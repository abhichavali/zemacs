//! What of a modeline fits, and where each part of it goes: the arithmetic, with
//! no window, that the drawing and the pointer both work from.
//!
//! The templates are written with blanks between the segments, because the strip
//! used to be a row of cells and a blank was the only way to say "apart". They still
//! say it, and nothing else: what is drawn is measured, the blanks at a segment's
//! ends are taken off it, and how many there were between two of them decides which
//! of three things they are to each other. None, and the second goes on where the
//! first ended. One, and they are a word apart, in one block: a file's name and the
//! dot that says it is not saved. Two or more, and they are different matters.
//!
//! A message is no part of either group. It is put into what they leave between them
//! once they are in their places ([`say`]), and so it cannot move one of them.

use super::*;

/// A segment of the strip, measured, and after [`lay_strip`] placed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece<'a> {
    pub template: &'a str,
    /// What it says, with no blanks at its ends.
    pub text: String,
    /// The file of an icon in front of that, or with none of it.
    pub icon: Option<std::sync::Arc<str>>,
    /// Which of its buffer's facts it is, when it is one.
    pub fact: Option<usize>,
    pub face: Option<HlKind>,
    pub bold: bool,
    pub filled: bool,
    /// Blanks it brought: before it and after it.
    pub before: usize,
    pub after: usize,
    /// How wide it is, and the least it may be cut to. Equal for a part that is no
    /// use by halves.
    pub w: i32,
    pub least: i32,
    /// How wide it was measured to be, whatever `w` is cut to.
    pub full: i32,
    pub x: i32,
}

/// Parts that are one thing: they share a pill, a well or a slanted block, in the
/// looks that have those.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Block {
    pub x: i32,
    pub w: i32,
    pub parts: std::ops::Range<usize>,
    /// Of the right group.
    pub right: bool,
}

/// The gaps of a style, in pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gaps {
    /// Between two parts of one block.
    pub word: i32,
    /// Between two blocks.
    pub block: i32,
    /// Between a block's ends and its words, and the same for a filled one.
    pub pad: i32,
    pub chip: i32,
}

impl<'a> Piece<'a> {
    /// `None` for a segment that is nothing but blanks, which is a gap.
    pub(crate) fn new(template: &'a str, seg: &modeline::Segment) -> Option<Self> {
        let text = seg.text.trim();
        let blanks = |s: &str| s.chars().count();
        (!text.is_empty() || seg.icon.is_some()).then(|| Piece {
            template,
            icon: seg.icon.clone(),
            fact: seg.fact,
            before: blanks(&seg.text) - blanks(seg.text.trim_start()),
            after: blanks(&seg.text) - blanks(seg.text.trim_end()),
            text: text.to_string(),
            face: seg.face,
            bold: seg.bold,
            filled: seg.filled,
            w: 0,
            least: 0,
            full: 0,
            x: 0,
        })
    }

    pub(crate) fn is(&self, code: char) -> bool {
        codes(self.template).any(|c| c == code)
    }
}

/// The `%` codes a template asks for.
pub(crate) fn codes(template: &str) -> impl Iterator<Item = char> + '_ {
    let mut chars = template.chars();
    std::iter::from_fn(move || {
        while let Some(c) = chars.next() {
            if c == '%' {
                match chars.next() {
                    Some('%') => {}
                    code => return code,
                }
            }
        }
        None
    })
}

/// How much a part is missed, by the best of its codes: the lowest is the first to
/// go when a window is too narrow. What a file is called and what the next key will
/// do go last, and what has never changed anybody's mind goes first.
fn worth(template: &str) -> u8 {
    codes(template)
        .map(|c| match c {
            'b' | 'f' => 12,
            'm' => 11,
            '+' | 'q' => 10,
            'k' => 9,
            'l' | 'c' => 8,
            's' => 7,
            'r' | 'i' => 6,
            'M' => 5,
            'B' => 4,
            'p' | 'N' | 'L' => 3,
            'n' => 2,
            // Where a file is fills what nothing else wants.
            'd' => 0,
            _ => 1,
        })
        .max()
        .unwrap_or(1)
}

