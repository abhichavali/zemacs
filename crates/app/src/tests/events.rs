//! Frames and the mouse: events routed to the right frame, the renderer and
//! frame vectors kept in step across a close, and divider drags.

use super::*;

// --- frames and their windows ----------------------------------------

const AREA: Rect = Rect {
    x: 0,
    y: 0,
    w: 1000,
    h: 600,
};

/// Stand-in for the renderer vector: the tests care about the indices, and
/// a `Renderer` needs a window.
fn windows(n: usize) -> Vec<u32> {
    (0..n as u32).collect()
}

#[test]
fn events_route_to_the_frame_that_owns_the_window() {
    // SDL window ids are opaque and not in any order, hence the lookup.
    let ids = [7u32, 3, 11];
    assert_eq!(frame_for_window(ids.into_iter(), 7), Some(0));
    assert_eq!(frame_for_window(ids.into_iter(), 3), Some(1));
    assert_eq!(frame_for_window(ids.into_iter(), 11), Some(2));
    // a window that has already gone: its queued events are dropped
    assert_eq!(frame_for_window(ids.into_iter(), 99), None);
    // the common case
    assert_eq!(frame_for_window([7u32].into_iter(), 7), Some(0));
}

#[test]
fn focus_shifts_down_only_when_it_sat_after_the_hole() {
    assert_eq!(focus_after_close(2, 0, 3), 1); // the user's frame moved down
    assert_eq!(focus_after_close(0, 2, 3), 0); // ...and here it did not
    assert_eq!(focus_after_close(1, 1, 3), 1); // closed the focused one
    assert_eq!(focus_after_close(2, 2, 3), 1); // ...at the end: step back
    assert_eq!(focus_after_close(1, 0, 2), 0);
    assert_eq!(focus_after_close(0, 1, 2), 0);
}

#[test]
fn closing_a_background_frame_keeps_the_vectors_in_step() {
    let mut ed = Editor::new();
    ed.apply(EditorCommand::NewFrame);
    ed.apply(EditorCommand::NewFrame);
    assert_eq!(ed.frames.len(), 3);

    let mut renderers = windows(3);
    ed.focus_frame = 2;
    close_frame(&mut ed, &mut renderers, 0);

    assert_eq!(ed.frames.len(), renderers.len(), "one window per frame");
    // the *right* windows survived, not just the right number of them
    assert_eq!(renderers, vec![1, 2]);
    // and the frame the user was on — index 2 — is now index 1
    assert_eq!(ed.focus_frame, 1);
    assert!(!ed.should_quit);
}

#[test]
fn closing_the_focused_frame_lands_on_a_neighbour() {
    let mut ed = Editor::new();
    ed.apply(EditorCommand::NewFrame);
    let mut renderers = windows(2);
    ed.focus_frame = 1;
    close_frame(&mut ed, &mut renderers, 1);
    assert_eq!(ed.frames.len(), 1);
    assert_eq!(renderers, vec![0]);
    assert_eq!(ed.focus_frame, 0);
}

#[test]
fn closing_the_last_frame_quits_instead() {
    let mut ed = Editor::new();
    let mut renderers = windows(1);
    close_frame(&mut ed, &mut renderers, 0);
    assert!(ed.should_quit);
    // core keeps the frame, so the window stays up until the loop notices
    assert_eq!(ed.frames.len(), 1);
    assert_eq!(renderers.len(), 1);
}

// --- mouse ------------------------------------------------------------

#[test]
fn a_press_grabs_a_divider_or_focuses_a_pane() {
    let mut f = Frame::new(0);
    let left = f.current;
    let right = f.split(Split::Columns);
    let divider = f.dividers(AREA)[0].clone();
    let mut mouse = Mouse::default();

    // inside a pane: focus it, and start nothing
    assert_eq!(mouse.press(&f, 0, AREA, 10, 10), Some(left));
    assert_eq!(mouse.dragging(), None);
    assert_eq!(mouse.press(&f, 0, AREA, AREA.w - 10, 10), Some(right));
    assert_eq!(mouse.dragging(), None);

    // on the divider: the opposite — a drag, and no focus change
    assert_eq!(mouse.press(&f, 0, AREA, divider.rect.x, 300), None);
    assert_eq!(mouse.dragging(), Some(0));

    // and the drag remembers which frame it belongs to
    let mut mouse = Mouse::default();
    assert_eq!(mouse.press(&f, 2, AREA, divider.rect.x, 300), None);
    assert_eq!(mouse.dragging(), Some(2));
}

