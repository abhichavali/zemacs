//! The panel of a transient: the arguments a command can take, which of them
//! are on, and the keys that run it. What it says is
//! `zemacs_core::Editor::transient_panel`; where each part goes is here.
//!
//! A sibling of the which-key panel, in its place and its colours, with one
//! difference that decides the layout: this is a thing you *read*, with headings,
//! and it stays up while you do. So a group is kept together, the arguments stand
//! above the commands as they do in Emacs, each with a switch that is on or off at a
//! glance, and a list of them that is long folds into columns before it takes the
//! window.

use zemacs_core::transient::{Panel, Row};

use super::*;

/// How long a list of arguments may be before it is worth two columns.
const LONG: usize = 6;

/// What the layout is made with, in pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    /// How wide the panel may be.
    pub w: i32,
    pub row_h: i32,
    pub head_h: i32,
    /// Between two groups or two columns of one, and between two bands of them.
    pub gap: i32,
    pub band: i32,
}

/// A group with its place, and its rows cut into columns.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub x: i32,
    pub y: i32,
    pub group: usize,
    /// Rows to a column, and how wide a column and the keys in it are.
    pub tall: usize,
    pub wide: i32,
    pub keys: i32,
}

/// `C-x s` as it is; `- f` as people write it, `-f`.
pub(crate) fn key_text(key: &str) -> String {
    match key.split(' ').all(|t| t.chars().count() == 1) {
        true => key.replace(' ', ""),
        false => key.to_string(),
    }
}

/// Lay `panel` out: groups side by side while they fit, the arguments in bands of
/// their own above. `of` measures a row, its keys and then the rest, and `head` a
/// heading. Answers the size of it all as well.
pub(crate) fn layout(panel: &Panel, g: Grid, of: impl Fn(&Row) -> (i32, i32), head: impl Fn(&str) -> i32) -> (Vec<Block>, (i32, i32)) {
    let mut out: Vec<Block> = Vec::new();
    let (mut x, mut y, mut deep, mut widest) = (0, 0, 0, 0);
    let mut last = None;
    for (i, (title, rows)) in panel.groups.iter().enumerate() {
        let args = rows.iter().any(|r| !r.arg.is_empty());
        let sizes: Vec<(i32, i32)> = rows.iter().map(&of).collect();
        let keys = sizes.iter().map(|s| s.0).max().unwrap_or(0);
        let wide = keys + sizes.iter().map(|s| s.1).max().unwrap_or(0);
        let fit = ((g.w + g.gap) / (wide + g.gap).max(1)).max(1) as usize;
        let many = if args { rows.len().div_ceil(LONG).clamp(1, fit) } else { 1 };
        let tall = rows.len().div_ceil(many);
        let whole = (many as i32 * (wide + g.gap) - g.gap).max(head(title));
        if x > 0 && (x + whole > g.w || last != Some(args)) {
            y += deep + g.band;
            (x, deep) = (0, 0);
        }
        out.push(Block { x, y, group: i, tall, wide, keys });
        widest = widest.max(x + whole);
        x += whole + g.gap;
        deep = deep.max(tall as i32 * g.row_h + if title.is_empty() { 0 } else { g.head_h });
        last = Some(args);
    }
    (out, (widest, y + deep))
}

