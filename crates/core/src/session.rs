//! The editor model as text, so `load-new-build` can exec a fresh binary and
//! come back to the same buffers, unsaved edits, cursors and layout.
//!
//! What is carried is *data*: which files were open and where in them you
//! were, the text of whatever has no file to re-read it from (an unsaved edit,
//! `*scratch*`), and the window trees. Everything derived from a file — its
//! mode, its codec, its highlighting, a dired listing — is re-derived by
//! opening it again through the app, because that is the one path that knows
//! how. Generated buffers that are a rendering of a process or of git state
//! (the dashboard, magit, terminals, a commit message) and pages that a mode drew
//! (results, help) cannot be rebuilt from text and are left behind; a window that showed one shows another buffer.
//!
//! The format is line records with **length-prefixed bodies**, the length in
//! bytes of the UTF-8: `TAG LEN\n` then exactly LEN bytes then `\n`. Counted
//! rather than escaped, so any text at all — newlines, a line that looks like
//! a record, invalid-looking unicode — round-trips with no quoting rules to
//! get wrong. The first line names the version and anything else is refused:
//! the reader is the *new* build, and guessing at an old layout is how a
//! restart would lose the edits it exists to keep.
//!
//! ```text
//! zemacs-session 1
//! buffer OLD-ID KIND CURSOR SCROLL MODIFIED
//! path LEN / name LEN / major LEN / text LEN / visited LEN   (bodies, optional)
//! video MS PLAYING SPEED                                      (optional)
//! frame CURRENT-WINDOW
//! window ID OLD-BUFFER CURSOR SCROLL SCROLL-ROW ZOOM
//! float ID X Y W H [columns|rows first|second RATIO BESIDE...]
//!                    (shares of the frame, lowest first; then where in the tree
//!                    it was lifted from, if it was: `frame::Home`)
//! full ID            (the window over the whole frame, if one is)
//! tabs OLD-BUFFER... (in the order they are drawn)
//! layout leaf ID | split columns|rows RATIO <first> <second>
//! focus FRAME
//! history KIND LEN
//! ```

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::frame::{self, Frame, Layout, Split, Viewport, Window, WindowId, ZOOM_STEPS};
use crate::minibuffer::PromptKind;
use crate::{BufferId, BufferKind, Editor, EditorCommand};

const VERSION: &str = "zemacs-session 1";

/// The prompt kinds whose history means the same thing in a new process. A
/// `Lisp` kind is keyed by a continuation id that dies with the image, and a
/// `Confirm` answer is a `yes` nobody wants replayed.
const HISTORY_KINDS: [(PromptKind, &str); 8] = [
    (PromptKind::Ex, "ex"),
    (PromptKind::Search, "search"),
    (PromptKind::Command, "command"),
    (PromptKind::File, "file"),
    (PromptKind::Buffer, "buffer"),
    (PromptKind::Line, "line"),
    (PromptKind::ProjectFile, "project-file"),
    (PromptKind::Grep, "grep"),
];

/// Whether this is a page that a mode drew and nobody types in: results, help. Its
/// text says nothing of what its rows are about, and every one would be dead.
fn drawn(b: &crate::Buffer) -> bool {
    b.read_only() != crate::ReadOnly::No && (b.scene.is_some() || b.page.iter().any(|l| l.key != 0))
}

/// Whether a buffer can be brought back, and from where: a file or directory
/// is reopened, a buffer of plain text is remade from its text.
fn carried(b: &crate::Buffer) -> bool {
    match b.kind {
        BufferKind::Text => b.path.is_some() || !(b.is_pristine() || drawn(b)),
        BufferKind::Scratch | BufferKind::Dired => true,
        _ => false,
    }
}

/// A dired buffer is named after its directory and has no path of its own —
/// the app's `show_named` gives it the directory as its name.
fn reopen_path(b: &crate::Buffer) -> Option<PathBuf> {
    match b.kind {
        BufferKind::Dired => b.path.clone().or_else(|| b.given_name.as_ref().map(PathBuf::from)),
        _ => b.path.clone(),
    }
}

fn body(out: &mut String, tag: &str, text: &str) {
    let _ = writeln!(out, "{tag} {}", text.len());
    out.push_str(text);
    out.push('\n');
}

