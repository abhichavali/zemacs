//! One SDL event, routed: [`App::route_event`] and what it leans on — the
//! mouse state machine and divider drags, pointer shapes, the gutter's hover
//! box, which frame a window belongs to and closing one, a wheel notch over a
//! scene, and the terminal cell a pixel lands on.

use sdl3::keyboard::Scancode;

use super::*;
use zemacs_core::scene::SceneEdit;
use zemacs_core::tabs::TabEdit;
use zemacs_render::BarId;
use zemacs_core::Cursors as EdCursors; // `Cursors` here is the pointer's shapes

pub(crate) enum InputEvent {
    Sdl(Event),
    FileDrop {
        window: u32,
        x: i32,
        y: i32,
        path: Option<PathBuf>,
    },
    /// Somebody else's files are over a window of ours, or (`None`) no longer.
    FilesOver { window: u32, at: Option<(i32, i32)> },
}

pub(crate) fn next_event(wait_ms: Option<u32>) -> Option<InputEvent> {
    use sdl3::sys::events::*;
    let mut raw = std::mem::MaybeUninit::uninit();
    unsafe {
        let ready = match wait_ms {
            Some(ms) => SDL_WaitEventTimeout(raw.as_mut_ptr(), ms.min(i32::MAX as u32) as i32),
            None => SDL_PollEvent(raw.as_mut_ptr()),
        };
        if !ready {
            return None;
        }
        Some(decode_event(raw.assume_init()))
    }
}

/// Whether an event may change the picture, which every kind may until it is
/// listed here.
///
/// A key coming back up is. Nothing answers it and nothing drawn depends on it,
/// and it follows every key by a tenth of a second: a whole frame drawn, compared
/// and thrown away for each letter typed. So is every step of files being carried
/// over a window, which light a row without the renderer.
pub(crate) fn asks_for_a_frame(event: &InputEvent) -> bool {
    !matches!(event, InputEvent::Sdl(Event::KeyUp { .. }) | InputEvent::FilesOver { .. })
}

/// The active union member must match the event type and its payload must be live.
unsafe fn decode_event(raw: sdl3::sys::events::SDL_Event) -> InputEvent {
    use sdl3::sys::events::{SDL_EVENT_DROP_COMPLETE, SDL_EVENT_DROP_FILE, SDL_EVENT_DROP_POSITION, SDL_EventType};
    let at = match SDL_EventType(raw.r#type) {
        SDL_EVENT_DROP_FILE => None,
        SDL_EVENT_DROP_POSITION => Some(Some((raw.drop.x as i32, raw.drop.y as i32))),
        SDL_EVENT_DROP_COMPLETE => Some(None),
        _ => return InputEvent::Sdl(Event::from_ll(raw)),
    };
    // The Rust binding omits the coordinates and converts file paths lossily.
    let drop = raw.drop;
    if let Some(at) = at {
        return InputEvent::FilesOver { window: drop.windowID.0, at };
    }
    let path = if drop.data.is_null() {
        None
    } else {
        let path = std::ffi::CStr::from_ptr(drop.data);
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Some(std::ffi::OsStr::from_bytes(path.to_bytes()).into())
        }
        #[cfg(not(unix))]
        path.to_str().ok().map(PathBuf::from)
    };
    InputEvent::FileDrop {
        window: drop.windowID.0,
        x: drop.x as i32,
        y: drop.y as i32,
        path,
    }
}

#[cfg(all(test, unix))]
#[test]
fn file_drop_keeps_its_window_position_and_native_path() {
    use sdl3::sys::events::{SDL_DropEvent, SDL_Event, SDL_EVENT_DROP_FILE};
    use sdl3::sys::video::SDL_WindowID;
    use std::os::unix::ffi::OsStrExt;

    let path = std::ffi::CString::new(&b"/tmp/paper\xff.pdf"[..]).unwrap();
    let raw = SDL_Event {
        drop: SDL_DropEvent {
            r#type: SDL_EVENT_DROP_FILE,
            windowID: SDL_WindowID(7),
            x: 350.0,
            y: 250.0,
            data: path.as_ptr(),
            ..Default::default()
        },
    };
    let InputEvent::FileDrop {
        window,
        x,
        y,
        path: Some(decoded),
    } = (unsafe { decode_event(raw) })
    else {
        panic!("expected a file drop");
    };
    assert_eq!((window, x, y), (7, 350, 250));
    assert_eq!(decoded.as_os_str().as_bytes(), path.as_bytes());

    // On the way there, and once they have gone or been let go.
    use sdl3::sys::events::{SDL_EventType, SDL_EVENT_DROP_COMPLETE, SDL_EVENT_DROP_POSITION};
    let over = |r#type: SDL_EventType| {
        let drop = SDL_DropEvent { r#type, windowID: SDL_WindowID(7), x: 35.0, y: 25.0, ..Default::default() };
        match unsafe { decode_event(SDL_Event { drop }) } {
            InputEvent::FilesOver { window, at } => (window, at),
            _ => panic!("expected files over a window"),
        }
    };
    assert_eq!(over(SDL_EVENT_DROP_POSITION), (7, Some((35, 25))));
    assert_eq!(over(SDL_EVENT_DROP_COMPLETE), (7, None));
}

// --- mouse ---------------------------------------------------------------

/// What the pointer has hold of.
enum Held {
    /// A divider, and how everything was when it was taken hold of.
    Divider(Divider, Placement),
    /// A float by its title bar or an edge, or any window by its modeline.
    Window(Hold),
    /// A button of a title bar, which counts if the pointer comes up on it too.
    Button(WindowId, Button),
    /// A file's row, by its key and where it was pressed: a click until the
    /// pointer has gone some way from there. No key when it cannot be lifted.
    Row(Option<i64>, (i32, i32)),
    /// Files, off their rows. See `carry.rs`.
    Files(Box<carry::Load>),
    /// The thumb of a scroll bar, and where along it.
    Bar(BarId, i32),
    /// A tab, which goes where it is dragged; or with `closes` the cross on it, which
    /// counts if the pointer comes up on it too.
    Tab { buffer: zemacs_core::BufferId, closes: bool },
}

/// Something being dragged, and the frame it belongs to.
struct Drag {
    frame: usize,
    held: Held,
    /// Where the pointer was last, for the key that changes where a window may
    /// go while the hand is still.
    at: (i32, i32),
}

/// The mouse state machine. A struct rather than a couple of locals in the
/// event loop so the transitions can be tested without opening a window.
#[derive(Default)]
pub(crate) struct Mouse {
    drag: Option<Drag>,
    /// The press landed in a terminal and the child did not take it, so this
    /// gesture is dragging out a text selection rather than being reported to
    /// whatever is running. Latched at the press: a drag has to keep meaning
    /// what it meant when it started, even if the child turns mouse reporting
    /// on halfway through it.
    selecting: bool,
    /// The press was for a menu or a floating surface, which has done what it does.
    /// The rest of the gesture is nobody's: a hand that shakes on the way up would
    /// otherwise be selecting text in the file the click has just opened.
    pub(crate) spent: bool,
}

impl Mouse {
    /// The frame something is being dragged in, if any.
    pub(crate) fn dragging(&self) -> Option<usize> {
        self.drag.as_ref().map(|d| d.frame)
    }

    /// Left button down in frame `index`. Grabs a divider if the press landed
    /// on one, otherwise reports the pane that was clicked so the caller can
    /// focus it. Dividers are tested first because their grab area deliberately
    /// overlaps both neighbouring panes.
    pub(crate) fn press(&mut self, frame: &Frame, index: usize, area: Rect, x: i32, y: i32) -> Option<WindowId> {
        match frame.divider_at(area, x, y) {
            Some(divider) => {
                let held = Held::Divider(divider, frame.placement());
                self.drag = Some(Drag { frame: index, held, at: (x, y) });
                None
            }
            None => frame.window_at(area, x, y),
        }
    }

    /// Take hold of a window in frame `index`.
    pub(crate) fn grab(&mut self, frame: &Frame, index: usize, area: Rect, window: WindowId, grip: Grip, at: (i32, i32)) {
        let held = match grip {
            Grip::Button(button) => Some(Held::Button(window, button)),
            _ => frame.hold(window, grip, area, at).map(Held::Window),
        };
        self.drag = held.map(|held| Drag { frame: index, held, at });
    }

    /// Take hold of a file's row in frame `index`.
    pub(crate) fn grab_row(&mut self, index: usize, key: i64, at: (i32, i32)) {
        self.drag = Some(Drag { frame: index, held: Held::Row(Some(key), at), at });
    }

