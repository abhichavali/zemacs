//! zemacs-latex — one LaTeX fragment in, one bitmap out.
//!
//! This is `org-latex-preview`'s engine and nothing else: it knows how to turn
//! `$E = mc^2$` into pixels the renderer can upload as a texture, and it does
//! not know that org, buffers or windows exist.
//!
//! The pipeline is Emacs': **`latex` → DVI → `dvipng` → PNG → RGBA**. Not
//! `pdflatex`, because a PDF has to go through a rasterizer we would then have
//! to link (poppler, mupdf, ghostscript); DVI is a page-description format so
//! simple that `dvipng` is a 2 MB self-contained converter, it is the path every
//! Emacs user has already exercised, and its output is exactly what we want —
//! a tight-cropped, transparent-background, single-colour bitmap.
//!
//! What makes the difference between "renders" and "usable":
//!
//! * **Many at a time.** Nearly all of a cold render is `latex` starting up and
//!   reading `amsmath`, not typesetting. So a run takes as many fragments as are
//!   waiting, one per page, and the preamble is dumped once into a format file
//!   that later runs load instead of reading. A paper with 367 different
//!   equations took 45 s at one process pair each and takes about 0.1 s in one
//!   batch; a single fragment takes about 45 ms, which is what lets an equation
//!   be previewed while it is being typed. [`render_all`] is that, and
//!   [`Queue`] is a thread that does it for whoever cannot wait.
//! * **A bad fragment is its own problem.** Every fragment is set in a box of its
//!   own between two marks in the log, so an error is charged to the fragment it
//!   happened in, and the ones after it are set again if it took them with it.
//! * **Transparent background, themed foreground.** The image lands on the
//!   editor's own background, so `-bg Transparent` and `-fg` the theme colour.
//!   dvipng then writes a 16-entry palette whose colour is constant and whose
//!   *alpha* carries the antialiasing, which is precisely straight-alpha RGBA
//!   once expanded.
//! * **Depth.** Text sits on a baseline; `$x_1$` hangs below it. [`Preview::depth`]
//!   is how far, in pixels, so an inline preview can be placed against a line of
//!   text instead of floating.
//! * **Width.** A numbered equation has its number at the right margin, so it is
//!   set at the width of the text it is in ([`Setting::width`]) and drawn against
//!   that margin. Nothing else depends on the width.
//! * **Cache.** Keyed on everything that decides the pixels and kept on disk, a
//!   re-preview is a file read and a PNG decode, and it survives a restart.

use std::collections::hash_map::DefaultHasher;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use std::{fs, io};

use anyhow::{anyhow, bail, Context, Result};

/// How long either child gets before it is killed. Generous, because the very
/// first `dvipng` run on a machine can stop to build a font cache; a warm
/// preview is well under a second.
const TIMEOUT: Duration = Duration::from_secs(20);

/// TeX's point, 1/72.27 in — *not* the 1/72 in PostScript point. `\the\dp0`
/// prints in these, and dvipng's `-D` is in real dots per inch.
const TEX_PT_PER_INCH: f64 = 72.27;

/// Marks `\typeout`ed around each fragment of a run. Anything that cannot appear
/// in TeX's own log chatter will do.
const BEGIN_TAG: &str = "ZEMACSBEGIN";
const END_TAG: &str = "ZEMACSEND";

/// The most fragments one run is given. A run's results arrive together, so this
/// is how long a screenful waits for the rest of a long document, against the
/// 40 ms a run costs whatever is in it.
const BATCH: usize = 64;

/// What every document starts with. `amsmath` and `amssymb` because real math
/// needs `align`, `\text` and half the symbols people actually type; the rest
/// are what papers reach for, and only where they are installed, since a small
/// TeX has not got them all. `\pagestyle{empty}` because a page number is ink,
/// and `-T tight` would crop to include it and everything between.
const PREAMBLE: &str = concat!(
    "\\documentclass{article}\n",
    "\\usepackage{amsmath}\n",
    "\\usepackage{amssymb}\n",
    "\\IfFileExists{mathtools.sty}{\\usepackage{mathtools}}{}\n",
    "\\IfFileExists{bm.sty}{\\usepackage{bm}}{}\n",
    "\\IfFileExists{mathrsfs.sty}{\\usepackage{mathrsfs}}{}\n",
    "\\IfFileExists{cancel.sty}{\\usepackage{cancel}}{}\n",
    "\\IfFileExists{xcolor.sty}{\\usepackage{xcolor}}{}\n",
    "\\pagestyle{empty}\n",
    "\\nofiles\n",
);

/// What the pages of a run are made with: a fragment's box is measured, reported
/// and shipped, and a display one is set in a column of the width asked for. A box
/// an error left empty is made one of nothing, since TeX ships no page for a void
/// one and every page after it would be taken for the fragment before its own.
const MACROS: &str = concat!(
    "\\newcommand\\ZemacsEnd[1]{\\typeout{ZEMACSEND #1 \\the\\dp0}\\ifvoid0 \\setbox0\\hbox{}\\fi\\shipout\\box0 }\n",
    "\\newcommand\\ZemacsWidth[1]{\\hsize#1\\textwidth#1\\columnwidth#1\\linewidth#1\\parindent0pt }\n",
);

