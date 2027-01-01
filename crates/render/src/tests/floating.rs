//! The floating surfaces, without a window: how a candidate is read, how text is
//! broken to a measured width, and where each box goes. A font is stood in for by a
//! closure that says how wide a string is.

use super::*;
use crate::palette::*;
use crate::popup::*;
use crate::scroll_bar::corner_inset;
use crate::transient::{key_text, layout, Grid};
use crate::which_key::{key_row, pages};
use zemacs_core::PromptKind;

/// Ten pixels to a letter.
fn ten(s: &str) -> i32 {
    s.chars().count() as i32 * 10
}

/// What a row says: its parts in the order they are drawn, each with its ink.
fn read(kind: PromptKind, text: &str, name_n: usize, skip: usize, prefix: usize) -> (Vec<(String, Ink)>, Entry) {
    let e = entry(kind, text, name_n, skip, prefix);
    let chars: Vec<char> = text.chars().collect();
    let parts = e.parts.iter().map(|p| (chars[p.from..p.to].iter().collect(), p.ink)).collect();
    (parts, e)
}

fn said(parts: &[(String, Ink)]) -> Vec<&str> {
    parts.iter().map(|(s, _)| s.as_str()).collect()
}

fn lisp() -> PromptKind {
    PromptKind::Lisp { id: 1, completing: true, previewing: false }
}

// --- the palette's rows -----------------------------------------------

#[test]
fn a_command_is_its_name_then_what_it_does_then_its_keys() {
    let text = "find-file  Open a file by name.  (SPC f f)";
    let (parts, e) = read(PromptKind::Command, text, 9, 0, 0);
    assert_eq!(parts, [("find-file".to_string(), Ink::Text), ("Open a file by name.".to_string(), Ink::Second)]);
    assert_eq!(e.keys, "SPC f f");

    // Brackets that end a sentence are the sentence's.
    let (parts, e) = read(PromptKind::Command, "sort-lines  Sort them (stable order)", 10, 0, 0);
    assert_eq!(said(&parts), ["sort-lines", "Sort them (stable order)"]);
    assert_eq!(e.keys, "");

    // Nothing to say about it at all.
    assert_eq!(said(&read(PromptKind::Command, "recenter", 8, 0, 0).0), ["recenter"]);
}

#[test]
fn a_file_is_its_name_first_and_where_it_is_after() {
    let (parts, e) = read(PromptKind::ProjectFile, "crates/render/src/palette.rs", 28, 0, 0);
    assert_eq!(parts, [("palette.rs".to_string(), Ink::Text), ("crates/render/src".to_string(), Ink::Second)]);
    assert_eq!(e.file.as_deref(), Some("palette.rs"));

    // What every candidate starts with is on the input row already.
    let (parts, _) = read(PromptKind::File, "~/Code/zemacs/README.md", 23, 14, 0);
    assert_eq!(said(&parts), ["README.md"]);

    // A directory keeps the slash that says so, and a file at the top has no place.
    assert_eq!(said(&read(PromptKind::File, "~/Code/zemacs/docs/", 19, 14, 0).0), ["docs/"]);
    assert_eq!(said(&read(PromptKind::ProjectFile, "Cargo.toml", 10, 0, 0).0), ["Cargo.toml"]);
}

#[test]
fn a_grep_hit_leads_with_its_place_and_keeps_its_text() {
    let (parts, e) = read(PromptKind::Grep, "src/ui/main.rs:42:    let x = 1;", 0, 0, 0);
    assert_eq!(
        parts,
        [
            ("main.rs".to_string(), Ink::Second),
            (":42".to_string(), Ink::Third),
            ("let x = 1;".to_string(), Ink::Text),
            ("src/ui".to_string(), Ink::Third),
        ]
    );
    assert!(e.code);
    // A colon in the text is the text's.
    assert_eq!(said(&read(PromptKind::Grep, "a.rs:7:x: u8", 0, 0, 0).0), ["a.rs", ":7", "x: u8"]);
    // Not a hit: ripgrep said something else, and it is shown as it was said.
    assert_eq!(said(&read(PromptKind::Grep, "no colons here", 0, 0, 0).0), ["no colons here"]);
}