fn split_name(dir: Split) -> &'static str {
    match dir {
        Split::Columns => "columns",
        Split::Rows => "rows",
    }
}

fn read_split(word: Option<&str>) -> Result<Split, String> {
    match word {
        Some("columns") => Ok(Split::Columns),
        Some("rows") => Ok(Split::Rows),
        _ => Err("session: bad split direction".into()),
    }
}

fn write_layout(out: &mut String, node: &Layout) {
    match node {
        Layout::Leaf(id) => {
            let _ = write!(out, " leaf {id}");
        }
        Layout::Split { dir, ratio, first, second } => {
            // `Display` for an f32 is the shortest text that parses back to the
            // same bits, so the divider lands on the pixel it was dragged to.
            let _ = write!(out, " split {} {ratio}", split_name(*dir));
            write_layout(out, first);
            write_layout(out, second);
        }
    }
}

/// The editor model as text: everything `restore` needs.
pub fn snapshot(ed: &Editor) -> String {
    let mut out = format!("{VERSION}\n");
    for b in ed.buffers().filter(|b| carried(b)) {
        let live = b.id == ed.buffer.id;
        // The live buffer's scroll is the editor's, not the copy parked on it.
        let scroll = if live { ed.view.scroll } else { b.saved_scroll };
        let _ = writeln!(
            out,
            "buffer {} {:?} {} {scroll} {}",
            b.id, b.kind, b.cursor, b.modified as u8
        );
        if let Some(name) = &b.given_name {
            body(&mut out, "name", name);
        }
        if let Some(v) = &b.video {
            let _ = writeln!(out, "video {} {} {}", v.position, v.playing as u8, v.speed);
            // Its mode with it. A file's is chosen anew when it is opened, and
            // for this one by Lisp and after a hook: a change of mode, which is
            // what ends a film.
            body(&mut out, "major", &b.major_mode);
        }
        match reopen_path(b) {
            Some(path) => {
                body(&mut out, "path", &path.to_string_lossy());
                // An unmodified file is read again; only an edit not yet on
                // disk has to travel. A dired listing is never text worth keeping.
                if b.modified && b.kind != BufferKind::Dired {
                    body(&mut out, "text", &b.text.to_string());
                    // The stamp `:w` compares the disk against. Re-reading the
                    // file would reset it to now, and a change made on disk
                    // under an unsaved edit would then be overwritten unasked.
                    if let Some(at) = b.visited.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
                        body(&mut out, "visited", &at.as_nanos().to_string());
                    }
                }
            }
            None => {
                body(&mut out, "major", &b.major_mode);
                body(&mut out, "text", &b.text.to_string());
            }
        }
    }
    let focused = ed.focus_frame.min(ed.frames.len() - 1);
    for (f, fr) in ed.frames.iter().enumerate() {
        let _ = writeln!(out, "frame {}", fr.current);
        for w in &fr.windows {
            // The focused window's position lives in the editor while it is
            // being edited and is only parked on the window by `sync_window`,
            // which a `&Editor` cannot run — so it is read where it really is.
            let (buffer, cursor, scroll, row) = if f == focused && w.id == fr.current {
                (ed.buffer.id, ed.buffer.cursor, ed.view.scroll, ed.view.scroll_row)
            } else {
                (w.buffer, w.cursor, w.view.scroll, w.view.scroll_row)
            };
            let _ = writeln!(out, "window {} {buffer} {cursor} {scroll} {row} {}", w.id, w.zoom);
        }
        for f in &fr.floats {
            let [x, y, w, h] = f.at;
            let _ = write!(out, "float {} {x} {y} {w} {h}", f.window);
            if let Some(home) = &f.home {
                let half = if home.first { "first" } else { "second" };
                let _ = write!(out, " {} {half} {}", split_name(home.dir), home.ratio);
                for w in &home.beside {
                    let _ = write!(out, " {w}");
                }
            }
            out.push('\n');
        }
        if let Some(id) = fr.full {
            let _ = writeln!(out, "full {id}");
        }
        if !fr.tabs.is_empty() {
            out.push_str("tabs");
            for id in &fr.tabs {
                let _ = write!(out, " {id}");
            }
            out.push('\n');
        }
        out.push_str("layout");
        write_layout(&mut out, &fr.layout);
        out.push('\n');
    }
    let _ = writeln!(out, "focus {focused}");
    for (kind, entry) in &ed.prompt_history {
        if let Some((_, name)) = HISTORY_KINDS.iter().find(|(k, _)| k == kind) {
            body(&mut out, &format!("history {name}"), entry);
        }
    }
    out
}

