//! The lines down the indentation of code, with the block the cursor is in a
//! little stronger than the rest.
//!
//! Nothing here looks at more of a file than is on screen, and a few lines past
//! the bottom of it when the last one drawn is blank. So the width of a level is
//! what the lines on screen step by, and the block the cursor is in is the part
//! of it that shows.

use super::*;
use zemacs_core::look::IndentGuides;

/// Lines looked at past the last one on screen for one that is not blank.
const BEYOND: usize = 30;

/// The indentation of the lines on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Guides {
    /// The first line.
    from: usize,
    /// How many levels in each line is, a blank one as its neighbours are.
    levels: Vec<usize>,
    /// Columns to a level.
    pub step: usize,
    /// The level of the block the cursor is in, and its lines. 0 for none.
    pub block: (usize, std::ops::Range<usize>),
}

impl Guides {
    /// How many guides `line` has, one for each level it is in.
    pub(crate) fn on(&self, line: usize) -> usize {
        line.checked_sub(self.from).and_then(|i| self.levels.get(i)).copied().unwrap_or(0)
    }

    /// Whether guide `level` of `line` is the block's.
    pub(crate) fn strong(&self, line: usize, level: usize) -> bool {
        self.block.0 == level + 1 && self.block.1.contains(&line)
    }

    /// From the columns each line is indented by, `None` for a blank one. `tab`
    /// is a level's width where nothing on screen says.
    pub(crate) fn from_columns(from: usize, columns: &[Option<usize>], shown: usize, cursor: usize, tab: usize) -> Self {
        // The step code goes in by most often. The first of two that tie is the
        // smaller, which is right about a file with one odd continuation line.
        let mut votes = [0usize; 9];
        let mut last = None;
        for &c in columns.iter().flatten() {
            if let Some(d) = last.and_then(|l| c.checked_sub(l)).filter(|d| (2..=8).contains(d)) {
                votes[d] += 1;
            }
            last = Some(c);
        }
        let most = votes.iter().copied().max().unwrap_or(0);
        let step = if most == 0 { tab.max(1) } else { votes.iter().position(|&v| v == most).unwrap_or(tab) };

        let level = |c: usize| c.div_ceil(step);
        let mut below: Vec<Option<usize>> = vec![None; columns.len()];
        let mut next = None;
        for (i, c) in columns.iter().enumerate().rev() {
            next = c.or(next);
            below[i] = next;
        }
        let mut above = 0;
        let mut levels: Vec<usize> = Vec::with_capacity(shown);
        for (i, c) in columns.iter().enumerate().take(shown) {
            levels.push(match (c, below[i]) {
                (Some(c), _) => {
                    above = level(*c);
                    above
                }
                // Between a line and a deeper one it is inside what the first
                // opened; otherwise it is wherever the next line is.
                (None, Some(b)) if level(b) > above => above + 1,
                (None, Some(b)) => level(b),
                (None, None) => 0,
            });
        }

        let block = cursor.checked_sub(from).filter(|&i| i < levels.len()).map_or((0, 0..0), |i| {
            // On the line that opens a block, that block and not the one outside.
            let here = match levels.get(i + 1) {
                Some(&next) if next > levels[i] => levels[i] + 1,
                _ => levels[i],
            };
            let first = if levels[i] < here { i + 1 } else { i };
            let start = (0..first).rev().find(|&j| levels[j] < here).map_or(0, |j| j + 1);
            let end = (first..levels.len()).find(|&j| levels[j] < here).unwrap_or(levels.len());
            (here, from + start..from + end)
        });
        Guides { from, levels, step, block }
    }
}

/// Whether the indentation of `buf` means anything: code does, and prose, a page
/// somebody drew and a terminal do not.
fn indented(buf: &Buffer) -> bool {
    let prose = ["org", "markdown", "latex", "diff", "text"];
    matches!(buf.kind, BufferKind::Text | BufferKind::Scratch)
        && buf.scene.is_none()
        && buf.language.as_deref().is_some_and(|l| !prose.contains(&l))
}

