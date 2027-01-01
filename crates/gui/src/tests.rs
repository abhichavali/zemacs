//! Layout, against a font that does not exist.

use crate::layout::{hit, layout, row, Layout, MAX_DEPTH};
use crate::wrap::{wrap, Line};
use crate::{Field, Hit, Justify, List, Piece, Region, Rows};
use crate::{Align, Block, Dir, Family, Ground, Length, Length::*, Measure, Node, NodeId, Rect, Run, Scene, Style, Tag};

/// A font that does not exist, and the reason this crate has no
/// dependencies: eight pixels a character, sixteen tall, twelve of them
/// above the baseline, all three scaled by the run's size percentage. Every
/// expected number below is arithmetic on those four facts.
///
/// The *proportional* family is the eight, not the monospace one, and that
/// is deliberate rather than backwards: [`Style::default`] is prose, so
/// every test here that says nothing about a family is measured in it, and
/// pinning the default to the number the tests were written against is what
/// keeps this fake honest about wrapping instead of about a family. A run
/// that asks for [`Family::Mono`] measures twelve, which is the only reason
/// a test can tell the two apart at all — a real proportional face differs
/// from a real monospace one by exactly this, a different width for the same
/// string.
struct Fake;

/// Pixels a character in `family`. Wider for mono, so a run that asked for
/// the coding font wraps sooner and the difference shows up as a line break
/// rather than as a number nobody looks at.
fn per_char(family: Family) -> i32 {
    match family {
        Family::Prose | Family::Ui => 8,
        Family::Mono => 12,
    }
}

impl Measure for Fake {
    fn advance(&self, text: &str, style: Style) -> f32 {
        (text.chars().count() as i32 * per_char(style.family) * style.size as i32 / 100) as f32
    }
    fn line(&self, style: Style) -> (i32, i32) {
        (16 * style.size as i32 / 100, 12 * style.size as i32 / 100)
    }
}

/// A real font's advances are fractions of a pixel, and a line is their sum.
/// Rounded a word and a space at a time, these fourteen characters would be
/// 56 pixels wide or 70, and the same text would fit a box it was measured
/// for or not depending on where its spaces were.
#[test]
fn a_line_is_rounded_once_and_fits_exactly_the_width_it_was_given_as() {
    struct Odd;
    impl Measure for Odd {
        fn advance(&self, text: &str, _: Style) -> f32 {
            text.chars().count() as f32 * 4.4
        }
        fn line(&self, _: Style) -> (i32, i32) {
            (16, 12)
        }
    }
    let runs = [run("aa aa aa "), run("aa aa")];
    let lines = wrap(&runs, 62, &Odd);
    assert_eq!(lines.len(), 1, "62 pixels of text did not fit in 62");
    let [a, b] = lines[0].pieces[..] else { panic!("two runs, two pieces") };
    assert_eq!((a.x, a.width, b.x, b.width), (0, 40, 40, 22), "they meet, and end at 61.6");
    assert_eq!(wrap(&runs, 61, &Odd).len(), 2);
}

/// A key's name in a sentence does not push the lines around it apart, and a
/// listing, which is nothing but code, keeps the line of its own face.
#[test]
fn code_in_a_sentence_sits_on_the_sentences_lines() {
    struct Tall;
    impl Measure for Tall {
        fn advance(&self, text: &str, _: Style) -> f32 {
            text.len() as f32
        }
        fn line(&self, style: Style) -> (i32, i32) {
            if style.family == Family::Mono { (22, 17) } else { (20, 15) }
        }
    }
    let of = |runs: &[Run]| wrap(runs, 100, &Tall).iter().map(|l| (l.height, l.baseline)).collect::<Vec<_>>();
    assert_eq!(of(&[run("press "), in_family("SPC", Family::Mono)]), [(20, 15)]);
    assert_eq!(of(&[in_family("let x", Family::Mono)]), [(22, 17)]);
    let heading = Run::Text { text: "BIG".into(), style: Style { size: 200, family: Family::Mono, ..Style::default() }, tag: None };
    assert_eq!(of(&[run("a "), heading]), [(22, 17)], "larger than the text is its own line's business");
}

fn run(text: &str) -> Run {
    Run::Text { text: text.into(), style: Style::default(), tag: None }
}

fn sized(text: &str, size: u16) -> Run {
    Run::Text { text: text.into(), style: Style { size, ..Style::default() }, tag: None }
}

fn in_family(text: &str, family: Family) -> Run {
    Run::Text { text: text.into(), style: Style { family, ..Style::default() }, tag: None }
}

fn tagged(text: &str, tag: Tag) -> Run {
    Run::Text { text: text.into(), style: Style::default(), tag: Some(tag) }
}

fn inline(width: u32, height: u32, depth: u32) -> Run {
    Run::Image { image: 1, width, height, depth, tag: None }
}

fn text(runs: Vec<Run>) -> Node {
    Node::Text { runs, align: Align::Start, lines: 0, leading: 0, fit: false }
}

fn rect(w: Length, h: Length) -> Node {
    Node::Rect { w, h, fill: None }
}

/// A scene of one paragraph, laid out `w` wide.
fn paragraph(runs: Vec<Run>, w: i32) -> Layout {
    let mut s = Scene::default();
    let id = s.push(text(runs));
    s.set_root(id);
    layout(&s, Rect { x: 0, y: 0, w, h: 1000 }, &Fake)
}

/// One block, `kids` inside it, laid out in `viewport`.
fn stack(block: Block, kids: Vec<Node>, viewport: Rect) -> Layout {
    let mut s = Scene::default();
    let ids: Vec<NodeId> = kids.into_iter().map(|n| s.push(n)).collect();
    let root = s.push(Node::Block(Block { children: ids, ..block }));
    s.set_root(root);
    layout(&s, viewport, &Fake)
}

/// The node and the tag under a point.
fn under(s: &Scene, out: &Layout, x: i32, y: i32) -> Option<(NodeId, Option<Tag>)> {
    let window = Rect { x: 0, y: 0, w: 1000, h: 1000 };
    hit(out, s, window, x, y).map(|h| (h.node, h.tag))
}

/// What each line reads as, which is the only readable way to assert that a
/// break landed where it should. An image run reads as one solid block,
/// because that is what it is.
fn text_of(runs: &[Run], lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            l.pieces
                .iter()
                .map(|p| match &runs[p.run] {
                    Run::Text { text, .. } => &text[p.start..p.end],
                    _ => "\u{25ae}",
                })
                .collect::<String>()
        })
        .collect()
}

#[test]
fn a_paragraph_wraps_at_the_viewport_width_and_the_break_lands_between_words() {
    let runs = vec![run("the quick brown fox")];
    let out = paragraph(runs.clone(), 100);
    let lines = &out.frames[0].lines;
    // Twelve characters fit in a hundred pixels. "the quick" is nine, and
    // "the quick brown" would be fifteen — so the break is at the space,
    // and the space itself is gone rather than opening the second line.
    assert_eq!(text_of(&runs, lines), vec!["the quick", "brown fox"]);
    assert_eq!((lines[0].y, lines[1].y), (0, 16));
    assert_eq!((lines[0].baseline, lines[0].descent()), (12, 4));
    // A paragraph reports its longest line, not the width it was offered —
    // this is what an `Auto` parent shrinks to.
    assert_eq!(out.frames[0].rect, Rect { x: 0, y: 0, w: 72, h: 32 });
}

