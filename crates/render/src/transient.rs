//! The panel of a transient: the arguments a command can take, which of them
//! are on, and the keys that run it. What it says is
//! `zemacs_core::Editor::transient_panel`; where each part goes is here.
//!
//! A sibling of the which-key panel in `popup.rs`, in its place and its colours,
//! with one difference that decides the layout: this is a thing you *read*, with
//! headings, and it stays up while you do. So a group is kept together, the
//! arguments stand above the commands as they do in Emacs, and a list of them
//! that is long folds into columns before it takes the window.

use zemacs_core::display::str_cells;
use zemacs_core::transient::{Panel, Row};
use zemacs_core::{Editor, HlKind};

use crate::mode_line::popup_bg;
use crate::popup::truncate;
use crate::{mix, rgb, Renderer, PAD, PADV};

/// Columns between two groups, or two columns of one.
const GAP: usize = 4;
/// How long a list of arguments may be before it is worth two columns.
const LONG: usize = 6;

/// A group with its place: the row of its heading, the column it starts at, and
/// its rows cut into columns.
#[derive(Debug, PartialEq, Eq)]
struct Block {
    row: usize,
    col: usize,
    group: usize,
    /// Rows to a column, and columns to one of those.
    tall: usize,
    wide: usize,
}

/// `C-x s` as it is; `- f` as people write it, `-f`.
fn key_text(key: &str) -> String {
    match key.split(' ').all(|t| t.chars().count() == 1) {
        true => key.replace(' ', ""),
        false => key.to_string(),
    }
}

fn key_width(rows: &[Row]) -> usize {
    rows.iter().map(|r| str_cells(&key_text(&r.key))).max().unwrap_or(0)
}

fn row_width(rows: &[Row]) -> usize {
    let text = |r: &Row| str_cells(&r.label) + if r.arg.is_empty() { 0 } else { str_cells(&r.arg) + 3 };
    key_width(rows) + 1 + rows.iter().map(text).max().unwrap_or(0)
}

/// Lay `panel` out in `cols` columns: groups side by side while they fit, the
/// arguments in rows of their own above. Answers the height with it.
fn layout(panel: &Panel, cols: usize) -> (Vec<Block>, usize) {
    let mut out: Vec<Block> = Vec::new();
    let (mut row, mut col, mut deep) = (0, 0, 0);
    let mut last = None;
    for (i, (title, rows)) in panel.groups.iter().enumerate() {
        let args = rows.iter().any(|r| !r.arg.is_empty());
        let wide = row_width(rows);
        let many = if args { rows.len().div_ceil(LONG).clamp(1, ((cols + GAP) / (wide + GAP)).max(1)) } else { 1 };
        let tall = rows.len().div_ceil(many);
        let whole = (many * (wide + GAP)).saturating_sub(GAP).max(str_cells(title));
        if col > 0 && (col + whole > cols || last != Some(args)) {
            row += deep + 1;
            (col, deep) = (0, 0);
        }
        out.push(Block { row, col, group: i, tall, wide });
        col += whole + GAP;
        deep = deep.max(tall + 1);
        last = Some(args);
    }
    (out, row + deep)
}