/// The column a line's text starts in, or `None` for a blank one.
fn column(buf: &Buffer, line: usize, tab: usize) -> Option<usize> {
    let mut at = 0;
    for c in buf.text.line(line).chars() {
        match c {
            ' ' => at += 1,
            '\t' => at += tab - at % tab,
            '\n' | '\r' => return None,
            _ => return Some(at),
        }
    }
    None
}

impl Renderer {
    /// The guides of a pane, `rows` rows of `buf` from `top`.
    pub(crate) fn guides(&self, buf: &Buffer, top: usize, rows: usize, cursor: usize, tab: usize) -> Option<Guides> {
        if self.look.guides == IndentGuides::None || !indented(buf) {
            return None;
        }
        let (tab, end) = (tab.max(1), (top + rows).min(buf.len_lines()));
        let mut columns: Vec<_> = (top..end).map(|l| column(buf, l, tab)).collect();
        let shown = columns.len();
        for l in end..(end + BEYOND).min(buf.len_lines()) {
            if columns.last().is_some_and(|c| c.is_some()) {
                break;
            }
            columns.push(column(buf, l, tab));
        }
        Some(Guides::from_columns(top, &columns, shown, cursor, tab))
    }

    /// The guides on one row of `line`: `at` is where a column of it is.
    pub(crate) fn draw_guides(&mut self, g: &Guides, line: usize, (y, h): (i32, i32), at: impl Fn(usize) -> i32, ground: [f32; 3], ink: [f32; 3]) {
        let w = self.pt(1);
        for level in 0..g.on(line) {
            let strong = g.strong(line, level);
            let x = at(level * g.step);
            match self.look.guides {
                IndentGuides::None => {}
                IndentGuides::Line => self.fill(x, y, w, h, rgb(mix(ground, ink, if strong { 0.36 } else { 0.13 }))),
                IndentGuides::Dots => {
                    // A whole number to a row, or they would bunch where two meet.
                    let n = (h / self.pt(5).max(1)).max(1);
                    let c = rgb(mix(ground, ink, if strong { 0.55 } else { 0.24 }));
                    for i in 0..n {
                        self.fill(x, y + (2 * i + 1) * h / (2 * n) - w / 2, w, w, c);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guides(text: &str, cursor: usize) -> Guides {
        let buf = Buffer::from_str(text);
        let columns: Vec<_> = (0..buf.len_lines()).map(|l| column(&buf, l, 4)).collect();
        Guides::from_columns(0, &columns, columns.len(), cursor, 4)
    }

    const CODE: &str = "fn a() {\n    if b {\n\n        c();\n\n    }\n\n    d();\n}\n\nfn e() {}";

    #[test]
    fn a_blank_line_has_the_guides_of_the_block_it_is_in() {
        let g = guides(CODE, 0);
        let on: Vec<_> = (0..11).map(|l| g.on(l)).collect();
        assert_eq!(on, [0, 1, 2, 2, 1, 1, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn the_strong_one_is_the_block_the_cursor_is_in_or_opens() {
        assert_eq!(guides(CODE, 3).block, (2, 2..4));
        assert_eq!(guides(CODE, 1).block, (2, 2..4), "on the line that opens it");
        assert_eq!(guides(CODE, 7).block, (1, 1..8));
        assert_eq!(guides(CODE, 0).block, (1, 1..8));
        assert_eq!(guides(CODE, 9).block.0, 0);
        assert!(guides(CODE, 3).strong(2, 1));
        assert!(!guides(CODE, 3).strong(2, 0));
    }

    #[test]
    fn a_level_is_as_wide_as_the_code_makes_it() {
        assert_eq!(guides("a\n  b\n    c\n  d\n", 0).step, 2);
        assert_eq!(guides("a\n\tb\n\t\tc\n", 0).step, 4, "a tab is as wide as tabs are");
        assert_eq!(guides("a\n    b\n          c(\n    d\n        e\n", 0).step, 4);
        assert_eq!(guides("a\nb\n", 0).step, 4, "nothing to go by");
    }
}