#[test]
fn a_word_longer_than_the_line_breaks_mid_word() {
    let runs = vec![run("supercalifragilistic")];
    let out = paragraph(runs.clone(), 80);
    assert_eq!(text_of(&runs, &out.frames[0].lines), vec!["supercalif", "ragilistic"]);
}

#[test]
fn a_word_that_only_misses_the_remainder_moves_whole_rather_than_breaking() {
    let runs = vec![run("ab cdefgh")];
    // Six characters fit. "ab" leaves room for three more, and "cdefgh"
    // needs six — but it fits on a line of its own, so it takes one whole
    // instead of leaving "cde" behind.
    let out = paragraph(runs.clone(), 48);
    assert_eq!(text_of(&runs, &out.frames[0].lines), vec!["ab", "cdefgh"]);
}

#[test]
fn a_run_boundary_inside_a_line_does_not_force_a_break() {
    let bold = Run::Text {
        text: "bold".into(),
        style: Style { bold: true, ..Style::default() },
        tag: None,
    };
    let runs = vec![run("a "), bold, run(" word")];
    let out = paragraph(runs.clone(), 400);
    let lines = &out.frames[0].lines;
    assert_eq!(lines.len(), 1, "three runs, one line");
    assert_eq!(text_of(&runs, lines), vec!["a bold word"]);
    // One piece per run, laid end to end: the painter needs to know which
    // face to set each stretch in, and nothing more.
    let at: Vec<(usize, i32, i32)> =
        lines[0].pieces.iter().map(|p| (p.run, p.x, p.width)).collect();
    assert_eq!(at, vec![(0, 0, 16), (1, 16, 32), (2, 48, 40)]);
}

/// A run's family reaches the metric, and reaches it per *run* rather than
/// per paragraph.
///
/// This is the whole of what this crate does with a family — it never
/// interprets one — so the failure it guards is the plumbing quietly
/// dropping it somewhere between the run and the `Measure` call: a
/// paragraph of prose with an inline identifier in it would then be laid
/// out as if the identifier were prose, and the piece after it would start
/// where the narrower face ended and be painted over.
#[test]
fn a_run_is_measured_in_its_own_family_and_its_neighbour_in_theirs() {
    let runs = vec![
        in_family("aaaa", Family::Prose),
        in_family("bbbb", Family::Mono),
        in_family("cccc", Family::Prose),
    ];
    let out = paragraph(runs.clone(), 400);
    let lines = &out.frames[0].lines;
    assert_eq!(lines.len(), 1, "three runs, one flow, one line");
    // Four characters at eight, twelve and eight pixels, laid end to end —
    // and each piece starting exactly where the one before it ended is the
    // property `sidesrather` was the symptom of losing.
    let at: Vec<(i32, i32)> = lines[0].pieces.iter().map(|p| (p.x, p.width)).collect();
    assert_eq!(at, vec![(0, 32), (32, 48), (80, 32)]);
}

/// The default family is prose, so a run that says nothing about one is set
/// the way a reader expects a paragraph to be — which is the reason this
/// field exists rather than a detail of it.
#[test]
fn a_run_that_names_no_family_is_measured_as_prose() {
    let plain = paragraph(vec![run("aaaaaaaa")], 400);
    let prose = paragraph(vec![in_family("aaaaaaaa", Family::Prose)], 400);
    let mono = paragraph(vec![in_family("aaaaaaaa", Family::Mono)], 400);
    let width = |l: &Layout| l.frames[0].lines[0].pieces[0].width;
    assert_eq!(width(&plain), width(&prose));
    assert!(width(&mono) > width(&plain), "the two families measured the same");
}

/// Wrapping asks the metric, so a family changes where the lines break and
/// not only how wide a piece is. A listing set in the coding font runs out
/// of measure sooner than the same words as prose, and that has to be what
/// the wrapper sees.
#[test]
fn a_family_moves_where_a_paragraph_breaks() {
    let words = "aaa bbb ccc";
    // Eighty pixels take all three words at eight pixels a character (11
    // characters, 88 — so the last word goes over) and only two at twelve.
    let prose = paragraph(vec![in_family(words, Family::Prose)], 88);
    let mono = paragraph(vec![in_family(words, Family::Mono)], 88);
    assert_eq!(
        text_of(&[in_family(words, Family::Prose)], &prose.frames[0].lines),
        vec!["aaa bbb ccc"]
    );
    assert_eq!(
        text_of(&[in_family(words, Family::Mono)], &mono.frames[0].lines),
        vec!["aaa bbb", "ccc"]
    );
}

#[test]
fn a_word_split_across_a_run_boundary_stays_one_word() {
    // "hel" and "lo" are two runs and one word, so the whole of "hello"
    // moves to the second line rather than the second run breaking off.
    let runs = vec![run("xx he"), run("llo")];
    let out = paragraph(runs.clone(), 56);
    assert_eq!(text_of(&runs, &out.frames[0].lines), vec!["xx", "hello"]);
}

#[test]
fn a_lines_height_follows_its_tallest_run() {
    let runs = vec![run("a "), sized("B", 200), run(" and then some more words")];
    let out = paragraph(runs.clone(), 200);
    let lines = &out.frames[0].lines;
    // 200% is 32 tall with a 24 ascent, so the first line clears it and the
    // second — all body text — does not pay for it.
    assert_eq!((lines[0].height, lines[0].baseline), (32, 24));
    assert_eq!((lines[1].height, lines[1].baseline), (16, 12));
    assert_eq!(lines[1].y, 32, "the second line starts below the big word");
}

#[test]
fn an_image_run_wraps_like_a_word() {
    let runs = vec![run("ab "), inline(40, 20, 4), run(" cd")];
    let out = paragraph(runs.clone(), 60);
    let lines = &out.frames[0].lines;
    // Sixty pixels take "ab" and no more: the bitmap is forty wide and the
    // space before it eight, so it takes a line, and "cd" is pushed off
    // that line in turn.
    assert_eq!(text_of(&runs, lines), vec!["ab", "\u{25ae}", "cd"]);
    assert_eq!(
        lines[1].pieces,
        vec![Piece { run: 1, start: 0, end: 0, x: 0, width: 40, pad: (0, 0), tag: None }]
    );
    assert_eq!(lines[2].y, 36, "below a line the bitmap made twenty tall");
}

#[test]
fn a_line_clears_an_image_runs_height_and_its_depth_below_the_baseline() {
    // Twenty tall hanging ten below the baseline: it rises only ten above,
    // which the body text already clears, but it hangs six lower than any
    // descender — so the line grows downwards and not up.
    let out = paragraph(vec![run("x"), inline(12, 20, 10)], 500);
    let l = &out.frames[0].lines[0];
    assert_eq!((l.height, l.baseline, l.descent()), (22, 12, 10));

    // Thirty tall hanging two below: now it is the ascent that grows, and
    // the text's own descender still sets the bottom of the line.
    let out = paragraph(vec![run("x"), inline(12, 30, 2)], 500);
    let l = &out.frames[0].lines[0];
    assert_eq!((l.height, l.baseline, l.descent()), (32, 28, 4));
}

#[test]
fn fill_siblings_split_the_leftover_space() {
    let out = stack(
        Block { width: Fill, height: Fill, ..Block::default() },
        vec![rect(Fill, Px(10)), rect(Fill, Fill), rect(Fill, Fill)],
        Rect { x: 0, y: 0, w: 200, h: 101 },
    );
    let h: Vec<(i32, i32)> = out.frames[1..].iter().map(|f| (f.rect.y, f.rect.h)).collect();
    // 101 less the fixed 10 is 91, which does not halve: the odd pixel goes
    // to the first `Fill` rather than being dropped into a visible seam.
    assert_eq!(h, vec![(0, 10), (10, 46), (56, 45)]);
    // Across the stack they take the whole content box.
    assert!(out.frames[1..].iter().all(|f| f.rect.w == 200));
}

