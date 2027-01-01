//! Chrome: the modeline and its bevel, chrome text.

use super::*;

/// What the words of a notice are broken by. A word can be a file that somebody put on one
/// line, so what is measured is what could fit and never all that is left.
#[test]
fn a_word_wider_than_the_row_is_cut_where_it_is_full() {
    let asked = std::cell::Cell::new(0);
    let wide = |s: &str| {
        asked.set(asked.get() + s.len());
        s.chars().count() as i32
    };
    assert_eq!(wrap_by("to be or not", 5, wide), ["to be", "or", "not"]);
    assert_eq!(wrap_by("a bcdefghij k", 4, wide), ["a", "bcde", "fghi", "j k"]);
    assert_eq!(wrap_by("  éàüß ñ\n\nx", 4, wide), ["  éà", "  üß", "  ñ", "", "x"]);
    assert_eq!(wrap_by("wide", 0, wide), ["w", "i", "d", "e"]);
    asked.set(0);
    let long = "x".repeat(100_000);
    let rows = wrap_by(&long, 80, wide);
    assert!(rows.len() == 1250 && rows.concat() == long);
    assert!(asked.get() < 100 * long.len(), "{} letters measured", asked.get());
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

        // A Lisp `(set-syntax-color "modeline" ...)` overrides the derived
        // shade; leaving it unset is what keeps the strip tracking the theme.
        let say = |ed: &mut Editor, face: &str, c| {
            ed.apply(zemacs_core::EditorCommand::SetSyntaxColor(face.into(), c));
        };
        say(&mut ed, "modeline", [0.5, 0.0, 0.0]);
        assert_eq!(modeline_bg(&ed, true), [0.5, 0.0, 0.0]);
        assert_eq!(chrome(&ed), [0.5, 0.0, 0.0], "and the tabs stand on it too");
        say(&mut ed, "modeline-inactive", [0.1, 0.2, 0.3]);
        assert_eq!(modeline_bg(&ed, false), [0.1, 0.2, 0.3]);
        assert_eq!(modeline_bg(&ed, true), [0.5, 0.0, 0.0]);
    }
}

/// An editor in a theme of these three colours.
fn themed(page: [f32; 3], text: [f32; 3], bar: [f32; 3]) -> Editor {
    let mut ed = Editor::new();
    ed.settings.background = page;
    ed.settings.foreground = text;
    ed.apply(zemacs_core::EditorCommand::SetSyntaxColor("modeline".into(), bar));
    ed
}

const ARCADE: [[f32; 3]; 3] = [[0.04, 0.04, 0.07], [0.95, 0.93, 1.0], [0.149, 0.125, 0.251]];
const PAPER: [[f32; 3]; 3] = [[0.98, 0.94, 0.78], [0.24, 0.22, 0.21], [0.70, 0.60, 0.45]];
const INVERSE: [[f32; 3]; 3] = [[0.97, 0.97, 0.95], [0.06, 0.06, 0.06], [0.06, 0.06, 0.06]];

/// The themes that ship, each as an editor in its colours. Read from the source, as
/// `crates/lisp/tests/themes.rs` reads it: a palette of `(NAME '(R G B))`, and faces that
/// are given one of its names.
fn shipped_themes() -> Vec<(String, Editor)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/themes");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let read = |file: &std::path::PathBuf| {
        let source = std::fs::read_to_string(file).unwrap();
        let code: String = source.lines().filter(|l| !l.trim_start().starts_with(';')).collect::<Vec<_>>().join("\n");
        let words = |s: &str| s.split([' ', '\n', '(', ')']).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
        let mut palette = std::collections::HashMap::new();
        for (i, _) in code.match_indices("'(") {
            let numbers: Vec<f32> = words(&code[i + 2..][..code[i + 2..].find(')').unwrap()]).iter().flat_map(|w| w.parse()).collect();
            if let (&[r, g, b], Some(name)) = (&numbers[..], words(&code[..i]).pop()) {
                palette.insert(name, [r, g, b]);
            }
        }
        let named = |after: &str| words(after).first().and_then(|w| palette.get(w).copied());
        let of = |call: &str| code.split_once(call).and_then(|(_, after)| named(after)).unwrap_or_else(|| panic!("{file:?}: {call}"));
        let mut ed = Editor::new();
        ed.settings.background = of("#'set-background");
        ed.settings.foreground = of("#'set-foreground");
        for call in code.split("(set-face \"").skip(1) {
            let (face, after) = call.split_once('"').unwrap();
            if let Some(c) = named(after) {
                ed.apply(zemacs_core::EditorCommand::SetSyntaxColor(face.into(), c));
            }
        }
        (file.file_stem().unwrap().to_string_lossy().into_owned(), ed)
    };
    files.iter().filter(|f| f.extension().is_some_and(|e| e == "lisp")).map(read).collect()
}