    /// Take hold of a window's scroll bar in frame `index`.
    pub(crate) fn grab_bar(&mut self, index: usize, bar: BarId, grip: i32, at: (i32, i32)) {
        self.drag = Some(Drag { frame: index, held: Held::Bar(bar, grip), at });
    }

    /// Take hold of a tab of frame `index`, or of its cross.
    fn grab_tab(&mut self, index: usize, buffer: zemacs_core::BufferId, closes: bool, at: (i32, i32)) {
        self.drag = Some(Drag { frame: index, held: Held::Tab { buffer, closes }, at });
    }

    /// The files in hand, and with `take_files` out of it.
    pub(crate) fn files(&self) -> Option<&carry::Load> {
        match self.drag.as_ref().map(|d| &d.held) {
            Some(Held::Files(load)) => Some(load),
            _ => None,
        }
    }

    pub(crate) fn take_files(&mut self) -> Option<Box<carry::Load>> {
        self.files()?;
        match self.drag.take()?.held {
            Held::Files(load) => Some(load),
            _ => None,
        }
    }

    /// Motion only means something while something is held; with no button down
    /// there is nothing to move. `panes` is whether a window may go into the
    /// pane under the pointer. False when what was held cannot be moved, which
    /// ends the drag.
    ///
    /// The coordinates are deliberately *not* range-checked. A drag has to
    /// survive the pointer leaving the pane and even the window — SDL captures
    /// the mouse for the duration of a press, so the numbers keep arriving in
    /// the right window's space — and clamping is `frame.rs`'s job.
    pub(crate) fn motion(&mut self, frames: &mut [Frame], area: Rect, at: (i32, i32), panes: bool) -> bool {
        let Some(drag) = &mut self.drag else { return true };
        let Some(frame) = frames.get_mut(drag.frame) else { return true };
        drag.at = at;
        let goes = match &mut drag.held {
            Held::Divider(divider, _) => {
                frame.drag_divider(divider, at.0, at.1);
                true
            }
            Held::Window(hold) => {
                frame.hover = None;
                frame.carry(hold, area, at, panes)
            }
            Held::Button(window, button) => {
                let on = frame.grip_at(area, at.0, at.1) == Some((*window, Grip::Button(*button)));
                frame.hover = on.then_some((*window, *button));
                true
            }
            Held::Row(..) | Held::Files(_) | Held::Bar(..) | Held::Tab { .. } => true,
        };
        if !goes {
            self.drag = None;
        }
        goes
    }

    /// Put whatever is held back to where it was taken from. False when nothing is.
    pub(crate) fn call_off(&mut self, frames: &mut [Frame]) -> bool {
        let Some(drag) = self.drag.take() else { return false };
        if let Some(frame) = frames.get_mut(drag.frame) {
            match drag.held {
                Held::Divider(_, before) => frame.restore(before),
                Held::Window(hold) => frame.call_off(hold),
                Held::Button(..) => frame.hover = None,
                // Nothing has moved yet, or a tab has, which is where it is now.
                Held::Row(..) | Held::Files(_) | Held::Tab { .. } => {}
                Held::Bar(..) => {} // the text stays where it was let go
            }
        }
        true
    }

    /// Every gesture ends here, including the ones that ended somewhere the
    /// press did not start — a drag out of a terminal and into another pane
    /// would otherwise leave `selecting` latched for the next press.
    pub(crate) fn release(&mut self) -> bool {
        self.drag = None;
        self.spent = false;
        std::mem::take(&mut self.selecting)
    }
}

/// Pointer shapes. Swapping in a resize arrow over a divider is the only hint
/// that it can be dragged at all.
pub(crate) struct Cursors {
    shapes: Vec<(SystemCursor, Cursor)>,
    shown: SystemCursor,
}

impl Cursors {
    /// `None` when the platform has no system cursors — the dummy video driver
    /// used for headless runs is one. Pointer feedback is a nicety, and losing
    /// it must not be able to stop the editor from starting.
    pub(crate) fn new() -> Option<Self> {
        use SystemCursor::*;
        let shapes = [Arrow, SizeWE, SizeNS, SizeNWSE, SizeNESW, Hand]
            .into_iter()
            .map(|s| Some((s, Cursor::from_system(s).ok()?)))
            .collect::<Option<_>>()?;
        Some(Self { shapes, shown: Arrow })
    }

    /// The shape for what is under the pointer. Guarded on the current one
    /// because this runs on every motion event.
    pub(crate) fn hover(&mut self, over: SystemCursor) {
        if self.shown == over {
            return;
        }
        self.shown = over;
        if let Some((_, c)) = self.shapes.iter().find(|(s, _)| *s == over) {
            c.set();
        }
    }
}

/// What the pointer looks like at `(x, y)`: which way the thing under it moves.
fn pointer_shape(frame: &Frame, area: Rect, x: i32, y: i32) -> SystemCursor {
    match frame.grip_at(area, x, y).map(|(_, grip)| grip) {
        Some(Grip::Resize(_, 0)) => SystemCursor::SizeWE,
        Some(Grip::Resize(0, _)) => SystemCursor::SizeNS,
        Some(Grip::Resize(h, v)) if h == v => SystemCursor::SizeNWSE,
        Some(Grip::Resize(..)) => SystemCursor::SizeNESW,
        Some(_) => SystemCursor::Arrow,
        None => match frame.divider_at(area, x, y).map(|d| d.dir) {
            Some(Split::Columns) => SystemCursor::SizeWE,
            Some(Split::Rows) => SystemCursor::SizeNS,
            None => SystemCursor::Arrow,
        },
    }
}

// --- frames and their windows --------------------------------------------

/// Which frame an SDL event belongs to, given every renderer's window id in
/// frame order. `None` for a window that has already been closed but still has
/// events queued behind it.
/// SDL's monotonic clock in nanoseconds — the unit `Event::timestamp` is in.
///
/// `sdl3::timer::ticks()` answers milliseconds, so it is deliberately not used
/// anywhere in this crate: one clock, one unit, no arithmetic between the two.
pub(crate) fn now_ns() -> u64 {
    unsafe { sdl3::sys::timer::SDL_GetTicksNS() }
}

pub(crate) fn frame_for_window(mut windows: impl Iterator<Item = u32>, window_id: u32) -> Option<usize> {
    windows.position(|id| id == window_id)
}

/// Close frame `index` and the window showing it.
///
/// Core only ever removes the *focused* frame, so focus is pointed at the
/// doomed one for the call and put back afterwards — closing someone else's
/// window must not steal the keyboard. Removing from `editor.frames` shifts
/// every later frame down, which is what [`focus_after_close`] is for, and the
/// renderer at the same index has to go in the same step or every frame after
/// the hole would be drawn into the wrong window.
///
/// Generic over the renderer purely so the bookkeeping is testable without SDL.
pub(crate) fn close_frame<R>(editor: &mut Editor, renderers: &mut Vec<R>, index: usize) {
    if index >= editor.frames.len() {
        return;
    }
    let focus = editor.focus_frame;
    let before = editor.frames.len();
    editor.focus_frame = index;
    editor.apply(EditorCommand::CloseFrame);
    if editor.frames.len() == before {
        // The last frame: core turned this into a quit and kept the frame, so
        // its window stays up until the loop notices `should_quit`.
        editor.focus_frame = focus;
        return;
    }
    renderers.remove(index);
    editor.focus_frame = focus_after_close(focus, index, before);
}

/// Where focus lands once the frame at `closed` is removed from `before`
/// frames: still on the frame the user was using, shifted down by one if it sat
/// after the hole, and clamped when the focused frame is the one that went.
pub(crate) fn focus_after_close(focus: usize, closed: usize, before: usize) -> usize {
    let last = before.saturating_sub(2); // highest index that survives
    if focus > closed { focus - 1 } else { focus }.min(last)
}

impl App {
    /// Which frame an SDL event belongs to. `None` for a window that has already
    /// been closed but still has events queued behind it.
    fn frame_for(&self, window_id: u32) -> Option<usize> {
        frame_for_window(self.renderers.iter().map(Renderer::window_id), window_id)
    }

    /// The same, for an event that also carries a position: the frame, and where
    /// in it *in pixels*. One call rather than two because every mouse arm below
    /// wanted exactly this pair and none of them wanted one without the other —
    /// SDL reports points, and everything past here counts pixels.
    pub(crate) fn pointer(&self, window_id: u32, x: i32, y: i32) -> Option<(usize, i32, i32)> {
        let i = self.frame_for(window_id)?;
        let (x, y) = self.renderers[i].to_pixels(x, y);
        Some((i, x, y))
    }

