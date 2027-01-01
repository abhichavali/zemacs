//! What of a modeline fits, and where each part of it goes: the arithmetic, with
//! no window, that the drawing and the pointer both work from.
//!
//! The strip is a row of the text's own cells, and a segment is as wide as what it says,
//! the blanks at its ends included: `"  %b"` stands two cells from what is before it and
//! goes with them when it has nothing to say. The left group is laid from the left edge
//! and the right one from the right, so that the position and the mode stay put while a
//! name and a message change length.
//!
//! Where there is not room for all of it, whole parts go and not letters, the least
//! missed first. Only a name and a message are cut, since most of one still says which.

use super::*;
use zemacs_core::look::ModelineStyle;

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
    /// How many cells its words are, and the fewest they may be cut to. Equal for a part
    /// that is no use by halves.
    pub w: usize,
    pub least: usize,
    /// Where its words start, in pixels.
    pub x: i32,
}

/// The cells an icon and the gap after it take.
const ICON: usize = 2;

impl<'a> Piece<'a> {
    pub(crate) fn new(template: &'a str, seg: modeline::Segment) -> Self {
        let text = seg.text.trim();
        let blanks = |s: &str| s.chars().count();
        // One that is nothing but blanks is all in front of itself.
        let before = blanks(&seg.text) - blanks(seg.text.trim_start());
        let after = if text.is_empty() { 0 } else { blanks(&seg.text) - blanks(seg.text.trim_end()) };
        let icon = if seg.icon.is_some() { ICON } else { 0 };
        let w = str_cells(text) + icon;
        let least = match codes(template).next() {
            Some('b' | 'f') => w.min(8),
            // Less of a message than a word or two is a smudge, and its room somebody else's.
            Some('s') => w.min(10),
            _ => w,
        };
        Piece { template, text: text.to_string(), icon: seg.icon, fact: seg.fact, face: seg.face, bold: seg.bold, filled: seg.filled, before, after, w, least, x: 0 }
    }

    /// Where its words are, after an icon if it has one.
    pub(crate) fn words(&self, cell: i32) -> i32 {
        self.x + if self.icon.is_some() { ICON as i32 * cell } else { 0 }
    }

