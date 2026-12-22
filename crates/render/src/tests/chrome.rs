//! Chrome: completion, corfu, which-key and the right-click menu, candidate
//! rows, the dashboard's menu, the modeline and its bevel, chrome text.

use super::*;

#[test]
fn centering_counts_chars_not_bytes() {
    // 3 chars, 9 bytes. A byte-length assumption gives 1, which is wrong.
    assert_eq!(center_col("███", 11), 4);
    assert_eq!(center_col("abc", 11), 4);
    assert_eq!(center_col("╔═╗", 3), 0);
    // Wider than the window: clamp to the left edge rather than underflow.
    assert_eq!(center_col("████████", 4), 0);
}

/// The block is as wide as the widest thing in it, measured from the left
/// edge in each case — a heading from the block's edge, an item from the
/// key column. Get that wrong and either the headings hang out of the block
/// or the hints overlap the longest label.
#[test]
fn the_menu_block_is_as_wide_as_its_widest_row() {
    let item = |label: &str, hint: &str| Dash::Item {
        key: 'f',
        label: label.into(),
        hint: hint.into(),
        selected: false,
    };
    let (key_w, body, hint) = menu_widths(&[item("Find file", "SPC f f")]);
    assert_eq!(key_w, 4); // one cell of key, three of gap
    assert_eq!(body, 4 + 9);
    assert_eq!(hint, 7 + HINT_PAD);

    // A heading is measured from the block's left edge, not the label's.
    let (_, body, _) = menu_widths(&[Dash::Heading("a-very-long-heading"), item("f", "")]);
    assert_eq!(body, 19);

    // Nothing has a hint: no hint column at all, rather than an empty gutter.
    let (_, _, hint) = menu_widths(&[item("Find file", "")]);
    assert_eq!(hint, 0);

    // Banners and blanks are prose and air; neither is part of the block.
    let (_, body, hint) = menu_widths(&[Dash::Banner("a very long tagline indeed".into()), Dash::Blank]);
    assert_eq!((body, hint), (0, 0));
}

/// Chrome measures in cells too — a CJK candidate that fit "by character
/// count" would run off the end of its box.
#[test]
fn chrome_measures_wide_text_in_cells() {
    assert_eq!(truncate("日本語", 6), "日本語");
    assert_eq!(truncate("日本語", 5), "日本…");
    // Cut at 4: 日本 is 4 cells, so only 日 plus the ellipsis fits in 3.
    assert_eq!(truncate("日本語", 4), "日…");
    // A wide character that would only half fit is dropped, never halved.
    assert_eq!(truncate("a漢b", 3), "a…");
    assert_eq!(center_col("日本", 10), 3);
}

/// The which-key panel is a *grid*, and this is all there is to it: how
/// short can it be and still fit across the window.
#[test]
fn a_which_key_panel_is_as_short_as_the_window_is_wide() {
    // Eight `f +file`-sized entries: 9 cells each, 11 with the gutter.
    let rows = |cols, room| which_key_rows(9, 8, cols, room);
    assert_eq!(rows(120, 10), 1); // ten columns fit: one row
    assert_eq!(rows(44, 10), 2); // four fit: two rows
    assert_eq!(rows(30, 10), 4); // two fit
    // Narrower than one column still draws one per row rather than none.
    assert_eq!(rows(4, 10), 8);
    assert_eq!(rows(0, 10), 8);
    // ...and never taller than the room above the status line. The tail is
    // dropped; Lisp has already said how many it left out.
    assert_eq!(rows(30, 3), 3);
    assert_eq!(rows(30, 0), 1);
    // A degenerate width must not divide by zero.
    assert_eq!(which_key_rows(0, 3, 0, 10), 3);
}

// --- corfu ------------------------------------------------------------

/// A caret `row` rows down a window `LH * 20` tall, in the usual cell.
fn caret_at(row: i32) -> Caret {
    Caret { x: 10 * CW, y: row * LH, cw: CW, row_h: LH }
}