    fn file_drop(&mut self, editor: &mut Editor, window_id: u32, x: i32, y: i32, path: &Path) {
        // Finder's Open With uses the same event without a window.
        if window_id == 0 {
            open_file(editor, path, &self.init_path, &mut self.remote);
            return;
        }
        let Some((i, x, y)) = self.pointer(window_id, x, y) else {
            return;
        };
        let area = self.renderers[i].content_area();
        let Some(window) = editor.frames[i].window_at(area, x, y) else {
            return;
        };
        self.dispatch(editor, EditorCommand::FocusFrame(i));
        self.dispatch(editor, EditorCommand::FocusWindow(window));
        if editor.buffer.kind == BufferKind::Dired {
            let into = self.folder_under(editor, i, x, y).map(|(_, dir)| dir);
            self.dired.drop_file(editor, path, into, zemacs_drag::copying());
        } else {
            self.drop_name(editor, path);
        }
    }

    /// A file let go on the window with the keyboard, which is no listing: what is
    /// wanted there is which file it is.
    pub(crate) fn drop_name(&mut self, editor: &mut Editor, path: &Path) {
        if editor.mode == zemacs_core::Mode::Terminal && self.term.paste_path(editor, path) {
            return;
        } else if editor.buffer.major_mode == "org-mode" {
            self.call_lisp("%FILE-DROPPED", &zemacs_rpc::lisp::string(&path.to_string_lossy()));
        } else {
            open_file(editor, path, &self.init_path, &mut self.remote);
        }
    }

    /// What the pointer at `(x, y)` in frame `i` is resting on, into
    /// [`Editor::tooltip`] — a diagnostic's message when it is a mark in the
    /// gutter, and nothing at all anywhere else. A button of a title bar lights up.
    ///
    /// **This runs once per pixel of pointer movement**, which is the whole
    /// shape of it. Resolving a pixel to a buffer line means walking the visible
    /// lines through folds, wraps and image rows — [`Renderer::click_target`],
    /// the drag path's own arithmetic — and doing that per pixel would allocate
    /// a cell vector per line per pixel. So the work is behind
    /// [`Renderer::gutter_row`], which answers in a pane lookup, one compare and
    /// one division, and the expensive half runs **once per row crossed**: a
    /// gutter mark is a row tall, so an answer cannot change inside one.
    ///
    /// `hovered` remembers what that cheap question last answered *and whether a
    /// box was up when it did*, and the second half is not decoration. Anything
    /// else may take the box down — a keystroke does, in `handle_key` — and
    /// without noticing that, the pointer sitting inside one row after a
    /// keystroke would be stuck: the cheap answer matches, the work is skipped,
    /// and the box only returns when you cross into the next row.
    pub(crate) fn hover(&mut self, editor: &mut Editor, i: usize, x: i32, y: i32) {
        self.point(i, x, y);
        let area = self.renderers[i].content_area();
        editor.frames[i].hover_tab = self.renderers[i].tab_at(x, y);
        // A float's edge lies over a divider, and is what a press there takes.
        let bare = editor.frames[i].grip_at(area, x, y).is_none();
        editor.frames[i].hover_divider =
            if bare { editor.frames[i].divider_at(area, x, y).map(|d| d.path) } else { None };
        editor.frames[i].hover = match editor.frames[i].grip_at(area, x, y) {
            Some((window, Grip::Button(button))) => Some((window, button)),
            _ => None,
        };
        editor.dashboard.hover = self.dashboard_row(editor, i, x, y);
        let hit = self.renderers[i].gutter_row(editor, i, x, y);
        let seen = (hit.map(|(w, row)| (i, w, row)), editor.tooltip.is_some());
        if seen == self.hovered {
            return;
        }
        // Through `click_target` rather than a second walk of its own: it is the
        // draw loop's twin, it already lands on column zero of the row for a
        // pointer in the gutter, and a hover box that disagreed with a click
        // about which line you are on would be worse than no box.
        let text = hit
            .and_then(|_| self.renderers[i].click_target(editor, i, x, y))
            .and_then(|(_, at)| editor.help_echo_at(at))
            .map(str::to_owned);
        // The pointer's position when the box *appeared*, not wherever it is
        // now: re-anchoring it per pixel would make it jitter under the hand
        // that is holding still to read it.
        editor.tooltip = text.map(|text| zemacs_core::Tooltip { frame: i, x, y, text });
        self.hovered = (hit.map(|(w, row)| (i, w, row)), editor.tooltip.is_some());
    }

    /// The row of a dashboard under the pointer. Nothing under an open prompt, a menu
    /// or a panel: what the pointer is over then is that.
    pub(crate) fn dashboard_row(&self, editor: &Editor, i: usize, x: i32, y: i32) -> Option<usize> {
        let covered = editor.prompt.is_some() || editor.context_menu.is_some() || self.renderers[i].spot_at(x, y).is_some();
        self.renderers[i].dashboard_row_at(editor, i, x, y).filter(|_| !covered)
    }

    /// Tell the child what the left button did, at cell `(col, row)`. Answers
    /// whether the program running in it wanted the report.
    ///
    /// Left only, and one function for all three of press, release and drag,
    /// because the three differ in exactly one field and getting *fewer* than
    /// three of them right is the bug: a program that only ever hears the press
    /// has a button held down forever. The right button never arrives here at
    /// all — it is the context menu's, in every mode.
    fn term_mouse(
        &self,
        editor: &Editor,
        kind: zemacs_term::MouseKind,
        col: usize,
        row: usize,
    ) -> bool {
        self.term.mouse(editor, zemacs_term::Mouse {
            button: zemacs_term::Button::Left,
            kind,
            col,
            row,
        })
    }

    /// Whether ⌘ is down now, for a click on a link.
    fn meta_held(&self) -> bool {
        self.sdl.keyboard().mod_state().intersects(Mod::LGUIMOD | Mod::RGUIMOD)
    }

    /// The link under the pointer, while ⌘ says it is one that is meant.
    fn link_under(&self, editor: &Editor, i: usize, x: i32, y: i32) -> Option<String> {
        // Nor one that a film is drawn in place of.
        if !self.meta_held() || self.renderers[i].video_at(editor, i, x, y).is_some() {
            return None;
        }
        let (window, at) = self.renderers[i].click_target(editor, i, x, y)?;
        let buffer = editor.frames[i].window(window)?.buffer;
        editor.buffer_by_id(buffer)?.link_at(at)
    }

    /// The pointer is at `(x, y)` in frame `i`, and in no other.
    fn point(&mut self, i: usize, x: i32, y: i32) {
        for (n, r) in self.renderers.iter_mut().enumerate() {
            r.point_at((n == i).then_some((x, y)));
        }
    }

    /// Whether ⌥ is down now. Asked of SDL because its mouse events do not carry
    /// the modifiers.
    pub(crate) fn alt_held(&self) -> bool {
        let alt = Mod::LALTMOD | Mod::RALTMOD;
        self.sdl.keyboard().mod_state().intersects(alt)
    }

    /// The pointer has gone to `to`, in pixels of frame `i`, with something held.
    fn drag_to(&mut self, editor: &mut Editor, i: usize, to: (i32, i32)) {
        let Some(area) = self.renderers.get(i).map(Renderer::content_area) else {
            return;
        };
        if let Some(Drag { held: Held::Row(key, from), .. }) = &self.mouse.drag {
            if let (Some(key), from, true) = (*key, *from, self.lifts(i, *from, to)) {
                let held = match self.lift(editor, i, key, from) {
                    Some(load) => Held::Files(Box::new(load)),
                    None => Held::Row(None, from),
                };
                self.mouse.drag = Some(Drag { frame: i, held, at: to });
            }
            return;
        }
        if let Some(Drag { held: Held::Bar(bar, grip), .. }) = &self.mouse.drag {
            let (bar, grip) = (*bar, *grip);
            return self.drag_bar(editor, i, bar, grip, to);
        }
        if let Some(Drag { held: Held::Tab { buffer, closes }, .. }) = &self.mouse.drag {
            let (buffer, closes) = (*buffer, *closes);
            editor.frames[i].hover_tab = self.renderers[i].tab_at(to.0, to.1).filter(|t| t.0 == buffer);
            if let (false, Some(at)) = (closes, self.renderers[i].tab_goes(buffer, to.0)) {
                editor.apply(EditorCommand::Tabs(TabEdit::Place(buffer, at)));
            }
            self.mouse.motion(&mut editor.frames, area, to, false);
            return;
        }
        let panes = self.alt_held();
        if !self.mouse.motion(&mut editor.frames, area, to, panes) {
            let why = "the only pane stays: `C-w f` floats a copy of it, and a split gives it a neighbour";
            editor.apply(EditorCommand::Message(why.into()));
        }
    }