/// A list item: its words fill what its bullet leaves, and the row is as tall as
/// they are *there*, not as they would be with the whole row to themselves.
#[test]
fn a_row_is_as_tall_as_the_text_that_fills_the_rest_of_it() {
    let mut s = Scene::default();
    let bullet = s.push(rect(Px(40), Px(16)));
    // Eleven characters of 8: one line in 100 pixels, two in the 60 left.
    let words = s.push(text(vec![run("aaaaa bbbbb")]));
    let body = s.push(Node::Block(Block { width: Fill, children: vec![words], ..Block::default() }));
    let item = s.push(Node::Block(Block {
        dir: Dir::Row,
        width: Length::Pct(100),
        children: vec![bullet, body],
        ..Block::default()
    }));
    let after = s.push(rect(Px(10), Px(16)));
    let root = s.push(Node::Block(Block { children: vec![item, after], ..Block::default() }));
    s.set_root(root);
    let out = layout(&s, Rect { x: 0, y: 0, w: 100, h: 500 }, &Fake);
    assert_eq!(out.rect_of(body).map(|r| (r.w, r.h)), Some((60, 32)));
    assert_eq!(out.rect_of(after).map(|r| r.y), Some(32), "under the item, not on its second line");
}

#[test]
fn a_percentage_is_of_the_parent_content_box() {
    let out = stack(
        Block { width: Px(200), pad: 20.into(), ..Block::default() },
        vec![rect(Pct(50), Px(10))],
        Rect { x: 0, y: 0, w: 500, h: 500 },
    );
    // The content box is 200 less twice the padding, so half of it is 80 —
    // not half of 200, and not half of the pane.
    assert_eq!(out.frames[1].rect, Rect { x: 20, y: 20, w: 80, h: 10 });
}

#[test]
fn an_auto_block_shrinks_to_its_content() {
    let out = stack(
        Block { pad: 5.into(), ..Block::default() },
        vec![text(vec![run("hi")])],
        Rect { x: 0, y: 0, w: 500, h: 500 },
    );
    // Two characters and five pixels of padding on each side, and the
    // height likewise — the block does not grow to the pane it was offered.
    assert_eq!(out.frames[0].rect, Rect { x: 0, y: 0, w: 26, h: 26 });
}

/// The workaround that stands in for a `Grid`: a table row is a
/// row-direction block of `Auto`-width cells, and it only holds up as long
/// as `Auto` across a row really is "as wide as this cell's own content".
/// The columns of two such rows then line up — until a cell wraps, which is
/// the ceiling written down in `docs/gui.org`.
#[test]
fn a_row_of_auto_cells_sizes_each_to_its_own_content() {
    let out = stack(
        Block { dir: Dir::Row, gap: 2, ..Block::default() },
        vec![text(vec![run("ab")]), text(vec![run("cdef")])],
        Rect { x: 0, y: 0, w: 500, h: 500 },
    );
    assert_eq!(out.frames[0].rect, Rect { x: 0, y: 0, w: 50, h: 16 });
    assert_eq!(out.frames[1].rect, Rect { x: 0, y: 0, w: 16, h: 16 });
    assert_eq!(out.frames[2].rect, Rect { x: 18, y: 0, w: 32, h: 16 });
}

#[test]
fn a_block_centres_a_child_narrower_than_itself() {
    let out = stack(
        Block { width: Px(100), align: Align::Center, ..Block::default() },
        vec![rect(Px(20), Px(10))],
        Rect { x: 0, y: 0, w: 500, h: 500 },
    );
    assert_eq!(out.frames[1].rect.x, 40);
    let out = stack(
        Block { width: Px(100), align: Align::End, ..Block::default() },
        vec![rect(Px(20), Px(10))],
        Rect { x: 0, y: 0, w: 500, h: 500 },
    );
    assert_eq!(out.frames[1].rect.x, 80);
}

#[test]
fn centring_a_short_line_moves_it_into_the_middle_of_the_measure() {
    let centred = |align| {
        let mut s = Scene::default();
        let t = s.push(Node::Text { runs: vec![run("ab")], align, lines: 0, leading: 0, fit: false });
        let root =
            s.push(Node::Block(Block { width: Px(100), children: vec![t], ..Block::default() }));
        s.set_root(root);
        layout(&s, Rect { x: 0, y: 0, w: 500, h: 500 }, &Fake)
    };
    // The paragraph takes the whole measure the column gave it — that is
    // what there is to be centred *in*, and a ragged frame would leave
    // alignment with nothing to say.
    let out = centred(Align::Center);
    assert_eq!(out.frames[1].rect.w, 100);
    assert_eq!(out.frames[1].lines[0].pieces[0].x, 42);
    let out = centred(Align::End);
    assert_eq!(out.frames[1].lines[0].pieces[0].x, 84);
    let out = centred(Align::Start);
    assert_eq!(out.frames[1].lines[0].pieces[0].x, 0);
}

/// A block, a nested block and a rect inside that: three levels, so an
/// offset composed with another can be told from one applied twice.
fn nested() -> (Scene, [NodeId; 4]) {
    let mut s = Scene::default();
    let dot = s.push(rect(Px(3), Px(3)));
    let inner = s.push(Node::Block(Block { pad: 2.into(), children: vec![dot], ..Block::default() }));
    let first = s.push(rect(Px(6), Px(6)));
    let root = s.push(Node::Block(Block {
        pad: 10.into(),
        gap: 4,
        children: vec![first, inner],
        ..Block::default()
    }));
    s.set_root(root);
    (s, [root, first, inner, dot])
}

#[test]
fn padding_and_gap_both_move_children_and_nesting_composes() {
    let (s, [root, ..]) = nested();
    let out = layout(&s, Rect { x: 0, y: 0, w: 500, h: 500 }, &Fake);
    let rects: Vec<Rect> = out.frames.iter().map(|f| f.rect).collect();
    assert_eq!(
        rects,
        vec![
            // The root: 10 of padding around a 6-wide column that is
            // 6 + 4 + 7 tall.
            Rect { x: 0, y: 0, w: 27, h: 37 },
            Rect { x: 10, y: 10, w: 6, h: 6 },
            // The gap pushes the nested block down past the first child,
            // and its own padding pushes its dot in again — one offset
            // composed with the other, not either applied twice.
            Rect { x: 10, y: 20, w: 7, h: 7 },
            Rect { x: 12, y: 22, w: 3, h: 3 },
        ]
    );
    assert_eq!(out.frames[0].node, root, "paint order is parents before children");
}

#[test]
fn rect_of_answers_for_a_node_nested_deep_in_the_tree() {
    let (s, [root, _, inner, dot]) = nested();
    let out = layout(&s, Rect { x: 0, y: 0, w: 500, h: 500 }, &Fake);
    assert_eq!(out.rect_of(root), Some(Rect { x: 0, y: 0, w: 27, h: 37 }));
    assert_eq!(out.rect_of(inner), Some(Rect { x: 10, y: 20, w: 7, h: 7 }));
    assert_eq!(out.rect_of(dot), Some(Rect { x: 12, y: 22, w: 3, h: 3 }));
    // A node that is not in this scene has no rect, which is what a mode
    // asking to scroll to a stale id has to be told.
    assert_eq!(out.rect_of(99), None);
}