// --- reading ----------------------------------------------------------------

struct SavedBuffer {
    id: BufferId,
    kind: BufferKind,
    cursor: usize,
    scroll: usize,
    modified: bool,
    name: Option<String>,
    path: Option<PathBuf>,
    major: Option<String>,
    text: Option<String>,
    visited: Option<std::time::SystemTime>,
    /// Where in its film it was, whether that was playing, and how fast.
    video: Option<(u64, bool, u32)>,
}

struct SavedFrame {
    current: WindowId,
    windows: Vec<(WindowId, BufferId, usize, usize, usize, u16)>,
    floats: Vec<frame::Float>,
    full: Option<WindowId>,
    tabs: Vec<BufferId>,
    layout: Option<Layout>,
}

struct Saved {
    buffers: Vec<SavedBuffer>,
    frames: Vec<SavedFrame>,
    focus: usize,
    history: Vec<(PromptKind, String)>,
}

fn num<T: std::str::FromStr>(field: Option<&str>, what: &str) -> Result<T, String> {
    field
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("session: bad {what}"))
}

fn read_layout<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<Layout, String> {
    match tokens.next() {
        Some("leaf") => Ok(Layout::Leaf(num(tokens.next(), "layout leaf")?)),
        Some("split") => {
            let dir = read_split(tokens.next())?;
            let ratio: f32 = num(tokens.next(), "split ratio")?;
            let first = Box::new(read_layout(tokens)?);
            let second = Box::new(read_layout(tokens)?);
            Ok(Layout::Split {
                dir,
                ratio: ratio.clamp(frame::MIN_RATIO, 1.0 - frame::MIN_RATIO),
                first,
                second,
            })
        }
        _ => Err("session: bad layout".into()),
    }
}