    /// The scroll bar at pixel `(x, y)` of frame `i`, unless that is a divider's:
    /// one is taken hold of a little either side of where it is drawn, and there is
    /// more of a thumb than that to miss it by. Nor is it one a float lies over.
    fn bar_under(&self, editor: &Editor, i: usize, x: i32, y: i32) -> Option<(BarId, i32)> {
        let (renderer, frame) = (&self.renderers[i], &editor.frames[i]);
        let area = renderer.content_area();
        let seen = |w: WindowId| frame.divider_at(area, x, y).is_none() && frame.window_at(area, x, y) == Some(w);
        renderer.bar_at(x, y).filter(|((w, _), _)| seen(*w))
    }

    /// The thumb of a scroll bar has been dragged to `to`. Its window has
    /// the keyboard, since the press on it gave it that, and so is the live one.
    fn drag_bar(&mut self, editor: &mut Editor, i: usize, bar: BarId, grip: i32, to: (i32, i32)) {
        let (window, region) = bar;
        if let Some(drag) = &mut self.mouse.drag {
            drag.at = to;
        }
        if editor.frames.get(i).is_none_or(|f| f.current != window) {
            return;
        }
        let Some(part) = self.renderers[i].bar_fraction(bar, grip, to.1) else { return };
        if editor.buffer.scene.is_some() && region != zemacs_render::TEXT_BAR {
            let Some(layout) = self.renderers[i].scene_layout(editor, i) else { return };
            let at = (part * layout.furthest(region) as f32).round() as i32;
            if let Some(scene) = &mut editor.buffer.scene {
                scene.scroll_to(region, at);
            }
            // Where the hand is, and not on its way there.
            return self.renderers[i].scene_moved(window, region, at);
        }
        // How far down the first line on screen can be, which is the same number
        // the thumb was drawn by.
        let lines = editor.buffer.last_line() + 1;
        let past = editor.settings.scroll_past_end && !editor.buffer.kind.is_generated();
        let most = lines.saturating_sub(if past { 1 } else { editor.view.viewport_lines });
        let top = f64::from(part) * most as f64;
        self.dispatch(editor, EditorCommand::ScrollTo(top as usize, (top.fract() * 1000.0) as u32));
    }

    /// The button came up with something held.
    fn drop_held(&mut self, editor: &mut Editor, drag: Drag) {
        let Some(frame) = editor.frames.get_mut(drag.frame) else {
            return;
        };
        match drag.held {
            Held::Divider(..) | Held::Row(..) | Held::Tab { closes: false, .. } => {}
            Held::Bar(..) => {
                if let Some(r) = self.renderers.get_mut(drag.frame) {
                    r.hold_bar(None);
                    r.point_at(Some(drag.at));
                }
            }
            Held::Tab { buffer, closes: true } => {
                if self.renderers[drag.frame].tab_at(drag.at.0, drag.at.1) == Some((buffer, true)) {
                    self.dispatch(editor, EditorCommand::Tabs(TabEdit::Close { buffer, asked: false }));
                }
            }
            // Let go before macOS had them, by a quick hand or where there is no
            // window to drag them out of.
            Held::Files(load) => {
                let copy = self.alt_held();
                self.let_go(editor, *load, drag.at, copy);
            }
            Held::Window(hold) if hold.moved => frame.let_go(hold),
            Held::Window(hold) => self.modeline_clicked(editor, drag.frame, hold.at),
            Held::Button(window, button) => {
                let area = self.renderers[drag.frame].content_area();
                let on = frame.grip_at(area, drag.at.0, drag.at.1) == Some((window, Grip::Button(button)));
                frame.hover = None;
                if on && frame.current == window {
                    let cmd = match button {
                        Button::Close => EditorCommand::CloseWindow,
                        Button::Full => EditorCommand::Arrange(Arrange::Full),
                        Button::Dock => EditorCommand::ToggleFloat,
                    };
                    self.dispatch(editor, cmd);
                }
            }
        }
    }

    /// A press on a modeline that did not turn into a drag. What a segment
    /// *means* is Lisp's, as it is for a scene and for a terminal, and behind the
    /// same `fboundp` guard: a config that never loaded `runtime/library.lisp`
    /// gets silence rather than an undefined function per click. The template
    /// names which segment; the text is what it said this frame.
    fn modeline_clicked(&mut self, editor: &mut Editor, i: usize, (x, y): (i32, i32)) {
        let clicked = self.renderers.get(i).and_then(|r| r.modeline_click(editor, i, x, y));
        if let Some(hit) = clicked {
            let said = [&hit.template, &hit.text, &hit.command].map(|s| zemacs_rpc::lisp::string(s));
            // No command is no argument, for a handler in a config from before there was one.
            let n = if hit.command.is_empty() { 2 } else { 3 };
            self.call_lisp("%MODELINE-CLICK", &said[..n].join(" "));
        }
    }

    /// A key typed while something is held, which is for the hand and not for the
    /// buffer: Escape puts it back where it was and the rest do nothing. False
    /// when nothing is held.
    pub(crate) fn key_while_dragging(&mut self, editor: &mut Editor, key: Key) -> bool {
        match key {
            Key::Esc => {
                if self.mouse.files().is_some() {
                    editor.apply(EditorCommand::Message(String::new())); // "dragging ..."
                }
                self.renderers.iter_mut().for_each(|r| r.hold_bar(None));
                self.mouse.call_off(&mut editor.frames)
            }
            _ => self.mouse.dragging().is_some(),
        }
    }

