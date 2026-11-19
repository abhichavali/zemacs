//! The system clipboard: mirroring the unnamed register, reading a picture
//! off the pasteboard, and pasting it into a terminal as a path.

use super::*;

// --- the system clipboard ------------------------------------------------
//
// `select-enable-clipboard t` is set in the config, so the unnamed register and
// the system clipboard are one thing: `yy` here pastes into a browser, and `⌘C`
// there is what `p` puts back. Core owns the register and cannot reach the
// window system, so the mirroring lives here.
//
// Push is polled once a frame off `register_revision` — an integer compare, not
// a string diff. Pull happens only on a paste, because reading the clipboard is
// a trip through the window server and doing it 60 times a second to answer a
// question nobody asked is exactly the kind of thing that shows up in a profile.

pub(crate) struct Clipboard {
    util: sdl3::clipboard::ClipboardUtil,
    /// The revision already pushed. Also updated after a *pull*, so adopting
    /// the clipboard's text does not read back as a register change and bounce
    /// straight out again.
    pushed: u64,
}

impl Clipboard {
    pub(crate) fn new(video: &sdl3::VideoSubsystem) -> Self {
        Clipboard {
            util: video.clipboard(),
            pushed: 0,
        }
    }

    pub(crate) fn push(&mut self, editor: &Editor) {
        let revision = editor.register_revision();
        if revision == self.pushed {
            return;
        }
        self.pushed = revision;
        let (text, _) = editor.register();
        if text.is_empty() {
            return;
        }
        // Silent on failure: no clipboard (the dummy video driver in tests, a
        // headless session) must not get between someone and their yank.
        let _ = self.util.set_clipboard_text(text);
    }

    /// Adopt the clipboard if it says something the register does not. Equal
    /// text is left alone so a plain `yy p` keeps its linewise-ness — the
    /// clipboard is a bare string and has no idea whether it holds whole lines.
    pub(crate) fn pull(&mut self, editor: &mut Editor) {
        let Ok(text) = self.util.clipboard_text() else {
            return;
        };
        if text.is_empty() || text == editor.register().0 {
            return;
        }
        // Text from outside is linewise only if it looks it — a trailing
        // newline is what `yy` would have produced, and pasting a whole line
        // above or below beats pasting it into the middle of the current one.
        let linewise = text.ends_with('\n');
        editor.adopt_register(text, linewise);
        self.pushed = editor.register_revision();
    }

    /// The clipboard's *image*, if it is holding one, as bytes and the
    /// extension to save them under.
    ///
    /// A coding agent takes screenshots — that is most of what you say to one
    /// about a UI — and the way every one of them takes it is a **path** typed
    /// into its prompt. So this reads the bytes and [`paste_image`] writes them
    /// somewhere the agent can open. Nothing here decodes the image; the editor
    /// has a decoder (`crates/figure`) and no reason to run it on the way past.
    ///
    /// Not in `sdl3`'s safe wrapper, which stops at text — so this is the raw
    /// call, and the two rules that come with it are that the buffer is SDL's
    /// to free and that it must be called on the main thread. Both hold here:
    /// this is the loop's own thread and the copy is made before the free.
    ///
    /// PNG first because it is what a screenshot is on every platform this
    /// runs on, and because it is lossless — a JPEG re-save of a screenshot is
    /// a screenshot with artefacts around the text.
    fn image(&self) -> Option<(Vec<u8>, &'static str)> {
        // Both spellings of each type, because SDL passes the name straight to
        // the platform's clipboard and the platforms do not agree on what a
        // picture is called. macOS stores *uniform type identifiers* —
        // `public.png` — and it is Finder and the screenshot key that put them
        // there, so asking only for the MIME name finds an empty clipboard on
        // the one platform this gesture matters most on. X11 and Wayland use
        // the MIME name.
        for (mime, ext) in [
            ("image/png", "png"),
            ("public.png", "png"),
            ("image/jpeg", "jpg"),
            ("public.jpeg", "jpg"),
            ("image/gif", "gif"),
            ("com.compuserve.gif", "gif"),
            ("image/bmp", "bmp"),
            // TIFF last, and only as a fallback: macOS puts one on the
            // pasteboard beside almost every image, and it is the format an
            // agent is least likely to take. Anything above this is preferred
            // precisely because something else is holding the same picture.
            ("image/tiff", "tiff"),
            ("public.tiff", "tiff"),
        ] {
            let name = std::ffi::CString::new(mime).ok()?;
            // SAFETY: `name` outlives the call, `size` is written before the
            // pointer is read, and the buffer is copied and then freed exactly
            // once. A NULL is "no data of that type", which is the common case.
            let bytes = unsafe {
                let mut size: usize = 0;
                let data = sdl3::sys::clipboard::SDL_GetClipboardData(name.as_ptr(), &mut size);
                if data.is_null() || size == 0 {
                    continue;
                }
                let copy = std::slice::from_raw_parts(data as *const u8, size).to_vec();
                sdl3::sys::stdinc::SDL_free(data);
                copy
            };
            return Some((bytes, ext));
        }
        None
    }
}