#[test]
fn a_divider_moves_only_while_it_is_held() {
    let mut frames = vec![Frame::new(0)];
    frames[0].split(Split::Columns);
    let width = |frames: &[Frame]| frames[0].panes(AREA)[0].rect.w;
    let before = width(&frames);

    // no button down: motion is inert
    let mut mouse = Mouse::default();
    mouse.motion(&mut frames, AREA, (250, 300), false);
    assert_eq!(width(&frames), before);

    let divider = frames[0].dividers(AREA)[0].clone();
    assert_eq!(mouse.press(&frames[0], 0, AREA, divider.rect.x, 300), None);
    mouse.motion(&mut frames, AREA, (250, 300), false);
    assert!((width(&frames) - 250).abs() <= zemacs_core::frame::DIVIDER);

    // overshooting the pane, and the window, keeps the drag alive — core
    // clamps, so both panes are still on screen
    mouse.motion(&mut frames, AREA, (-400, 900), false);
    assert!(frames[0].panes(AREA)[0].rect.w > 0);
    assert!(frames[0].panes(AREA)[1].rect.w > 0);

    // ...and the button coming up ends it
    mouse.release();
    assert_eq!(mouse.dragging(), None);
    let held = width(&frames);
    mouse.motion(&mut frames, AREA, (700, 300), false);
    assert_eq!(width(&frames), held);
}

/// Escape, whatever it is that is held.
#[test]
fn a_drag_called_off_leaves_everything_where_it_was() {
    let mut frames = vec![Frame::new(0)];
    let right = frames[0].split(Split::Columns);
    let was = frames[0].placement();
    let mut mouse = Mouse::default();
    assert!(!mouse.call_off(&mut frames), "nothing is held, so Escape is the buffer's");

    let divider = frames[0].dividers(AREA)[0].clone();
    mouse.press(&frames[0], 0, AREA, divider.rect.x, 300);
    mouse.motion(&mut frames, AREA, (250, 300), false);
    assert_ne!(frames[0].placement(), was);
    assert!(mouse.call_off(&mut frames));
    assert_eq!((frames[0].placement(), mouse.dragging()), (was.clone(), None));

    // A pane by its modeline, over a place that would take it.
    let at = (AREA.w - 100, AREA.h - 5);
    mouse.grab(&frames[0], 0, AREA, right, Grip::Move, at);
    assert!(mouse.motion(&mut frames, AREA, (AREA.w / 2, 0), false));
    assert!(frames[0].is_floating(right) && frames[0].docking.is_some());
    assert!(mouse.call_off(&mut frames));
    assert_eq!(frames[0].placement(), was);
    assert!(frames[0].docking.is_none());
}

/// The common case: one frame, one pane, no dividers to get in the way.
#[test]
fn a_single_pane_frame_has_nothing_to_drag() {
    let f = Frame::new(0);
    let mut mouse = Mouse::default();
    assert!(f.dividers(AREA).is_empty());
    assert_eq!(mouse.press(&f, 0, AREA, 500, 300), Some(f.current));
    assert_eq!(mouse.dragging(), None);
}

// --- the wheel --------------------------------------------------------

#[test]
fn a_wheels_notches_glide_and_a_trackpads_fractions_stay_under_the_finger() {
    let (now, later) = (Duration::from_millis(16), Duration::from_secs(1));
    // A mouse only ever sends whole ticks, however fast it is spun.
    assert_eq!(wheel_tau(1.0, GLIDE_TAU, later), GLIDE_TAU);
    assert_eq!(wheel_tau(-3.0, GLIDE_TAU, now), GLIDE_TAU);
    assert_eq!(wheel_tau(0.3, GLIDE_TAU, later), TRACKPAD_TAU);
    // Ten points of a finger is 1.0 too, and is no notch mid-gesture...
    assert_eq!(wheel_tau(1.0, TRACKPAD_TAU, now), TRACKPAD_TAU);
    // ...but is one when the hand has gone back to the mouse.
    assert_eq!(wheel_tau(1.0, TRACKPAD_TAU, later), GLIDE_TAU);
}

/// A key coming up is the one event nobody draws for; a new kind of event is
/// drawn for until somebody has said otherwise.
#[test]
fn letting_a_key_go_asks_for_no_frame() {
    let key = |down: bool| {
        let (timestamp, window_id) = (0, 1);
        let (keycode, scancode, keymod) = (Some(Keycode::A), None, Mod::NOMOD);
        let (repeat, which, raw) = (false, 0, 0);
        InputEvent::Sdl(match down {
            true => Event::KeyDown { timestamp, window_id, keycode, scancode, keymod, repeat, which, raw },
            false => Event::KeyUp { timestamp, window_id, keycode, scancode, keymod, repeat, which, raw },
        })
    };
    assert!(asks_for_a_frame(&key(true)));
    assert!(!asks_for_a_frame(&key(false)));
    let resized = Event::Window { timestamp: 0, window_id: 1, win_event: WindowEvent::Resized(80, 40) };
    assert!(asks_for_a_frame(&InputEvent::Sdl(resized)));
    assert!(asks_for_a_frame(&InputEvent::Sdl(Event::Unknown { timestamp: 0, type_: 0 })));
}