#[test]
fn a_line_of_the_buffer_is_its_number_and_then_code() {
    let (parts, e) = read(PromptKind::Line, "2  let x = 1", 0, 0, 3);
    assert_eq!(parts, [("2  ".to_string(), Ink::Third), ("let x = 1".to_string(), Ink::Text)]);
    assert!(e.code);
}

#[test]
fn a_picker_of_the_images_tells_a_name_from_what_is_said_of_it() {
    let of = |text: &str| said(&read(lisp(), text, 0, 0, 0).0).iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(of("nord"), ["nord"]);
    assert_eq!(of("nord\ta cold dark one"), ["nord", "a cold dark one"]);
    assert_eq!(of("main   3 days ago"), ["main", "3 days ago"]);
    assert_eq!(of("find-file [function]: Open a file"), ["find-file [function]: Open a file"]);
    assert_eq!(of("find-file [function]\tOpen a file"), ["find-file", "[function]", "Open a file"]);
    // One blank is part of a name.
    assert_eq!(of("Gruvbox Light"), ["Gruvbox Light"]);
    // A path is read as one, whoever asked.
    assert_eq!(of("/usr/local/bin"), ["bin", "/usr/local"]);
}

/// Nothing that is a candidate may stop the frame it is drawn in: the parts stay
/// inside the text, whatever it is and whatever the prompt claims of it.
#[test]
fn no_candidate_is_read_past_its_end() {
    let texts = ["", " ", "/", "//", ":", "::", "a:", ":1:", "(", "()", " ()", "[]", "x []", "\t", "\t\t", "日本語", "日/本:1:語", "~/"];
    let kinds = || [PromptKind::Command, PromptKind::File, PromptKind::Buffer, PromptKind::Line, PromptKind::ProjectFile, PromptKind::Grep, lisp()];
    for text in texts {
        let n = text.chars().count();
        for claim in 0..5 {
            for kind in kinds() {
                for p in entry(kind.clone(), text, claim, claim, claim).parts {
                    assert!(p.from < p.to && p.to <= n, "{kind:?} {text:?} {claim}: {p:?}");
                }
            }
        }
    }
}

#[test]
fn box_titles_drop_the_prompt_punctuation() {
    assert_eq!(title_of("M-x "), "M-x");
    assert_eq!(title_of("Find file: "), "Find file");
    assert_eq!(title_of("Buffer: "), "Buffer");
    assert_eq!(title_of(""), "");
}

/// `consult-line` rows wear the buffer's own colours, taken from the spans it already
/// has and shifted right by the number in front of them. An off-by-`prefix` here
/// would colour the wrong word.
#[test]
fn a_line_borrows_the_buffer_s_own_highlight() {
    let mut buf = Buffer::from_str("one\nlet x = 1\nthree");
    buf.highlights = vec![span(4, 7, HlKind::Keyword), span(12, 13, HlKind::Number)];
    let runs = line_colours(&buf, 1, 3);
    assert_eq!(runs, [(3, 6, HlKind::Keyword), (11, 12, HlKind::Number)]);
    let row = "2  let x = 1";
    assert_eq!((&row[3..6], &row[11..12]), ("let", "1"));
    assert!(line_colours(&buf, 0, 3).is_empty());
    // The line is gone: the buffer changed under the prompt.
    assert!(line_colours(&buf, 99, 3).is_empty());
}

// --- the palette's box ------------------------------------------------

#[test]
fn the_palette_is_centred_near_the_top_and_only_as_wide_as_reads_well() {
    let u = 20;
    let (b, split) = palette_box(1600, 900, u, false);
    assert_eq!(split, None);
    assert_eq!(b.x, (1600 - b.w) / 2);
    assert!(b.y > 0 && b.y < 900 / 5, "near the top: {b:?}");
    // Three times the window is not three times the walk from a name to its keys.
    assert_eq!(palette_box(4800, 900, u, false).0.w, b.w);
    for (w, h) in [(1, 1), (4, 760), (300, 760), (700, 20), (1600, 0)] {
        let (b, _) = palette_box(w, h, u, false);
        assert!(b.w > 0 && b.w <= w.max(1) && b.y >= 0, "{w}x{h}: {b:?}");
    }
}