/// The window every test below measures against: 20 rows of text and a
/// status strip under them.
const POPUP_H: i32 = 20 * LH + STATUS;

#[test]
fn a_completion_popup_hangs_below_the_caret_while_there_is_room_under_it() {
    let b = point_popup(caret_at(2), 80 * CW, POPUP_H, STATUS, LH, 12, 5);
    assert_eq!(b.rows, 5, "all five fit under a caret near the top");
    assert_eq!(b.y, 3 * LH, "the row after the caret's, not over it");
    assert_eq!(b.x, 10 * CW, "and it starts at the caret");
}

#[test]
fn a_completion_popup_flips_above_the_caret_rather_than_shrinking_against_the_bottom() {
    // Two rows left below, five candidates: the box goes up, because a
    // popup is most wanted exactly where you cannot see what comes next.
    let b = point_popup(caret_at(18), 80 * CW, POPUP_H, STATUS, LH, 12, 5);
    assert_eq!(b.rows, 5);
    assert!(b.y + b.h <= 18 * LH, "it must not cover the line being typed on");
}

#[test]
fn a_completion_popup_never_hangs_off_the_right_edge() {
    // A caret three cells from the right, a box ten times wider than that.
    let w = 40 * CW;
    let caret = Caret { x: 37 * CW, y: 0, cw: CW, row_h: LH };
    let b = point_popup(caret, w, POPUP_H, STATUS, LH, 30, 4);
    assert!(b.x >= 0 && b.x + b.w <= w, "clamped, not overflowing: {b:?}");
    // Moved rather than narrowed: a box that changed width as you typed
    // across a line would read as broken.
    assert_eq!(b.w, point_popup(caret_at(0), 80 * CW, POPUP_H, STATUS, LH, 30, 4).w);
    // The one case where it *is* narrowed, because there is no alternative:
    // a window narrower than the box. `x` still lands on the left edge
    // rather than going negative.
    let tiny = point_popup(caret, 20 * CW, POPUP_H, STATUS, LH, 30, 4);
    assert_eq!((tiny.x, tiny.w), (0, 20 * CW));
}

#[test]
fn the_right_click_menu_flips_at_an_edge_rather_than_sliding_out_from_the_pointer() {
    let (w, h) = (80 * CW, 20 * LH);
    let menu = |x, y| ContextMenu { x, y, ..Default::default() };

    // Room for it: the pointer is the top-left corner, which is what every
    // platform does.
    let b = context_menu_box(&menu(4 * CW, 2 * LH), w, h, CW, LH);
    assert_eq!((b.x, b.y), (4 * CW, 2 * LH));

    // Against the bottom-right: flipped, so the box is still under the hand
    // and entirely on screen.
    let b = context_menu_box(&menu(w - CW, h - LH), w, h, CW, LH);
    assert!(b.x + b.w <= w && b.y + b.h <= h, "off the edge: {b:?}");
    assert!(b.x < w - CW && b.y < h - LH, "flipped, not shoved: {b:?}");

    // And a window too small for either placement still yields a box on
    // screen rather than a negative origin.
    let b = context_menu_box(&menu(0, 0), 4 * CW, 2 * LH, CW, LH);
    assert!(b.x >= 0 && b.y >= 0, "{b:?}");
}

#[test]
fn a_candidate_row_splits_into_three_columns_and_degrades_to_one() {
    let r = Row::parse("function\tformat!\tmacro");
    assert_eq!((r.kind, r.label, r.detail), (HlKind::Function, "format!", "macro"));
    assert_eq!(r.badge(), "ƒ");

    // A kind the face table does not know, and a candidate with no detail:
    // both are well-formed rows, not errors.
    let r = Row::parse("nonsense\tfoo\t");
    assert_eq!((r.kind, r.label, r.detail), (HlKind::Default, "foo", ""));

    // ...and a bare string, which is what a caller that knows nothing about
    // the columns produces. All label — never a kind, or `foo` would draw
    // as an unnamed face and lose its own name.
    let r = Row::parse("foo_bar");
    assert_eq!((r.kind, r.label, r.detail), (HlKind::Default, "foo_bar", ""));
}