impl Renderer {
    /// The open transient, above the status line. Yields to a prompt: an option
    /// asks for its value in one, in the same place.
    pub(crate) fn draw_transient(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        if editor.prompt.is_some() {
            return;
        }
        let Some(panel) = editor.transient_panel() else { return };
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let theme = &editor.theme;
        let key_c = rgb(theme.color(HlKind::Keyword, fg));
        let head_c = rgb(theme.color(HlKind::Heading1, fg));
        let on_c = rgb(theme.color(HlKind::String, fg));
        let label_c = rgb(mix(bg, fg, 0.85));
        let quiet_c = rgb(mix(bg, fg, 0.45));
        let gone_c = rgb(mix(bg, fg, 0.28));

        let cols = ((w - 2 * PAD).max(0) / self.cell_w.max(1)) as usize;
        let (blocks, tall) = layout(&panel, cols);
        // One line of the document stays in sight, as with every panel here.
        // ponytail: what does not fit in a very short window is not drawn, and
        // its keys still answer; scrolling the panel is the way up.
        let avail = (h - status_h).max(self.line_h);
        let room = ((avail - self.line_h - 2 * PADV) / self.line_h).max(0) as usize;
        let shown = tall.min(room);
        if shown == 0 {
            return;
        }
        let box_h = 2 * PADV + shown as i32 * self.line_h;
        let top = avail - box_h;
        self.fill(0, top, w, box_h, rgb(popup_bg(editor, 0.0)));
        self.fill(0, top, w, 1, rgb(mix(bg, fg, 0.20)));

        let at = |cell: usize, row: usize, me: &Self| (PAD + cell as i32 * me.cell_w, top + PADV + row as i32 * me.line_h);
        if panel.groups.iter().flat_map(|(_, r)| r).any(|r| !r.arg.is_empty()) && cols > 90 {
            let (_, y) = at(0, 0, self);
            self.draw_right("C-x s keeps these   C-x C-s saves them", w - PAD, y, gone_c);
        }
        for b in &blocks {
            let (title, rows) = &panel.groups[b.group];
            if b.row >= shown {
                continue;
            }
            let (x, y) = at(b.col, b.row, self);
            self.draw_weighted(&truncate(title, cols.saturating_sub(b.col)), x, y, head_c, true);
            let keys = key_width(rows);
            for (i, r) in rows.iter().enumerate() {
                let (c, line) = (i / b.tall, b.row + 1 + i % b.tall);
                let col = b.col + c * (b.wide + GAP);
                if line >= shown || col >= cols {
                    continue;
                }
                let (x, y) = at(col, line, self);
                let dim = |c| if r.reachable { c } else { gone_c };
                self.draw_weighted(&key_text(&r.key), x, y, dim(key_c), true);
                let x = x + (keys as i32 + 1) * self.cell_w;
                let left = cols.saturating_sub(col + keys + 1);
                let x = self.draw_str(&truncate(&r.label, left), x, y, dim(label_c));
                let left = left.saturating_sub(str_cells(&r.label) + 3);
                if r.arg.is_empty() || left == 0 {
                    continue;
                }
                // An argument that is on is the one thing here that has changed
                // since the panel opened, so it is the one thing with weight.
                let x = self.draw_str(" (", x, y, dim(quiet_c));
                let x = self.draw_weighted(&truncate(&r.arg, left), x, y, dim(if r.on { on_c } else { quiet_c }), r.on);
                self.draw_str(")", x, y, dim(quiet_c));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, label: &str, arg: &str) -> Row {
        Row { key: key.into(), label: label.into(), arg: arg.into(), on: false, reachable: true }
    }

    #[test]
    fn arguments_stand_above_and_commands_side_by_side() {
        let args = vec![row("- f", "Force", "--force"), row("- n", "Dry run", "--dry-run")];
        let to = vec![row("p", "origin", ""), row("u", "upstream", "")];
        let panel = Panel { title: "Push".into(), groups: vec![("Arguments".into(), args), ("Push to".into(), to.clone()), ("Push".into(), to)] };
        let (blocks, tall) = layout(&panel, 100);
        assert_eq!((blocks[0].row, blocks[1].row, blocks[2].row), (0, 4, 4));
        assert!(blocks[2].col > blocks[1].col);
        assert_eq!(tall, 7);
        // In a narrow window the last goes under instead of off the edge.
        assert_eq!(layout(&panel, 16).0[2].row, 8);
    }

    #[test]
    fn a_long_list_of_arguments_folds_into_columns() {
        let args: Vec<Row> = (0..12).map(|i| row("- x", &format!("Argument {i}"), "--long-name")).collect();
        let panel = Panel { title: String::new(), groups: vec![("Arguments".into(), args)] };
        assert_eq!(layout(&panel, 120).0[0].tall, 6);
        assert_eq!(layout(&panel, 40).0[0].tall, 12, "no room for two");
    }

    #[test]
    fn a_sequence_is_written_the_way_it_is_said() {
        assert_eq!((key_text("- f").as_str(), key_text("C-x s").as_str()), ("-f", "C-x s"));
    }
}