#[test]
fn the_palette_makes_room_for_a_preview_only_where_both_can_be_read() {
    let u = 20;
    let (b, split) = palette_box(1600, 900, u, true);
    let list = split.expect("room for a list and a preview");
    assert!(list > 0 && list < b.w / 2, "the preview has the larger half: {list} of {b:?}");
    assert!(b.x >= 0 && b.x + b.w <= 1600 && b.y >= 0 && b.y + b.h <= 900, "{b:?}");
    assert!(palette_box(900, 900, u, true).1.is_none(), "too narrow: the list alone");
    assert!(palette_box(1600, 300, u, true).1.is_none(), "too short: the list alone");
}

#[test]
fn a_long_answer_wraps_at_blanks_and_loses_nothing() {
    let text = "one two three four";
    let rows = wrap_typed(text, 90, ten);
    let of = |rows: &[(usize, usize)], t: &str| rows.iter().map(|&(a, b)| t[a..b].to_string()).collect::<Vec<_>>();
    assert_eq!(of(&rows, text), ["one two ", "three ", "four"]);
    // One word wider than the box is cut, and between letters of any width.
    let long = "日本語日本語";
    assert_eq!(of(&wrap_typed(long, 40, ten), long), ["日本語日", "本語"]);
    assert_eq!(wrap_typed("", 40, ten), [(0, 0)]);
    // The rows are the text, end to end: what finds the caret counts on it.
    for text in ["", "a", "   ", "a  b", "wide word here", "aaaaaaaaaaaaaaaaaaaaaaaa b", "é ü 日 本"] {
        for w in [1, 10, 25, 60, 500] {
            let rows = wrap_typed(text, w, ten);
            assert_eq!(rows[0].0, 0);
            assert_eq!(rows.last().unwrap().1, text.len());
            assert!(rows.windows(2).all(|r| r[0].1 == r[1].0 && r[0].1 > r[0].0), "{text:?} at {w}: {rows:?}");
        }
    }
}

// --- which-key --------------------------------------------------------

#[test]
fn a_which_key_panel_is_as_short_as_the_window_is_wide() {
    let entries = vec![(20, 80); 16];
    let of = |w| pages(&entries, 10, w, 8);
    // Wide: the fewest rows, which is not one long line of them.
    let wide = of(2000);
    assert_eq!((wide.len(), wide[0].rows, wide[0].columns.len()), (1, 4, 4));
    // Narrower: fewer columns, more rows, and still one page.
    let less = of(220);
    assert_eq!((less.len(), less[0].rows, less[0].columns.len()), (1, 8, 2));
    // Three keys are three rows and no more.
    assert_eq!(pages(&entries[..3], 10, 2000, 8)[0].rows, 3);
}

#[test]
fn what_does_not_fit_is_on_another_page_and_none_of_it_is_lost() {
    // The widths differ, so that the pages do.
    let entries: Vec<_> = (0..57).map(|i| (20 + i % 3 * 10, 60 + i % 7 * 20)).collect();
    for w in [1, 150, 400, 900] {
        for most in [0, 1, 3, 8] {
            let all = pages(&entries, 10, w, most);
            let mut at = 0;
            for p in &all {
                assert_eq!(p.from, at, "width {w}, {most} rows");
                assert!(p.to > p.from && p.rows <= most.max(1));
                assert_eq!(p.columns.len(), (p.to - p.from).div_ceil(p.rows));
                let across: i32 = p.columns.iter().map(|(k, l)| k + l + 10).sum::<i32>() - 10;
                assert!(across <= w || p.columns.len() == 1, "{across} in {w}");
                at = p.to;
            }
            assert_eq!(at, entries.len());
        }
    }
    assert_eq!(pages(&[], 10, 400, 8).iter().map(|p| p.to).max().unwrap_or(0), 0);
}

#[test]
fn a_which_key_row_says_whether_more_keys_follow() {
    assert_eq!(key_row("f find-file"), ("f", "find-file", false));
    assert_eq!(key_row("g +git"), ("g", "git", true));
    assert_eq!(key_row("z +..."), ("z", "more", true));
    assert_eq!(key_row("<tab> next buffer"), ("<tab>", "next buffer", false));
    assert_eq!(key_row("x"), ("x", "", false));
}