#[test]
fn a_completion_popup_with_no_room_either_side_asks_for_no_rows_at_all() {
    // A window two rows tall: nothing fits above or below without covering
    // the caret, and the caller draws nothing rather than a box over point.
    let b = point_popup(caret_at(0), 80 * CW, LH + STATUS, STATUS, LH, 12, 5);
    assert_eq!(b.rows, 0);
}

#[test]
fn a_completion_popup_is_as_wide_as_its_widest_candidate_up_to_a_ceiling() {
    let wide = |widest| point_popup(caret_at(0), 400 * CW, POPUP_H, STATUS, LH, widest, 3).w;
    assert_eq!(wide(12), 12 * CW + 2 * PAD);
    assert_eq!(wide(0), CW + 2 * PAD, "an empty row still gets a box");
    assert_eq!(
        wide(500),
        POINT_POPUP_COLS as i32 * CW + 2 * PAD,
        "a candidate that is really a signature stops widening the box"
    );
}

/// `consult-line` rows wear the buffer's own colours, taken from the spans
/// it already has and shifted right by the number in front of them. Nothing
/// is re-parsed, so this is also the check that the shift is right: an
/// off-by-`prefix` here would colour the wrong token in the popup.
#[test]
fn a_consult_line_row_borrows_the_buffer_s_own_highlight() {
    let mut ed = Editor::new();
    //                             0123456789
    ed.buffer = Buffer::from_str("one\nlet x = 1\nthree");
    // "let" on line 1: chars 4..7 of the buffer.
    ed.buffer.highlights = vec![span(4, 7, HlKind::Keyword), span(12, 13, HlKind::Number)];
    ed.open_prompt(zemacs_core::PromptKind::Line);
    let p = ed.prompt.as_ref().unwrap();

    // Three lines, so "3" plus two spaces.
    assert_eq!(p.prefix, 3);
    let row = p.items[1].clone();
    assert_eq!(row, "2  let x = 1");

    let runs = candidate_runs(&ed, p, 1, &row);
    assert_eq!(
        runs,
        vec![
            (0, 3, HlKind::Comment),  // the number, dimmed like the gutter
            (3, 6, HlKind::Keyword),  // "let", shifted by the prefix
            (11, 12, HlKind::Number), // "1"
        ]
    );
    // ...and the run really does cover "let" in the row as drawn.
    assert_eq!(&row[3..6], "let");
    assert_eq!(&row[11..12], "1");

    // A row whose line is gone (the buffer changed under the prompt) is
    // drawn flat rather than reaching past the end of the rope.
    assert!(candidate_runs(&ed, p, 99, &row).is_empty());
}

/// A grep hit is `path:line:text` and has no spans to borrow — the file is
/// not open. Its structure gets the colour instead, split on the same two
/// colons the app splits on to open it.
#[test]
fn a_grep_row_colours_its_path_and_line_number() {
    let mut ed = Editor::new();
    ed.open_prompt(zemacs_core::PromptKind::Grep);
    let p = ed.prompt.as_ref().unwrap();

    let row = "src/main.rs:42:    let x = 1;";
    assert_eq!(
        candidate_runs(&ed, p, 0, row),
        vec![
            (0, 11, HlKind::Function),   // src/main.rs
            (11, 12, HlKind::Punctuation),
            (12, 14, HlKind::Number),    // 42
            (14, 15, HlKind::Punctuation),
        ]
    );
    assert_eq!(&row[0..11], "src/main.rs");
    assert_eq!(&row[12..14], "42");

    // A row that is not a hit at all — ripgrep printed something else, or
    // the list is still empty — is left alone rather than mis-split.
    assert!(candidate_runs(&ed, p, 0, "no colons here").is_empty());
}