/// In every theme: a tab's name whether it is in front or not, all there is on a bar with
/// the keyboard and on one without, and the letters of every mode on their block.
#[test]
fn every_shipped_theme_has_tabs_and_modes_that_can_be_read() {
    let themes = shipped_themes();
    assert!(themes.len() > 50, "{} themes", themes.len());
    let mut faint = Vec::new();
    for (name, ed) in &themes {
        let mut least = |what: &str, color, ground, least| {
            let c = contrast(color, ground);
            if c < least {
                faint.push(format!("{name}: {what} {c:.2}"));
            }
        };
        for (what, ground) in [("bar", chrome(ed)), ("tab in front", ed.settings.background)] {
            let on = Letters::on(ed, ground, true);
            least(what, on.strong, ground, 4.5);
            least(&format!("quiet on {what}"), on.quiet, ground, 4.5);
            least(&format!("dot on {what}"), on.unsaved(ed), ground, 3.0);
        }
        let bar = chrome(ed);
        for (ground, active) in [(bar, true), (modeline_bg(ed, false), false)] {
            let on = Letters::on(ed, ground, active);
            least("name on a bar", on.strong, ground, 3.0);
            for face in [HlKind::Comment, HlKind::Type, HlKind::Warning, HlKind::Constant, HlKind::Accent] {
                let floor = least_of(Some(face));
                let c = legible(ed.theme.color(face, ed.settings.foreground), ground, floor);
                least(&format!("{face:?} on a bar"), c, ground, floor);
            }
        }
        // The two blocks: the five colours a mode has, and the position's.
        for face in [HlKind::Constant, HlKind::String, HlKind::Keyword, HlKind::Function, HlKind::Accent] {
            let block = ed.theme.color(face, ed.settings.foreground);
            least(&format!("letters on {face:?}"), Letters::cut(ed, block, bar).strong, block, 4.5);
        }
    }
    assert!(faint.is_empty(), "{faint:#?}");
}

/// Everything on the chrome can be read: on its ground, on an idle one's, and knocked out
/// of a block of any colour a theme may have for a mode.
#[test]
fn what_stands_on_the_chrome_can_be_read() {
    for [page, text, bar] in [ARCADE, PAPER, INVERSE] {
        let ed = themed(page, text, bar);
        assert_eq!(chrome(&ed), bar, "a theme's bar is the chrome, hue and all");
        let on = Letters::on(&ed, bar, true);
        assert!(contrast(on.strong, on.ground) >= 4.5 && contrast(on.quiet, on.ground) >= 4.5, "{on:?}");
        let idle = Letters::on(&ed, modeline_bg(&ed, false), false);
        assert!(contrast(idle.strong, idle.ground) >= 3.0 && contrast(idle.quiet, idle.ground) >= 3.0, "{idle:?}");
        for r in 0..=4 {
            for g in 0..=4 {
                for b in 0..=4 {
                    let block = [r, g, b].map(|v| v as f32 / 4.0);
                    let cut = Letters::cut(&ed, block, bar);
                    assert!(contrast(cut.strong, block) >= 4.5, "{cut:?}");
                    // In the bar's own colour wherever that can be read, as it always was.
                    assert!(cut.strong == bar || contrast(bar, block) < 4.5, "{cut:?}");
                }
            }
        }
    }
}

#[test]
fn modeline_hugs_the_bottom_of_its_window() {
    let set = Settings { modeline_relief: 2, ..Settings::default() };
    let mh = modeline_h(LH, 1.0, &set);
    assert!(mh > LH, "the box and padding must add height, not eat the text row");
    assert_eq!(mh, self::mh() + 2 * 2, "and the box is on both edges");

    let frame = Area { x: 0, y: 0, w: 1100, h: 760 };
    let r = modeline_rect(frame, mh);
    assert_eq!(r, Area { x: 0, y: 760 - mh, w: 1100, h: mh });
    assert_eq!(r.y + r.h, frame.h); // flush with the bottom edge
    // Tall enough for the full relief, by construction.
    assert_eq!(bevel_width(r, set.modeline_relief), 2);

    // A window that is not the frame — the multi-window case.
    let pane = Area { x: 550, y: 100, w: 550, h: 300 };
    let r = modeline_rect(pane, mh);
    assert_eq!(r, Area { x: 550, y: 400 - mh, w: 550, h: mh });
}

#[test]
fn a_degenerate_window_yields_no_negative_modeline() {
    let mh = mh();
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
fn an_inactive_pane_names_its_own_buffer() {
    let mut ed = Editor::new();
    // The shipped strip is `runtime/init.lisp`'s now, so a test about what a
    // pane says has to say what this one's format is. `%m` is the code that
    // belongs to the *focused* window; `%b` and `%+` belong to whichever
    // buffer the pane is showing.
    ed.load("text", None, None);
    ed.apply(zemacs_core::EditorCommand::SetMode(zemacs_core::Mode::Normal));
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
    assert!(!idle.contains("NORMAL"), "{idle}");
    // ...and the active pane is the one that names the mode.
    assert!(text(&ed.buffer, true).contains("NORMAL"));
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