#[test]
fn a_key_is_written_with_its_name_out_of_brackets() {
    assert_eq!(key_name("SPC f f"), "SPC f f");
    assert_eq!(key_name("C-x <esc>"), "C-x esc");
    // The keys that are brackets.
    assert_eq!(key_name("< > <>"), "< > <>");
    assert_eq!(key_name(""), "");
}

/// A theme picks its colours to be read on its page. A panel's other grounds are its
/// selection and its own, and a light theme's selection is halfway to its ink.
#[test]
fn what_is_written_on_a_chosen_row_can_be_read_there() {
    let mut ed = Editor::new();
    let (paper, ink) = ([0.984, 0.945, 0.780], [0.235, 0.219, 0.211]);
    (ed.settings.background, ed.settings.foreground) = (paper, ink);
    ed.theme.reset();
    for (kind, c) in [(HlKind::Comment, [0.573, 0.514, 0.455]), (HlKind::Region, [0.741, 0.682, 0.576]), (HlKind::Constant, [0.843, 0.600, 0.129])] {
        ed.theme.set(kind, c);
    }
    let floats = |c: Color| [c.r, c.g, c.b].map(|v| f32::from(v) / 255.0);
    for tones in [Tones::of(&ed), Tones::of(&ed).on_chosen(&ed)] {
        let on = floats(tones.ground);
        for c in [tones.text, tones.second, tones.key, tones.does, tones.group] {
            assert!(contrast(floats(c), on) > 4.3, "{c:?} on {on:?}");
        }
        assert!(contrast(floats(tones.third), on) > 2.9);
    }
}

// --- transients -------------------------------------------------------

/// A panel of groups, each `(title, how many rows, whether they are arguments)`.
fn panel(groups: &[(&str, usize, bool)]) -> zemacs_core::transient::Panel {
    let row = |arg: bool| zemacs_core::transient::Row {
        key: "a".into(),
        label: "label".into(),
        arg: if arg { "--flag".into() } else { String::new() },
        on: false,
        reachable: true,
    };
    let groups = groups.iter().map(|&(t, n, arg)| (t.to_string(), vec![row(arg); n])).collect();
    zemacs_core::transient::Panel { title: "Push".into(), groups }
}

#[test]
fn a_transients_groups_stand_side_by_side_and_its_arguments_above_them() {
    let grid = |w| Grid { w, row_h: 20, head_h: 15, gap: 30, band: 12 };
    let of = |p: &zemacs_core::transient::Panel, w| layout(p, grid(w), |_| (20, 100), ten);
    let p = panel(&[("Arguments", 3, true), ("Push to", 3, false), ("Configure", 2, false)]);
    let (b, (w, h)) = of(&p, 1000);
    // The arguments have a band to themselves.
    assert_eq!((b[0].x, b[0].y), (0, 0));
    assert_eq!((b[1].x, b[1].y), (0, 15 + 3 * 20 + 12));
    assert_eq!((b[2].x, b[2].y), (120 + 30, b[1].y));
    assert_eq!((w, h), (120 + 30 + 120, b[1].y + 15 + 3 * 20));
    // Where two do not fit beside each other, one is under the other.
    let (b, (w, _)) = of(&p, 200);
    assert_eq!((b[2].x, b[2].y, w), (0, b[1].y + 15 + 3 * 20 + 12, 120));

    // A long list of arguments folds, and never into more columns than there is room for.
    let long = panel(&[("Arguments", 13, true)]);
    assert_eq!(of(&long, 1000).0[0].tall, 5);
    assert_eq!(of(&long, 280).0[0].tall, 7);
    assert_eq!(of(&long, 10).0[0].tall, 13);
}

#[test]
fn an_arguments_key_is_written_as_people_type_it() {
    assert_eq!(key_text("- f"), "-f");
    assert_eq!(key_text("p"), "p");
    assert_eq!(key_text("C-x s"), "C-x s");
}

// --- at the caret -----------------------------------------------------