impl Renderer {
    /// The open transient, over the foot of the window. Yields to a prompt: an option
    /// asks for its value in one.
    pub(crate) fn draw_transient(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        if editor.prompt.is_some() {
            return;
        }
        let Some(panel) = editor.transient_panel() else { return };
        let tones = Tones::of(editor, 0.0);
        let (ui, small, title_ui) = (Ui::body(), Ui::small(), Ui::body().bold());
        let (px, py, margin) = (self.air(18), self.air(14), self.pt(12));
        let after_key = self.air(10);
        let (sw, sh) = self.switch_size();
        let after_switch = self.air(8);
        let row_h = self.cap_h().max(self.ui_h(ui)) + self.air(5);
        let grid = Grid {
            w: (w - 2 * margin - 2 * px).max(1),
            row_h,
            head_h: self.ui_h(small) + self.air(6),
            gap: self.air(28),
            band: self.air(14),
        };
        let of = |r: &Row| {
            let arg = match r.arg.is_empty() {
                true => 0,
                false => sw + after_switch + self.air(10) + self.ui_w(&r.arg, small),
            };
            // A pixel for each piece that is rounded to one.
            (self.keys_w(&key_text(&r.key)) + after_key, self.ui_w(&r.label, ui) + arg + 2)
        };
        let (blocks, (inner_w, inner_h)) = layout(&panel, grid, of, |t| self.ui_w(t, small.bold()));
        let any_args = panel.groups.iter().flat_map(|(_, r)| r).any(|r| !r.arg.is_empty());

        let title = panel.title.trim();
        let keeps = [("C-x s", "keep these"), ("C-x C-s", "save them")];
        let keeps_w: i32 = keeps.iter().map(|(k, t)| self.keys_w(k) + self.air(6) + self.ui_w(t, small) + self.air(16)).sum();
        let title_w = self.ui_w(title, title_ui);
        let inner = inner_w.max(title_w).max(self.pt(220)).min(grid.w);
        let keeping = any_args && title_w + self.air(24) + keeps_w <= grid.w;
        let inner = if keeping { inner.max(title_w + self.air(24) + keeps_w) } else { inner };
        let head_h = if title.is_empty() && !keeping { 0 } else { self.ui_h(title_ui).max(self.cap_h()) + self.air(12) };

        // Some of the document stays in sight, as with every panel here.
        // ponytail: what does not fit in a very short window is not drawn, and its
        // keys still answer; scrolling the panel is the way up.
        let most = h - status_h - 2 * margin - self.line_h;
        let box_h = (inner_h + head_h + 2 * py).min(most);
        if box_h < head_h + 2 * py + row_h {
            return;
        }
        let box_w = inner + 2 * px;
        let b = Area { x: (w - box_w) / 2, y: h - status_h - margin - box_h, w: box_w, h: box_h };

        self.floating("transient", b, 12, &tones, |me, b| {
            let (left, foot) = (b.x + px, b.y + b.h - py);
            if head_h > 0 {
                let line_h = head_h - me.air(12);
                me.ui_text(title, left, me.mid(b.y + py, line_h, title_ui), tones.text, title_ui);
                if keeping {
                    let mut x = b.x + b.w - px - keeps_w + me.air(16);
                    for (keys, said) in keeps {
                        let end = me.draw_keys(keys, x, b.y + py, line_h, tones.third, &tones) + me.air(6);
                        x = me.ui_text(said, end, me.mid(b.y + py, line_h, small), tones.third, small) + me.air(16);
                    }
                }
            }
            let top = b.y + py + head_h;
            for block in &blocks {
                let (heading, rows) = &panel.groups[block.group];
                let (bx, mut by) = (left + block.x, top + block.y);
                if !heading.is_empty() {
                    if by + grid.head_h > foot {
                        continue;
                    }
                    let fitted = me.ui_fit(heading, b.x + b.w - px - bx, small.bold());
                    me.ui_text(&fitted, bx, by, tones.third, small.bold());
                    by += grid.head_h;
                }
                for (i, r) in rows.iter().enumerate() {
                    let x = bx + (i / block.tall) as i32 * (block.wide + grid.gap);
                    let at = Area { x, y: by + (i % block.tall) as i32 * row_h, w: block.wide, h: row_h };
                    if at.y + row_h > foot + me.air(5) || at.x + block.keys >= b.x + b.w - px {
                        continue;
                    }
                    let id = block.group * 100 + i;
                    // Out of reach of the keys typed so far: still there to be read,
                    // but as faint as something that has been put away.
                    me.faded(if r.reachable { 1.0 } else { 0.4 }, |me| {
                        me.draw_argument(r, at, block.keys, id, (sw, sh), b.x + b.w - px, &tones);
                    });
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_argument(&mut self, r: &Row, at: Area, keys: i32, id: usize, (sw, sh): (i32, i32), end: i32, tones: &Tones) {
        let (ui, small) = (Ui::body(), Ui::small());
        if r.reachable {
            let around = Area { x: at.x - self.air(6), w: at.w + 2 * self.air(6), ..at };
            self.press_row("transient", id, around, self.radius_in(self.air(8)), Spot::Keys(r.key.clone()), tones);
        }
        self.draw_keys(&key_text(&r.key), at.x, at.y, at.h, tones.text, tones);
        let mut x = at.x + keys;
        if !r.arg.is_empty() {
            self.draw_switch(r.on, x, at.y + (at.h - sh) / 2, id, tones);
            x += sw + self.air(8);
        }
        let y = self.mid(at.y, at.h, ui);
        let label = self.ui_fit(&r.label, end - x, ui);
        let x = self.ui_text(&label, x, y, tones.text, ui) + self.air(10);
        if !r.arg.is_empty() {
            let arg = self.ui_fit(&r.arg, end - x, small);
            let ink = if r.on { tones.accent } else { tones.third };
            self.ui_text(&arg, x, self.beside(y, small), ink, small);
        }
    }

    fn switch_size(&self) -> (i32, i32) {
        let h = self.ui_h(Ui::body()) * 3 / 4;
        (h * 7 / 4, h)
    }

    /// A switch, on or off, whose knob slides over when it is thrown.
    fn draw_switch(&mut self, on: bool, x: i32, y: i32, id: usize, tones: &Tones) {
        let (w, h) = self.switch_size();
        let r = if self.look.radius == 0 { 0 } else { h / 2 };
        let t = self.toward(Moving::Hover("switch", id as u64), f32::from(u8::from(on))).clamp(0.0, 1.0);
        self.fill_rounded(x, y, w, h, r, Color { a: 64, ..tones.text });
        if t > 0.0 {
            self.faded(t, |me| me.fill_rounded(x, y, w, h, r, tones.accent));
        }
        let inset = self.pt(2);
        let side = h - 2 * inset;
        let kx = x + inset + ((w - 2 * inset - side) as f32 * t).round() as i32;
        self.fill_rounded(kx, y + inset, side, side, (r - inset).max(0), tones.ground);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, label: &str, arg: &str) -> Row {
        Row { key: key.into(), label: label.into(), arg: arg.into(), on: false, reachable: true }
    }

    /// Everything a cell wide and a row high, which is arithmetic you can do by eye.
    fn laid(panel: &Panel, w: i32) -> Vec<Block> {
        let cells = |s: &str| s.chars().count() as i32;
        let grid = Grid { w, row_h: 1, head_h: 1, gap: 4, band: 1 };
        let of = |r: &Row| (cells(&key_text(&r.key)) + 1, cells(&r.label) + if r.arg.is_empty() { 0 } else { cells(&r.arg) + 1 });
        layout(panel, grid, of, cells).0
    }

    #[test]
    fn arguments_stand_above_and_commands_side_by_side() {
        let args = vec![row("- f", "Force", "--force"), row("- n", "Dry run", "--dry-run")];
        let to = vec![row("p", "origin", ""), row("u", "upstream", "")];
        let panel = Panel { title: "Push".into(), groups: vec![("Arguments".into(), args), ("Push to".into(), to.clone()), ("Push".into(), to)] };
        let blocks = laid(&panel, 100);
        assert_eq!((blocks[0].y, blocks[1].y, blocks[2].y), (0, 4, 4));
        assert!(blocks[2].x > blocks[1].x);
        // In a narrow window the last goes under instead of off the edge.
        assert_eq!(laid(&panel, 16)[2].y, 8);
    }

    #[test]
    fn a_long_list_of_arguments_folds_into_columns() {
        let args: Vec<Row> = (0..12).map(|i| row("- x", &format!("Argument {i}"), "--long-name")).collect();
        let panel = Panel { title: String::new(), groups: vec![("Arguments".into(), args)] };
        assert_eq!(laid(&panel, 120)[0].tall, 6);
        assert_eq!(laid(&panel, 40)[0].tall, 12, "no room for two");
    }

    #[test]
    fn a_sequence_is_written_the_way_it_is_said() {
        assert_eq!((key_text("- f").as_str(), key_text("C-x s").as_str()), ("-f", "C-x s"));
    }
}