/// A paragraph with a tagged word, inside a tagged block, inside an
/// untagged one — which is every case `hit` has to tell apart.
fn tagged_scene() -> (Scene, [NodeId; 3]) {
    let mut s = Scene::default();
    let t = s.push(text(vec![run("click "), tagged("here", 9)]));
    let inner = s.push(Node::Block(Block {
        pad: 5.into(),
        tag: Some(7),
        children: vec![t],
        ..Block::default()
    }));
    let root = s.push(Node::Block(Block {
        pad: 10.into(),
        width: Fill,
        height: Fill,
        children: vec![inner],
        ..Block::default()
    }));
    s.set_root(root);
    (s, [root, inner, t])
}

#[test]
fn hit_testing_finds_the_innermost_node() {
    let (s, [root, inner, t]) = tagged_scene();
    let out = layout(&s, Rect { x: 0, y: 0, w: 200, h: 200 }, &Fake);
    // The paragraph is at (15, 15) and ten characters wide.
    assert_eq!(under(&s, &out, 20, 20).map(|h| h.0), Some(t));
    // Inside the inner block but below its one line of prose.
    assert_eq!(under(&s, &out, 12, 34).map(|h| h.0), Some(inner));
    // In the root's own padding, outside everything it contains.
    assert_eq!(under(&s, &out, 2, 2).map(|h| h.0), Some(root));
    assert_eq!(under(&s, &out, 300, 2), None, "outside the scene is nothing at all");
}

#[test]
fn hit_testing_reports_the_nearest_enclosing_tag() {
    let (s, [root, inner, t]) = tagged_scene();
    let out = layout(&s, Rect { x: 0, y: 0, w: 200, h: 200 }, &Fake);
    // The untagged root has no tag to give.
    assert_eq!(under(&s, &out, 2, 2), Some((root, None)));
    // A click on the tagged block's own padding is a click on the block —
    // a figure with a caption is a box, and its margin is part of it.
    assert_eq!(under(&s, &out, 12, 34), Some((inner, Some(7))));
    // Everything inside it inherits the tag, including a paragraph that has
    // none of its own.
    assert_eq!(under(&s, &out, 20, 20), Some((t, Some(7))));
    // ...and a tagged run outranks it, which is the whole point of a link
    // inside a sentence. "click " is six characters, so 15 + 48 is where
    // the tagged word starts.
    assert_eq!(under(&s, &out, 65, 20), Some((t, Some(9))));
    assert_eq!(under(&s, &out, 62, 20), Some((t, Some(7))), "one pixel earlier is still prose");
}

/// Scrolling lays nothing out again: the frames stay, and the distance is added by
/// whoever paints them or asks what is under the pointer.
#[test]
fn a_scrolled_page_is_the_same_layout_looked_at_from_further_down() {
    let mut s = Scene::default();
    let a = s.push(rect(Px(10), Px(150)));
    let b = s.push(rect(Px(10), Px(150)));
    let root = s.push(Node::Block(Block { children: vec![a, b], ..Block::default() }));
    s.set_root(root);
    let view = Rect { x: 0, y: 100, w: 200, h: 200 };
    let out = layout(&s, view, &Fake);
    let stamp = s.stamp();
    assert_eq!(under(&s, &out, 5, 240).map(|h| h.0), Some(a));
    s.scroll = 40;
    assert_eq!((s.stamp(), layout(&s, view, &Fake)), (stamp, out.clone()));
    assert_eq!(under(&s, &out, 5, 240).map(|h| h.0), Some(b));
    assert_eq!(hit(&out, &s, view, 5, 90), None, "what has gone off the top is not under anything");
    assert_eq!(out.furthest(0), 100);
}

/// The number the scroll is clamped against, so it must not move when the
/// scroll does — otherwise the end of a document walks away as you approach
/// it.
#[test]
fn content_height_is_the_same_scrolled_or_not() {
    let mut s = Scene::default();
    let a = s.push(rect(Px(10), Px(30)));
    let b = s.push(rect(Px(10), Px(50)));
    let root = s.push(Node::Block(Block {
        children: vec![a, b],
        ..Block::default()
    }));
    s.set_root(root);
    let view = Rect { x: 0, y: 0, w: 200, h: 40 };
    let unscrolled = layout(&s, view, &Fake).content_height();
    assert_eq!(unscrolled, 80);
    s.scroll = 25;
    assert_eq!(layout(&s, view, &Fake).content_height(), unscrolled);
}

/// The blank line between two paragraphs of a listing. `docs/gui.org` says
/// a code block is one `text` node per line precisely because there are no
/// hard breaks — so if a whitespace-only line has no height, every blank
/// line in every listing closes up.
#[test]
fn a_paragraph_of_nothing_but_spaces_still_occupies_a_line() {
    let out = paragraph(vec![run("   ")], 400);
    assert_eq!(out.frames[0].lines.len(), 1);
    assert!(out.frames[0].lines[0].height > 0);
    assert!(out.frames[0].rect.h > 0, "and the frame has that height");
}

/// ...but a space that merely *trails* a word is still the space a break
/// ate, and must not buy a second line.
#[test]
fn a_space_after_the_last_word_does_not_add_a_line() {
    let out = paragraph(vec![run("hi ")], 400);
    assert_eq!(out.frames[0].lines.len(), 1);
}

#[test]
fn an_empty_scene_lays_out_to_nothing() {
    let out = layout(&Scene::default(), Rect { x: 0, y: 0, w: 100, h: 100 }, &Fake);
    assert!(out.frames.is_empty());
    assert_eq!(under(&Scene::default(), &out, 0, 0), None);
    assert_eq!(out.rect_of(0), None);
}

#[test]
fn a_zero_width_viewport_breaks_every_character_rather_than_hanging() {
    let runs = vec![run("abc")];
    let out = paragraph(runs.clone(), 0);
    // One character a line, because a line that already has something on it
    // is the only line a break is allowed to take a character off.
    assert_eq!(text_of(&runs, &out.frames[0].lines), vec!["a", "b", "c"]);
    // ...and a block in the same viewport divides no leftover by no
    // siblings.
    let out = stack(
        Block { width: Fill, height: Fill, ..Block::default() },
        vec![rect(Fill, Fill)],
        Rect { x: 0, y: 0, w: 0, h: 0 },
    );
    assert_eq!(out.frames[1].rect, Rect { x: 0, y: 0, w: 0, h: 0 });
}

/// A paragraph with *nothing in it* has no lines — which is why a deliberate
/// gap is a `Rect` and not an empty paragraph.
///
/// Whitespace is deliberately not in this list, though it was once: three
/// spaces are content, and a `text` node of three spaces is a line of three
/// spaces. See `a_paragraph_of_nothing_but_spaces_still_occupies_a_line` —
/// the blank line in a listing is written as exactly that node, and having
/// it measure zero closed up every code block that had one.
#[test]
fn a_paragraph_of_no_text_is_a_paragraph_of_no_lines() {
    for runs in [vec![], vec![run("")]] {
        let out = paragraph(runs, 100);
        assert!(out.frames[0].lines.is_empty());
        assert_eq!(out.frames[0].rect.h, 0);
    }
}