/// Packages that lay out a page, or need another engine. A fragment has no page,
/// so leaving them out of a preview changes nothing in it, and some of them stop
/// `latex` outright.
const LAYOUT_PACKAGES: &[&str] = &[
    "geometry", "hyperref", "fancyhdr", "titlesec", "setspace", "parskip", "inputenc", "fontenc",
    "babel", "fontspec", "polyglossia", "graphicx", "caption", "subcaption", "float", "enumitem",
    "listings", "minted", "biblatex", "natbib", "cleveref", "microtype", "authblk", "lineno",
    "fullpage", "a4wide", "tocloft", "url", "booktabs", "longtable", "wrapfig", "rotating", "ulem",
    "capt-of",
];

/// Everything but the fragment itself that decides how it comes out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Setting {
    /// dvipng's resolution. See [`dpi_for_em`].
    pub dpi: u32,
    /// The colour of the glyphs.
    pub color: (u8, u8, u8),
    /// The document's own preamble lines: `\newcommand`s and `\usepackage`s.
    pub preamble: String,
    /// The column a display fragment is set in, in TeX points, and 0 for
    /// `article`'s own 345. Only a numbered equation comes out differently.
    pub width: u32,
}

/// A rendered fragment.
#[derive(Clone, PartialEq, Eq)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    /// Rows top to bottom, `width * height * 4` bytes, `R G B A` per pixel,
    /// stride `width * 4`, **straight** (not premultiplied) alpha. The RGB is
    /// the colour passed to [`render`] in *every* pixel, transparent ones
    /// included; only the alpha varies. So it is a coverage mask that can be
    /// blended over any background, and a filtered scale cannot smear some
    /// other colour into the glyph edges.
    pub rgba: Vec<u8>,
    /// Pixels the image descends *below* the text baseline — always `>= 0`, and
    /// `0` for a fragment that sits entirely on the line (`$E = mc^2$`). To
    /// place the image against a line of text, put its bottom edge `depth`
    /// pixels below that line's baseline.
    pub depth: u32,
}

impl std::fmt::Debug for Preview {
    /// Without this, one `{:?}` of a failed assertion prints a megabyte of
    /// pixel values into the test output.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preview")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("depth", &self.depth)
            .field("rgba", &format_args!("{} bytes", self.rgba.len()))
            .finish()
    }
}

/// Render one fragment, delimiters and all — `$x^2$`, `\[…\]`,
/// `\begin{align}…\end{align}` are all pasted into the document body verbatim,
/// because each is already valid LaTeX there. A display fragment may have
/// `\setcounter{equation}{N}` in front of it, which is how it gets its number.
///
/// Hits the disk cache first; a cold render shells out.
///
/// Errors are for the status line: a missing toolchain, a TeX syntax error (the
/// offending `!` line from the log), a timeout. Never panics.
pub fn render(source: &str, setting: &Setting) -> Result<Preview> {
    render_all(&[source], setting).pop().expect("one answer per fragment")
}

/// The fragment as the cache has it, without running anything.
pub fn cached(source: &str, setting: &Setting) -> Option<Preview> {
    load(&cache_path(source, setting)?, setting.color)
}

/// [`render`], for as many fragments as there are, in one run of TeX: one answer
/// each, in order.
pub fn render_all(sources: &[&str], setting: &Setting) -> Vec<Result<Preview>> {
    let mut out: Vec<Option<Result<Preview>>> = sources
        .iter()
        .map(|source| match refuse(source) {
            Some(why) => Some(Err(anyhow!("{why}"))),
            None => cached(source, setting).map(Ok),
        })
        .collect();
    let mut left: Vec<usize> = (0..sources.len()).filter(|&i| out[i].is_none()).collect();
    while !left.is_empty() {
        let batch: Vec<usize> = left.drain(..left.len().min(BATCH)).collect();
        let these: Vec<&str> = batch.iter().map(|&i| sources[i]).collect();
        match run_tex(&these, setting) {
            Ok(done) => {
                let mut again = Vec::new();
                for (&i, one) in batch.iter().zip(done) {
                    match one {
                        Set::Done(answer) => out[i] = Some(answer),
                        Set::Lost => again.push(i),
                    }
                }
                // At least one fragment of every run has an answer, so this ends.
                left.splice(0..0, again);
            }
            // No TeX, or no answer from it: the same for every one of them.
            Err(e) => {
                let why = format!("{e:#}");
                for i in batch.into_iter().chain(left.drain(..)) {
                    out[i] = Some(Err(anyhow!("{why}")));
                }
            }
        }
    }
    out.into_iter().map(|one| one.expect("every fragment was answered")).collect()
}

/// Why a fragment is not worth a run, if it is not.
///
/// The braces are the one that matters: an unclosed one takes the rest of the
/// run's document as its argument, so every fragment after it would be lost with
/// it. It is also what every fragment looks like half-typed.
fn refuse(source: &str) -> Option<&'static str> {
    if source.trim().is_empty() {
        // LaTeX is perfectly happy to typeset nothing, and dvipng crops it to a
        // 1x1 transparent dot. Better to say so than to hand back a ghost.
        return Some("nothing to preview");
    }
    let (mut depth, mut chars) = (0i32, source.chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '%' => drop(chars.find(|&c| c == '\n')),
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return Some("a } with no {");
        }
    }
    (depth > 0).then_some("a { with no }")
}

/// Are both binaries there? For a caller that would rather say "install TeX
/// Live" up front than let the first preview fail.
pub fn available() -> bool {
    ["latex", "dvipng"].iter().all(|name| {
        Command::new(program(name))
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    })
}

/// The dvipng resolution that makes a preview match text drawn `px` pixels to
/// the em. `article`'s body font is 10pt, so one em of the document is 10 TeX
/// points and `px` pixels have to cover them.
pub fn dpi_for_em(px: f32) -> u32 {
    (f64::from(px) / 10.0 * TEX_PT_PER_INCH).round().clamp(30.0, 1200.0) as u32
}

