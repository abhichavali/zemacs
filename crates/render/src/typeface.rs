//! One open font, and which of a family's cuts it is.
//!
//! The `sdl3` crate opens a font by its file, and a file is not a cut. Menlo's
//! four are faces of one `.ttc`; SF Mono's six weights are named instances of
//! one variable `.ttf`, whose *default* is Light. Opened by name alone, the one
//! gives a smeared bold and the other a whole editor in a weight nobody chose.
//! SDL_ttf can open any of them by number, so [`Font`] is its handle with that
//! number in the constructor, and [`source`] is which number a cut is.

use super::*;
use sdl3::surface::Surface;
use sdl3::ttf::sys as ttf_sys;
use std::ffi::{CStr, CString};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Mutex;

/// An open font. Only what the renderer asks of one.
pub(crate) struct Font {
    raw: NonNull<ttf_sys::TTF_Font>,
    /// How far to the right it is struck a second time, in pixels, where the
    /// family has no bold. Nothing for every other cut.
    second_strike: f32,
}

/// How far apart the two strikes of an imitated bold are, in ems. The bolds people
/// draw are half as heavy again as their regular, which is nearer 0.045; at that
/// the `m` of a pixel face, whose gaps are two of its dots at the most, fills in.
const STRIKE: f32 = 0.03;

/// Where a cut's outlines are, and what has to be done to them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) path: PathBuf,
    /// The face's number in its file, with a variable font's named instance in
    /// the upper sixteen bits, counted from one. That is FreeType's own numbering.
    pub(crate) face: i64,
    /// The family has no such cut, so this one is struck twice or leaned over.
    pub(crate) fake_bold: bool,
    pub(crate) fake_italic: bool,
}

/// Held while a font is opened and while one is closed. FreeType keeps a list of its
/// faces that two threads may not change at once. The editor draws from one; the
/// tests open fonts from eight, and one run in some dozens died of it.
static FACES: Mutex<()> = Mutex::new(());

impl Font {
    pub(crate) fn open(path: &Path, face: i64, size: f32) -> anyhow::Result<Self> {
        use sdl3::sys::properties as props;
        ttf()?;
        let failed = || anyhow::anyhow!("{}", sdl3::get_error());
        let file = CString::new(path.as_os_str().as_encoded_bytes())?;
        // SAFETY: the properties live from here to the destroy below, SDL copies
        // the string it is given, and SDL_ttf was initialised by `ttf` and is
        // never quit.
        let raw = unsafe {
            let _one = FACES.lock();
            let p = props::SDL_CreateProperties();
            props::SDL_SetStringProperty(p, ttf_sys::TTF_PROP_FONT_CREATE_FILENAME_STRING, file.as_ptr());
            props::SDL_SetNumberProperty(p, ttf_sys::TTF_PROP_FONT_CREATE_FACE_NUMBER, face);
            props::SDL_SetFloatProperty(p, ttf_sys::TTF_PROP_FONT_CREATE_SIZE_FLOAT, size);
            let raw = ttf_sys::TTF_OpenFontWithProperties(p);
            props::SDL_DestroyProperties(p);
            raw
        };
        let font = Self { raw: NonNull::new(raw).ok_or_else(failed)?, second_strike: 0.0 };
        // macOS does not hint: CoreText draws the outline where it falls and lets
        // the resolution carry it. Snapping stems or heights to the pixel grid,
        // which is what every other setting does some of, is a font that looks
        // subtly wrong beside a native application. Compared glyph by glyph with
        // CoreText at four sizes, none is the closest at all of them.
        unsafe { ttf_sys::TTF_SetFontHinting(font.raw(), ttf_sys::TTF_HintingFlags::NONE) };
        Ok(font)
    }

    /// Draw only the outline of the letters from now on, reaching `px` pixels to
    /// each side of it.
    pub(crate) fn outlined(&mut self, px: i32) {
        unsafe { ttf_sys::TTF_SetFontOutline(self.raw(), px) };
    }

    pub(crate) fn raw(&self) -> *mut ttf_sys::TTF_Font {
        self.raw.as_ptr()
    }

    /// Imitate a cut the family does not have: FreeType leans the outlines, and a
    /// bold is the regular struck twice.
    ///
    /// Which is how a typewriter and a terminal made theirs. FreeType's own bold
    /// moves the outline out on every side: the counters of an `m` or an `e` close
    /// at the size of code, and the letters come out wider than their cells.
    fn fake(&mut self, bold: bool, italic: bool, size: f32) {
        if bold {
            self.second_strike = size * STRIKE;
        }
        if italic {
            unsafe { ttf_sys::TTF_SetFontStyle(self.raw(), ttf_sys::TTF_STYLE_ITALIC) };
        }
    }