fn parse(text: &str) -> Result<Saved, String> {
    let mut rest = text
        .strip_prefix(VERSION)
        .and_then(|r| r.strip_prefix('\n'))
        .ok_or_else(|| {
            let first = text.lines().next().unwrap_or("");
            format!("session: not a {VERSION} snapshot (it says {first:?})")
        })?;
    let mut saved = Saved { buffers: Vec::new(), frames: Vec::new(), focus: 0, history: Vec::new() };
    while !rest.is_empty() {
        let (line, after) = rest.split_once('\n').ok_or("session: truncated record")?;
        rest = after;
        let mut f = line.split_whitespace();
        let tag = f.next().unwrap_or("");
        // A body record: LEN bytes, then the newline that closes it.
        let mut take_body = |len: Option<&str>| -> Result<String, String> {
            let n: usize = num(len, "body length")?;
            if rest.len() <= n || !rest.is_char_boundary(n) || rest.as_bytes()[n] != b'\n' {
                return Err("session: body does not end where its length says".into());
            }
            let s = rest[..n].to_string();
            rest = &rest[n + 1..];
            Ok(s)
        };
        match tag {
            "buffer" => {
                let id = num(f.next(), "buffer id")?;
                let kind = match f.next() {
                    Some("Text") => BufferKind::Text,
                    Some("Scratch") => BufferKind::Scratch,
                    Some("Dired") => BufferKind::Dired,
                    k => return Err(format!("session: cannot restore a buffer of kind {k:?}")),
                };
                saved.buffers.push(SavedBuffer {
                    id,
                    kind,
                    cursor: num(f.next(), "cursor")?,
                    scroll: num(f.next(), "scroll")?,
                    modified: num::<u8>(f.next(), "modified flag")? != 0,
                    name: None,
                    path: None,
                    major: None,
                    text: None,
                    visited: None,
                    video: None,
                });
            }
            "video" => {
                let b = saved.buffers.last_mut().ok_or("session: a video before any buffer")?;
                b.video = Some((
                    num(f.next(), "video place")?,
                    num::<u8>(f.next(), "video playing")? != 0,
                    num(f.next(), "video speed")?,
                ));
            }
            "name" | "path" | "major" | "text" | "visited" => {
                let s = take_body(f.next())?;
                let b = saved.buffers.last_mut().ok_or("session: a body before any buffer")?;
                match tag {
                    "name" => b.name = Some(s),
                    "path" => b.path = Some(PathBuf::from(s)),
                    "major" => b.major = Some(s),
                    "visited" => {
                        let nanos: u64 = num(Some(&s), "visited stamp")?;
                        b.visited = Some(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(nanos));
                    }
                    _ => b.text = Some(s),
                }
            }
            "history" => {
                let name = f.next();
                let s = take_body(f.next())?;
                if let Some((kind, _)) = HISTORY_KINDS.iter().find(|(_, n)| Some(*n) == name) {
                    saved.history.push((*kind, s));
                }
            }
            "frame" => saved.frames.push(SavedFrame {
                current: num(f.next(), "current window")?,
                windows: Vec::new(),
                floats: Vec::new(),
                full: None,
                tabs: Vec::new(),
                layout: None,
            }),
            "window" => {
                let w = (
                    num(f.next(), "window id")?,
                    num(f.next(), "window buffer")?,
                    num(f.next(), "window cursor")?,
                    num(f.next(), "window scroll")?,
                    num(f.next(), "window scroll row")?,
                    num(f.next(), "window zoom")?,
                );
                saved.frames.last_mut().ok_or("session: a window before any frame")?.windows.push(w);
            }
            "float" => {
                let window = num(f.next(), "float window")?;
                let mut at = [0.0; 4];
                for v in &mut at {
                    *v = num::<f32>(f.next(), "float place")?.clamp(0.0, 1.0);
                }
                let home = match f.next() {
                    None => None,
                    dir => Some(frame::Home {
                        dir: read_split(dir)?,
                        first: f.next() == Some("first"),
                        ratio: num(f.next(), "float home")?,
                        beside: f.by_ref().map(|w| num(Some(w), "float home")).collect::<Result<_, _>>()?,
                    }),
                };
                let fr = saved.frames.last_mut().ok_or("session: a float before any frame")?;
                fr.floats.push(frame::Float { window, at, home });
            }
            "full" => {
                let id = num(f.next(), "full window")?;
                saved.frames.last_mut().ok_or("session: a full window before any frame")?.full = Some(id);
            }
            "tabs" => {
                let fr = saved.frames.last_mut().ok_or("session: tabs before any frame")?;
                fr.tabs = f.map(|id| num(Some(id), "tab")).collect::<Result<_, _>>()?;
            }
            "layout" => {
                let layout = read_layout(&mut f)?;
                let fr = saved.frames.last_mut().ok_or("session: a layout before any frame")?;
                let mut leaves = frame::leaves(&layout);
                leaves.extend(fr.floats.iter().map(|f| f.window));
                let mut ids: Vec<WindowId> = fr.windows.iter().map(|w| w.0).collect();
                leaves.sort_unstable();
                ids.sort_unstable();
                if leaves != ids {
                    return Err("session: a layout that does not match its windows".into());
                }
                fr.layout = Some(layout);
            }
            "focus" => saved.focus = num(f.next(), "focus")?,
            "" => {}
            other => return Err(format!("session: unknown record {other:?}")),
        }
    }
    if saved.frames.iter().any(|f| f.layout.is_none()) {
        return Err("session: a frame with no layout".into());
    }
    Ok(saved)
}