// --- the document ---------------------------------------------------------

/// A fragment without the `\setcounter{equation}{N}` it may start with.
fn unnumbered(source: &str) -> &str {
    let s = source.trim_start();
    match s.strip_prefix("\\setcounter{equation}{") {
        Some(rest) => rest.split_once('}').map_or(s, |(_, s)| s.trim_start()),
        None => s,
    }
}

/// Is this display math, i.e. does it belong on a line of its own? Display math
/// cannot go in an `\hbox`, which is how the inline case measures its depth.
pub fn is_display(source: &str) -> bool {
    let s = unnumbered(source);
    s.starts_with("$$") || s.starts_with("\\[") || s.starts_with("\\begin{")
}

/// Whether a fragment has an equation number, and so depends on the width it is
/// set at: amsmath's numbering environments, or any `\tag`.
pub fn is_numbered(source: &str) -> bool {
    let s = unnumbered(source);
    let env = s.strip_prefix("\\begin{").and_then(|r| r.split_once('}')).map_or("", |(name, _)| name);
    let numbers = ["equation", "align", "gather", "multline", "flalign", "alignat", "eqnarray"];
    is_display(source) && (s.contains("\\tag{") || numbers.contains(&env))
}

/// The document one run typesets: a page per fragment, each set in a box of its
/// own between two marks in the log.
///
/// Boxed so TeX can be *asked* for the depth: `\the\dp0` is exact and needs
/// nothing installed. dvipng's own `--depth` would be the obvious answer and is
/// what Emacs' preview-latex uses, but it only means anything when `preview.sty`
/// is loaded — without it dvipng measures from the page origin. `preview.sty` is
/// not in BasicTeX, so requiring it would make previews work on some TeX
/// installs and not others.
fn document(sources: &[&str], width: u32) -> String {
    let mut out = String::from("\\begin{document}\n");
    let width = if width == 0 { 345 } else { width };
    for (i, source) in sources.iter().enumerate() {
        let set = match is_display(source) {
            true => format!("\\vbox{{\\ZemacsWidth{{{width}pt}}{source}\n}}"),
            false => format!("\\hbox{{{source}}}"),
        };
        out += &format!("\\typeout{{{BEGIN_TAG} {i}}}\\setbox0{set}\n\\ZemacsEnd{{{i}}}\n");
    }
    out + "\\end{document}\n"
}

/// The preamble a run is set with: ours, and what of the document's own means
/// anything to a fragment.
fn preamble(own: &str) -> String {
    let own: Vec<String> = own.lines().filter_map(own_line).collect();
    format!("{PREAMBLE}{}\n{MACROS}", own.join("\n"))
}

/// One preamble line of the document's, as a preview wants it. A `\usepackage` is
/// for the packages that are installed and are about more than the page: a
/// missing one stops TeX, and with it every equation in the file.
fn own_line(line: &str) -> Option<String> {
    let line = line.trim();
    let Some(rest) = line.strip_prefix("\\usepackage") else {
        return (!line.is_empty()).then(|| line.to_string());
    };
    let (options, names) = match rest.strip_prefix('[') {
        Some(rest) => rest.split_once(']').map(|(o, names)| (format!("[{o}]"), names))?,
        None => (String::new(), rest),
    };
    let names = names.strip_prefix('{')?.split_once('}')?.0;
    let kept: Vec<String> = names
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty() && !LAYOUT_PACKAGES.contains(name))
        .map(|name| format!("\\IfFileExists{{{name}.sty}}{{\\usepackage{options}{{{name}}}}}{{}}"))
        .collect();
    (!kept.is_empty()).then(|| kept.join("\n"))
}

// --- shelling out ---------------------------------------------------------

/// What became of one fragment of a run.
enum Set {
    Done(Result<Preview>),
    /// An earlier one's error took it along, so it has not been tried at all.
    Lost,
}

/// Run the two children in a scratch directory, and say what became of each
/// fragment. At least one is [`Set::Done`]. An error is about the run as a whole.
fn run_tex(sources: &[&str], setting: &Setting) -> Result<Vec<Set>> {
    let dir = TempDir::new()?;
    let head = preamble(&setting.preamble);
    let body = document(sources, setting.width);

    let format = format_file(&head);
    let mut log = match &format {
        Some(path) => typeset(&dir.0, &body, Some(path))?,
        None => String::new(),
    };
    // No format, or one that TeX will not load, which is what an update of TeX
    // makes of it. Reading the preamble is slower and always works.
    if !log.contains(BEGIN_TAG) {
        if let Some(path) = &format {
            let _ = fs::remove_file(path);
        }
        log = typeset(&dir.0, &format!("{head}{body}"), None)?;
    }
    if !log.contains(BEGIN_TAG) {
        bail!("{}", tex_error(&log).unwrap_or_else(|| "LaTeX could not start".into()));
    }

    let verdicts = verdicts(&log, sources.len());
    // A page for every fragment that got to its end, in order.
    let pages: Vec<usize> = (0..sources.len()).filter(|&i| verdicts[i].depth.is_some()).collect();
    if pages.iter().any(|&i| verdicts[i].error.is_none()) {
        rasterise(&dir.0, setting)?;
    }
    let image = |i: usize, depth: f64| -> Result<Preview> {
        let page = pages.iter().position(|&p| p == i).expect("it has a depth, so it has a page") + 1;
        let png = fs::read(dir.0.join(format!("f{page}.png"))).context("dvipng wrote no image")?;
        let depth = (depth * f64::from(setting.dpi) / TEX_PT_PER_INCH).round().max(0.0) as u32;
        // Store before decoding: a cache we failed to write is not an error, and a
        // decode failure is one we want reported rather than silently re-run.
        if let Some(path) = cache_path(sources[i], setting) {
            store(&path, depth, &png);
        }
        decode(&png, depth, setting.color)
    };

    let mut lost = false;
    Ok(verdicts
        .into_iter()
        .enumerate()
        .map(|(i, v)| match (v.error, v.depth) {
            _ if lost => Set::Lost,
            (Some(why), depth) => {
                lost = depth.is_none();
                Set::Done(Err(anyhow!("{why}")))
            }
            (None, Some(depth)) => Set::Done(image(i, depth)),
            // It never ended and nothing was said about it. TeX gives up after a
            // hundred errors, say: whoever is first here is to blame or alone.
            (None, None) => {
                lost = true;
                Set::Done(Err(anyhow!("LaTeX failed to typeset the fragment")))
            }
        })
        .collect())
}