/// A caret `row` rows down a window, in the usual cell.
fn caret_at(row: i32) -> Caret {
    Caret { x: 10 * CW, y: row * LH, cw: CW, row_h: LH }
}

/// The window the tests below measure against: twenty rows of text.
const FLOOR: i32 = 20 * LH;

fn hung(row: i32, want: usize) -> (Area, usize) {
    point_popup(caret_at(row), 10 * CW, 200, (80 * CW, FLOOR), LH, 6, want)
}

#[test]
fn a_completion_box_hangs_below_the_caret_while_there_is_room_under_it() {
    let (b, rows) = hung(2, 5);
    assert_eq!((rows, b.x, b.y), (5, 10 * CW, 3 * LH));
}

#[test]
fn a_completion_box_flips_above_the_caret_rather_than_shrinking_against_the_bottom() {
    let (b, rows) = hung(18, 5);
    assert_eq!(rows, 5);
    assert!(b.y >= 0 && b.y + b.h <= 18 * LH, "it must not cover the line being typed on: {b:?}");
}

#[test]
fn a_completion_box_moves_rather_than_narrows_at_the_right_edge() {
    let (b, _) = point_popup(caret_at(2), 78 * CW, 200, (80 * CW, FLOOR), LH, 6, 5);
    assert_eq!((b.x + b.w, b.w), (80 * CW, 200));
    // Wider than the window: from its left edge, and not from left of it.
    assert_eq!(point_popup(caret_at(2), 78 * CW, 2000, (80 * CW, FLOOR), LH, 6, 5).0.x, 0);
}

#[test]
fn a_completion_box_with_no_room_either_side_asks_for_no_rows_at_all() {
    assert_eq!(point_popup(caret_at(0), 0, 200, (80 * CW, LH), LH, 6, 5).1, 0);
}

/// A caret in the middle of a window leaves neither side the width the text was wrapped
/// for, and the box used to be drawn over the list.
#[test]
fn the_documentation_stands_beside_the_list_and_never_over_it() {
    let list = |x| Area { x, y: 0, w: 400, h: 300 };
    assert_eq!(beside(list(20), 500, 200, 1200, 6), Some((426, 500)), "on the right");
    assert_eq!(beside(list(700), 500, 200, 1200, 6), Some((194, 500)), "or on the left, against it");
    assert_eq!(beside(list(450), 500, 200, 1200, 6), Some((6, 438)), "narrower where neither has room");
    assert_eq!(beside(list(100), 500, 200, 640, 6), None, "or not at all");
    // A short note needs no more than it needs.
    assert_eq!(beside(list(20), 90, 200, 560, 6), Some((426, 90)));
    for x in (0..800).step_by(7) {
        for want in [50, 300, 900] {
            if let Some((at, w)) = beside(list(x), want, 200, 1200, 6) {
                assert!(at >= 6 && at + w <= 1194, "{at} {w}");
                assert!(at + w <= x || at >= x + 400, "over the list at {x}: {at} {w}");
            }
        }
    }
}

#[test]
fn a_candidate_row_splits_into_three_columns_and_degrades_to_one() {
    let r = Row::parse("function\tformat!\tmacro");
    assert_eq!((r.kind, r.label, r.detail), (HlKind::Function, "format!", "macro"));
    assert_eq!(r.badge(), "ƒ");
    // A face with a letter of its own to show.
    let r = Row::parse("type/S\tString\tstruct");
    assert_eq!((r.kind, r.badge()), (HlKind::Type, "S"));
    // A kind the face table does not know is a row like any other.
    let r = Row::parse("nonsense\tfoo\t");
    assert_eq!((r.kind, r.label, r.detail), (HlKind::Default, "foo", ""));
    // A bare string is all label, and never a kind that would lose its own name.
    let r = Row::parse("foo_bar");
    assert_eq!((r.kind, r.label, r.detail), (HlKind::Default, "foo_bar", ""));
}

#[test]
fn the_typed_start_of_a_name_is_all_of_it_or_nothing() {
    assert_eq!(common_start("println", "pri"), 3);
    assert_eq!(common_start("PathBuf", "path"), 4);
    assert_eq!(common_start("élan", "É"), 2, "bytes, not letters");
    assert_eq!(common_start("print", "prx"), 0);
    assert_eq!(common_start("pr", "print"), 0);
    assert_eq!(common_start("print", ""), 0);
}