/// The segments of one side as parts, each measured by `measure`, which answers its
/// width and the least it may be cut to.
pub(crate) fn parts<'a>(
    side: &[(&'a str, modeline::Segment)],
    mut measure: impl FnMut(&Piece) -> (i32, i32),
) -> Vec<Piece<'a>> {
    let mut out: Vec<Piece> = Vec::new();
    let mut blanks = 0;
    for (template, seg) in side {
        match Piece::new(template, seg) {
            Some(mut p) => {
                p.before += std::mem::take(&mut blanks);
                (p.w, p.least) = measure(&p);
                p.full = p.w;
                out.push(p);
            }
            // One that is only blanks is more of the gap it is in.
            None => match out.last_mut() {
                Some(last) => last.after += seg.text.chars().count(),
                None => blanks += seg.text.chars().count(),
            },
        }
    }
    out
}

/// Whether two parts that follow each other are in one block.
fn joined(a: &Piece, b: &Piece) -> bool {
    a.after + b.before < 2 && !a.filled && !b.filled
}

/// The gap in front of `b`, and the room `parts` take with it.
fn between(a: &Piece, b: &Piece, g: Gaps) -> i32 {
    match (joined(a, b), a.after + b.before) {
        (true, 0) => 0,
        (true, _) => g.word,
        (false, _) => ends(a, g) + g.block + ends(b, g),
    }
}

fn ends(p: &Piece, g: Gaps) -> i32 {
    if p.filled { g.chip } else { g.pad }
}

/// How wide a side is when each of its parts is as wide as `w` says.
fn width(side: &[Piece], g: Gaps, w: impl Fn(&Piece) -> i32) -> i32 {
    let (Some(first), Some(last)) = (side.first(), side.last()) else { return 0 };
    let gaps: i32 = side.windows(2).map(|p| between(&p[0], &p[1], g)).sum();
    ends(first, g) + side.iter().map(w).sum::<i32>() + gaps + ends(last, g)
}

/// The parts of `side` whose turn has come, which are the ones `kept` says. The
/// blanks of one that is out stay, or what it stood between would run together.
fn those<'a>(side: &[Piece<'a>], kept: &[bool]) -> Vec<Piece<'a>> {
    let mut blanks = 0;
    let mut out = Vec::new();
    for (p, &kept) in side.iter().zip(kept) {
        if kept {
            out.push(Piece { before: p.before.max(std::mem::take(&mut blanks)), ..p.clone() });
        } else {
            blanks = blanks.max(p.before);
        }
    }
    out
}

/// The parts of both sides there is room for, let in one at a time by how much each
/// is missed.
fn let_in<'a>(
    left: Vec<Piece<'a>>,
    right: Vec<Piece<'a>>,
    room: i32,
    least: impl Fn(&[Piece], &[Piece]) -> i32,
) -> (Vec<Piece<'a>>, Vec<Piece<'a>>) {
    let split = left.len();
    let mut kept = vec![false; split + right.len()];
    // Of two missed as much, the one nearer its end of the strip.
    let mut turns: Vec<usize> = (0..split).chain((split..kept.len()).rev()).collect();
    turns.sort_by_key(|&i| std::cmp::Reverse(worth(left.iter().chain(&right).nth(i).map_or("", |p| p.template))));
    let sides = |kept: &[bool]| (those(&left, &kept[..split]), those(&right, &kept[split..]));
    for (nth, i) in turns.into_iter().enumerate() {
        kept[i] = true;
        let (l, r) = sides(&kept);
        // The first stays whatever it takes: a strip that says nothing is no strip.
        kept[i] = nth == 0 || least(&l, &r) <= room;
    }
    sides(&kept)
}