/// One run of `latex` over `tex`, as its log.
///
/// `nonstopmode` is what stops TeX sitting at its `?` prompt forever on a bad
/// fragment; a null stdin means even a prompt we did not anticipate reads EOF and
/// gives up. Not `-halt-on-error`: the next fragment is worth going on for.
/// `-no-shell-escape` because the fragment comes out of a buffer, and `\write18`
/// in an org file someone mailed you should not run commands.
fn typeset(dir: &Path, tex: &str, format: Option<&Path>) -> Result<String> {
    fs::write(dir.join("f.tex"), tex).context("writing the LaTeX job")?;
    let _ = fs::remove_file(dir.join("f.log"));
    let format = format.map(|f| format!("-fmt={}", f.with_extension("").display()));
    let mut args = vec!["-interaction=nonstopmode", "-no-shell-escape"];
    args.extend(format.as_deref());
    args.push("f.tex");
    run(&program("latex"), &args, dir)?;
    let log = fs::read(dir.join("f.log")).unwrap_or_default();
    Ok(String::from_utf8_lossy(&log).into_owned())
}

/// Every page of `f.dvi` as `f1.png`, `f2.png`, ...
///
/// `-T tight` crops to the ink, which is what makes the result a fragment rather
/// than a page with a fragment in the corner.
fn rasterise(dir: &Path, setting: &Setting) -> Result<()> {
    let (r, g, b) = setting.color;
    let part = |v: u8| f64::from(v) / 255.0;
    let fg = format!("rgb {:.3} {:.3} {:.3}", part(r), part(g), part(b));
    let dpi = setting.dpi.to_string();
    let args = ["-q", "-D", &dpi, "-T", "tight", "-bg", "Transparent", "-fg", &fg, "-o", "f%d.png", "f.dvi"];
    match run(&program("dvipng"), &args, dir)? {
        true => Ok(()),
        false => bail!("dvipng could not convert the fragment"),
    }
}

/// What a log says about one fragment: the first error between its marks, and its
/// depth in TeX points if it got to its end.
#[derive(Debug, Default, PartialEq)]
struct Verdict {
    error: Option<String>,
    depth: Option<f64>,
}

fn verdicts(log: &str, n: usize) -> Vec<Verdict> {
    let mut out: Vec<Verdict> = (0..n).map(|_| Verdict::default()).collect();
    let mut at = None;
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix(BEGIN_TAG) {
            at = rest.trim().parse::<usize>().ok().filter(|&i| i < n);
        } else if let Some(rest) = line.strip_prefix(END_TAG) {
            let mut words = rest.split_whitespace();
            let i = words.next().and_then(|w| w.parse::<usize>().ok()).filter(|&i| i < n);
            let depth = words.next().and_then(|w| w.strip_suffix("pt")).and_then(|w| w.parse().ok());
            if let Some(i) = i {
                out[i].depth = Some(depth.unwrap_or(0.0));
            }
            at = None;
        } else if let (Some(i), Some(why)) = (at, line.strip_prefix("! ")) {
            out[i].error.get_or_insert_with(|| why.trim_end().to_string());
        }
    }
    out
}

/// The format file with `head` already read into it, made if there is none. A
/// format is what `latex` itself is: TeX's memory, dumped. `None` when one cannot
/// be made, and then the preamble is read by every run.
fn format_file(head: &str) -> Option<PathBuf> {
    let dir = cache_dir();
    fs::create_dir_all(&dir).ok()?;
    let mut hasher = DefaultHasher::new();
    head.hash(&mut hasher);
    let path = dir.join(format!("{:016x}.fmt", hasher.finish()));
    if path.is_file() {
        return Some(path);
    }
    let scratch = TempDir::new().ok()?;
    fs::write(scratch.0.join("head.tex"), format!("{head}\\dump\n")).ok()?;
    let args = ["-ini", "-interaction=nonstopmode", "-no-shell-escape", "-jobname=head", "&latex", "head.tex"];
    // Its status is not the question: a mistake in the document's own preamble is
    // reported and stepped over, and the rest is still worth having.
    run(&program("latex"), &args, &scratch.0).ok()?;
    // Under a name of its own first, and then renamed: another window may be
    // making the same one.
    let part = path.with_extension(format!("{}.part", std::process::id()));
    fs::copy(scratch.0.join("head.fmt"), &part).ok()?;
    fs::rename(&part, &path).ok()?;
    Some(path)
}