    /// `text` in white on nothing. Not refused for a character the font lacks:
    /// that is drawn as a box, so ask [`Font::has`] first.
    pub(crate) fn white(&self, text: &str) -> Option<Surface<'static>> {
        let white = sdl3::sys::pixels::SDL_Color { r: 255, g: 255, b: 255, a: 255 };
        // SAFETY: the text is handed over with its length, and the surface is ours.
        let once = unsafe {
            let s = ttf_sys::TTF_RenderText_Blended(self.raw(), text.as_ptr().cast(), text.len(), white);
            (!s.is_null()).then(|| Surface::from_ll(s))
        }?;
        if self.second_strike > 0.0 { struck_twice(&once, self.second_strike) } else { Some(once) }
    }

    /// The width of `text` as one string, ink that leans out of it included.
    pub(crate) fn width(&self, text: &str) -> i32 {
        let (mut w, mut h) = (0, 0);
        // A zero length would mean "up to the NUL", and there is not one.
        if !text.is_empty() {
            unsafe { ttf_sys::TTF_GetStringSize(self.raw(), text.as_ptr().cast(), text.len(), &mut w, &mut h) };
        }
        w
    }

    /// How far `c` moves the pen, in fractions of a pixel.
    ///
    /// SDL_ttf only answers in whole ones, rounded up: 20 for JetBrains Mono's
    /// 19.2 at 32 pixels, and a grid four per cent looser than the font. A row of
    /// them rounds once.
    pub(crate) fn pitch(&self, c: char) -> f32 {
        const ROW: usize = 64;
        self.width(&String::from(c).repeat(ROW)) as f32 / ROW as f32
    }

    pub(crate) fn has(&self, c: char) -> bool {
        unsafe { ttf_sys::TTF_FontHasGlyph(self.raw(), c as u32) }
    }

    /// How far the ink of `c` reaches out of its box, to the left and above.
    pub(crate) fn overhang(&self, c: char) -> (i32, i32) {
        let (mut left, mut top) = (0, 0);
        let none = std::ptr::null_mut();
        // SAFETY: the font is open for as long as `self` is, and the measures not
        // wanted may be null.
        let known = unsafe { ttf_sys::TTF_GetGlyphMetrics(self.raw(), c.into(), &mut left, none, none, &mut top, none) };
        if known { ((-left).max(0), (top - self.ascent()).max(0)) } else { (0, 0) }
    }

    pub(crate) fn ascent(&self) -> i32 {
        unsafe { ttf_sys::TTF_GetFontAscent(self.raw()) }
    }

    pub(crate) fn line_spacing(&self) -> i32 {
        unsafe { ttf_sys::TTF_GetFontLineSkip(self.raw()) }
    }

    pub(crate) fn fixed_width(&self) -> bool {
        unsafe { ttf_sys::TTF_FontIsFixedWidth(self.raw()) }
    }

    pub(crate) fn family(&self) -> Option<String> {
        text_of(unsafe { ttf_sys::TTF_GetFontFamilyName(self.raw()) })
    }

    pub(crate) fn style(&self) -> String {
        text_of(unsafe { ttf_sys::TTF_GetFontStyleName(self.raw()) }).unwrap_or_default()
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        let _one = FACES.lock();
        // SAFETY: nothing else closes it, and SDL_ttf is never quit.
        unsafe { ttf_sys::TTF_CloseFont(self.raw()) }
    }
}

fn text_of(s: *const std::ffi::c_char) -> Option<String> {
    (!s.is_null()).then(|| unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned())
}

/// `text`, white on nothing, and itself again `by` pixels to the right.
///
/// The two are apart by less than any stroke is wide, so between them there is
/// never a gap. The part of a pixel in `by` is a share of the pixel beside it.
fn struck_twice(text: &Surface, by: f32) -> Option<Surface<'static>> {
    use sdl3::pixels::PixelFormat;
    let text = text.convert_format(PixelFormat::ARGB8888).ok()?;
    let (whole, part) = (by as usize, by.fract());
    let width = text.width() as usize;
    let mut both = Surface::new(text.width() + by.ceil() as u32, text.height(), PixelFormat::ARGB8888).ok()?;
    let (from_pitch, to_pitch) = (text.pitch() as usize, both.pitch() as usize);
    text.with_lock(|from| {
        both.with_lock_mut(|to| {
            for (from, to) in from.chunks_exact(from_pitch).zip(to.chunks_exact_mut(to_pitch)) {
                // A pixel is blue, green, red and then its coverage.
                let ink = |x: Option<usize>| x.filter(|&x| x < width).map_or(0.0, |x| f32::from(from[x * 4 + 3]));
                for (x, pixel) in to.chunks_exact_mut(4).enumerate() {
                    let second = ink(x.checked_sub(whole)) * (1.0 - part) + ink(x.checked_sub(whole + 1)) * part;
                    pixel.copy_from_slice(&[255, 255, 255, ink(Some(x)).max(second).round() as u8]);
                }
            }
        })
    });
    Some(both)
}

/// The cut of the family at `path` that is this bold and this italic, opened.
pub(crate) fn open_cut(path: &Path, bold: bool, italic: bool, size: f32) -> anyhow::Result<Font> {
    let from = source(path, bold, italic);
    let mut font = Font::open(&from.path, from.face, size)
        .map_err(|e| anyhow::anyhow!("cannot open font {} at {size}pt: {e}", from.path.display()))?;
    if from.fake_bold || from.fake_italic {
        font.fake(from.fake_bold, from.fake_italic, size);
    }
    Ok(font)
}