// --- at the pointer ---------------------------------------------------

#[test]
fn a_box_at_the_pointer_flips_at_an_edge_rather_than_sliding_out_from_under_it() {
    let at = |x, y| pointer_origin((x, y), 200, 100, 800, 400);
    assert_eq!(at(40, 40), (40, 40), "its corner is the pointer");
    assert_eq!(at(790, 390), (590, 290), "and near an edge, the opposite corner");
    assert_eq!(at(790, 40), (590, 40));
    assert_eq!(pointer_origin((5, 5), 200, 100, 80, 40), (0, 0), "never off the top or the left");
}

// --- text in a box ----------------------------------------------------

#[test]
fn prose_never_exceeds_the_width_it_is_set_in() {
    let cases = [
        "",
        "short",
        "error: expected `;`, found `}` [probe]",
        // One long word, which cannot be broken between and must not widen anything.
        "/a/very/long/path/that/is/one/word/with/no/spaces/in/it/at/all.rs",
        "two\nparagraphs\n\nwith a gap",
        "漢字 漢字漢字 a🙂b",
        "   leading and trailing   ",
    ];
    for s in cases {
        for w in (10..240).step_by(10) {
            for row in wrap_by(s, w, ten) {
                assert!(ten(&row) <= w, "wrap_by({s:?}, {w}) gave {row:?}");
            }
        }
    }
    assert_eq!(wrap_by("a b c", 30, ten), ["a b", "c"]);
    // A left edge is kept, on the rows it wraps to as well, and a blank line is a line.
    assert_eq!(wrap_by("if x:\n    a b\n\tc", 70, ten), ["if x:", "   a b", "   c"]);
    assert_eq!(wrap_by("  one two", 60, ten), ["  one", "  two"]);
    assert_eq!(wrap_by("one\n\ntwo", 400, ten), ["one", "", "two"]);
}

#[test]
fn a_notice_tells_code_from_prose() {
    let of = |t: &str, code| notice_lines(t, code);
    let line = |s: &str, code| (s.to_string(), code);
    assert_eq!(of("Saved.\nTwice.", false), [line("Saved.", false), line("Twice.", false)]);
    // A fence says so, and is not a line itself.
    assert_eq!(of("Try:\n```rust\nlet x = 1;\n```\nthen", false), [line("Try:", false), line("let x = 1;", true), line("then", false)]);
    // So does an indent.
    assert_eq!(of("    ls\n\tpwd", false), [line("    ls", true), line("    pwd", true)]);
    // The caller knew: a fence in a diff is a line of the diff.
    assert_eq!(of("+```\n-x", true), [line("+```", true), line("-x", true)]);
}

#[test]
fn code_is_cut_by_columns_and_loses_nothing() {
    assert_eq!(cut_cells("let x = 1", 4), ["let ", "x = ", "1"]);
    assert_eq!(cut_cells("", 4), [""]);
    // A wide letter that would half fit goes to the next row whole.
    assert_eq!(cut_cells("a日本", 4), ["a日", "本"]);
    for cols in 0..9 {
        let rows = cut_cells("fn 日本(a: u8) -> 🙂 {", cols);
        assert_eq!(rows.concat(), "fn 日本(a: u8) -> 🙂 {");
        assert!(rows.iter().all(|r| str_cells(r) <= cols.max(2)), "{rows:?}");
    }
}

// --- round corners ----------------------------------------------------

#[test]
fn a_scroll_thumb_starts_where_the_round_corner_has_ended() {
    assert_eq!(corner_inset(0, 2), 0, "a square panel has none");
    assert_eq!(corner_inset(20, 20), 0);
    assert_eq!(corner_inset(20, 0), 20);
    for r in 1..40 {
        for d in 0..r {
            let y = corner_inset(r, d);
            // The point is in the quarter circle, and the one above it is not.
            let inside = |y: i32| (r - d).pow(2) + (r - y).pow(2) <= r * r;
            assert!(inside(y) && (y == 0 || !inside(y - 1)), "radius {r}, {d} in: {y}");
        }
    }
}