#[test]
fn bottom_panel_grows_up_from_the_status_strip() {
    let b = bottom_popup(1100, 760, STATUS, LH, 8);
    assert_eq!(b.rows, 8); // plenty of room, nothing clamped
    assert_eq!(b.x, 0);
    assert_eq!(b.w, 1100); // full bleed, like consult
    assert_eq!(b.h, bottom_chrome_h(LH) + 8 * LH);
    // Bottom edge is exactly the top of the status strip.
    assert_eq!(b.y + b.h, 760 - STATUS);
    // ...and it leaves document visible above.
    assert!(b.y >= LH);
}

#[test]
fn bottom_panel_clamps_instead_of_underflowing_in_a_short_window() {
    // Room for the chrome and about two rows, not the ten asked for.
    let b = bottom_popup(600, STATUS + bottom_chrome_h(LH) + 3 * LH, STATUS, LH, 10);
    assert_eq!(b.rows, 2); // one line held back for the document
    assert_eq!(b.y + b.h, bottom_chrome_h(LH) + 3 * LH);

    // Absurdly short: no rows, still a real rectangle at a sane origin.
    for h in [0, 1, 20, STATUS, STATUS + 5] {
        let b = bottom_popup(600, h, STATUS, LH, 10);
        assert_eq!(b.rows, 0, "h={h}");
        assert!(b.y >= 0 && b.h > 0, "h={h} -> {b:?}");
        assert!(b.h <= (h - STATUS).max(LH), "h={h} -> {b:?}");
    }
}

#[test]
fn bottom_panel_never_asks_for_more_rows_than_requested() {
    // A huge window still honours the caller's cap.
    assert_eq!(bottom_popup(1100, 4000, STATUS, LH, 3).rows, 3);
    assert_eq!(bottom_popup(1100, 4000, STATUS, LH, 0).rows, 0);
}

#[test]
fn center_box_floats_above_the_middle() {
    let b = center_popup(1100, 760, STATUS, LH, CW, 8);
    assert_eq!(b.rows, 8);
    assert_eq!(b.w, 1100 * CENTER_PCT / 100);
    assert_eq!(b.x, (1100 - b.w) / 2); // horizontally centered
    assert_eq!(b.h, center_chrome_h(LH) + 8 * LH);
    // Its centre is above the centre of the document area, and it is fully
    // inside it.
    let avail = 760 - STATUS;
    assert!(b.y + b.h / 2 < avail / 2);
    assert!(b.y > 0 && b.y + b.h <= avail);
}

#[test]
fn center_box_width_is_clamped_at_both_ends() {
    // Narrow window: 66% would be under the minimum, but it must not spill
    // outside the window either.
    let b = center_popup(300, 760, STATUS, LH, CW, 8);
    assert!(b.w <= 300 - 2 * PAD, "{b:?}");
    assert!(b.x >= 0 && b.x + b.w <= 300, "{b:?}");
    // Ultra-wide window: capped in columns, not left to sprawl.
    let b = center_popup(6000, 760, STATUS, LH, CW, 8);
    assert_eq!(b.w, CENTER_MAX_COLS * CW);
    // Degenerate width: still a positive rectangle on screen.
    let b = center_popup(4, 760, STATUS, LH, CW, 8);
    assert!(b.w > 0 && b.x >= 0, "{b:?}");
}

#[test]
fn center_box_clamps_rows_in_a_short_window() {
    let h = STATUS + center_chrome_h(LH) + 4 * LH;
    let b = center_popup(1100, h, STATUS, LH, CW, 10);
    assert_eq!(b.rows, 2); // two document lines held back
    assert_eq!(b.h, center_chrome_h(LH) + 2 * LH);
    assert!(b.y >= 0 && b.y + b.h <= h - STATUS);

    for h in [0, 1, 30, STATUS, STATUS + LH] {
        let b = center_popup(1100, h, STATUS, LH, CW, 10);
        assert_eq!(b.rows, 0, "h={h}");
        assert!(b.y >= 0 && b.h > 0, "h={h} -> {b:?}");
    }
}