/// Where a pasted image goes. Beside the auto-saves, and not in the project:
/// the same argument `autosave_dir` makes, one step further — a screenshot
/// dropped into an agent is scratch, and a tree that grows `Screenshot 3.png`
/// every time you describe a bug is a tree with a `.gitignore` problem.
fn image_dir() -> Option<PathBuf> {
    let dir = config_dir()?.join("images");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// The clipboard's image when SDL cannot reach it, which on a Mac is always.
///
/// SDL3 keeps its own record of what is on the clipboard and answers
/// `SDL_GetClipboardData` out of it, so it can hand back a picture *this*
/// process copied and nothing else — and the picture that matters here was put
/// there by Preview, by Finder, or by ⌘⇧4. The pasteboard genuinely holds it
/// (`osascript -e 'clipboard info'` lists PNG, TIFF, GIF, JPEG and BMP for a
/// screenshot); SDL simply has no route to another application's data.
///
/// So: the platform's own tool, which is the same answer this app already gives
/// for ripgrep and for git. AppleScript writes the PNG straight out rather than
/// handing back hex for us to decode, and a clipboard with no picture in it
/// makes the script fail, which is the `None` this wants.
#[cfg(target_os = "macos")]
fn platform_clipboard_image() -> Option<(Vec<u8>, &'static str)> {
    let tmp = std::env::temp_dir().join(format!("zemacs-clipboard-{}.png", std::process::id()));
    let out = std::process::Command::new("osascript")
        .arg("-e")
        .arg(format!(
            "set f to open for access POSIX file \"{}\" with write permission",
            tmp.display()
        ))
        .arg("-e")
        .arg("set eof f to 0")
        // PNG and not TIFF: macOS puts both on the pasteboard for almost every
        // picture, and TIFF is the one an agent is least likely to accept.
        .arg("-e")
        .arg("write (the clipboard as «class PNGf») to f")
        .arg("-e")
        .arg("close access f")
        .output()
        .ok()?;
    let bytes = std::fs::read(&tmp).ok();
    let _ = std::fs::remove_file(&tmp);
    match out.status.success() {
        true => bytes.filter(|b| !b.is_empty()).map(|b| (b, "png")),
        false => None,
    }
}

/// The same on Linux, where the tool depends on the display server. Both are
/// asked for `image/png` by name and both print it to stdout.
#[cfg(all(unix, not(target_os = "macos")))]
fn platform_clipboard_image() -> Option<(Vec<u8>, &'static str)> {
    for (program, args) in [
        ("wl-paste", vec!["--no-newline", "--type", "image/png"]),
        ("xclip", vec!["-selection", "clipboard", "-t", "image/png", "-o"]),
    ] {
        let Ok(out) = std::process::Command::new(program).args(&args).output() else {
            continue;
        };
        if out.status.success() && !out.stdout.is_empty() {
            return Some((out.stdout, "png"));
        }
    }
    None
}

#[cfg(not(unix))]
fn platform_clipboard_image() -> Option<(Vec<u8>, &'static str)> {
    None
}

/// Write the clipboard's image out and answer where it went.
///
/// Named by *content*, so pasting the same screenshot twice is one file: the
/// directory is a cache rather than a log, and an agent asked about the same
/// picture twice should be given the same path.
// ponytail: nothing ever evicts. A screenshot is a few hundred kilobytes and
// the naming collapses repeats, so this grows by what you actually showed an
// agent — but it grows. The upgrade is the sweep `autosave_dir` will want too:
// drop anything older than a month on the way past.
pub(crate) fn write_clipboard_image(clipboard: &Clipboard) -> Option<PathBuf> {
    let (bytes, ext) = clipboard.image().or_else(platform_clipboard_image)?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&bytes, &mut hash);
    let name = format!("{:016x}.{ext}", std::hash::Hasher::finish(&hash));
    let path = image_dir()?.join(name);
    if !path.exists() {
        std::fs::write(&path, &bytes).ok()?;
    }
    Some(path)
}

impl App {
    /// Put the clipboard's image somewhere, and type its path into the child.
    ///
    /// The one gesture a coding agent needs that a text editor has no reason to
    /// have: you take a screenshot of the thing that is wrong and hand it over.
    /// Every harness takes one the same way — a path in its prompt — so the
    /// whole feature is *write the bytes down and type where they went*.
    ///
    /// Reported when there is no image, unlike the plain paste beside it, and
    /// the difference is what the gesture means: `paste` with an empty register
    /// is a key that did nothing, and this is a key you pressed *because* you
    /// had just copied a picture. Being told the clipboard has text in it is the
    /// answer to "why did nothing happen".
    pub(crate) fn paste_image(&mut self, editor: &mut Editor) {
        let Some(path) = write_clipboard_image(&self.clipboard) else {
            // Text in the clipboard is the overwhelmingly likely case, and
            // pasting it is what was meant by anyone who pressed this by
            // mistake. So do that rather than refuse.
            if self.clipboard.util.has_clipboard_text() {
                self.term.paste(editor);
                return;
            }
            editor.apply(EditorCommand::Message(
                "no image in the clipboard".into(),
            ));
            return;
        };
        if !self.term.paste_path(editor, &path) {
            editor.apply(EditorCommand::Message(format!(
                "no terminal here — the image is at {}",
                display_path(&path)
            )));
        }
    }
}