#[test]
fn a_cycle_in_the_arena_stops_instead_of_hanging() {
    let mut s = Scene::default();
    let a = s.push(Node::Block(Block { children: vec![1], ..Block::default() }));
    let b = s.push(Node::Block(Block { children: vec![a], ..Block::default() }));
    assert_eq!(b, 1, "the two blocks name each other");
    s.set_root(a);
    let out = layout(&s, Rect { x: 0, y: 0, w: 100, h: 100 }, &Fake);
    assert!(out.frames.len() <= MAX_DEPTH as usize + 1);
}

#[test]
fn a_child_naming_no_node_is_silently_nothing() {
    let out = stack(
        Block { gap: 4, ..Block::default() },
        vec![rect(Px(6), Px(6))],
        Rect { x: 0, y: 0, w: 100, h: 100 },
    );
    let mut s = Scene::default();
    let real = s.push(rect(Px(6), Px(6)));
    let root =
        s.push(Node::Block(Block { gap: 4, children: vec![real, 99], ..Block::default() }));
    s.set_root(root);
    let dangling = layout(&s, Rect { x: 0, y: 0, w: 100, h: 100 }, &Fake);
    // The missing child draws nothing but still takes its gap, so the two
    // walks agree about which child is which — and the height differs from
    // the one-child case by exactly that gap.
    assert_eq!(dangling.frames.len(), 2);
    assert_eq!(dangling.frames[0].rect.h, out.frames[0].rect.h + 4);
}

// --- what a page of an application asks for ----------------------------------

/// Blocks by name, so that a test can say which box it means.
struct Page(Scene);

impl Page {
    fn new() -> Page {
        Page(Scene::default())
    }

    fn block(&mut self, b: Block, children: Vec<NodeId>) -> NodeId {
        self.0.push(Node::Block(Block { children, ..b }))
    }

    /// A box of a stated size.
    fn sized(&mut self, w: Length, h: Length) -> NodeId {
        self.block(Block { width: w, height: h, ..Block::default() }, vec![])
    }

    fn lay(&mut self, root: NodeId, w: i32, h: i32) -> Layout {
        self.0.set_root(root);
        layout(&self.0, Rect { x: 0, y: 0, w, h }, &Fake)
    }
}

fn row_of(b: Block) -> Block {
    Block { dir: Dir::Row, ..b }
}

fn at(out: &Layout, id: NodeId) -> (i32, i32, i32, i32) {
    out.rect_of(id).map_or((-1, -1, -1, -1), |r| (r.x, r.y, r.w, r.h))
}

#[test]
fn room_left_over_is_shared_by_what_grows_up_to_its_limit() {
    let mut p = Page::new();
    let a = p.block(Block { width: Px(20), height: Px(5), grow: 1, ..Block::default() }, vec![]);
    let b = p.block(Block { width: Px(20), height: Px(5), grow: 3, ..Block::default() }, vec![]);
    let c = p.block(Block { width: Fill, max: (30, 0), height: Px(5), ..Block::default() }, vec![]);
    let root = p.block(row_of(Block { width: Fill, ..Block::default() }), vec![a, b, c]);
    let out = p.lay(root, 150, 100);
    // 110 left over in five shares; `c` stops at 30 of them, and the 80 there are
    // then go one to three.
    let widths = [a, b, c].map(|id| at(&out, id).2);
    assert_eq!(widths.iter().sum::<i32>(), 150, "nothing of the row is lost");
    assert!(widths[2] <= 30 && widths[1] > 2 * widths[0], "{widths:?}");
}

#[test]
fn a_title_gives_way_to_the_buttons_beside_it_and_ends_in_an_ellipsis() {
    let mut p = Page::new();
    let title = p.0.push(Node::Text { runs: vec![run("a very long title indeed")], align: Align::Start, lines: 1, leading: 0, fit: false });
    let button = p.sized(Px(40), Px(20));
    let root = p.block(row_of(Block { width: Fill, gap: 8, ..Block::default() }), vec![title, button]);
    let out = p.lay(root, 120, 50);
    assert_eq!(at(&out, button), (80, 0, 40, 20), "the button is all there");
    let line = &out.frames.iter().find(|f| f.node == title).expect("the title").lines[0];
    let last = line.pieces.last().expect("a word");
    assert_eq!((last.end, line.more), (8, 8), "eight letters and an ellipsis in 72 pixels");
    // With room for all of it there is nothing to cut.
    assert_eq!(p.lay(root, 400, 50).frames[1].lines[0].more, 0);
    // And so does one in a row that is only as wide as what is in it, which is then no
    // wider than the page: the tabs of a narrow window.
    let button = p.sized(Px(40), Px(20));
    let tabs = p.block(row_of(Block { gap: 8, ..Block::default() }), vec![title, button]);
    let page = p.block(Block::default(), vec![tabs]);
    assert_eq!(at(&p.lay(page, 120, 50), button), (80, 0, 40, 20));
}

#[test]
fn a_row_that_wraps_puts_the_gap_between_its_lines_too() {
    let mut p = Page::new();
    let kids: Vec<NodeId> = (0..5).map(|_| p.sized(Px(30), Px(10))).collect();
    let chips = p.block(row_of(Block { wrap: true, gap: 5, width: Fill, ..Block::default() }), kids.clone());
    let below = p.sized(Px(1), Px(1));
    let root = p.block(Block::default(), vec![chips, below]);
    let out = p.lay(root, 100, 100);
    assert_eq!(at(&out, kids[2]), (70, 0, 30, 10));
    assert_eq!(at(&out, kids[3]), (0, 15, 30, 10));
    assert_eq!(at(&out, below).1, 25, "and the row is as tall as its lines");
}

#[test]
fn slack_goes_where_justify_says_and_stretch_makes_cards_of_one_height() {
    let mut p = Page::new();
    let (a, b) = (p.sized(Px(10), Auto), p.sized(Px(10), Px(40)));
    let bar = Block { width: Fill, align: Align::Stretch, justify: Justify::Between, ..Block::default() };
    let root = p.block(row_of(bar), vec![a, b]);
    let out = p.lay(root, 100, 100);
    assert_eq!((at(&out, a), at(&out, b)), ((0, 0, 10, 40), (90, 0, 10, 40)));
}

#[test]
fn a_badge_is_placed_over_its_parent_and_takes_no_room_in_it() {
    let mut p = Page::new();
    let words = p.sized(Px(50), Px(20));
    let corner = Block { width: Px(6), height: Px(6), place: Some([Some(2), Some(3), None, None]), ..Block::default() };
    let badge = p.block(corner, vec![]);
    let cover = p.block(Block { place: Some([Some(0); 4]), ..Block::default() }, vec![]);
    let root = p.block(Block { pad: 10.into(), ..Block::default() }, vec![badge, cover, words]);
    let out = p.lay(root, 500, 500);
    assert_eq!(at(&out, root), (0, 0, 70, 40));
    assert_eq!(at(&out, badge), (61, 2, 6, 6));
    assert_eq!(at(&out, cover), (0, 0, 70, 40));
    let last: Vec<NodeId> = out.frames.iter().rev().take(2).map(|f| f.node).collect();
    assert_eq!(last, [cover, badge], "painted over what is in the flow");
}

#[test]
fn a_column_is_left_out_of_a_window_too_narrow_for_it() {
    let mut p = Page::new();
    let main = p.sized(Fill, Px(10));
    let tags = p.block(Block { width: Px(40), height: Px(10), above: 100, ..Block::default() }, vec![]);
    let root = p.block(row_of(Block { width: Fill, gap: 10, ..Block::default() }), vec![main, tags]);
    assert_eq!(at(&p.lay(root, 200, 50), main).2, 150);
    let narrow = p.lay(root, 99, 50);
    assert_eq!((at(&narrow, main).2, narrow.rect_of(tags)), (99, None));
}

