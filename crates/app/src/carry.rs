//! Files dragged out of a dired listing: which ones a press on a row takes hold
//! of, when the press turns into a drag, and what a drop on each part of a window
//! means. The dragging itself is macOS's, and `zemacs-drag` is what asks it.
//!
//! The parts, in the order a hand goes through them:
//!
//! - [`App::press_row`], a button down on a file's row. Still a click.
//! - [`App::lifts`], whether the pointer has gone far enough to mean it.
//! - [`App::lift`], what is then in hand: a [`Load`], which holds everything the
//!   drag will want to know. Nobody can be asked once it has begun, since the
//!   main thread is macOS's until the files are let go.
//! - [`App::carry_files`], the drag, from the top of the main loop.
//! - [`App::let_go`], for files dropped on ourselves. Dropped on anything else
//!   they are that application's, and nothing here moves or deletes them: when
//!   Finder has moved one, the listing notices as it would any other change.
//!
//! A drag that began in another application is the last part of this file. It
//! lights the directory it is over ([`App::files_over`]) like one of ours.

use std::collections::HashMap;

use super::*;
use zemacs_core::Buffer;
use zemacs_drag::{Ended, Look, Spot, Takes};

/// How far the pointer goes, in points, before a press on a row is a drag. A
/// click wobbles by one or two.
const LIFT: f64 = 5.0;

/// Files in hand, and what may become of them. In points and not pixels, since
/// macOS counts in those.
pub(crate) struct Load {
    frame: usize,
    files: Vec<zemacs_drag::File>,
    /// The one that was pressed.
    leader: usize,
    at: (f64, f64),
    /// Where in our windows they may be let go, what is in front first, and what
    /// that would do.
    spots: Vec<Spot>,
    onto: Vec<Onto>,
    look: Look,
}

#[derive(Clone, Debug, PartialEq)]
enum Onto {
    Nothing,
    /// Into a directory: one with a row in this window, or the one it lists.
    Directory(usize, WindowId, PathBuf),
    /// On a window that has no files, by name.
    Window(usize, WindowId),
}

/// See [`App::follow_drop`].
pub(crate) struct Follow {
    frame: usize,
    window: WindowId,
    since: Instant,
}

impl Load {
    /// `a.txt`, or how many.
    fn what(&self) -> String {
        match self.files.as_slice() {
            [one] => one.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            many => format!("{} files", many.len()),
        }
    }
}

/// Whether `dir` is somewhere to put `files`: none of them is it or holds it, and
/// they are not all in it now.
fn welcome(files: &[PathBuf], dir: &Path) -> bool {
    !files.iter().any(|f| dir.starts_with(f)) && !files.iter().all(|f| f.parent() == Some(dir))
}

impl App {
    /// How many pixels a point is, in frame `i`.
    fn density(&self, i: usize) -> f64 {
        self.renderers[i].to_pixels(1000, 0).0 as f64 / 1000.0
    }

    fn points(&self, i: usize, r: Rect) -> zemacs_drag::Rect {
        let px = self.density(i);
        zemacs_drag::Rect { x: r.x as f64 / px, y: r.y as f64 / px, w: r.w as f64 / px, h: r.h as f64 / px }
    }

    /// The button went down at `at` in the window with the keyboard. If that is on
    /// a file, it is held by its row, to be dragged or only clicked.
    ///
    /// On what the row says, and not in the blank after it: from there, from a line
    /// that is no file and with ⇧ the mouse selects text, here as everywhere.
    pub(crate) fn press_row(&mut self, editor: &Editor, i: usize, at: (i32, i32), clicks: u8) {
        let shift = self.sdl.keyboard().mod_state().intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        if !zemacs_drag::AVAILABLE || editor.buffer.kind != BufferKind::Dired || clicks != 1 || shift {
            return;
        }
        let lines = self.renderers[i].lines_on_screen(editor, i, editor.frames[i].current);
        let row = lines.iter().find(|l| l.band.contains(at.0, at.1) && at.0 < l.end);
        let key = row.map_or(0, |l| editor.buffer.row_key(l.line));
        // Not `..`, whose key is negative: it is a way to go, and nobody means to
        // give away the directory they are in.
        if key > 0 {
            self.mouse.grab_row(i, key, at);
        }
    }

    /// Whether going from `from` to `to`, pixels of frame `i`, is a drag.
    pub(crate) fn lifts(&self, i: usize, from: (i32, i32), to: (i32, i32)) -> bool {
        f64::from(to.0 - from.0).hypot(f64::from(to.1 - from.1)) >= LIFT * self.density(i)
    }