/// Rebuild the model `snapshot` wrote into a freshly started editor.
/// `open` is the app's: it opens `path` (a file or a directory) the way the app
/// opens anything — modes, codecs, dired — making it the live buffer, and answers
/// false if it could not. Buffers with no path are created here. Answers how many
/// buffers came back, or Err with a reason for a snapshot it cannot read.
pub fn restore(
    ed: &mut Editor,
    text: &str,
    open: &mut dyn FnMut(&mut Editor, &Path) -> bool,
) -> Result<usize, String> {
    // Parsed whole before anything is touched, so a snapshot that cannot be
    // read leaves the fresh editor exactly as it started.
    let saved = parse(text)?;
    let mut map: HashMap<BufferId, BufferId> = HashMap::new();
    // Oldest first: every open makes its buffer live and stacks the previous
    // one at the front, so the last opened is the one that was live and the
    // switcher's most-recently-used order comes back as it was.
    for b in saved.buffers.iter().rev() {
        let back = match &b.path {
            Some(path) => {
                // Checked rather than trusted: an open that lands later (a
                // remote file, say) leaves some other buffer live, and writing
                // the carried text into *that* would be the worst outcome here.
                open(ed, path)
                    && match b.kind {
                        BufferKind::Dired => ed.buffer.kind == BufferKind::Dired,
                        _ => ed.buffer.path.as_deref() == Some(path.as_path()),
                    }
            }
            None => {
                let name = b.name.clone().unwrap_or_else(|| match b.kind {
                    BufferKind::Scratch => "*scratch*".into(),
                    _ => "*untitled*".into(),
                });
                // `create_buffer` reuses a buffer of the same name, so a second
                // `*untitled*` would land its text on the first. It is made
                // under a name nothing has and given its real one back below;
                // `*scratch*` alone means the fresh editor's own.
                let mut unique = name.clone();
                let mut n = 2;
                while b.kind != BufferKind::Scratch && ed.buffers().any(|o| o.name() == unique) {
                    unique = format!("{name}<{n}>");
                    n += 1;
                }
                ed.create_buffer(unique);
                // `create_buffer` names what it makes and calls it Text; put
                // back what this one really was, `*untitled*` having no name.
                ed.buffer.kind = b.kind;
                ed.buffer.given_name = b.name.clone();
                true
            }
        };
        let back = back
            || match (&b.path, &b.text) {
                // A file that could not be opened again (its directory went,
                // it is no longer readable, it is remote and arrives later) but
                // whose unsaved text came with it: remade from that text, at its
                // path, so the edit is still there to save. A remote read landing
                // later finds the buffer open and switches to it, not over it.
                (Some(path), Some(text)) if b.kind != BufferKind::Dired => {
                    ed.load(text, Some(path.clone()), None);
                    ed.buffer.path.as_deref() == Some(path.as_path())
                }
                _ => false,
            };
        if !back {
            continue;
        }
        if let Some(text) = &b.text {
            // A fresh history: the undo list of the file just read describes
            // the file, and `u` must not walk the carried text back into it.
            ed.adopt_text(text);
            ed.buffer.modified = b.modified;
            if b.visited.is_some() {
                ed.buffer.visited = b.visited;
            }
            ed.revision += 1;
        }
        if let Some(major) = &b.major {
            if *major != ed.buffer.major_mode {
                ed.apply(EditorCommand::SetMajorMode(major.clone()));
            }
        }
        // Before its mode asks for the film, which then finds it already up.
        if let (Some((ms, playing, speed)), Some(path)) = (b.video, &b.path) {
            let mut video = crate::Video::new(path, playing);
            video.go(ms);
            video.speed = speed;
            ed.buffer.video = Some(video);
        }
        // Clamped: the file may have changed on disk since the snapshot.
        ed.buffer.cursor = b.cursor.min(ed.buffer.len_chars());
        let scroll = b.scroll.min(ed.buffer.len_lines().saturating_sub(1));
        ed.buffer.saved_scroll = scroll;
        ed.view.show_from(scroll);
        map.insert(b.id, ed.buffer.id);
    }

    if !map.is_empty() && !saved.frames.is_empty() {
        // A window whose buffer did not come back shows the one that was live
        // (or the first that came back), so the layout survives the loss.
        let fallback = saved
            .buffers
            .iter()
            .find_map(|b| map.get(&b.id).copied())
            .unwrap_or(ed.buffer.id);
        let frames = saved
            .frames
            .into_iter()
            .map(|f| {
                let windows = f
                    .windows
                    .iter()
                    .map(|&(id, old, cursor, scroll, row, zoom)| {
                        let (buffer, cursor, scroll, row) = match map.get(&old) {
                            Some(&new) => (new, cursor, scroll, row),
                            None => {
                                let b = ed.buffer_by_id(fallback).expect("restored buffer");
                                (fallback, b.cursor, b.saved_scroll, 0)
                            }
                        };
                        let b = ed.buffer_by_id(buffer).expect("restored buffer");
                        let (len, lines) = (b.len_chars(), b.len_lines());
                        Window {
                            id,
                            buffer,
                            cursor: cursor.min(len),
                            view: Viewport {
                                scroll: scroll.min(lines.saturating_sub(1)),
                                scroll_row: if scroll < lines { row } else { 0 },
                                ..Default::default()
                            },
                            zoom: if ZOOM_STEPS.contains(&zoom) { zoom } else { 100 },
                        }
                    })
                    .collect::<Vec<_>>();
                let layout = f.layout.expect("checked in parse");
                let current = if windows.iter().any(|w| w.id == f.current) {
                    f.current
                } else {
                    frame::leaves(&layout)[0]
                };
                let mut frame = Frame::from_parts(windows, layout, f.floats, current);
                frame.full = f.full.filter(|id| frame.window(*id).is_some());
                // One whose buffer was left behind goes with it.
                frame.tabs = f.tabs.iter().filter_map(|old| map.get(old).copied()).collect();
                frame
            })
            .collect();
        ed.frames = frames;
        ed.focus_frame = saved.focus.min(ed.frames.len() - 1);
        // The focused window decides which buffer is live and where its cursor
        // is — the same step every focus change takes.
        ed.adopt_window();
    }

    // Older than anything typed since this process started.
    ed.prompt_history.splice(0..0, saved.history);
    ed.touch();
    Ok(map.len())
}