/// Put both sides into `room` pixels, from 0: which of them stay, how wide each is
/// and where it goes.
///
/// A part that does not fit is out whole, since half a percentage is worse than none.
/// They are let in by how much each is missed, so what goes first is what is missed
/// least, and one that is out for its size leaves its room to the ones after it. Two
/// sorts can be cut instead: a name, and a message, which has what the others leave.
pub(crate) fn lay_strip<'a>(
    left: Vec<Piece<'a>>,
    right: Vec<Piece<'a>>,
    room: i32,
    g: Gaps,
) -> (Vec<Piece<'a>>, Vec<Block>) {
    let middle = |l: &[Piece], r: &[Piece]| if l.is_empty() || r.is_empty() { 0 } else { g.block };
    let least = |l: &[Piece], r: &[Piece]| width(l, g, |p| p.least) + width(r, g, |p| p.least) + middle(l, r);
    // All of it, in nearly every window there is: asked first, since this is every
    // frame.
    let (mut left, mut right) = match least(&left, &right) <= room {
        true => (left, right),
        false => let_in(left, right, room, least),
    };
    let mut spare = (room - least(&left, &right)).max(0);
    // The name first: a message is read once, and the rest of it is a click away.
    let mut by_worth: Vec<&mut Piece> = left.iter_mut().chain(right.iter_mut()).collect();
    by_worth.sort_by_key(|p| std::cmp::Reverse(worth(p.template)));
    for p in by_worth {
        let more = (p.w - p.least).min(spare);
        spare -= more;
        p.w = (p.least + more).min(room);
    }

    let from = room - width(&right, g, |p| p.w);
    let split = left.len();
    let mut blocks = Vec::new();
    for (side, at, base, on_right) in [(&mut left, 0, 0, false), (&mut right, from, split, true)] {
        let mut x = at;
        for i in 0..side.len() {
            let gap = if i == 0 { ends(&side[0], g) } else { between(&side[i - 1], &side[i], g) };
            x += gap;
            side[i].x = x;
            let end = x + side[i].w + ends(&side[i], g);
            if i > 0 && joined(&side[i - 1], &side[i]) {
                let b: &mut Block = blocks.last_mut().expect("the part before is in one");
                b.parts.end = base + i + 1;
                b.w = end - b.x;
            } else {
                let b = x - ends(&side[i], g);
                blocks.push(Block { x: b, w: end - b, parts: base + i..base + i + 1, right: on_right });
            }
            x += side[i].w;
        }
    }
    left.append(&mut right);
    (left, blocks)
}

/// Put a message between the two groups, `few` pixels of it at the least: cut to what is
/// there, and neither group moves. Where there is not even that much, it takes the right
/// group's room for as long as it is up, and the name and the mode stay where they are.
pub(crate) fn say<'a>(parts: &mut Vec<Piece<'a>>, blocks: &mut Vec<Block>, mut said: Piece<'a>, room: i32, few: i32, g: Gaps) {
    let split = blocks.partition_point(|b| !b.right);
    let from = blocks[..split].last().map_or(0, |b| b.x + b.w + g.block);
    let to = blocks.get(split).map_or(room, |b| b.x - g.block);
    let round = 2 * ends(&said, g);
    let least = said.full.min(few);
    let at = blocks.get(split).map_or(parts.len(), |b| b.parts.start);
    let to = match to - from - round >= least {
        true => to,
        false if room - from - round < least => return,
        false => {
            parts.truncate(at);
            blocks.truncate(split);
            room
        }
    };
    said.w = said.full.min(to - from - round);
    said.x = from + round / 2;
    parts.insert(at, said);
    for b in &mut blocks[split..] {
        b.parts = b.parts.start + 1..b.parts.end + 1;
    }
    blocks.insert(split, Block { x: from, w: parts[at].w + round, parts: at..at + 1, right: false });
}