/// The header of a page: over what scrolls, and never under it.
#[test]
fn a_part_of_a_page_scrolls_and_the_rest_stays() {
    let mut p = Page::new();
    let head = p.sized(Fill, Px(20));
    let rows: Vec<NodeId> = (0..10).map(|_| p.sized(Fill, Px(30))).collect();
    let body = Block { width: Fill, height: Fill, scroll: true, ..Block::default() };
    let body = p.block(body, rows.clone());
    let root = p.block(Block { width: Fill, height: Fill, ..Block::default() }, vec![head, body]);
    let out = p.lay(root, 100, 120);
    assert_eq!(out.regions, [Region { view: Rect { x: 0, y: 20, w: 100, h: 100 }, parent: None, height: 300, stick: false }]);
    assert_eq!(out.furthest(0), 200);
    p.0.scroll = 45;
    assert_eq!(under(&p.0, &out, 5, 25).map(|h| h.0), Some(rows[1]));
    assert_eq!(under(&p.0, &out, 5, 10).map(|h| h.0), Some(head), "rows that went under it are not there");
}

// --- lists -------------------------------------------------------------------

/// A page of a filter and a list under it.
fn listing(table: &str) -> (Page, NodeId) {
    let mut p = Page::new();
    let cell = |col| Run::Cell { col, style: Style::default(), when: vec![], around: None };
    let title = p.0.push(Node::Text { runs: vec![cell(1)], align: Align::Start, lines: 1, leading: 0, fit: false });
    let known = Run::Icon { path: "x.svg".into(), style: Style::default(), spin: false, tag: None };
    let state = Run::Cell { col: 2, style: Style::default(), when: vec![("done".into(), known)], around: None };
    let state = p.0.push(text(vec![state]));
    let template = p.block(row_of(Block { width: Fill, ..Block::default() }), vec![title, state]);
    let list = List {
        table: 1,
        rows: Rows::new(table.into()).into(),
        shown: [].into(),
        template,
        height: 4,
        search: vec![0, 1],
        keep: vec![],
        tag: Some(5),
    };
    let list = p.0.push(Node::List(list));
    let body = Block { width: Fill, height: Fill, scroll: true, ..Block::default() };
    let root = p.block(body, vec![list]);
    p.0.set_root(root);
    p.0.set_field(Field { placeholder: "Search".into(), ..Field::default() });
    (p, list)
}

const TABLE: &str = "1\tTwo Sum\tdone\n15\tThree Sum\t\n2\tAdd Two Numbers\t\n70\tClimbing Stairs\tdone\n";

#[test]
fn a_table_is_cells_by_row_and_column_and_nothing_where_there_is_none() {
    let rows = Rows::new("a\tb\tc\nd\n\t\tz\n".into());
    let read = |r| [0, 1, 2].map(|c| rows.cell(r, c).to_string());
    assert_eq!((read(0), read(1)), (["a", "b", "c"].map(String::from), ["d", "", ""].map(String::from)));
    assert_eq!((read(2), read(9)), (["", "", "z"].map(String::from), ["", "", ""].map(String::from)));
    assert_eq!(rows.len(), 3);
    assert_eq!((Rows::new(String::new()).len(), rows.cell(0, 7)), (0, ""));
}

#[test]
fn a_filter_puts_first_what_begins_with_the_words() {
    let rows = Rows::new(TABLE.into());
    let ids = |words: &str, keep: &[(u16, Vec<String>)]| -> Vec<String> {
        rows.filter(words, &[0, 1], keep).iter().map(|&r| rows.cell(r as usize, 0).into()).collect()
    };
    assert_eq!(ids("", &[]), ["1", "15", "2", "70"], "in the table's order, with nothing typed");
    assert_eq!(ids("two", &[]), ["1", "2"]);
    assert_eq!(ids("sum t", &[]), ["1", "15"], "every word, in any order");
    assert_eq!(ids("1", &[]), ["1", "15"], "by number");
    assert_eq!(ids("", &[(2, vec!["done".into()])]), ["1", "70"]);
    assert!(ids("zebra", &[]).is_empty());
    // A cell with several values in it, which are not searched for but are.
    let tags = Rows::new("1\tArray, Hash Table\n2\tHash\n3\tArray\n".into());
    assert_eq!(tags.filter("", &[], &[(1, vec!["Hash Table".into()])]), [0]);
    assert_eq!(tags.filter("", &[], &[(1, vec!["Array".into()])]), [0, 2]);
}

/// What a page says when nothing is left has no room while something is.
#[test]
fn a_list_with_no_rows_left_makes_room_for_saying_so() {
    let (mut p, list) = listing(TABLE);
    let nothing = p.0.push(Node::Rect { w: Length::Fill, h: Length::Px(40), fill: None });
    let said = p.0.push(Node::Block(Block { empty: true, children: vec![nothing], ..Block::default() }));
    let root = p.0.push(Node::Block(Block { width: Length::Fill, children: vec![list, said], ..Block::default() }));
    p.0.set_root(root);
    let screen = Rect { x: 0, y: 0, w: 200, h: 200 };
    assert!(layout(&p.0, screen, &Fake).rect_of(nothing).is_none());
    p.0.type_in(|f| f.text = "zebra".into());
    assert_eq!(layout(&p.0, screen, &Fake).rect_of(nothing).map(|r| (r.y, r.h)), Some((0, 40)));
}

#[test]
fn a_list_is_one_box_and_a_row_of_it_is_laid_out_when_asked_for() {
    let (mut p, list) = listing(TABLE);
    let out = layout(&p.0, Rect { x: 0, y: 0, w: 200, h: 50 }, &Fake);
    // A line of sixteen and four of air, four times.
    assert_eq!((at(&out, list), out.furthest(0)), ((0, 0, 200, 80), 30));
    p.0.scroll = 30;
    assert_eq!(hit(&out, &p.0, Rect { x: 0, y: 0, w: 100, h: 100 }, 5, 0), Some(Hit { node: list, tag: Some(5), row: Some(1) }));
    let Some(Node::List(l)) = p.0.node(list) else { panic!("no list") };
    let one = row(&p.0, l, l.shown[0], 200, 20, &Fake);
    let runs = |n: usize| one.frames[n].runs.clone().expect("a cell");
    assert!(matches!(&runs(1)[0], Run::Text { text, .. } if text == "Two Sum"));
    assert!(matches!(&runs(2)[0], Run::Icon { .. }), "a value the template has a picture for");
}

/// A letter typed is the rows it leaves, chosen from the first, and what the row the
/// keyboard is on says is its number in the table and not on the screen.
#[test]
fn typing_filters_the_list_and_the_keyboard_goes_through_what_is_left() {
    let (mut p, list) = listing(TABLE);
    p.0.select(3);
    p.0.type_in(|f| f.text = "two".into());
    assert_eq!((p.0.tally(), p.0.selected), (2, Some(0)));
    p.0.select(1);
    assert_eq!((p.0.item(1), p.0.says(1)), (Some((list, 1)), Some((5, Some(2)))));
    p.0.select(99);
    assert_eq!(p.0.selected, Some(1), "it stops at the last");
    let out = layout(&p.0, Rect { x: 0, y: 0, w: 200, h: 30 }, &Fake);
    assert_eq!(out.reveal(&p.0, 0), Some((0, 10)), "the second row's foot is at the window's");
}