    /// All of it with its blanks: where that starts and how wide it is.
    pub(crate) fn span(&self, cell: i32) -> (i32, i32) {
        (self.x - self.before as i32 * cell, (self.before + self.w + self.after) as i32 * cell)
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
/// do go last, and after them the block at the other end, which is half of what the
/// strip looks like; what has never changed anybody's mind goes first.
fn worth(template: &str) -> u8 {
    codes(template)
        .map(|c| match c {
            'b' | 'f' => 12,
            'm' => 11,
            '+' => 10,
            'p' => 9,
            'k' => 8,
            'l' | 'c' => 7,
            'M' => 6,
            // After what is there all day: the last one stays until the next, read or not.
            's' => 5,
            'i' | 'B' | 'N' => 4,
            'r' => 3,
            'P' => 2,
            _ => 1,
        })
        .max()
        .unwrap_or(1)
}

/// What the two ends of the strip and the name are worth at the least.
const ENDS: u8 = 9;

/// Put both groups into `room` pixels from `from`: which of them stay, how much of each
/// and where it goes.
///
/// They are let in one at a time, by how much each is missed and at the least it can be,
/// and then a name has what is over, and a message what that leaves. One that is out for
/// its size leaves its room to the ones after it.
pub(crate) fn lay_strip<'a>(left: Vec<Piece<'a>>, right: Vec<Piece<'a>>, from: i32, room: i32, cell: i32) -> Vec<Piece<'a>> {
    let cols = (room.max(0) / cell.max(1)) as usize;
    let split = left.len();
    let mut all: Vec<Piece> = left.into_iter().chain(right).collect();
    let whole = |p: &Piece, w: usize| p.before + w + p.after;
    // A cell between the groups, which are not one thing.
    let middle = usize::from(split > 0 && split < all.len());
    let mut used = middle + all.iter().map(|p| whole(p, p.least)).sum::<usize>();
    let mut kept = vec![true; all.len()];
    // All of it, in nearly every window there is: asked first, since this is every frame.
    if used > cols {
        kept.fill(false);
        // Of two missed as much, the one nearer its end of the strip.
        let mut turns: Vec<usize> = (0..split).chain((split..all.len()).rev()).collect();
        turns.sort_by_key(|&i| std::cmp::Reverse(worth(all[i].template)));
        used = middle;
        let mut named = false;
        for (nth, i) in turns.into_iter().enumerate() {
            // The two ends are in, and a name is worth more than what is between them: it
            // may have as much as most names are before any of that is let in.
            if worth(all[i].template) < ENDS && !std::mem::replace(&mut named, true) {
                for p in all.iter_mut().zip(&kept).filter(|(p, k)| **k && p.least < p.w).map(|(p, _)| p) {
                    let more = (p.w.min(14) - p.least).min(cols.saturating_sub(used));
                    p.least += more;
                    used += more;
                }
            }
            let w = whole(&all[i], all[i].least);
            // The first stays whatever it takes: a strip that says nothing is no strip.
            kept[i] = nth == 0 || used + w <= cols;
            used += if kept[i] { w } else { 0 };
        }
    }
    let mut spare = cols.saturating_sub(used);
    let mut cut: Vec<usize> = (0..all.len()).filter(|&i| kept[i] && all[i].least < all[i].w).collect();
    cut.sort_by_key(|&i| std::cmp::Reverse(worth(all[i].template)));
    for i in cut {
        let more = (all[i].w - all[i].least).min(spare);
        spare -= more;
        all[i].w = (all[i].least + more).min(cols.max(1));
    }

    let wide = |p: &Piece| whole(p, p.w) as i32 * cell;
    let rights: i32 = all.iter().zip(&kept).skip(split).filter(|(_, k)| **k).map(|(p, _)| wide(p)).sum();
    let mut x = from;
    for (i, p) in all.iter_mut().enumerate() {
        if i == split {
            x = from + room - rights;
        }
        if kept[i] {
            p.x = x + p.before as i32 * cell;
            x += wide(p);
        }
    }
    let mut kept = kept.into_iter();
    all.retain(|_| kept.next().unwrap_or(false));
    all
}

/// The part at `x`, its blanks included.
pub(crate) fn part_at<'p, 'a>(parts: &'p [Piece<'a>], x: i32, cell: i32) -> Option<&'p Piece<'a>> {
    parts.iter().find(|p| {
        let (from, w) = p.span(cell);
        (from..from + w).contains(&x)
    })
}

/// How wide the box round a strip is: Emacs' `:box :line-width`. Positive raises it,
/// negative sinks it (see [`bevel`]), and 0 is flat.
///
/// What a config says with `(set-modeline-relief n)`, or the style that is raised of
/// itself: enough to be a lit edge and not a hairline.
pub(crate) fn relief(set: &Settings, density: f32) -> i32 {
    match set.look.modeline {
        ModelineStyle::Bevel if set.modeline_relief == 0 => (1.5 * density).round() as i32,
        _ => set.modeline_relief,
    }
}

/// Total height of a modeline: one line of the text, `line_h` tall, its padding, and the
/// box on both edges. The relief is *added* rather than eaten out of the text row,
/// matching Emacs, where a wider `:box` makes the mode line taller.
///
/// The one place it is worked out. The text above it, the pointer, a film and the
/// size a terminal's child is told all start from this number.
pub(crate) fn modeline_h(line_h: i32, density: f32, set: &Settings) -> i32 {
    line_h + set.modeline_pad + 2 * relief(set, density).abs()
}

/// The modeline strip inside `area`: full width, hugging the bottom edge.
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