    /// One SDL event, routed. `Break` is the window server saying quit — the one
    /// answer that ends the loop rather than the iteration.
    ///
    /// Everything that has to survive the *rest* of the batch goes into `batch`
    /// rather than being acted on here; see [`Batch`] for why each of the three
    /// does.
    pub(crate) fn route_event(
        &mut self,
        editor: &mut Editor,
        event: InputEvent,
        batch: &mut Batch,
    ) -> ControlFlow<()> {
        // Every event but one, before the match decides which it was. Most arms end
        // in a command and would say so anyway; the ones that do not are the
        // ones that matter here — a resize writes each pane's width straight
        // onto the editor from inside the *draw*, so a window the loop had
        // stopped drawing would keep its old geometry for as long as it took the
        // safety net to notice. See [`Editor::generation`].
        //
        if asks_for_a_frame(&event) {
            editor.touch();
        }
        // Everything but a thread's wakeup is somebody at the machine — a key,
        // the mouse, the window manager. See [`App::revert_every`].
        if !matches!(event, InputEvent::Sdl(Event::User { .. })) {
            self.last_input = Instant::now();
        }
        let event = match event {
            InputEvent::Sdl(event) => event,
            InputEvent::FileDrop { window, x, y, path } => {
                if let Some(path) = path {
                    self.file_drop(editor, window, x, y, &path);
                } else {
                    editor.apply(EditorCommand::Message("could not read the dropped file's path".into()));
                }
                return ControlFlow::Continue(());
            }
            InputEvent::FilesOver { window, at } => {
                self.files_over(editor, window, at);
                return ControlFlow::Continue(());
            }
        };
        match event {
            // Mid-handoff: see the quit guard in the main loop.
            Event::Quit { .. } if self.handoff.is_some() => editor.apply(EditorCommand::Message(
                "loading the new build — this one quits when it is up".into(),
            )),
            Event::Quit { .. } => return ControlFlow::Break(()),
            // Event-driven rather than polled: reading the clipboard is a
            // trip through the window server, and SDL is already watching
            // it for us. ponytail: if a platform turns out not to raise
            // this, the fallback is a once-a-second pull beside the
            // auto-save timer — same call, worse latency.
            Event::ClipboardUpdate { .. } => self.clipboard.pull(editor),
            Event::Window {
                window_id,
                win_event,
                ..
            } => {
                let frame = self.frame_for(window_id);
                // Anything the *window system* says happened is a reason to
                // put the frame up again whether or not the editor moved:
                // exposed, resized, un-minimised, dragged to another
                // display. This is the one case where "the picture is
                // identical" is not the same as "the screen is right", and
                // it is what the skipped present below is safe *because* of.
                // Window events are rare, so the extra present costs nothing
                // anyone can measure.
                if let Some(i) = frame {
                    self.renderers[i].invalidate();
                }
                match win_event {
                    // The window manager decides which frame is current and
                    // the editor follows it; there is no other source of
                    // truth.
                    //
                    // ponytail: a bare assignment, so the *live* buffer and
                    // cursor follow the pointer into the newly focused frame
                    // instead of that frame's own window being adopted. Core
                    // does the adopting (`Editor::adopt_window`) but only
                    // from inside `apply`, and it has no command for "focus
                    // frame N" — every window command works on
                    // `focus_frame`. Fixing it properly means an
                    // `EditorCommand::FocusFrame(usize)` in core, next to
                    // `NewFrame`; until then two frames showing different
                    // buffers swap contents when you click between them.
                    WindowEvent::FocusGained => {
                        self.focused = true;
                        // Straight away rather than on the next tick: while
                        // nobody was looking the sweep below was running at a
                        // quarter of its rate, so the first thing to answer on
                        // coming back is "did any of this change while I was
                        // away". One stat per open file, once, on an event that
                        // happens when a human moves a mouse.
                        self.last_revert = Instant::now() - REVERT_EVERY * 4;
                        if let Some(i) = frame {
                            // Through the command, not a bare assignment:
                            // the live buffer belongs to the focused window,
                            // so core has to park it and adopt the new
                            // frame's.
                            self.dispatch(editor, EditorCommand::FocusFrame(i));
                        }
                    }
                    WindowEvent::CloseRequested => {
                        if let Some(i) = frame {
                            batch.closing.get_or_insert(i);
                        }
                    }
                    // The one way the pointer can leave a hover box behind that
                    // motion cannot clean up after: the last motion event is at
                    // the edge, and there is no motion *outside* the window to
                    // notice with. Without this, walking the mouse off the side
                    // of the frame while over a diagnostic leaves the message
                    // painted there until the next keystroke.
                    // Nothing has to touch `hovered`: it records whether a box
                    // was up, so taking one down is itself the invalidation.
                    WindowEvent::MouseLeave => {
                        editor.tooltip = None;
                        self.renderers.iter_mut().for_each(|r| r.point_at(None));
                        self.leave_drawing();
                        editor.dashboard.hover = None;
                        if let Some(frame) = frame.and_then(|i| editor.frames.get_mut(i)) {
                            (frame.hover, frame.hover_divider, frame.hover_tab) = (None, None, None);
                        }
                    }
                    // Nobody is looking. Not "stop drawing" — anything that
                    // actually changes still draws, because `generation` says
                    // so and the waker brings the loop round to see it — only
                    // "stop doing the things whose whole purpose was that
                    // somebody might be looking". See [`App::focused`].
                    WindowEvent::FocusLost => {
                        self.focused = false;
                        self.held.stop();
                        // A window in hand goes back where it was. The button may
                        // come up over another application and never be heard of
                        // here, and until it is, every key but Escape is the
                        // drag's: see `key_while_dragging`.
                        if frame.is_some() && self.mouse.dragging() == frame {
                            self.renderers.iter_mut().for_each(|r| r.hold_bar(None));
                            self.mouse.call_off(&mut editor.frames);
                        }
                    }
                    _ => {}
                }
            }
            // ⌥ says whether a window in hand may go into the pane under it,
            // and is pressed and let go with the pointer still.
            Event::KeyDown { keycode: Some(Keycode::LAlt | Keycode::RAlt), .. }
            | Event::KeyUp { keycode: Some(Keycode::LAlt | Keycode::RAlt), .. } => {
                if let Some((i, at)) = self.mouse.drag.as_ref().map(|d| (d.frame, d.at)) {
                    self.drag_to(editor, i, at);
                    editor.touch(); // a key coming up asks for no frame by itself
                }
            }
            // Keys are not routed by window: the editor is global and the
            // focused frame is where they land.
            Event::KeyDown {
                keycode: Some(kc),
                scancode,
                keymod,
                timestamp,
                repeat,
                ..
            } => {
                batch.stamp(timestamp);
                // A game asks what is held (`held_keys`), and a key that went on
                // being pressed as well would punch thirty times a second.
                if repeat && editor.playing() {
                    return ControlFlow::Continue(());
                }
                let key = key_from_keydown(kc, keymod, !self.text_input_on);
                let every = Duration::from_millis(editor.settings.key_repeat.into());
                let at = scancode.unwrap_or(Scancode::Unknown);
                if self.held.pressed(key, at, repeat, every, Instant::now()) {
                    batch.keys.extend(key);
                }
            }
            Event::KeyUp { scancode: Some(at), .. } => self.held.let_go(at),
            // The right button, whose one job is the menu. Deliberately not
            // sent to a terminal child even in Terminal mode: a right-click
            // is how you reach the *window manager* here, and there is no
            // other gesture that opens a second frame with the mouse.
            Event::MouseButtonDown {
                window_id,
                mouse_btn: MouseButton::Right,
                x,
                y,
                ..
            } => {
                if let Some((i, x, y)) = self.pointer(window_id, x as i32, y as i32) {
                    // Focused first, for the left click's reason: the menu's
                    // verbs act on the focused frame, and right-clicking an
                    // unfocused window and getting a split in another one is
                    // the one outcome nobody means.
                    self.dispatch(editor, EditorCommand::FocusFrame(i));
                    editor.open_context_menu(x, y);
                }
            }
            // The middle one closes a tab, as it does in everything that has them.
            Event::MouseButtonDown { window_id, mouse_btn: MouseButton::Middle, x, y, .. } => {
                let at = self.pointer(window_id, x as i32, y as i32);
                let tab = at.and_then(|(i, x, y)| Some((i, self.renderers[i].tab_at(x, y)?.0)));
                if let Some((i, buffer)) = tab {
                    self.dispatch(editor, EditorCommand::FocusFrame(i));
                    self.dispatch(editor, EditorCommand::Tabs(TabEdit::Close { buffer, asked: false }));
                }
            }
            Event::MouseButtonDown {
                window_id,
                mouse_btn: MouseButton::Left,
                x,
                y,
                clicks,
                ..
            } => {
                let Some((i, x, y)) = self.pointer(window_id, x as i32, y as i32) else {
                    return ControlFlow::Continue(());
                };
                // A box that only says what is under the pointer has nothing to
                // add once the pointer has been *used*, and a click is very
                // often the start of something that moves the text under it.
                editor.tooltip = None;
                let area = self.renderers[i].content_area();
                // A menu is modal to the pointer: while one is up, the
                // left button belongs to it and to nothing else. Picking
                // takes it down, and so does a click that missed — which
                // is what a click outside a menu means everywhere.
                if editor.context_menu.is_some() {
                    self.mouse.spent = true;
                    let row = self.renderers[i].context_menu_row(editor, x, y);
                    let picked = editor.pick_context_menu(row);
                    if let Some(verb) = picked {
                        // Through `run_action`, the door a keybinding
                        // uses: a menu entry cannot do anything a key
                        // could not.
                        for cmd in editor.run_action(verb) {
                            self.dispatch(editor, cmd);
                        }
                    }
                    return ControlFlow::Continue(());
                }
                // What floats over the page takes the click, and the page under it
                // hears nothing of it.
                if let Some(spot) = self.spot(editor, i, x, y) {
                    self.mouse.spent = true;
                    self.press_spot(editor, spot, batch);
                    return ControlFlow::Continue(());
                }
                // A click anywhere in a window focuses its frame. The
                // `FocusGained` above would do it a moment later anyway;
                // doing it here means the `FocusWindow` below addresses
                // the frame that was actually clicked.
                self.dispatch(editor, EditorCommand::FocusFrame(i));
                // The strip along the top, where there is nothing but tabs. Beside
                // them it is the window's title bar, and where that is ours a press
                // on it never gets here: see `titlebar.m` in `crates/render`.
                if self.renderers[i].on_strip(y) {
                    if let Some((buffer, closes)) = self.renderers[i].tab_at(x, y) {
                        if !closes {
                            self.dispatch(editor, EditorCommand::Tabs(TabEdit::Select(buffer)));
                        }
                        self.mouse.grab_tab(i, buffer, closes, (x, y));
                    }
                    return ControlFlow::Continue(());
                }
                // A float's title bar and edges, before anything under them.
                if let Some((window, grip)) = editor.frames[i].grip_at(area, x, y) {
                    self.dispatch(editor, EditorCommand::FocusWindow(window));
                    if grip == Grip::Move && clicks > 1 && clicks % 2 == 0 {
                        self.dispatch(editor, EditorCommand::Arrange(Arrange::Full));
                    } else {
                        self.mouse.grab(&editor.frames[i], i, area, window, grip, (x, y));
                    }
                    return ControlFlow::Continue(());
                }
                // Then a scroll bar, which lies over whatever its window shows and
                // beside the divider at its edge.
                if let Some((bar, grip)) = self.bar_under(editor, i, x, y) {
                    self.dispatch(editor, EditorCommand::FocusWindow(bar.0));
                    self.glide = 0.0; // or what is left of a notch would pull against the hand
                    self.renderers[i].hold_bar(Some(bar));
                    self.mouse.grab_bar(i, bar, grip, (x, y));
                    self.drag_bar(editor, i, bar, grip, (x, y));
                    return ControlFlow::Continue(());
                }
                if let Some(url) = self.link_under(editor, i, x, y) {
                    self.call_lisp("BROWSE-URL", &zemacs_rpc::lisp::string(&url));
                    return ControlFlow::Continue(());
                }
                // A modeline that is in no pane: the frame's, and the head over each. The
                // line between two rows is under the second one's head, and comes first.
                let apart = self.renderers[i].modeline_of(editor, i, x, y);
                let apart = apart.filter(|_| editor.frames[i].window_at(area, x, y).is_none() && editor.frames[i].divider_at(area, x, y).is_none());
                if let Some(window) = apart {
                    self.dispatch(editor, EditorCommand::FocusWindow(window));
                    self.mouse.grab(&editor.frames[i], i, area, window, Grip::Move, (x, y));
                    return ControlFlow::Continue(());
                }
                let pressed = self.mouse.press(&editor.frames[i], i, area, x, y);
                if let Some(window) = pressed {
                    self.dispatch(editor, EditorCommand::FocusWindow(window));
                    // The strip along the bottom of the pane, before anything
                    // treats the press as a position in the text. It is inside
                    // the pane rectangle, so without this the pointer fell
                    // through to `click_target`, which measures rows from the
                    // top of the document and answers end-of-buffer for
                    // anything below the last one: clicking the modeline
                    // teleported the cursor to the end of the file.
                    //
                    // It is what a window is held by, so whether this is a click
                    // on a segment or the start of a drag is known only when the
                    // pointer moves or the button comes up: see `modeline_clicked`.
                    if self.renderers[i].modeline_of(editor, i, x, y).is_some() {
                        self.mouse.grab(&editor.frames[i], i, area, window, Grip::Move, (x, y));
                        return ControlFlow::Continue(());
                    }
                    if self.click_video(editor, i, x, y) {
                        return ControlFlow::Continue(());
                    }
                    if let Some(row) = self.dashboard_row(editor, i, x, y) {
                        for cmd in editor.dashboard_pick(row) {
                            self.dispatch(editor, cmd);
                        }
                        return ControlFlow::Continue(());
                    }
                    // A shape in a drawing, before the page it is on.
                    if self.press_drawing(editor, i, (x, y)) {
                        return ControlFlow::Continue(());
                    }
                    // A pane showing a scene has no character to land
                    // on: there is no point in a scene and no offset a
                    // click could name, so the gesture is a hit test and
                    // what it means is Lisp's — the same division of
                    // labour an `OverlayId` has. Same guard as the
                    // terminal's click and as a mode hook: a config that
                    // never defined the handler is silence, not an
                    // error. Nothing is escaped because a tag is an
                    // integer, which is the reason a tag *is* an
                    // integer.
                    //
                    // Something that can be clicked is, when the button comes
                    // up over it still, as a button is everywhere: till then
                    // it is drawn held down, and moving off it lets it go.
                    // What cannot be is told at once, with NIL.
                    // The part of a page that is the buffer's own text is clicked as
                    // that is, anywhere.
                    let on_a_page = editor.buffer.scene.is_some() && !self.renderers[i].in_text_area(window, x, y);
                    match on_a_page {
                        true => {
                            self.point(i, x, y);
                            let held = self.renderers[i].press_scene(editor, i, true);
                            let item = held.zip(editor.buffer.scene.as_mut()).and_then(|((_, hit), scene)| {
                                Some((scene.item_number(hit.node, hit.row.unwrap_or(0))?, scene))
                            });
                            if let Some((n, scene)) = item {
                                scene.select(n as i64);
                            }
                            if held.is_none() {
                                self.call_lisp("%SCENE-CLICK", "nil");
                            }
                        }
                        // ...and then land on the character that was
                        // clicked. Focusing alone made the pointer a way
                        // to pick a *pane* and nothing smaller, which is
                        // the one thing everybody expects a mouse to do.
                        // The arithmetic belongs to the renderer — see
                        // `click_target` for why — and it comes back
                        // after the focus so the window it names is live.
                        false => {
                            let target = self.renderers[i].click_target(editor, i, x, y);
                            if let Some((_, at)) = target {
                                // ⌥-click adds a cursor there, or takes away
                                // the one there is; a plain click is one again.
                                if self.alt_held() {
                                    let cmd = EditorCommand::Cursors(EdCursors::Toggle(at));
                                    self.dispatch(editor, cmd);
                                    // ...and is how a drag that copies begins.
                                    self.press_row(editor, i, (x, y), clicks);
                                    return ControlFlow::Continue(());
                                }
                                if editor.other_cursors().next().is_some() {
                                    let cmd = EditorCommand::Cursors(EdCursors::Clear);
                                    self.dispatch(editor, cmd);
                                }
                                // A click collapses whatever was
                                // selected, the way it does everywhere
                                // else — without this, clicking during
                                // a selection drags its far end instead
                                // of starting again. Left to `MoveTo`
                                // alone the drag below would also find
                                // an anchor it never set.
                                if editor.mode.is_visual() {
                                    let cmd = EditorCommand::SetMode(zemacs_core::Mode::Normal);
                                    self.dispatch(editor, cmd);
                                }
                                self.dispatch(editor, EditorCommand::MoveTo(at));
                                // Twice on a file opens it.
                                if clicks == 2 && editor.mode == zemacs_core::Mode::Dired && editor.buffer.row_key_at(at) != 0 {
                                    for cmd in editor.run_action("dired-enter") {
                                        self.dispatch(editor, cmd);
                                    }
                                    return ControlFlow::Continue(());
                                }
                                self.press_row(editor, i, (x, y), clicks);
                            }
                        }
                    }
                }
                // A program that asked for mouse events gets the click:
                // that is what makes vim, htop and tmux usable in here.
                // Focusing the pane happened first, so clicking into an
                // unfocused terminal both focuses it and reaches the
                // program in one gesture.
                if editor.mode == zemacs_core::Mode::Terminal {
                    let (col, row, right) = cell_at(editor, &self.renderers, x, y);
                    // Shift takes the mouse back off the child, which is
                    // the convention in every terminal emulator there is
                    // and the only way to copy text out of a full-screen
                    // program that has claimed it. Read from SDL rather
                    // than carried on the event because SDL3's button
                    // events do not carry a modifier field.
                    let shift = self
                        .sdl
                        .keyboard()
                        .mod_state()
                        .intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
                    let taken = !shift
                        && self.term_mouse(editor, zemacs_term::MouseKind::Press, col, row);
                    // Nobody wanted it. A shell never turns mouse
                    // reporting on, so this is the gesture that used to
                    // do nothing at all: it starts a selection in the
                    // grid, and if it turns out to have been a click
                    // rather than a drag, the release below hands it to
                    // Lisp instead.
                    self.mouse.selecting = !taken;
                    if taken {
                        self.term.select_clear(editor);
                    } else {
                        let kind = zemacs_term::Select::from_clicks(clicks);
                        self.term.select_start(editor, col, row, right, kind);
                    }
                }
            }
            Event::MouseButtonUp {
                window_id,
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => {
                if let Some(drag) = self.mouse.drag.take() {
                    self.drop_held(editor, drag);
                    return ControlFlow::Continue(());
                }
                if self.mouse.spent {
                    self.mouse.release();
                    return ControlFlow::Continue(());
                }
                let selecting = self.mouse.release();
                if let Some((i, x, y)) = self.pointer(window_id, x as i32, y as i32) {
                    self.point(i, x, y);
                    if let Some(tag) = self.release_drawing(i, (x, y)) {
                        self.call_lisp("%SCENE-CLICK", &tag.to_string());
                        return ControlFlow::Continue(());
                    }
                    let clicked = self.renderers[i].press_scene(editor, i, false);
                    if let Some((_, zemacs_gui::Hit { tag: Some(tag), row, .. })) = clicked {
                        // To another part of the page, which takes nobody but the page.
                        if let Some(name) = editor.buffer.scene.as_ref().and_then(|s| s.goes(tag)) {
                            let cmd = EditorCommand::SceneEdit(SceneEdit::Go(name.to_string(), 0));
                            self.dispatch(editor, cmd);
                            return ControlFlow::Continue(());
                        }
                        // A row by its number in the table, which is what it is
                        // called whatever the filter.
                        let row = row.and_then(|_| editor.buffer.scene.as_ref()?.says(editor.buffer.scene.as_ref()?.selected?)?.1);
                        let row = row.map_or("nil".into(), |r| r.to_string());
                        self.call_lisp("%SCENE-CLICK", &format!("{tag} {row}"));
                        return ControlFlow::Continue(());
                    }
                }
                // A press with no release is half a gesture. SGR reporting
                // makes the two separate events, so a program that only
                // ever hears the press has a button held down forever —
                // which is why clicking in `vim` or `htop` in here did
                // nothing until the *next* click.
                if editor.mode == zemacs_core::Mode::Terminal {
                    if let Some((_, x, y)) = self.pointer(window_id, x as i32, y as i32) {
                        let (col, row, _) = cell_at(editor, &self.renderers, x, y);
                        if !selecting {
                            self.term_mouse(editor, zemacs_term::MouseKind::Release, col, row);
                        } else if !self.term.copy_selection(editor) {
                            // Selected nothing, so the gesture was a click
                            // after all: it goes to Lisp with the row it
                            // landed on and whatever OSC 8 link the child
                            // hung on that cell, and which of the two is a
                            // link is decided there. Same guard as a mode
                            // hook: a config that never defined it is
                            // silence.
                            if let Some((line, uri)) = self.term.click_context(editor, col, row) {
                                let uri =
                                    uri.map_or("nil".into(), |u| zemacs_rpc::lisp::string(&u));
                                self.call_lisp(
                                    "%TERMINAL-CLICK",
                                    &format!("{} {col} {uri}", zemacs_rpc::lisp::string(&line)),
                                );
                            }
                        }
                    }
                }
            }
            Event::MouseMotion { mousestate, .. } if mousestate.left() && self.mouse.spent => {}
            Event::MouseMotion {
                window_id,
                x,
                y,
                mousestate,
                ..
            } => match self.mouse.dragging() {
                // A held divider keeps its own frame rather than the event's:
                // SDL captures the mouse for the press, so the coordinates
                // stay in that window's space even once the pointer has left
                // it, and letting go of the drag at the edge is exactly the
                // bug this avoids.
                Some(i) => {
                    if let Some(renderer) = self.renderers.get(i) {
                        let to = renderer.to_pixels(x as i32, y as i32);
                        self.drag_to(editor, i, to);
                    }
                }
                None => {
                    if let Some((i, x, y)) = self.pointer(window_id, x as i32, y as i32) {
                        let area = self.renderers[i].content_area();
                        self.point(i, x, y);
                        if !mousestate.left() && self.rest_on_spot(editor, i, x, y) {
                            return ControlFlow::Continue(());
                        }
                        let on_a_link = self.bar_under(editor, i, x, y).is_none()
                            && (self.link_under(editor, i, x, y).is_some()
                                || self.dashboard_row(editor, i, x, y).is_some()
                                || self.renderers[i].modeline_click(editor, i, x, y).is_some_and(|hit| hit.clicks)
                                || self.renderers[i].scene_hit(editor, i, x, y).is_some_and(|(_, h)| h.tag.is_some()));
                        if let Some(cursors) = &mut self.cursors {
                            cursors.hover(match on_a_link {
                                true => SystemCursor::Hand,
                                false => pointer_shape(&editor.frames[i], area, x, y),
                            });
                        }
                        self.menu_under(editor, i, x, y);
                        // ...and a mark in the gutter says what it is about.
                        // Not while a button is down: that is a drag, a
                        // gesture with a destination, and a box appearing
                        // under the hand halfway through one is noise.
                        if !mousestate.left() {
                            self.hover(editor, i, x, y);
                        }
                        self.move_on_drawing(editor, i, (x, y));
                        // Held-button motion is a drag, which is how a
                        // selection is made in `vim` or a pane resized in
                        // `tmux`. The terminal drops it unless the child
                        // asked for drag reporting, so this costs nothing
                        // for a program that did not — and when the press
                        // was ours rather than the child's, the same
                        // motion drags out the grid selection instead.
                        if mousestate.left() && editor.mode == zemacs_core::Mode::Terminal {
                            let (col, row, right) = cell_at(editor, &self.renderers, x, y);
                            if self.mouse.selecting {
                                self.term.select_update(editor, col, row, right);
                            } else {
                                self.term_mouse(editor, zemacs_term::MouseKind::Drag, col, row);
                            }
                        }
                        // ...and everywhere else a drag is a selection. The
                        // press already put the cursor where the gesture
                        // started, so entering Visual anchors it there and
                        // every motion after it moves only the far end —
                        // the machinery `v` uses, which is the whole reason
                        // `y`, `d`, `gv` and the modeline all work on what
                        // was dragged without knowing a mouse was involved.
                        //
                        // `click_target` answers `None` over a dashboard or
                        // a terminal, so neither needs excluding here: one
                        // is a menu and the other is a grid the child owns.
                        //
                        // Not with ⌥ down: that press placed a cursor, or took
                        // one away, and the hand is still on the button.
                        if mousestate.left()
                            && editor.mode != zemacs_core::Mode::Terminal
                            && !self.alt_held()
                        {
                            let target = self.renderers[i].click_target(editor, i, x, y);
                            if let Some((window, at)) = target {
                                // Only over the pane the press landed in. A
                                // drag that wanders into the next split
                                // would otherwise read an offset out of
                                // *that* buffer and apply it to this one.
                                let same = window == editor.frames[i].current;
                                // A click that wobbles by a pixel is still a
                                // click. Measured in characters rather than
                                // pixels, because a character is the unit a
                                // selection is actually made of.
                                let moved = at != editor.buffer.cursor;
                                if same && (moved || editor.mode.is_visual()) {
                                    if !editor.mode.is_visual() {
                                        let cmd = EditorCommand::SetMode(zemacs_core::Mode::Visual);
                                        self.dispatch(editor, cmd);
                                    }
                                    self.dispatch(editor, EditorCommand::MoveTo(at));
                                }
                            }
                        }
                    }
                }
            },
            // SDL reports natural-scroll wheels with `direction: Flipped`
            // and the raw sign, so undo that first; then negate, because a
            // wheel push (positive y) moves the view *up* the file.
            //
            // ponytail: and then negate *again*, below, because the wheel
            // that reads right on this desk is the other one. Hard-coded
            // rather than a setting — a `set-scroll-direction` primitive is
            // a C shim, an extern, a defprim and an export for one bool.
            // Add it when a second person disagrees about which way is up.
            // `integer_y`, not `y`. SDL3 made `y` the *precise* delta — a
            // trackpad delivers a stream of fractions — where SDL2's `y` was the
            // quantised notch count this arm is written against. `integer_y` is
            // that notch count, so it is the port of the old field and not the
            // similarly-named new one; taking `y` as a count of lines compiles
            // and then scrolls either not at all or wildly, depending on where
            // you truncate. A document takes `y` anyway, as a distance in
            // pixels (notches times three lines), which is where fractions
            // belong; terminals and scenes still count notches.
            Event::MouseWheel {
                window_id,
                integer_y: y,
                y: fine,
                x: across,
                direction,
                mouse_x,
                mouse_y,
                ..
            } => {
                let (y, fine) = match direction {
                    MouseWheelDirection::Flipped => (y, fine),
                    _ => (-y, -fine),
                };
                // The one gesture that moves the text under a pointer that has
                // not moved, so nothing else will notice the box has gone stale.
                editor.tooltip = None;
                let frame = self.pointer(window_id, mouse_x as i32, mouse_y as i32);
                if let Some((i, x, py)) = frame {
                    // -y, for the sign a document scrolls by.
                    let spot = self.spot(editor, i, x, py);
                    if spot.is_some_and(|spot| self.wheel_spot(editor, &spot, -y)) {
                        return ControlFlow::Continue(());
                    }
                }
                // Over the tabs it goes along them, whichever way it is turned.
                if let Some((i, _, _)) = frame.filter(|&(i, _, y)| self.renderers[i].on_strip(y)) {
                    let by = if across.abs() > fine.abs() { across } else { -fine };
                    let step = 3.0 * self.renderers[i].cell_size().0 as f32;
                    self.renderers[i].scroll_tabs((by * step) as i32);
                    return ControlFlow::Continue(());
                }
                if let (true, Some((i, px, py))) = (y != 0 || fine != 0.0, frame) {
                    // Scroll the pane under the pointer — by focusing it
                    // first. `ScrollLines` moves the *live* window, and
                    // focusing is the only way to make a pane live without
                    // duplicating core's scroll clamping out here. It also
                    // matches the click: pointing at a pane and acting on it
                    // is the same gesture either way.
                    let area = self.renderers[i].content_area();
                    editor.focus_frame = i;
                    let window = editor.frames[i].window_at(area, px, py);
                    if let Some(window) = window {
                        self.dispatch(editor, EditorCommand::FocusWindow(window));
                    }
                    // A terminal has its own scrollback, and while the shell
                    // has the keyboard the buffer holds only the *visible*
                    // grid — scrolling that would move through a screenful
                    // that is already all there is. `wheel` also knows to
                    // hand the notch to a program that asked for mouse
                    // events, or to send arrow keys to `less`.
                    if y == 0 && editor.mode == zemacs_core::Mode::Terminal {
                        // A fraction of a notch, which a terminal has no use for.
                    } else if editor.mode == zemacs_core::Mode::Terminal {
                        let (col, row, _) = cell_at(editor, &self.renderers, px, py);
                        self.term.wheel(editor, -y * SCROLL_LINES, col, row);
                    } else if editor.buffer.scene.is_some()
                        && !window.is_some_and(|w| self.renderers[i].text_area_scrolls(w, px, py))
                    {
                        // A scene scrolls in pixels and has no viewport of
                        // lines for `ScrollLines` to move — the cursor does
                        // not exist here, so there is nothing to keep on
                        // screen and nothing for core to clamp against. The
                        // notch is the same three lines the document gets,
                        // in the pane's own line height.
                        let step = -fine * (SCROLL_LINES * self.renderers[i].cell_size().1) as f32;
                        wheel_scene(editor, &mut self.renderers[i], i, step, (px, py));
                        // No `invalidate()` here. What moved reaches the frame
                        // digest, so a notch that changed the picture presents and
                        // a notch against the end of the document does not, which
                        // is what an unconditional invalidate got wrong in
                        // the second case.
                    } else {
                        // In *pixels*, and not at once: a notch is three
                        // rows' worth of distance that `App::glide` spends
                        // over the next frames, so the text slides instead of
                        // jumping. The *precise* delta, so a trackpad's
                        // fractions of a notch count too, though those are
                        // spent sooner: see `wheel_tau`.
                        self.glide_tau = wheel_tau(fine, self.glide_tau, self.glide_at.elapsed());
                        if self.glide == 0.0 {
                            self.glide_at = Instant::now();
                        }
                        let line_h = self.renderers[i].cell_size().1 as f32;
                        self.glide += -fine * SCROLL_LINES as f32 * line_h;
                    }
                }
            }
            // Every character macOS hands us, including the ones it composed
            // from an Option combo and the second half of a dead-key pair.
            Event::TextInput {
                text, timestamp, ..
            } => {
                // Insert mode arrives here rather than as `KeyDown`, and it
                // is the most latency-sensitive thing anyone does.
                batch.stamp(timestamp);
                batch.keys.extend(text.chars().map(Key::Char));
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

// --- scenes ----------------------------------------------------------------

/// Keep the focused pane's scene to what there is of it: every region of it scrolled
/// no further than its end, and the item the keyboard went to in view.
///
/// Core cannot do either, because both need a page laid out and so a font. What it
/// writes to [`Scene::scroll`](zemacs_gui::Scene) is a request: a page swapped in
/// for a longer one carries that one's place, and `(scene-scroll)` says whatever
/// Lisp worked out. It stays one until this has run, which is once before every
/// frame. The layout is the renderer's, and the one it is about to draw.
pub(crate) fn settle_scene(editor: &mut Editor, renderer: &mut Renderer, frame_index: usize) {
    let Some(layout) = renderer.scene_layout(editor, frame_index) else { return };
    let air = renderer.cell_size().1 / 2;
    let Some(scene) = editor.buffer.scene.as_mut() else { return };
    // What goes to a part of it is a jump made in full; what moves the reader by rows is
    // kept as short as it can be.
    for (name, above) in std::mem::take(&mut scene.go) {
        if let Some((region, to)) = layout.bring(scene, &name, air + above * 2 * air) {
            scene.scroll_to(region, to);
        }
    }
    if std::mem::take(&mut scene.follow) {
        if let Some((region, to)) = layout.reveal(scene, air) {
            scene.scroll_to(region, to);
        }
    }
    for n in 0..layout.regions.len() {
        let at = layout.scrolled(scene, n);
        scene.rest(n, at, at == layout.furthest(n));
    }
}

/// The wheel turned by `step` pixels with the pointer at `at`, over the focused
/// pane's scene: the region under it moves. Whole notches glide there, as a key's
/// step does; a trackpad's fractions are where the fingers are already.
fn wheel_scene(editor: &mut Editor, renderer: &mut Renderer, i: usize, step: f32, (x, y): (i32, i32)) {
    let Some(layout) = renderer.scene_layout(editor, i) else { return };
    let window = editor.frames[i].current;
    let Some(scene) = editor.buffer.scene.as_mut() else { return };
    let n = layout.region_at(scene, x, y);
    let to = (layout.scrolled(scene, n) + step.round() as i32).clamp(0, layout.furthest(n));
    scene.scroll_to(n, to);
    if step.fract() != 0.0 || step.abs() < renderer.cell_size().1 as f32 {
        renderer.scene_moved(window, n, to);
    }
}

// --- input translation ---------------------------------------------------

/// The cell a pixel lands on, relative to the pane showing the terminal, and
/// whether it landed in that cell's right half.
///
/// The terminal thinks in cells and knows nothing about panes or HiDPI, so this
/// is where those stop being its problem. The half is there for one caller: a
/// *selection* has to know whether the character under the press is inside it,
/// which is the difference between dragging out `hello` and `ello`. A mouse
/// report names a cell and has no use for it.
fn cell_at(editor: &Editor, renderers: &[Renderer], x: i32, y: i32) -> (usize, usize, bool) {
    let index = editor.focus_frame.min(renderers.len().saturating_sub(1));
    let Some(renderer) = renderers.get(index) else {
        return (0, 0, false);
    };
    let (cell_w, line_h) = renderer.cell_size();
    // The mouse only ever reaches the session whose buffer is live, so that is
    // the pane the pixels are relative to.
    let (pane, _) = terminal_rect(editor, renderers, editor.buffer.id);
    let rect = renderer.terminal_area(&editor.settings, pane);
    let cell_w = cell_w.max(1);
    let dx = (x - rect.x).max(0);
    let col = (dx / cell_w) as usize;
    let row = ((y - rect.y).max(0) / line_h.max(1)) as usize;
    (col, row, dx % cell_w >= cell_w / 2)
}

/// The pane buffer `id` occupies and the renderer drawing it, or the focused
/// frame's whole content area when it is not on screen anywhere.
///
/// Every frame is searched, not just the focused one: with sessions in the
/// plural, an agent running in another OS window still has to be sized to the
/// pane it is actually in.
fn terminal_rect<'a>(
    editor: &Editor,
    renderers: &'a [Renderer],
    id: zemacs_core::BufferId,
) -> (Rect, Option<&'a Renderer>) {
    for (i, renderer) in renderers.iter().enumerate() {
        let Some(frame) = editor.frames.get(i) else {
            continue;
        };
        let area = renderer.content_area();
        let found = frame
            .panes(area)
            .into_iter()
            .find(|p| frame.window(p.window).map(|w| w.buffer) == Some(id))
            .map(|p| p.rect);
        if let Some(rect) = found {
            return (rect, Some(renderer));
        }
    }
    let index = editor.focus_frame.min(renderers.len().saturating_sub(1));
    match renderers.get(index) {
        Some(renderer) => (renderer.content_area(), Some(renderer)),
        None => (Rect { x: 0, y: 0, w: 0, h: 0 }, None),
    }
}

/// Columns and rows for the child, taken from the pane its buffer is shown in.
///
/// The pane rather than the window: with a split, sizing the child to the whole
/// frame means half its output is drawn outside the pane and `clear` leaves
/// debris. Falls back to the focused frame's content area when the session is
/// not on screen anywhere, so a background agent keeps a sane size rather than
/// being wrapped to nothing.
pub(crate) fn terminal_size(
    editor: &Editor,
    renderers: &[Renderer],
    id: zemacs_core::BufferId,
) -> (usize, usize) {
    let (rect, renderer) = terminal_rect(editor, renderers, id);
    let Some(renderer) = renderer else {
        return (80, 24);
    };
    // The renderer's own arithmetic, not a second copy of it: this used to
    // model the modeline as one text row and ignore the document padding, so
    // the child was told it had a row and a column that the draw loop then
    // refused to draw — which is why the bottom line of a shell was never on
    // the screen.
    renderer.terminal_grid(&editor.settings, rect)
}