    /// Take the file of row `key` off its row, with the rest of the marked ones if
    /// it is marked. `None` when it cannot be, and the status line has why.
    pub(crate) fn lift(&mut self, editor: &mut Editor, i: usize, key: i64, from: (i32, i32)) -> Option<Load> {
        let (files, leader) = match self.dired.carried(editor, key) {
            Ok(files) => files,
            Err(why) => {
                editor.apply(EditorCommand::Message(why));
                return None;
            }
        };
        // What a press with ⌥ left behind.
        editor.apply(EditorCommand::Cursors(zemacs_core::Cursors::Clear));
        let window = editor.frames[i].current;
        let rows: HashMap<i64, zemacs_drag::Rect> = self.renderers[i]
            .lines_on_screen(editor, i, window)
            .into_iter()
            .map(|l| {
                let name = Rect::new(l.home, l.band.y, (l.end - l.home).max(1), l.band.h);
                (editor.buffer.row_key(l.line), self.points(i, name))
            })
            .collect();
        let paths: Vec<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
        let (spots, onto) = self.spots(editor, (i, window), &paths).into_iter().unzip();
        let [paper, edge, accent] = zemacs_render::panel_colors(editor);
        let px = self.density(i);
        let load = Load {
            frame: i,
            files: files
                .into_iter()
                .map(|(path, key)| zemacs_drag::File {
                    // Of the link itself, for a link: that is what is being given.
                    directory: path.symlink_metadata().is_ok_and(|m| m.is_dir()),
                    row: rows.get(&key).copied(),
                    path,
                })
                .collect(),
            leader,
            at: (from.0 as f64 / px, from.1 as f64 / px),
            spots,
            onto,
            look: Look { paper, ink: editor.settings.foreground, edge, accent },
        };
        editor.apply(EditorCommand::Message(format!("dragging {}", load.what())));
        Some(load)
    }

    /// The rows of a window that are directories on this machine, and where.
    fn folders(&self, editor: &Editor, i: usize, window: WindowId) -> Vec<(Rect, PathBuf)> {
        let buffer = editor.frames[i].window(window).and_then(|w| editor.buffer_by_id(w.buffer));
        let Some(buffer) = buffer.filter(|b| b.kind == BufferKind::Dired) else {
            return Vec::new();
        };
        let lines = self.renderers[i].lines_on_screen(editor, i, window);
        let mut dirs = self.dired.directories(buffer, lines.iter().map(|l| buffer.row_key(l.line)));
        lines.iter().filter_map(|l| Some((l.band, dirs.remove(&buffer.row_key(l.line))?))).collect()
    }

    /// The directory whose row is at `(x, y)` of frame `i`.
    pub(crate) fn folder_under(&self, editor: &Editor, i: usize, x: i32, y: i32) -> Option<(Rect, PathBuf)> {
        let window = editor.frames[i].window_at(self.renderers[i].content_area(), x, y)?;
        self.folders(editor, i, window).into_iter().find(|(band, _)| band.contains(x, y))
    }

    /// Everything on screen that `files`, from a window called `source`, may be let
    /// go on, and what is in front of something that may.
    fn spots(&self, editor: &Editor, source: (usize, WindowId), files: &[PathBuf]) -> Vec<(Spot, Onto)> {
        let mut out = Vec::new();
        for (i, renderer) in self.renderers.iter().enumerate() {
            let Some(frame) = editor.frames.get(i) else { continue };
            let mut add = |rect, takes, onto| out.push((Spot { window: i, rect: self.points(i, rect), takes }, onto));
            for pane in frame.panes(renderer.content_area()).into_iter().rev() {
                let window = pane.window;
                for (band, dir) in self.folders(editor, i, window) {
                    if welcome(files, &dir) {
                        add(band, Takes::Files, Onto::Directory(i, window, dir));
                    }
                }
                let shows = frame.window(window).and_then(|w| editor.buffer_by_id(w.buffer));
                let listed = |b: &Buffer| (b.kind == BufferKind::Dired).then(|| b.path.clone()).flatten();
                match shows.map(listed) {
                    // The rest of the listing they are from takes nothing, even the
                    // ones from a directory open in place: files that are dropped a
                    // row away from where they were have been dropped by mistake.
                    Some(Some(dir)) if (i, window) != source && dired::here(&dir) && welcome(files, &dir) => {
                        add(pane.rect, Takes::Files, Onto::Directory(i, window, dir));
                    }
                    Some(None) => add(pane.rect, Takes::Names, Onto::Window(i, window)),
                    _ => add(pane.rect, Takes::Nothing, Onto::Nothing),
                }
            }
        }
        out
    }