/// Spawn `program`, wait for it, kill it if it overruns. `Ok(false)` means it
/// ran and failed, which is the caller's cue to go read the log.
///
/// Both children are silenced rather than piped: nothing we need is on stdout
/// (the depth and the errors are both in the `.log`), and a pipe nobody drains
/// is a deadlock waiting for a verbose enough error message.
fn run(program: &Path, args: &[&str], cwd: &Path) -> Result<bool> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => anyhow!(
                "{} not found — install TeX Live, or put it on PATH",
                program.display()
            ),
            _ => anyhow!("cannot run {}: {e}", program.display()),
        })?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait().context("waiting for TeX")? {
            Some(status) => return Ok(status.success()),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait(); // reap, so we leave no zombie behind
                bail!(
                    "{} did not finish in {}s",
                    program.display(),
                    TIMEOUT.as_secs()
                );
            }
            // 2 ms: a run is some 40 of them, and somebody may be typing the
            // equation it is for. It used to be 50, which doubled a warm run.
            None => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}

/// Where a TeX binary actually is. A macOS app launched from Finder inherits a
/// PATH without `/Library/TeX/texbin`, which is the only place MacTeX puts its
/// binaries — so previews would work from a terminal and mysteriously not from
/// the Dock.
fn program(name: &str) -> PathBuf {
    let mactex = Path::new("/Library/TeX/texbin").join(name);
    if mactex.is_file() {
        mactex
    } else {
        PathBuf::from(name)
    }
}

/// The first real complaint in a TeX log. TeX writes errors as a line starting
/// `!`, followed by context.
fn tex_error(log: &str) -> Option<String> {
    let line = log.lines().find(|l| l.starts_with('!'))?;
    Some(line.trim_start_matches("! ").trim_end().to_string())
}

/// A scratch directory that deletes itself. TeX scatters `.aux`, `.log` and
/// `.dvi` next to its input, so it gets a directory rather than a file, and the
/// [`Drop`] is what keeps a failed or panicking render from leaving it behind.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("zemacs-latex-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).context("creating a scratch directory")?;
        Ok(TempDir(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// --- PNG ------------------------------------------------------------------

/// Expand dvipng's output to straight-alpha RGBA.
///
/// dvipng writes a 4-bit palette PNG plus a `tRNS` chunk: one colour, sixteen
/// alphas. `EXPAND` turns the palette into RGB and `tRNS` into an alpha
/// channel, `ALPHA` covers the case where dvipng ever decides not to write a
/// `tRNS`, and `STRIP_16` guarantees 8 bits a sample.
///
/// The RGB is then overwritten with `color` throughout. dvipng leaves the fully
/// transparent palette entry *white* — invisible under normal blending, but a
/// white halo the moment anything filters or premultiplies the texture.
fn decode(bytes: &[u8], depth: u32, color: (u8, u8, u8)) -> Result<Preview> {
    use png::{ColorType, Transformations};

    let mut decoder = png::Decoder::new(io::Cursor::new(bytes));
    decoder.set_transformations(
        Transformations::EXPAND | Transformations::ALPHA | Transformations::STRIP_16,
    );
    let mut reader = decoder.read_info().context("dvipng wrote an unreadable PNG")?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf).context("truncated PNG")?;
    buf.truncate(info.buffer_size());

    let mut rgba: Vec<u8> = match info.color_type {
        ColorType::Rgba => buf,
        ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        ColorType::GrayscaleAlpha => {
            buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        ColorType::Indexed => bail!("PNG palette was not expanded"),
    };
    for px in rgba.chunks_exact_mut(4) {
        px[..3].copy_from_slice(&[color.0, color.1, color.2]);
    }
    let (width, height) = (info.width, info.height);
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        bail!("PNG is {width}x{height} but decoded to {} bytes", rgba.len());
    }
    Ok(Preview {
        width,
        height,
        rgba,
        depth,
    })
}

// --- cache ----------------------------------------------------------------

/// Where previews live between runs: `~/Library/Caches/zemacs/latex` on macOS,
/// `$XDG_CACHE_HOME/zemacs/latex` (or `~/.cache/...`) elsewhere. Regenerable,
/// so a cache directory and not a data one — deleting it costs a re-render.
pub fn cache_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(xdg).join("zemacs").join("latex");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        home.join("Library/Caches/zemacs/latex")
    } else {
        home.join(".cache/zemacs/latex")
    }
}

/// The cache file for a fragment, creating the directory on the way. `None` when
/// the directory cannot be made — then every render is a cold one, which is slow
/// but correct.
///
/// Hashing the *preamble* along with the fragment means a change to
/// [`PREAMBLE`] invalidates every entry for free. The width is only in it for a
/// fragment that it changes, so resizing a window costs the numbered equations.
///
/// ponytail: `DefaultHasher` is SipHash-1-3 with a fixed key. It is not
/// promised to be stable across Rust releases, so a toolchain upgrade costs one
/// cold cache; and a 64-bit collision would show the wrong preview, which needs
/// ~4 billion distinct fragments to become likely. A real digest is one
/// dependency away if either ever matters.
fn cache_path(source: &str, setting: &Setting) -> Option<PathBuf> {
    let dir = cache_dir();
    fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{:016x}.preview", key(source, setting))))
}

/// A number for exactly what decides a fragment's pixels: equal for two that come
/// out the same.
pub fn key(source: &str, setting: &Setting) -> u64 {
    let width = if is_numbered(source) { setting.width } else { 0 };
    let mut hasher = DefaultHasher::new();
    (source, preamble(&setting.preamble), width, setting.dpi, setting.color).hash(&mut hasher);
    hasher.finish()
}