/// Something that arrives while a page is being read builds it again, and the reader
/// stays where they were.
#[test]
fn a_new_page_takes_over_the_place_and_what_was_typed() {
    let (mut old, _) = listing(TABLE);
    old.0.type_in(|f| (f.text, f.active) = ("sum".into(), true));
    old.0.select(1);
    old.0.scroll = 7;
    let (mut new, _) = listing(TABLE);
    new.0.take_over(old.0);
    let field = new.0.field().expect("a field");
    assert_eq!((field.text.as_str(), field.active), ("sum", true));
    assert_eq!((new.0.scroll, new.0.selected, new.0.tally()), (7, Some(1), 2));
}

// --- words with something behind them ----------------------------------------

#[test]
fn a_chip_is_wider_than_its_words_and_never_broken() {
    let chip = Style { ground: Ground::Chip, ..Style::default() };
    let runs = [run("a "), Run::Text { text: "two words".into(), style: chip, tag: None }];
    // Two of eight, nine of eight, and seven on each side.
    let lines = wrap(&runs, 200, &Fake);
    let p = lines[0].pieces[1];
    assert_eq!((p.x, p.width, p.pad), (16, 86, (7, 7)));
    assert_eq!(lines[0].height, 20, "and stands two clear above and below");
    let narrow = wrap(&runs, 90, &Fake);
    assert_eq!(narrow.len(), 2);
    assert_eq!(narrow[1].pieces[0].end, 9, "whole, on a line of its own");
}

#[test]
fn the_cap_of_a_narrow_key_is_as_wide_as_it_is_tall() {
    struct Narrow;
    impl Measure for Narrow {
        fn advance(&self, text: &str, _: Style) -> f32 {
            text.len() as f32 * 4.0
        }
        fn line(&self, _: Style) -> (i32, i32) {
            (16, 12)
        }
    }
    let cap = |key: &str| {
        let runs = [Run::Text { text: key.into(), style: Style { ground: Ground::Key, ..Style::default() }, tag: None }];
        let line = &wrap(&runs, 200, &Narrow)[0];
        (line.pieces[0].width, line.pieces[0].pad, line.height)
    };
    // Four, and the five each side that a name has, would be a sliver.
    assert_eq!(cap("/"), (18, (7, 7), 18));
    assert_eq!(cap("C-c"), (22, (5, 5), 18));
}

#[test]
fn a_long_listing_costs_its_nodes_and_not_its_depth() {
    // Twenty blocks around one another, each asking about all it contains, was a
    // million questions of the font.
    use std::cell::Cell;
    struct Counting(Cell<usize>);
    impl Measure for Counting {
        fn advance(&self, text: &str, _: Style) -> f32 {
            self.0.set(self.0.get() + 1);
            text.len() as f32 * 8.0
        }
        fn line(&self, _: Style) -> (i32, i32) {
            (16, 12)
        }
    }
    let mut p = Page::new();
    let mut id = p.0.push(text(vec![run("word")]));
    for _ in 0..20 {
        id = p.block(row_of(Block { width: Fill, ..Block::default() }), vec![id]);
    }
    p.0.set_root(id);
    let asked = Counting(Cell::new(0));
    layout(&p.0, Rect { x: 0, y: 0, w: 100, h: 100 }, &asked);
    assert!(asked.0.get() < 10, "{} measurements of one word", asked.0.get());
}

/// A page that scrolls as a whole goes on under the margins it was laid out inside,
/// up to the edge of its window, and can be clicked there; a part of one stops where
/// it does.
#[test]
fn a_page_scrolls_under_its_margins_and_a_part_of_one_does_not() {
    for whole in [true, false] {
        let mut p = Page::new();
        let rows: Vec<NodeId> = (0..10).map(|_| p.sized(Fill, Px(30))).collect();
        let body = Block { width: Fill, height: if whole { Length::Auto } else { Fill }, scroll: !whole, ..Block::default() };
        let root = p.block(body, rows.clone());
        p.0.set_root(root);
        p.0.scroll = 30;
        let out = layout(&p.0, Rect { x: 40, y: 20, w: 100, h: 100 }, &Fake);
        let window = Rect { x: 0, y: 0, w: 180, h: 130 };
        let view = out.view(Some(0), window, &|_| 30);
        assert_eq!(view, if whole { window } else { Rect { x: 40, y: 20, w: 100, h: 100 } });
        // The first row, ten pixels of it in the margin.
        assert_eq!(under(&p.0, &out, 50, 12).map(|h| h.0), whole.then_some(rows[0]));
    }
}

/// A label in a column that centres what is in it is centred with it, as a page of the
/// web would. In a document a paragraph has the whole measure whatever its parent does.
#[test]
fn a_label_is_centred_with_what_is_round_it() {
    for (app, x) in [(true, 84), (false, 0)] {
        let mut scene = Scene::default();
        scene.set_app(app);
        let words = Run::Text { text: "abcd".into(), style: Style::default(), tag: None };
        let label = scene.push(Node::Text { runs: vec![words], align: Align::Start, lines: 0, leading: 0, fit: false });
        let root = scene.push(Node::Block(Block { width: Length::Fill, align: Align::Center, children: vec![label], ..Block::default() }));
        scene.set_root(root);
        let at = layout(&scene, Rect { x: 0, y: 0, w: 200, h: 100 }, &Fake).rect_of(label).unwrap();
        assert_eq!(at.x, x, "{at:?}");
    }
}

// --- what a page to read is made of ------------------------------------------

/// The column of short things is as wide as they are, and the one of sentences has the
/// rest; both are as wide as they like where there is room for that.
#[test]
fn a_tables_short_column_is_never_squeezed_by_a_long_one() {
    use crate::layout::column_widths;
    assert_eq!(column_widths(&[80, 200], &[20, 40], 400), [80, 200]);
    assert_eq!(column_widths(&[80, 900], &[20, 40], 400), [80, 320]);
    assert_eq!(column_widths(&[300, 900], &[20, 40], 400), [100, 300]);
    // No narrower than its longest word, up to an even share.
    assert_eq!(column_widths(&[300, 2700], &[90, 40], 400), [90, 310]);
    assert_eq!(column_widths(&[300, 2700], &[290, 290], 400), [200, 200]);

    let mut s = Scene::default();
    let mut rows = Vec::new();
    for (key, does) in [("ab", "one two three four five"), ("abcd", "six")] {
        let cells = [key, does].map(|t| s.push(text(vec![run(t)]))).to_vec();
        rows.push(s.push(Node::Block(Block { dir: Dir::Row, gap: 8, children: cells, ..Block::default() })));
    }
    let root = s.push(Node::Block(Block { table: true, width: Pct(100), children: rows, ..Block::default() }));
    s.set_root(root);
    let out = layout(&s, Rect { x: 0, y: 0, w: 140, h: 1000 }, &Fake);
    let cells: Vec<Rect> = out.frames.iter().filter(|f| !f.lines.is_empty()).map(|f| f.rect).collect();
    assert_eq!(cells.iter().map(|r| (r.x, r.w)).collect::<Vec<_>>(), [(0, 32), (40, 100), (0, 32), (40, 100)]);
    assert_eq!(cells[2].y, cells[1].h, "the second row is under all of the first");
    assert_eq!(cells[1].h, 48, "twelve characters to a line: one two, three four, five");
}

