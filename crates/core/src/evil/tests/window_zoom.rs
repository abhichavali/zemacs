//! Per-window zoom: `C-w +`/`-`/`=` and the zoom verbs, against the global
//! font size.

use crate::tests::fresh;
use crate::*;

fn zoom(ed: &Editor) -> u16 {
    ed.frames[0].current_window().zoom
}

/// Magnification is a property of the *window*, so zooming one pane leaves
/// its neighbour alone — which is the whole point of it being per window
/// and is what a per-frame font size could not do.
#[test]
fn zooming_one_window_leaves_its_neighbour_alone() {
    let mut ed = fresh("hello\n");
    assert_eq!(zoom(&ed), 100);
    ed.apply(EditorCommand::SplitWindow(frame::Split::Columns));
    let zoomed = ed.frames[0].current;

    for cmd in ed.run_action("zoom-in") {
        ed.apply(cmd);
    }
    assert_eq!(zoom(&ed), 125);
    ed.apply(EditorCommand::FocusNextWindow);
    assert_ne!(ed.frames[0].current, zoomed, "a different pane");
    assert_eq!(zoom(&ed), 100, "which nobody zoomed");
}

#[test]
fn zoom_reset_goes_back_to_the_body_size() {
    let mut ed = fresh("hello\n");
    for _ in 0..3 {
        for cmd in ed.run_action("zoom-in") {
            ed.apply(cmd);
        }
    }
    assert_eq!(zoom(&ed), 200);
    for cmd in ed.run_action("zoom-out") {
        ed.apply(cmd);
    }
    assert_eq!(zoom(&ed), 150);
    for cmd in ed.run_action("zoom-reset") {
        ed.apply(cmd);
    }
    assert_eq!(zoom(&ed), 100);
}

/// The global font size is a separate knob and stays one: a window's zoom
/// multiplies it rather than replacing it.
#[test]
fn the_global_font_size_is_untouched_by_a_window_zoom() {
    let mut ed = fresh("hello\n");
    ed.apply(EditorCommand::Set { name: "font-size".into(), value: "20".into() });
    for cmd in ed.run_action("zoom-in") {
        ed.apply(cmd);
    }
    assert_eq!(ed.settings.font_size, 20.0);
    assert_eq!(zoom(&ed), 125);
}

/// ...and it is reachable by name, so `M-x` and a `define-key` both find it.
#[test]
fn the_zoom_verbs_are_published() {
    for name in ["zoom-in", "zoom-out", "zoom-reset"] {
        assert!(crate::evil::BUILTIN_COMMANDS.contains(&name), "{name} is not offered");
    }
}