// --- modeline ---------------------------------------------------------

/// Enough to compare two shades of the same hue; the bevel only ever pushes
/// a colour toward white or black, so a channel sum orders them correctly.
fn luma(c: [f32; 3]) -> f32 {
    c[0] + c[1] + c[2]
}

/// A modeline-shaped strip at the bottom of a 1100x760 window.
const STRIP: Area = Area {
    x: 0,
    y: 726,
    w: 1100,
    h: 34,
};

#[test]
fn positive_relief_lights_the_top_and_left() {
    let edges = bevel(STRIP, 2);
    assert_eq!(
        edges,
        vec![
            (Area { x: 0, y: 726, w: 1100, h: 2 }, true),   // top: lit
            (Area { x: 0, y: 758, w: 1100, h: 2 }, false),  // bottom: shadow
            (Area { x: 0, y: 726, w: 2, h: 34 }, true),     // left: lit
            (Area { x: 1098, y: 726, w: 2, h: 34 }, false), // right: shadow
        ]
    );
    // Every edge is inside the strip it decorates.
    for (e, _) in bevel(STRIP, 2) {
        assert!(e.x >= STRIP.x && e.x + e.w <= STRIP.x + STRIP.w, "{e:?}");
        assert!(e.y >= STRIP.y && e.y + e.h <= STRIP.y + STRIP.h, "{e:?}");
    }
}

#[test]
fn negative_relief_swaps_highlight_and_shadow() {
    let raised = bevel(STRIP, 2);
    let sunken = bevel(STRIP, -2);
    // Same four rectangles...
    let rects = |v: &[(Area, bool)]| v.iter().map(|&(a, _)| a).collect::<Vec<_>>();
    assert_eq!(rects(&raised), rects(&sunken));
    // ...with the light source flipped, which is the entire difference
    // between a raised modeline and a pressed one.
    for (&(_, a), &(_, b)) in raised.iter().zip(&sunken) {
        assert_ne!(a, b);
    }
    assert!(!sunken[0].1 && sunken[1].1); // top shadowed, bottom lit
}

#[test]
fn relief_zero_or_no_room_draws_no_bevel() {
    assert!(bevel(STRIP, 0).is_empty());
    // Degenerate strips: no bevel rather than facing edges overlapping into
    // one solid shadow-coloured bar, and never a negative rectangle.
    for h in [0, 1, 2, 3, 4] {
        for w in [0, 1, 2, 1100] {
            let r = Area { x: 0, y: 0, w, h };
            for relief in [-2, 0, 2] {
                for (e, _) in bevel(r, relief) {
                    assert!(e.w > 0 && e.h > 0, "w={w} h={h} relief={relief} -> {e:?}");
                    assert!(e.w <= r.w && e.h <= r.h, "w={w} h={h} -> {e:?}");
                }
            }
        }
    }
    // A 4px strip can hold a 2px box exactly, a 3px one only half of it.
    assert_eq!(bevel_width(Area { x: 0, y: 0, w: 100, h: 4 }, 2), 2);
    assert_eq!(bevel_width(Area { x: 0, y: 0, w: 100, h: 3 }, 2), 1);
}