/// A heading is set smaller before a word of it is broken, and a word that has to be
/// is broken after a slash and not wherever the edge is.
#[test]
fn a_long_word_is_made_to_fit_and_else_broken_where_it_joins() {
    let of = |words: &str, fit: bool, w: i32| {
        let mut s = Scene::default();
        let id = s.push(Node::Text { runs: vec![sized(words, 100)], align: Align::Start, lines: 0, leading: 0, fit });
        s.set_root(id);
        let out = layout(&s, Rect { x: 0, y: 0, w, h: 1000 }, &Fake);
        let f = &out.frames[0];
        let runs = f.runs.clone().unwrap_or_else(|| vec![sized(words, 100)]);
        (runs[0].style().unwrap().size, text_of(&runs, &f.lines))
    };
    assert_eq!(of("Language servers", true, 64), (100, vec!["Language".into(), "servers".into()]));
    assert_eq!(of("Language servers", true, 48), (70, vec!["Language".into(), "servers".into()]));
    assert_eq!(of("Language servers", false, 48).1, ["Langua", "ge", "server", "s"]);
    assert_eq!(of("runtime/modes/pdf", false, 80).1, ["runtime/", "modes/pdf"]);
    assert_eq!(of("aaaaaaaaaaaa/bb", false, 80).1, ["aaaaaaaaaa", "aa/bb"]);
}

/// A conversation is at its end until the reader goes up it, and again once the reader
/// has come back down.
#[test]
fn what_stays_at_its_end_does_until_it_is_scrolled() {
    let page = |lines: i32| {
        let mut s = Scene::default();
        let long = s.push(rect(Px(10), Px(lines)));
        let root = s.push(Node::Block(Block { scroll: true, stick: true, height: Fill, children: vec![long], ..Block::default() }));
        s.set_root(root);
        s
    };
    let lay = |s: &Scene| layout(s, Rect { x: 0, y: 0, w: 100, h: 100 }, &Fake);
    // What the app does before each frame, and then another page.
    let settle = |s: &mut Scene| {
        let out = lay(s);
        let at = out.scrolled(s, 0);
        s.rest(0, at, at == out.furthest(0));
        at
    };
    let next = |old: Scene, lines: i32| {
        let mut s = page(lines);
        s.take_over(old);
        s
    };
    let mut s = page(50);
    assert_eq!(settle(&mut s), 0);
    s = next(s, 300);
    assert_eq!(lay(&s).scrolled(&s, 0), 200, "whether or not anybody has settled it");
    assert_eq!(settle(&mut s), 200);
    s.scroll -= 50;
    s = next(s, 400);
    assert_eq!(settle(&mut s), 150, "the reader is reading");
    s.scroll = 10_000;
    assert_eq!(settle(&mut s), 300);
    s = next(s, 500);
    assert_eq!(settle(&mut s), 400);
}

/// A part of a page is gone to by its name, and is the one being read from when it
/// has reached the upper part of the window until the next one has.
#[test]
fn a_part_of_a_page_has_a_name_to_go_to_it_by() {
    let mut s = Scene::default();
    let mut kids = Vec::new();
    for name in ["one", "two", "three"] {
        let inside = s.push(rect(Px(10), Px(200)));
        kids.push(s.push(Node::Block(Block { name: Some(name.into()), children: vec![inside], ..Block::default() })));
    }
    let root = s.push(Node::Block(Block { scroll: true, height: Fill, children: kids, ..Block::default() }));
    s.set_root(root);
    let out = layout(&s, Rect { x: 0, y: 0, w: 100, h: 120 }, &Fake);
    assert_eq!(out.bring(&s, "two", 10), Some((0, 190)));
    assert_eq!(out.bring(&s, "three", 0), Some((0, 400)));
    assert_eq!(out.bring(&s, "four", 0), None);
    let mut read = |at: i32| {
        s.scroll = at;
        out.reading(&s).map(|n| n.to_string()).unwrap()
    };
    assert_eq!([0, 150, 170, 480].map(&mut read), ["one", "one", "two", "three"]);
}

/// A list of contents beside an article has the one it is of in sight, and is otherwise
/// left where the reader has it.
#[test]
fn a_part_of_a_list_beside_the_page_is_only_brought_into_sight() {
    let mut s = Scene::default();
    let article = s.push(rect(Px(10), Px(500)));
    let article = s.push(Node::Block(Block { scroll: true, height: Fill, children: vec![article], ..Block::default() }));
    let topics: Vec<_> = (0..20)
        .map(|n| {
            let words = s.push(rect(Px(10), Px(20)));
            s.push(Node::Block(Block { name: Some(format!("topic {n}").into()), children: vec![words], ..Block::default() }))
        })
        .collect();
    let list = s.push(Node::Block(Block { scroll: true, height: Fill, children: topics, ..Block::default() }));
    let root = s.push(Node::Block(Block { dir: Dir::Row, height: Fill, children: vec![article, list], ..Block::default() }));
    s.set_root(root);
    let out = layout(&s, Rect { x: 0, y: 0, w: 100, h: 100 }, &Fake);
    assert_eq!(out.bring(&s, "topic 3", 5), Some((1, 0)), "it is in sight");
    assert_eq!(out.bring(&s, "topic 9", 5), Some((1, 105)), "the last that can be");
    s.scroll_to(1, 300);
    assert_eq!(out.bring(&s, "topic 9", 5), Some((1, 175)), "the first");
    assert_eq!(out.reading(&s), None, "nor is it what is being read");
}

/// In a row the other way round the first child, which is the first region and so the
/// one the keys scroll, is at the right.
#[test]
fn a_row_the_other_way_round_begins_at_its_right() {
    let kids = vec![rect(Fill, Px(10)), rect(Px(30), Px(10))];
    let out = stack(Block { dir: Dir::Row, reverse: true, width: Px(100), ..Block::default() }, kids, Rect { x: 0, y: 0, w: 100, h: 50 });
    assert_eq!(out.frames[1..].iter().map(|f| (f.rect.x, f.rect.w)).collect::<Vec<_>>(), [(30, 70), (0, 30)]);
}

/// A search shows the part of a text it found the words in, with them marked.
#[test]
fn an_excerpt_is_the_part_of_a_text_with_the_words_in_it() {
    use crate::wrap::excerpt;
    let of = |text: &str, words: &str| {
        let mut out = Vec::new();
        excerpt(text, words, Style::default(), 7, &mut out);
        out.iter().map(|r| match r {
            Run::Text { text, style, .. } if style.face == Some(7) => format!("[{text}]"),
            Run::Text { text, .. } => text.clone(),
            _ => unreachable!(),
        }).collect::<String>()
    };
    assert_eq!(of("Press Dired, then dired", "dired"), "Press [Dired], then [dired]");
    assert_eq!(of("nothing of it", "zebra"), "nothing of it");
    assert_eq!(of("nothing of it", ""), "nothing of it");
    let long = format!("{} the key İs here", "word ".repeat(40));
    let out = of(&long, "key");
    assert!(out.starts_with("\u{2026}word") && out.ends_with("the [key] İs here"), "{out}");
}

/// The input of a chat is as tall as the font says the text in it is.
#[test]
fn a_text_area_is_as_wide_as_its_box_and_as_tall_as_its_text() {
    let mut s = Scene::default();
    let area = s.push(Node::TextArea { least: 3, most: 8, hint: "".into() });
    let root = s.push(Node::Block(Block { width: Pct(100), pad: 5.into(), children: vec![area], ..Block::default() }));
    s.set_root(root);
    let out = layout(&s, Rect { x: 0, y: 0, w: 100, h: 50 }, &Fake);
    assert_eq!((s.area(), out.area(&s)), (Some(area), Some(Rect { x: 5, y: 5, w: 90, h: 48 })));
}