/// The part at `x`, out to the ends of its block and halfway to its neighbours.
pub(crate) fn part_at<'p, 'a>(parts: &'p [Piece<'a>], blocks: &[Block], x: i32) -> Option<&'p Piece<'a>> {
    let b = blocks.iter().find(|b| (b.x..b.x + b.w).contains(&x))?;
    let mine = &parts[b.parts.clone()];
    let last = mine.iter().rposition(|p| p.x <= x).unwrap_or(0);
    match (&mine[last], mine.get(last + 1)) {
        (p, Some(next)) if x - (p.x + p.w) > next.x - x => Some(next),
        (p, _) => Some(p),
    }
}

/// How the room a pane keeps for its modeline is spent, in pixels: what is clear of
/// the bar at each side, and what is round the words inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Room {
    pub top: i32,
    pub side: i32,
    pub bottom: i32,
    /// Between the bar's edge and the row of words.
    pub air: i32,
    /// The line along the top of it, or the lip all round it.
    pub edge: i32,
}

/// The room of a look's style on a display of `density` pixels to a point.
pub(crate) fn strip_room(set: &Settings, density: f32) -> Room {
    use zemacs_core::look::ModelineStyle as S;
    let look = &set.look;
    let air = |n: i32| points(look.air(n), density);
    let edge = points(look.border, density);
    let plain = Room { air: air(4), ..Room::default() };
    match look.modeline {
        S::Flat => Room { edge, ..plain },
        // The line is what this one is, so a look with no lines still has it.
        S::Line => Room { edge: edge.max(1), air: air(5), ..plain },
        S::Bevel => Room { edge: lip(set.modeline_relief, density), air: air(5), ..plain },
        S::Pills => Room { top: air(3), side: air(8), bottom: air(6), ..plain },
        S::Island => Room { top: air(4), side: air(10), bottom: air(8), air: air(5), edge },
        S::Slant => plain,
        S::Bare => Room { air: air(3), ..plain },
    }
}

/// How wide the edge of a raised bar is that no setting has given a width: enough
/// to be a lit edge and not a hairline.
fn lip(relief: i32, density: f32) -> i32 {
    if relief == 0 { (1.5 * density).round() as i32 } else { 0 }
}

/// Total height of a modeline: a row of words `row` pixels tall, what the style puts
/// round it, the padding a config asked for, and the box on both edges. The relief
/// is *added* rather than eaten out of the row, matching Emacs, where a wider `:box`
/// makes the mode line taller.
///
/// The one place it is worked out. The text above it, the pointer, a film and the
/// size a terminal's child is told all start from this number.
pub(crate) fn modeline_h(row: i32, density: f32, set: &Settings) -> i32 {
    let r = strip_room(set, density);
    // A line is along the top only; a lip, like the relief, is on both.
    let edges = match set.look.modeline {
        zemacs_core::look::ModelineStyle::Flat | zemacs_core::look::ModelineStyle::Line => r.edge,
        _ => 2 * r.edge,
    };
    r.top + r.bottom + edges + row + 2 * r.air + set.modeline_pad + 2 * set.modeline_relief.abs()
}

/// The room a modeline has inside `area`: full width, hugging the bottom edge. What
/// is drawn may stand clear of its sides; see [`bar_in`].
///
/// Clamped to `area`, so a window too short for a modeline gets a shorter one
/// (possibly empty) rather than a rectangle with a negative height or a `y`
/// hanging off the top of its own window.
pub(crate) fn modeline_rect(area: Area, h: i32) -> Area {
    let avail = area.h.max(0);
    let h = h.clamp(0, avail);
    Area {
        x: area.x,
        y: area.y + avail - h,
        w: area.w.max(0),
        h,
    }
}

/// The bar itself in the room [`modeline_rect`] keeps for it.
pub(crate) fn bar_in(rect: Area, r: Room) -> Area {
    let side = r.side.min(rect.w / 4);
    // A strip cut short by a tiny window loses its margins before its words.
    let clear = (r.top + r.bottom).min(rect.h / 3);
    let top = if r.top + r.bottom == 0 { 0 } else { clear * r.top / (r.top + r.bottom) };
    Area { x: rect.x + side, y: rect.y + top, w: rect.w - 2 * side, h: rect.h - clear }
}