/// An entry is the depth in decimal, a newline, then dvipng's PNG verbatim —
/// one file, one read, and still a PNG you can look at with `tail -c +N`.
///
/// Anything unexpected in it is a miss, never an error: a cache is a place a
/// half-written file or a leftover from an older format is normal.
fn load(path: &Path, color: (u8, u8, u8)) -> Option<Preview> {
    let bytes = fs::read(path).ok()?;
    let split = bytes.iter().position(|&b| b == b'\n')?;
    let depth = std::str::from_utf8(&bytes[..split]).ok()?.parse().ok()?;
    decode(&bytes[split + 1..], depth, color).ok()
}

/// Write through a temporary name and rename, so a reader never sees half a
/// file — two windows previewing the same fragment at once is normal.
fn store(path: &Path, depth: u32, png: &[u8]) {
    let mut entry = format!("{depth}\n").into_bytes();
    entry.extend_from_slice(png);
    let tmp = path.with_extension("part");
    if fs::write(&tmp, &entry).is_ok() && fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

// --- background rendering -------------------------------------------------

/// One fragment to render, under a name of the caller's.
#[derive(Clone, Debug)]
pub struct Job {
    pub id: u64,
    pub source: String,
    pub setting: Setting,
}

/// What a [`Queue`] hands back: the jobs of a run, each with its answer.
pub type Finished = Vec<(Job, Result<Preview, String>)>;

/// A thread that renders whatever is waiting, as many to a run as there are.
///
/// The thread that asks must not wait: it is the one that evaluates every binding
/// and hook. So [`Queue::push`] returns at once and `done` is called, on the
/// queue's thread, with each run's answers.
///
/// The order is the caller's, first come first served, except that an `urgent` job
/// goes to the front: it is the equation under somebody's cursor. A job with the
/// name of one still waiting takes its place, which is what a burst of keystrokes
/// in one equation is.
pub struct Queue {
    waiting: Arc<(Mutex<VecDeque<Job>>, Condvar)>,
}

impl Queue {
    pub fn new(done: impl Fn(Finished) + Send + 'static) -> Queue {
        let waiting: Arc<(Mutex<VecDeque<Job>>, Condvar)> = Arc::default();
        let theirs = waiting.clone();
        std::thread::Builder::new()
            .name("zemacs-latex".into())
            .spawn(move || loop {
                let batch = {
                    let (lock, arrived) = &*theirs;
                    let mut jobs = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while jobs.is_empty() {
                        jobs = arrived.wait(jobs).unwrap_or_else(|e| e.into_inner());
                    }
                    take_run(&mut jobs)
                };
                let sources: Vec<&str> = batch.iter().map(|j| j.source.as_str()).collect();
                let answers = render_all(&sources, &batch[0].setting);
                // `{:#}` flattens anyhow's context chain into one line, which is
                // the shape a status line wants.
                let answers = answers.into_iter().map(|a| a.map_err(|e| format!("{e:#}")));
                let finished = batch.iter().cloned().zip(answers).collect();
                done(finished);
            })
            .expect("failed to spawn latex thread");
        Queue { waiting }
    }

    /// Queue a fragment. Never blocks.
    pub fn push(&self, job: Job, urgent: bool) {
        let (lock, arrived) = &*self.waiting;
        let mut jobs = lock.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|j| j.id != job.id);
        match urgent {
            true => jobs.push_front(job),
            false => jobs.push_back(job),
        }
        arrived.notify_one();
    }

    /// Forget everything still waiting.
    pub fn clear(&self) {
        self.waiting.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// The next run's jobs: the first in the queue, and those after it that are set
/// the same way, since a run has one size, one colour and one preamble.
fn take_run(jobs: &mut VecDeque<Job>) -> Vec<Job> {
    let setting = jobs.front().expect("something is waiting").setting.clone();
    let (mut run, mut rest) = (Vec::new(), VecDeque::new());
    for job in jobs.drain(..) {
        match run.len() < BATCH && job.setting == setting {
            true => run.push(job),
            false => rest.push_back(job),
        }
    }
    *jobs = rest;
    run
}

#[cfg(test)]
mod tests {
    use super::*;

    const FG: (u8, u8, u8) = (220, 220, 220);

    fn at(dpi: u32) -> Setting {
        Setting { dpi, color: FG, ..Setting::default() }
    }

    /// Every test that shells out is guarded on this: a machine without TeX
    /// should report "nothing to run here", not a wall of failures.
    fn toolchain() -> bool {
        static ONCE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ONCE.get_or_init(available)
    }

    /// A dpi nothing else will have cached, so a cache test starts cold.
    fn unique_dpi() -> u32 {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed) as u32;
        // 900+ dpi renders are still fast and are nobody's real setting.
        900 + (std::process::id() % 97) * 3 + n
    }

    #[test]
    fn a_fragment_renders_to_rgba_of_plausible_size() {
        if !toolchain() {
            return;
        }
        let p = render("$E = mc^2$", &at(200)).expect("render failed");
        assert!(p.width > 20 && p.width < 2000, "{p:?}");
        assert!(p.height > 5 && p.height < 500, "{p:?}");
        assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
        // Transparent background, so most of the image is alpha 0 and the ink
        // is the colour we asked for. A blank or black image fails both.
        assert!(p.rgba.chunks_exact(4).any(|px| px[3] > 200), "no ink: {p:?}");
        assert!(p.rgba.chunks_exact(4).any(|px| px[3] == 0), "opaque: {p:?}");
        // Every pixel, transparent ones included — a stray white would haloe.
        for px in p.rgba.chunks_exact(4) {
            assert_eq!((px[0], px[1], px[2]), FG, "not the requested colour");
        }
    }

    /// The whole point of returning a depth: `$x_1$` hangs below its baseline
    /// and `$xx$` does not.
    #[test]
    fn a_subscript_descends_below_the_baseline_and_plain_text_does_not() {
        if !toolchain() {
            return;
        }
        assert_eq!(render("$xx$", &at(200)).unwrap().depth, 0);
        assert!(render("$x_1$", &at(200)).unwrap().depth > 0);
    }

    #[test]
    fn display_math_renders_in_every_delimiter_org_uses() {
        if !toolchain() {
            return;
        }
        for src in [
            "$$x + y$$",
            "\\[x + y\\]",
            "\\begin{align}a &= b\\\\c &= d\\end{align}",
        ] {
            let p = render(src, &at(150)).unwrap_or_else(|e| panic!("{src}: {e:#}"));
            assert!(p.width > 0 && p.height > 0, "{src}: {p:?}");
        }
    }

    #[test]
    fn the_second_render_of_a_fragment_comes_from_the_cache() {
        if !toolchain() {
            return;
        }
        let (src, dpi) = ("$1 + 1 = 2$", unique_dpi());
        let path = cache_path(src, &at(dpi)).expect("no cache directory");
        let _ = fs::remove_file(&path);

        let cold = render(src, &at(dpi)).expect("cold render failed");
        assert!(path.is_file(), "nothing was cached at {}", path.display());

        let start = Instant::now();
        let warm = render(src, &at(dpi)).expect("warm render failed");
        assert_eq!(cold, warm, "the cache returned different pixels");
        assert!(
            start.elapsed() < Duration::from_millis(100),
            "a cache hit took {:?} — it shelled out again",
            start.elapsed()
        );
        let _ = fs::remove_file(&path);
    }

    /// Truncated, empty and outright wrong cache entries all have to read as a
    /// miss; an editor that cannot start because of a bad cache file is worse
    /// than one that re-renders.
    #[test]
    fn a_corrupt_cache_entry_is_a_miss_not_a_failure() {
        let dir = TempDir::new().unwrap();
        let path = dir.0.join("junk.preview");
        for junk in [&b""[..], b"\n", b"12\nnot a png", b"no newline at all", b"9\n\x89PNG"] {
            fs::write(&path, junk).unwrap();
            assert!(load(&path, FG).is_none(), "{junk:?} was accepted");
        }
        assert!(load(&dir.0.join("absent.preview"), FG).is_none());
    }

    #[test]
    fn a_malformed_fragment_reports_the_latex_error_instead_of_hanging() {
        if !toolchain() {
            return;
        }
        let start = Instant::now();
        let err = render("$\\thisIsNotACommand$", &at(150)).unwrap_err();
        // TeX would sit at its `?` prompt forever without nonstopmode.
        assert!(start.elapsed() < TIMEOUT, "it hung");
        let msg = format!("{err:#}");
        assert!(msg.contains("Undefined control sequence"), "unhelpful: {msg}");
    }

    /// `\end{document}` with no `\begin` is the other flavour of broken: TeX
    /// runs to completion but produces nothing to convert.
    #[test]
    fn an_empty_fragment_fails_cleanly() {
        if !toolchain() {
            return;
        }
        assert!(render("", &at(150)).is_err());
    }

    #[test]
    fn a_missing_binary_is_reported_rather_than_panicking() {
        let dir = TempDir::new().unwrap();
        let err = run(Path::new("zemacs-no-such-binary"), &[], &dir.0).unwrap_err();
        assert!(format!("{err:#}").contains("not found"), "{err:#}");
    }

    /// TeX's `.aux`/`.log`/`.dvi` litter is confined to a scratch directory
    /// whose [`Drop`] deletes it, which is what makes the error and panic paths
    /// clean up too — there is no other exit from [`run_tex`].
    #[test]
    fn a_scratch_directory_deletes_itself() {
        let path = {
            let dir = TempDir::new().unwrap();
            fs::write(dir.0.join("f.log"), "litter").unwrap();
            assert!(dir.0.is_dir());
            dir.0.clone()
        };
        assert!(!path.exists(), "{} survived", path.display());
    }

    /// The whole reason a run takes many: what goes wrong in one is about that one.
    #[test]
    fn a_bad_fragment_in_a_run_does_not_cost_the_others_theirs() {
        if !toolchain() {
            return;
        }
        let good = render("$a_1$", &at(140)).unwrap();
        let sources = [
            "$a_1$",
            "$\\thisIsNotACommand$",
            "$\\frac{1}{2$",                                // never closed: not run at all
            "\\[\\begin{matrix}a\\]",                      // closed by the wrong thing
            "\\begin{tikzpicture}\\draw(0,0);\\end{tikzpicture}",
            "$a_1 $",                                       // the same pixels, another name
            "\\begin{align}a &= b\\\\ c &= d\\end{align}",
        ];
        let out = render_all(&sources, &at(140));
        let worked: Vec<bool> = out.iter().map(|r| r.is_ok()).collect();
        assert_eq!(worked, [true, false, false, false, false, true, true], "{out:?}");
        assert_eq!(out[5].as_ref().unwrap(), &good);
        let why = format!("{:#}", out[1].as_ref().unwrap_err());
        assert!(why.contains("Undefined control sequence"), "{why}");
    }

    #[test]
    fn a_numbered_equation_is_as_wide_as_the_text_and_has_the_number_it_was_given() {
        if !toolchain() {
            return;
        }
        let set = |width| Setting { width, ..at(144) };
        let eq = "\\begin{equation}a = b\\end{equation}";
        let (narrow, wide) = (render(eq, &set(300)).unwrap(), render(eq, &set(500)).unwrap());
        // From the equation in the middle to the number at the edge: half of what
        // the column grew by, at two pixels to the point.
        let grew = wide.width as i32 - narrow.width as i32;
        assert!((grew - 199).abs() < 5, "{narrow:?} {wide:?}");
        let seventh = render(&format!("\\setcounter{{equation}}{{6}}{eq}"), &set(300)).unwrap();
        assert_ne!(seventh.rgba, narrow.rgba, "(7) looks like (1)");
        // ...and nothing else cares how wide the text is.
        assert_eq!(key("\\[a = b\\]", &set(300)), key("\\[a = b\\]", &set(500)));
        assert_ne!(key(eq, &set(300)), key(eq, &set(500)));
    }

    #[test]
    fn a_documents_own_macros_are_there_and_its_page_layout_is_not() {
        if !toolchain() {
            return;
        }
        let setting = Setting {
            preamble: "\\usepackage[margin=1in]{geometry}\n\\usepackage{no-such-package}\n\\newcommand{\\RR}{\\mathbb{R}}".into(),
            ..at(150)
        };
        let theirs = render("$x \\in \\RR$", &setting).unwrap_or_else(|e| panic!("{e:#}"));
        assert_eq!(theirs, render("$x \\in \\mathbb{R}$", &at(150)).unwrap());
        assert_eq!(own_line("\\usepackage[margin=1in]{geometry}"), None);
        assert_eq!(own_line("  "), None);
        assert_eq!(
            own_line("\\usepackage{bm, geometry}").as_deref(),
            Some("\\IfFileExists{bm.sty}{\\usepackage{bm}}{}")
        );
    }

    #[test]
    fn braces_are_counted_the_way_tex_does() {
        for ok in ["$x$", "$\\{a\\}$", "$\\frac{1}{2}$", "\\[a % }\n\\]"] {
            assert_eq!(refuse(ok), None, "{ok}");
        }
        for bad in ["", "  ", "$\\frac{1}{2$", "$a}$", "$\\{a}$"] {
            assert!(refuse(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_queue_answers_every_job_and_an_urgent_one_goes_first() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let queue = Queue::new(move |finished| tx.send(finished).unwrap());
        // A run already under way, so that the rest have to wait and be sorted.
        let job = |id: u64, source: &str, dpi| Job { id, source: source.into(), setting: at(dpi) };
        for (id, source) in [(0, "$a$"), (1, "$b$"), (2, "$\\notacommand$")] {
            queue.push(job(id, source, 150), false);
        }
        queue.push(job(3, "$c$", 151), true);
        let (mut seen, end) = (Vec::new(), Instant::now() + Duration::from_secs(60));
        while seen.len() < 4 && Instant::now() < end {
            for (job, answer) in rx.recv_timeout(Duration::from_secs(60)).into_iter().flatten() {
                seen.push((job.id, answer.is_ok()));
            }
        }
        seen.sort();
        let works = toolchain();
        assert_eq!(seen, [(0, works), (1, works), (2, false), (3, works)]);
    }

    #[test]
    fn a_run_is_the_jobs_set_the_same_way_and_the_rest_keep_their_order() {
        let job = |id, dpi| Job { id, source: "$x$".into(), setting: at(dpi) };
        let mut jobs = VecDeque::from([job(0, 100), job(1, 125), job(2, 100), job(3, 125)]);
        let ids = |jobs: &[Job]| jobs.iter().map(|j| j.id).collect::<Vec<_>>();
        assert_eq!(ids(&take_run(&mut jobs)), [0, 2]);
        assert_eq!(ids(&take_run(&mut jobs)), [1, 3]);
    }

    #[test]
    fn display_math_is_told_apart_from_inline() {
        for src in [
            "$$x$$",
            "\\[x\\]",
            "\\begin{equation}x\\end{equation}",
            "  $$x$$",
            "\\setcounter{equation}{3}\\begin{align}x\\end{align}",
        ] {
            assert!(is_display(src), "{src}");
        }
        for src in ["$x$", "\\(x\\)", "$x$$y$"] {
            assert!(!is_display(src), "{src}");
        }
    }

    #[test]
    fn a_log_says_what_became_of_each_fragment() {
        let log = "This is pdfTeX\n! Not about any of them.\nZEMACSBEGIN 0\nZEMACSEND 0 1.49998pt\n\
                   ZEMACSBEGIN 1\n! Undefined control sequence.\nl.6 \\foo\n! Emergency.\nZEMACSEND 1 0.0pt\n\
                   ZEMACSBEGIN 2\n! Missing $ inserted.\n";
        let got = verdicts(log, 4);
        let wrong = |why: &str| Some(why.to_string());
        assert_eq!(got[0], Verdict { error: None, depth: Some(1.49998) });
        assert_eq!(got[1], Verdict { error: wrong("Undefined control sequence."), depth: Some(0.0) });
        assert_eq!(got[2], Verdict { error: wrong("Missing $ inserted."), depth: None });
        assert_eq!(got[3], Verdict::default());
        assert_eq!(tex_error(log).as_deref(), Some("Not about any of them."));
        assert_eq!(tex_error("nothing wrong here"), None);
    }

    #[test]
    fn dpi_scales_with_the_font_and_stays_sane() {
        assert!(dpi_for_em(16.0) > dpi_for_em(12.0));
        assert!((dpi_for_em(16.0) as i64 - 116).abs() < 3, "{}", dpi_for_em(16.0));
        assert!(dpi_for_em(0.0) >= 30 && dpi_for_em(1e9) <= 1200);
    }
}