/// Where the cut of the family at `path` that is this bold and this italic is.
///
/// The designed one wherever the family keeps it, and an imitation of the nearest
/// only when there is none: a bold that is the regular struck twice, an italic
/// that is the upright leaned over. See [`Font::fake`].
///
/// Remembered, since finding out opens every face of up to three files.
pub(crate) fn source(path: &Path, bold: bool, italic: bool) -> Source {
    static KNOWN: Mutex<Vec<((PathBuf, bool, bool), Source)>> = Mutex::new(Vec::new());
    let find = |known: &[((PathBuf, bool, bool), Source)]| {
        known.iter().find(|(k, _)| k.0 == path && (k.1, k.2) == (bold, italic)).map(|(_, s)| s.clone())
    };
    let lock = || KNOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(s) = find(&lock()) {
        return s;
    }
    let s = search(path, bold, italic);
    // Looked for again: another window may have got here first.
    let mut known = lock();
    if find(&known).is_none() {
        known.push(((path.to_path_buf(), bold, italic), s.clone()));
    }
    s
}

fn search(path: &Path, bold: bool, italic: bool) -> Source {
    let real = |b, i| {
        designed(path, b, i).map(|(path, face)| Source { path, face, fake_bold: bold && !b, fake_italic: italic && !i })
    };
    real(bold, italic)
        .or_else(|| (bold && italic).then(|| real(true, false).or_else(|| real(false, true))).flatten())
        .or_else(|| real(false, false))
        // Not a family with a regular in it: somebody chose this very file.
        .unwrap_or(Source { path: path.to_path_buf(), face: 0, fake_bold: bold, fake_italic: italic })
}

/// The file and face of a cut the family really has.
///
/// In the file itself first, by the name of each face's style; then in the file
/// beside it that is named for the cut; then in the one beside it named for the
/// slant, which is where a variable family keeps the weights of its italic.
fn designed(path: &Path, bold: bool, italic: bool) -> Option<(PathBuf, i64)> {
    let wanted = |file: &Path| {
        let (n, _) = faces(file).find(|(_, style)| cut_named(style) == Some((bold, italic)))?;
        Some((file.to_path_buf(), n))
    };
    let cut = match (bold, italic) {
        (false, false) => return wanted(path),
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "Bold Italic",
    };
    let named = |cut: &str| beside(path, cut);
    wanted(path)
        .or_else(|| named(cut).map(|file| wanted(&file).unwrap_or((file, 0))))
        .or_else(|| italic.then(|| named("Italic")).flatten().and_then(|file| wanted(&file)))
}

/// The semibold of the family at `path`, where it keeps one in a file of its own.
/// A label is told from its neighbours by less than a word in a sentence is: a
/// real bold in a tab or a menu shouts.
pub(crate) fn semibold(path: &Path, italic: bool) -> Option<PathBuf> {
    beside(path, if italic { "SemiBold Italic" } else { "SemiBold" })
}

/// `Family-Bold.ttf`, `Family Bold.ttf` or `FamilyBold.ttf`, for any of
/// `Family.ttf`, `Family-Regular.ttf` and `Family Regular.ttf`.
fn beside(path: &Path, cut: &str) -> Option<PathBuf> {
    let (stem, ext) = path.file_name()?.to_str()?.rsplit_once('.')?;
    let family = ["Regular", "Roman", "Book"]
        .iter()
        .find_map(|r| stem.strip_suffix(r))
        .map_or(stem, |f| f.trim_end_matches(['-', ' ', '_']));
    let run_on = cut.replace(' ', "");
    [format!("{family}-{run_on}"), format!("{family} {cut}"), format!("{family}{run_on}")]
        .into_iter()
        .map(|name| path.with_file_name(format!("{name}.{ext}")))
        .find(|file| file.is_file())
}

/// Every face of a font file and what its style is called: the faces of a
/// collection, and the named instances of a variable font. Opened as they are
/// asked for, since the one wanted is usually the first.
fn faces(path: &Path) -> impl Iterator<Item = (i64, String)> + '_ {
    let style = move |n| Font::open(path, n, 12.0).ok().map(|font| (n, font.style()));
    // Until one will not open, which is how a file says that was the last. The
    // caps are for a file that never does.
    (0..64)
        .map_while(move |face| style(face))
        .flat_map(move |first| std::iter::once(first.clone()).chain((1..64).map_while(move |i| style((i << 16) | first.0))))
}

/// Whether a style called `name` is bold, and whether it is italic. `None` is a
/// weight or a width that is neither of a text's two: a Light, a Black, a
/// Condensed Bold.
pub(crate) fn cut_named(name: &str) -> Option<(bool, bool)> {
    let (mut bold, mut italic) = (false, false);
    for word in name.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
        match word {
            "regular" | "roman" | "book" | "normal" | "plain" => {}
            "bold" => bold = true,
            "italic" | "oblique" => italic = true,
            "bolditalic" | "boldoblique" => (bold, italic) = (true, true),
            _ => return None,
        }
    }
    Some((bold, italic))
}