/// Buffers that cannot be carried faithfully across a restart: modified buffers
/// that have a `codec` (a notebook — its text is re-derived from the file by an
/// asynchronous Lisp load that would overwrite carried text). Names, for a refusal message.
pub fn unsafe_to_restart(ed: &Editor) -> Vec<String> {
    ed.buffers()
        .filter(|b| b.modified && b.codec.is_some())
        .map(|b| b.name())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Split;

    fn opener(ed: &mut Editor, p: &Path) -> bool {
        match std::fs::read_to_string(p) {
            Ok(text) => {
                ed.load(&text, Some(p.into()), None);
                true
            }
            Err(_) => false,
        }
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zemacs-session-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unsaved_text_survives_a_vanished_file_a_twin_untitled_and_keeps_its_visited_stamp() {
        let dir = scratch_dir("survive");
        let gone = dir.join("sub").join("gone.txt");
        std::fs::create_dir_all(gone.parent().unwrap()).unwrap();
        std::fs::write(&gone, "on disk\n").unwrap();
        let mut ed = Editor::new();
        opener(&mut ed, &gone);
        ed.buffer.adopt("unsaved\n");
        ed.buffer.modified = true;
        let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(1_700_000_000_123_456_789);
        ed.buffer.visited = Some(stamp);
        for body in ["first untitled", "second untitled"] {
            ed.stack_buffer();
            ed.adopt_text(body);
            ed.buffer.path = None;
            ed.buffer.kind = BufferKind::Text;
            ed.buffer.given_name = None;
        }
        let text = snapshot(&ed);
        // The file's directory goes between the snapshot and the restore.
        std::fs::remove_dir_all(gone.parent().unwrap()).unwrap();

        let mut fresh = Editor::new();
        restore(&mut fresh, &text, &mut opener).unwrap();
        let g = fresh.buffers().find(|b| b.path.as_deref() == Some(gone.as_path())).expect("the vanished file's edit");
        assert_eq!(g.text.to_string(), "unsaved\n");
        assert!(g.modified);
        assert_eq!(g.visited, Some(stamp), "`:w` must still see the disk as it was when visited");
        let mut untitled: Vec<String> =
            fresh.buffers().filter(|b| b.name() == "*untitled*").map(|b| b.text.to_string()).collect();
        untitled.sort();
        assert_eq!(untitled, ["first untitled", "second untitled"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_page_that_a_mode_drew_is_left_behind() {
        let mut ed = Editor::new();
        let row = crate::page::PageRow { key: 4, cells: vec![crate::page::PageCell::new("a hit")], ..Default::default() };
        for (name, read_only) in [("*xref*", true), ("*mine*", false)] {
            ed.create_buffer(name.into());
            ed.draw_page(ed.buffer.id, vec![row.clone()], crate::page::PageCursor::First);
            ed.buffer.read_only = read_only;
        }
        let text = snapshot(&ed);
        assert!(!text.contains("*xref*") && text.contains("*mine*"), "{text}");
    }

    #[test]
    fn a_session_round_trips_buffers_layout_cursors_and_unsaved_text() {
        let dir = scratch_dir("round");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "alpha\nbeta\ngamma\n").unwrap();
        std::fs::write(&b, "on disk\n").unwrap();

        let mut ed = Editor::new();
        ed.create_buffer("*notes*".into());
        ed.buffer.adopt("notes body\nwith a line\nbuffer 9 Text 0 0 0\n");
        ed.buffer.modified = true;
        opener(&mut ed, &a);
        ed.buffer.cursor = 8;
        ed.view.scroll = 1;
        opener(&mut ed, &b);
        // Unsaved, unicode, and holding text that looks like a record.
        let edited = "é ünïcode 🚀\nlayout leaf 0\ntext 3\n\n";
        ed.buffer.adopt(edited);
        ed.buffer.modified = true;
        ed.buffer.cursor = 4;
        ed.apply(EditorCommand::SplitWindow(Split::Columns));
        ed.frame_mut().set_ratio(&[], 0.3125);
        ed.apply(EditorCommand::ZoomWindow(1));
        ed.apply(EditorCommand::OpenFloat);
        ed.apply(EditorCommand::FocusNextWindow);
        let a_id = ed.buffers().find(|x| x.path.as_deref() == Some(a.as_path())).unwrap().id;
        ed.switch_buffer_id(a_id);
        ed.buffer.cursor = 10;
        ed.prompt_history.push((PromptKind::Ex, "w".into()));
        ed.prompt_history.push((PromptKind::Lisp { id: 3, completing: false, previewing: false }, "x".into()));
        let text = snapshot(&ed);

        let mut fresh = Editor::new();
        let n = restore(&mut fresh, &text, &mut opener).unwrap();
        // a, b, *notes*, *scratch*.
        assert_eq!(n, 4);
        assert_eq!(fresh.buffer.path.as_deref(), Some(a.as_path()));
        assert_eq!(fresh.buffer.cursor, 10);
        assert_ne!(fresh.buffer.kind, BufferKind::Dashboard);

        let bb = fresh.buffers().find(|x| x.path.as_deref() == Some(b.as_path())).unwrap();
        assert_eq!(bb.text.to_string(), edited);
        assert!(bb.modified);
        let notes = fresh.buffers().find(|x| x.name() == "*notes*").unwrap();
        assert_eq!(notes.text.to_string(), "notes body\nwith a line\nbuffer 9 Text 0 0 0\n");
        assert!(notes.modified);
        let aa = fresh.buffers().find(|x| x.path.as_deref() == Some(a.as_path())).unwrap();
        assert!(!aa.modified);

        let fr = fresh.frame();
        assert_eq!(fr.windows.len(), 3);
        assert_eq!(fr.floats, ed.frame().floats);
        let Layout::Split { dir: split, ratio, .. } = &fr.layout else { panic!("no split") };
        assert_eq!((*split, *ratio), (Split::Columns, 0.3125));
        let zoomed = fr.windows.iter().find(|w| w.id != fr.current && !fr.is_floating(w.id)).unwrap();
        assert_eq!(zoomed.zoom, 125);
        assert_eq!(zoomed.buffer, bb.id);
        assert_eq!(zoomed.cursor, 4);
        assert_eq!(fr.current_window().buffer, fresh.buffer.id);
        assert_eq!(fresh.prompt_history, vec![(PromptKind::Ex, "w".to_string())]);
        // A pane that was lifted out goes back to its place in the tree, and one
        // over the whole frame still is.
        let layout = fr.layout.clone();
        fresh.frame_mut().float(0);
        fresh.apply(EditorCommand::Arrange(frame::Arrange::Full));
        let text = snapshot(&fresh);
        let mut again = Editor::new();
        restore(&mut again, &text, &mut opener).unwrap();
        assert_eq!(again.frame().full, Some(0));
        assert_eq!(again.frame().floats, fresh.frame().floats);
        again.frame_mut().put_back(0);
        assert_eq!((&again.frame().layout, again.frame().full), (&layout, None));
        // A float saved before there was either has no place of its own.
        let new = " columns first 0.3125 1\nfull 0\n";
        assert!(text.contains(new), "{text}");
        let old = text.replace(new, "\n");
        restore(&mut again, &old, &mut opener).unwrap();
        assert_eq!(again.frame().full, None);
        assert!(again.frame().floats.iter().all(|f| f.home.is_none()));
        // The live buffer's switcher order: a first, then the one left before it.
        let names: Vec<String> = fresh.buffers().take(3).map(|x| x.name()).collect();
        assert_eq!(names, ["a.txt", "b.txt", "*notes*"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The mode's hook runs after this and asks for the film again, which finds
    /// it up already: that is what leaves the place alone.
    #[test]
    fn the_tabs_come_back_in_the_order_they_had_been_put_in() {
        use crate::tabs::TabEdit;
        let dir = scratch_dir("tabs");
        let mut ed = Editor::new();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.join(name), name).unwrap();
            opener(&mut ed, &dir.join(name));
            ed.sync_tabs();
        }
        // An order that opening them again would not give.
        ed.apply(EditorCommand::Tabs(TabEdit::Move(-2)));
        let labels = |ed: &Editor| ed.tabs(ed.frame()).iter().map(|t| t.label.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&ed), ["c.txt", "a.txt", "b.txt"]);
        let mut fresh = Editor::new();
        restore(&mut fresh, &snapshot(&ed), &mut opener).unwrap();
        fresh.sync_tabs();
        assert_eq!(labels(&fresh), ["c.txt", "a.txt", "b.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_film_comes_back_where_it_was_and_doing_what_it_did() {
        let dir = scratch_dir("film");
        let film = dir.join("a.mp4");
        std::fs::write(&film, "name").unwrap();
        let mut ed = Editor::new();
        opener(&mut ed, &film);
        let mut v = crate::Video::new(&film, false);
        (v.position, v.speed) = (61_500, 150);
        ed.apply(EditorCommand::SetMajorMode("video-mode".into()));
        ed.buffer.video = Some(v);
        let mut fresh = Editor::new();
        restore(&mut fresh, &snapshot(&ed), &mut opener).unwrap();
        assert_eq!(fresh.buffer.major_mode, "video-mode");
        fresh.apply(EditorCommand::Video(None, crate::VideoEdit::Open { playing: true, again: false }));
        let v = fresh.buffer.video.as_ref().expect("the film");
        assert_eq!((v.seek, v.position, v.playing, v.speed), (Some(61_500), 61_500, false, 150));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_shrank_on_disk_clamps_the_cursor_instead_of_panicking() {
        let dir = scratch_dir("shrank");
        let a = dir.join("a.txt");
        std::fs::write(&a, "a long file\nwith lines\nand more\n").unwrap();
        let mut ed = Editor::new();
        opener(&mut ed, &a);
        ed.buffer.cursor = 25;
        ed.view.scroll = 2;
        let text = snapshot(&ed);
        std::fs::write(&a, "x").unwrap();
        let mut fresh = Editor::new();
        assert_eq!(restore(&mut fresh, &text, &mut opener), Ok(2));
        assert_eq!(fresh.buffer.cursor, 1);
        assert_eq!(fresh.view.scroll, 0);
        assert_eq!(fresh.frame().current_window().cursor, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_snapshot_from_another_version_is_refused() {
        let mut ed = Editor::new();
        let text = snapshot(&ed).replacen("zemacs-session 1", "zemacs-session 2", 1);
        assert!(restore(&mut ed, &text, &mut opener).is_err());
        assert_eq!(ed.buffer.kind, BufferKind::Dashboard);
    }

    #[test]
    fn unsafe_to_restart_names_a_modified_buffer_with_a_codec_and_not_an_unmodified_one() {
        let mut ed = Editor::new();
        ed.load("{}", Some("/tmp/x.ipynb".into()), None);
        ed.buffer.codec = Some("ZEMACS::NOTEBOOK-CODEC".into());
        assert!(unsafe_to_restart(&ed).is_empty());
        ed.buffer.modified = true;
        assert_eq!(unsafe_to_restart(&ed), ["x.ipynb"]);
    }
}