    /// The drag, if files have been lifted: over when they are let go, wherever
    /// that is.
    ///
    /// Called with no lock held, unlike everything else here, and takes it for the
    /// end. A hand may keep the button down for a minute, and Lisp and the
    /// terminals do not wait for it.
    ///
    /// ponytail: this window's picture holds still meanwhile, all but the light on
    /// what is under the pointer. macOS runs a drag inside one call, and the loop
    /// that draws is on the outside of it. The upgrade is the body of that loop as
    /// a function, called from a timer that runs during a drag.
    pub(crate) fn carry_files(&mut self, shared: &zemacs_core::Shared) {
        let Some(load) = self.mouse.files() else { return };
        let windows: Vec<_> = self.renderers.iter().map(Renderer::native_window).collect();
        // SDL takes a drop on the title bar too, and would hand us our own files.
        let sdl_drops = |on| {
            use sdl3::sys::events::{SDL_SetEventEnabled, SDL_EVENT_DROP_FILE, SDL_EVENT_DROP_TEXT};
            // Safe: the main thread, and only which events are wanted.
            unsafe {
                SDL_SetEventEnabled(SDL_EVENT_DROP_FILE.0, on);
                SDL_SetEventEnabled(SDL_EVENT_DROP_TEXT.0, on);
            }
        };
        sdl_drops(false);
        // Safe: the main thread, and the windows are the renderers', which are here.
        let ended = unsafe {
            zemacs_drag::carry(&windows, load.frame, &load.files, load.leader, &load.spots, &load.look, load.at)
        };
        sdl_drops(true);
        // Not begun: the button is up already and the event that says so is on its
        // way, or there is no window to drag anything out of.
        let Some(ended) = ended else { return };
        let Some(load) = self.mouse.take_files() else { return };
        let mut editor = shared.lock().unwrap_or_else(|e| e.into_inner());
        editor.touch();
        match ended {
            Ended::Landed { spot, copy } => self.land(&mut editor, &load, spot, copy),
            Ended::Taken => editor.apply(EditorCommand::Message(format!("dropped {}", load.what()))),
            Ended::Back => editor.apply(EditorCommand::Message(String::new())),
        }
    }

    /// The files were let go at `at`, in pixels of the frame they are from, without
    /// macOS having had them.
    pub(crate) fn let_go(&mut self, editor: &mut Editor, load: Load, at: (i32, i32), copy: bool) {
        let px = self.density(load.frame);
        let (x, y) = (at.0 as f64 / px, at.1 as f64 / px);
        let on = |s: &Spot| {
            let r = s.rect;
            s.window == load.frame && x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
        };
        match load.spots.iter().position(on) {
            Some(spot) if load.spots[spot].takes != Takes::Nothing => self.land(editor, &load, spot, copy),
            _ => editor.apply(EditorCommand::Message(String::new())),
        }
    }

    fn land(&mut self, editor: &mut Editor, load: &Load, spot: usize, copy: bool) {
        let paths: Vec<PathBuf> = load.files.iter().map(|f| f.path.clone()).collect();
        match &load.onto[spot] {
            Onto::Nothing => {}
            Onto::Directory(frame, window, dir) => {
                self.dired.take_in(editor, &paths, dir, copy);
                let here = (editor.focus_frame, editor.frames[editor.focus_frame].current);
                if (*frame, *window) != here {
                    self.follow_drop = Some(Follow { frame: *frame, window: *window, since: Instant::now() });
                }
            }
            Onto::Window(frame, window) => {
                self.dispatch(editor, EditorCommand::FocusFrame(*frame));
                self.dispatch(editor, EditorCommand::FocusWindow(*window));
                for path in paths {
                    self.drop_name(editor, &path);
                }
            }
        }
    }

    /// Go to the window files were dropped in, once the listing they came from has
    /// been drawn without them.
    ///
    /// Both have to be drawn and there is one [`zemacs_core::Listing`] to draw
    /// from, which belongs to the window with the keyboard. So the two take turns.
    /// Not for long: a config that never draws the first keeps the keyboard there.
    pub(crate) fn follow_drop(&mut self, editor: &mut Editor) {
        let Some(to) = &self.follow_drop else { return };
        let late = to.since.elapsed() > Duration::from_secs(1);
        if !editor.listing.drawn && !late {
            return;
        }
        if let (Some(to), false) = (self.follow_drop.take(), late) {
            self.dispatch(editor, EditorCommand::FocusFrame(to.frame));
            self.dispatch(editor, EditorCommand::FocusWindow(to.window));
        }
    }

    // --- somebody else's files ---------------------------------------------------

    /// They are over a window of ours, at a point of it, or have gone: light the
    /// directory they would go into, when it is not simply the one listed.
    pub(crate) fn files_over(&mut self, editor: &Editor, window_id: u32, at: Option<(i32, i32)>) {
        let at = at.and_then(|(x, y)| self.pointer(window_id, x, y));
        let lit = at.and_then(|(i, x, y)| Some((i, self.folder_under(editor, i, x, y)?.0)));
        let [.., accent] = zemacs_render::panel_colors(editor);
        for (i, renderer) in self.renderers.iter().enumerate() {
            let rect = lit.filter(|(frame, _)| *frame == i).map(|(_, band)| self.points(i, band));
            // Safe: the main thread, and the window is the renderer's.
            unsafe { zemacs_drag::light(renderer.native_window(), rect, accent) };
        }
    }
}

#[cfg(test)]
#[test]
fn a_directory_welcomes_what_is_not_in_it_and_does_not_hold_it() {
    let files = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
    let dir = Path::new("/a/sub");
    assert!(welcome(&files(&["/a/x"]), dir));
    // Already there, all of them or only some.
    assert!(!welcome(&files(&["/a/sub/x", "/a/sub/y"]), dir));
    assert!(welcome(&files(&["/a/sub/x", "/a/y"]), dir));
    // Itself, and something inside itself.
    assert!(!welcome(&files(&["/a/sub"]), dir));
    assert!(!welcome(&files(&["/a/x", "/a"]), dir));
    // A name that only starts the same.
    assert!(welcome(&files(&["/a/su"]), dir));
}