#[test]
fn bevel_shades_straddle_the_strip_background() {
    // Both directions matter: on a light theme a "lighten" that clipped to
    // white would make the two edges identical and kill the 3D read.
    for background in [[0.06, 0.06, 0.09], [0.98, 0.97, 0.94]] {
        let set = Settings {
            background,
            foreground: [1.0 - background[0]; 3],
            ..Settings::default()
        };
        // The colours are theme-aware now, so they need a whole Editor.
        let mut ed = Editor::new();
        ed.settings = set;

        let base = modeline_bg(&ed, true);
        assert!(luma(highlight_shade(base)) > luma(base), "{background:?}");
        assert!(luma(shadow_shade(base)) < luma(base), "{background:?}");
        // Distinct from the buffer behind it, or the strip has no edge at all.
        assert_ne!(luma(base), luma(background), "{background:?}");
        // The active strip is the brighter and higher-contrast of the two.
        let idle = modeline_bg(&ed, false);
        assert!((luma(base) - luma(background)).abs() > (luma(idle) - luma(background)).abs());
        assert_ne!(luma(modeline_fg(&ed, true)), luma(modeline_fg(&ed, false)));

        // A Lisp `(set-syntax-color "modeline" ...)` overrides the derived
        // shade; leaving it unset is what keeps the strip tracking the theme.
        ed.apply(zemacs_core::EditorCommand::SetSyntaxColor(
            "modeline".into(),
            [0.5, 0.0, 0.0],
        ));
        assert_eq!(modeline_bg(&ed, true), [0.5, 0.0, 0.0]);
        assert_eq!(modeline_bg(&ed, false), idle, "inactive is its own face");
    }
}

#[test]
fn modeline_hugs_the_bottom_of_its_window() {
    let set = Settings::default();
    let mh = modeline_h(LH, &set);
    assert!(mh > LH, "the box and padding must add height, not eat the text row");

    let frame = Area { x: 0, y: 0, w: 1100, h: 760 };
    let r = modeline_rect(frame, mh);
    assert_eq!(r, Area { x: 0, y: 760 - mh, w: 1100, h: mh });
    assert_eq!(r.y + r.h, frame.h); // flush with the bottom edge
    // Tall enough for the full relief, by construction.
    assert_eq!(bevel_width(r, relief(&set)), relief(&set).abs());

    // A window that is not the frame — the multi-window case.
    let pane = Area { x: 550, y: 100, w: 550, h: 300 };
    let r = modeline_rect(pane, mh);
    assert_eq!(r, Area { x: 550, y: 400 - mh, w: 550, h: mh });
}

#[test]
fn a_degenerate_window_yields_no_negative_modeline() {
    let mh = modeline_h(LH, &Settings::default());
    for h in [-10, 0, 1, 5, mh - 1, mh, mh + 1] {
        for w in [-4, 0, 1, 1100] {
            let area = Area { x: 3, y: 7, w, h };
            let r = modeline_rect(area, mh);
            assert!(r.w >= 0 && r.h >= 0, "w={w} h={h} -> {r:?}");
            assert!(r.h <= h.max(0), "w={w} h={h} -> {r:?}");
            assert!(r.y >= area.y, "w={w} h={h} -> {r:?}"); // never above its window
            assert_eq!(r.y + r.h, area.y + h.max(0), "w={w} h={h} -> {r:?}");
        }
    }
}

#[test]
fn truncation_counts_chars_not_bytes() {
    // 5 chars, 10 bytes. `&s[..3]` would panic on a codepoint boundary and
    // `s.len() <= cols` would truncate a string that fits.
    assert_eq!(truncate("ααααα", 3), "αα…");
    assert_eq!(truncate("ααααα", 5), "ααααα");
    assert_eq!(truncate("ααααα", 9), "ααααα");
    // Paths and command names, the real payload.
    assert_eq!(truncate("~/Code/zemacs/README.org", 10), "~/Code/ze…");
    assert_eq!(truncate("find-file", 9), "find-file");
    // Degenerate widths must not underflow `n - 1`.
    assert_eq!(truncate("abc", 1), "…");
    assert_eq!(truncate("abc", 0), "");
    assert_eq!(truncate("", 0), "");
}

#[test]
fn box_titles_drop_the_prompt_punctuation() {
    assert_eq!(title_of("M-x "), "M-x");
    assert_eq!(title_of("Find file: "), "Find file");
    assert_eq!(title_of("Buffer: "), "Buffer");
    assert_eq!(title_of(""), "");
}

