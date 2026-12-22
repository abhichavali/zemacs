//! A window's zoom: its units, how it composes with a line's scale, and a
//! click in a zoomed pane.

use super::*;

// The same body metrics `tests` uses, redeclared because they are private
// to that module and this one is a sibling.
const LH: i32 = 22;
const CW: i32 = 11;
const STATUS: i32 = LH + PAD;

/// A zoomed pane measures in its own cell and its own row.
///
/// The arithmetic the draw loop and the click map share, asserted on the
/// shared half: `scaled` is what turns the editor's body size into this
/// window's, and it is the identity at 100 — which is the claim that every
/// unzoomed pane is byte-for-byte what it was.
#[test]
fn a_windows_units_are_its_body_size_times_its_zoom() {
    assert_eq!((scaled(CW, 100), scaled(LH, 100)), (CW, LH));
    assert_eq!(scaled(CW, 200), CW * 2);
    assert_eq!(scaled(LH, 150), LH * 3 / 2);
    // Never zero, whatever the arithmetic says: a cell of no width is a
    // division by zero everywhere downstream.
    assert_eq!(scaled(1, 100), 1);
}

/// Zoom composes with an overlay's own scale onto one of the four steps —
/// which is what keeps the face cache bounded while a heading inside a
/// magnified pane still draws larger than the text around it.
#[test]
fn a_windows_zoom_and_a_lines_scale_compose_onto_a_step() {
    let compose =
        |pct: u16, zoom: u16| scale_step((u32::from(pct) * u32::from(zoom) / 100) as u16);
    // An unzoomed pane is exactly what it always was.
    for pct in SCALE_STEPS {
        assert_eq!(compose(pct, 100), pct);
    }
    // Body text in a zoomed pane is the zoom itself.
    assert_eq!(compose(100, 150), 150);
    // A heading in a zoomed pane is bigger still, and snapped.
    assert_eq!(compose(150, 150), 200);
    assert_eq!(compose(125, 125), 150);
    // ...and every answer is a step the cache can hold.
    for pct in SCALE_STEPS {
        for zoom in zemacs_core::frame::ZOOM_STEPS {
            assert!(SCALE_STEPS.contains(&compose(pct, zoom)));
        }
    }
}

/// The zoom levels a window may be at have to be sizes the face cache can
/// hold — the two lists are one list written twice, and a drift between
/// them is an unbounded cache.
#[test]
fn the_zoom_steps_are_the_scale_steps() {
    assert_eq!(SCALE_STEPS, zemacs_core::frame::ZOOM_STEPS);
}

/// A click in a zoomed pane lands on the character the eye is over. The
/// same test as `a_click_lands_on_the_character_under_it`, in a pane whose
/// cells are twice the size — the case that goes wrong if the draw loop and
/// the click map are handed different units.
#[test]
fn a_click_in_a_zoomed_pane_lands_on_the_character_under_it() {
    let (cw, lh) = (scaled(CW, 200), scaled(LH, 200));
    let pane = Area { x: 0, y: 0, w: 40 * cw, h: 9 * lh + 2 * PAD };
    let set = Settings::default();
    let buf = Buffer::from_str("alpha\nbeta\n");
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        scroll: 0,
        viewport_lines: 8,
        scroll_row: 0,
        scroll_px: (0, 0, 0),
        pane: Default::default(),
        wrap_cols: 0,
        zoom: 200,
    };
    let doc = doc_rect(pane, STATUS, 0);
    let gutter = gutter_w(&buf, &set, cw);
    let ed = Editor::new();
    // The pane's own cell and row, the body's ascent — what `click_target`
    // builds for a zoomed window.
    let m = Metrics { editor: &ed, cell_w: cw, line_h: lh, ascent: LH * 3 / 4 };
    let hit = |row: i32, col: i32| {
        let x = doc.x + gutter + col * cw + cw / 2;
        let y = doc.y + row * lh + lh / 2;
        offset_at(m, &buf, &win, &set, pane, STATUS, x, y)
    };
    assert_eq!(hit(0, 0), 0);
    assert_eq!(hit(0, 3), 3, "'h' of alpha");
    assert_eq!(hit(1, 0), 6, "'b' of beta, one zoomed row down");
    assert_eq!(hit(1, 2), 8);
}