#[test]
fn an_inactive_pane_names_its_own_buffer() {
    let mut ed = Editor::new();
    // The shipped strip is `runtime/init.lisp`'s now, so a test about what a
    // pane says has to say what this one's format is. `%m` is the code that
    // belongs to the *focused* window; `%b` and `%+` belong to whichever
    // buffer the pane is showing.
    ed.modeline.clear();
    ed.modeline
        .push(false, zemacs_core::modeline::Spec::text(" %m "));
    ed.modeline
        .push(false, zemacs_core::modeline::Spec::text("  %b %+"));
    let ed = ed;
    let mut other = Buffer::from_str("");
    other.id = 9;
    other.modified = true;
    other.path = Some(PathBuf::from("/tmp/notes.org"));

    let text = |buf: &Buffer, active: bool| {
        let (left, right) = modeline::segments(&ed, buf, active);
        left.iter()
            .chain(right.iter())
            .map(|s| s.text.clone())
            .collect::<String>()
    };

    let idle = text(&other, false);
    assert!(idle.contains("notes.org") && idle.contains('●'), "{idle}");
    // Nothing about the focused window: the mode, the position and the
    // messages all describe a window this pane is not.
    assert!(!idle.contains(&ed.buffer.name()), "{idle}");
    assert!(!idle.contains("DASHBOARD"), "{idle}");
    // ...and the active pane is the one that names the mode.
    assert!(text(&ed.buffer, true).contains("DASHBOARD"));
}

#[test]
fn the_divider_is_its_own_shade() {
    for background in [[0.06, 0.06, 0.09], [0.98, 0.97, 0.94]] {
        let mut ed = Editor::new();
        ed.settings = Settings {
            background,
            foreground: [1.0 - background[0]; 3],
            ..Settings::default()
        };
        let d = divider_shade(&ed);
        // Distinct from the buffer it sits between and from both modeline
        // faces, or a split has no visible seam at all.
        assert_ne!(luma(d), luma(background), "{background:?}");
        assert_ne!(luma(d), luma(modeline_bg(&ed, true)), "{background:?}");
        assert_ne!(luma(d), luma(modeline_bg(&ed, false)), "{background:?}");
        // Further from the buffer than either strip, on a light theme too.
        let from_bg = |c: [f32; 3]| (luma(c) - luma(background)).abs();
        assert!(from_bg(d) > from_bg(modeline_bg(&ed, true)), "{background:?}");
    }
}

#[test]
fn a_long_prompt_wraps_and_the_caret_follows_the_cursor() {
    use crate::popup::wrap_input;
    // "Ask: " plus words at 10 columns: broken at spaces, caret at the end.
    let (lines, caret) = wrap_input("Ask: ", "one two three", 13, 10, 10);
    let flat: Vec<String> = lines.iter().map(|(l, t)| format!("{l}{t}")).collect();
    assert_eq!(flat, ["Ask: one ", "two three"]);
    assert_eq!(lines[0].0, "Ask: ");
    assert_eq!(caret, (1, 9));
    // ...and in the middle, where the cursor was moved to.
    assert_eq!(wrap_input("Ask: ", "one two three", 4, 10, 10).1, (1, 0));

    // Exactly full: the caret needs a cell of its own on the next line.
    let (lines, caret) = wrap_input("", "abcdefgh", 8, 8, 10);
    assert_eq!((lines.len(), caret), (2, (1, 0)));

    // Capped: only the lines up to the caret's are shown.
    let (lines, caret) = wrap_input("", &"x".repeat(40), 40, 8, 2);
    assert_eq!((lines.len(), caret), (2, (1, 0)));
}

#[test]
fn the_picker_splits_for_a_preview_only_in_a_window_big_enough_to_read_both() {
    use crate::popup::picker_box;
    let b = picker_box(1600, 900, LH, CW).expect("room for a list and a preview");
    assert!(b.x >= 0 && b.x + b.w <= 1600 && b.y >= 0 && b.y + b.h <= 900, "{b:?}");
    assert_eq!(b.x, (1600 - b.w) / 2);
    assert!(picker_box(60 * CW, 900, LH, CW).is_none(), "too narrow: one column");
    assert!(picker_box(1600, 6 * LH, LH, CW).is_none(), "too short: one column");
}
