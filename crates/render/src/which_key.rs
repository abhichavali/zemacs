//! which-key: what can follow the keys typed so far, on a panel floating over the
//! foot of the window.
//!
//! It is not a question. There is no input, nothing is chosen and nothing is dimmed:
//! it is a hint about a keystroke the keymap is still going to receive. So it is
//! drawn from rows the image sent, and it goes the moment nothing is pending.
//!
//! The rows are measured and set in as few lines as the width allows, read down a
//! column, since looking for a key is running an eye down a list of them. What does
//! not fit is on another page, and the panel says so and how to get there.

use super::*;

/// Fewest rows a panel with that many keys has. One long line of them is no easier to
/// search than the status line was.
const LEAST: usize = 4;

/// Some of the keys, laid out: `from..to` of them, `rows` to a column, and how wide
/// each column's keys and labels are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Page {
    pub from: usize,
    pub to: usize,
    pub rows: usize,
    pub columns: Vec<(i32, i32)>,
}

/// Set entries of these widths, a key's and its label's, in columns `gap` apart in
/// `w`: on one page in the fewest rows that will do it, or in pages of `most` rows.
pub(crate) fn pages(widths: &[(i32, i32)], gap: i32, w: i32, most: usize) -> Vec<Page> {
    let most = most.max(1);
    let column = |c: &[(i32, i32)]| {
        let widest = |f: fn(&(i32, i32)) -> i32| c.iter().map(f).max().unwrap_or(0);
        (widest(|e| e.0), widest(|e| e.1))
    };
    let across = |cols: &[(i32, i32)]| cols.iter().map(|(k, l)| k + l + gap).sum::<i32>() - gap;
    for rows in LEAST.min(most).min(widths.len().max(1))..=most {
        let columns: Vec<_> = widths.chunks(rows).map(column).collect();
        if across(&columns) <= w {
            return vec![Page { from: 0, to: widths.len(), rows, columns }];
        }
    }
    let mut out = Vec::new();
    let mut from = 0;
    while from < widths.len() {
        let mut columns: Vec<(i32, i32)> = Vec::new();
        for c in widths[from..].chunks(most).map(column) {
            columns.push(c);
            // At least one, however narrow the window.
            if columns.len() > 1 && across(&columns) > w {
                columns.pop();
                break;
            }
        }
        let to = (from + columns.len() * most).min(widths.len());
        out.push(Page { from, to, rows: most, columns });
        from = to;
    }
    out
}

/// A row as the image sends it, `KEY LABEL`: the key, what it does, and whether that
/// is to lead on to more keys. A normalised key never has a blank in it.
pub(crate) fn key_row(row: &str) -> (&str, &str, bool) {
    let (key, label) = row.split_once(' ').unwrap_or((row, ""));
    match label.strip_prefix('+') {
        // Emacs' own way of writing a prefix nobody has named.
        Some("...") => (key, "more", true),
        Some(group) => (key, group, true),
        None => (key, label, false),
    }
}

/// The air over and under the rows, in points.
const PAD_V: i32 = 12;

impl Renderer {
    /// The most rows the panel can have in a window `h` tall, and 0 when it is not
    /// drawn: for want of keys, or of room, or because a prompt is open. The modeline
    /// asks as well, since it repeats the keys where there is no panel to say them.
    pub(crate) fn which_key_rows(&self, editor: &Editor, h: i32, status_h: i32) -> usize {
        if editor.which_key.is_empty() || editor.prompt.is_some() {
            return 0;
        }
        // Never more than half of the window: it is over what you were reading.
        let room_h = (h - status_h) / 2 - 2 * self.air(PAD_V) - self.which_key_head_h(&editor.typed_keys());
        (room_h / self.which_key_row_h()).clamp(0, 12) as usize
    }

    fn which_key_row_h(&self) -> i32 {
        self.cap_h().max(self.ui_h(Ui::body())) + self.air(5)
    }

    fn which_key_head_h(&self, typed: &str) -> i32 {
        if typed.is_empty() { 0 } else { self.cap_h() + self.air(10) }
    }

    /// The panel, over the foot of the window. It yields to an open prompt, which is
    /// the answer to the key that was pressed.
    pub(crate) fn draw_which_key(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let items = &editor.which_key;
        let most = self.which_key_rows(editor, h, status_h);
        if most == 0 {
            return;
        }
        let tones = Tones::of(editor, 0.0);
        let (ui, small) = (Ui::body(), Ui::small());
        let u = self.ui_h(ui);
        let row_h = self.which_key_row_h();
        let (px, py, margin) = (self.air(16), self.air(PAD_V), self.pt(12));
        let (gap, after_key) = (self.air(24), self.air(8));
        let typed = editor.typed_keys();

        let entries: Vec<(&str, String, bool)> = items
            .iter()
            .map(|item| {
                let (key, label, group) = key_row(item);
                (key, self.ui_fit(label, u * 14, ui), group)
            })
            .collect();
        let chevron = self.ui_w(" ›", ui);
        let widths: Vec<(i32, i32)> = entries
            .iter()
            .map(|(k, l, group)| (self.keys_w(k) + after_key, self.ui_w(l, ui) + if *group { chevron } else { 0 }))
            .collect();
        let head_h = self.which_key_head_h(&typed);
        let room_w = (w - 2 * margin - 2 * px).min(u * 76).max(1);
        let all = pages(&widths, gap, room_w, most);
        let at = editor.which_key_page % all.len();
        let page = &all[at];
        let across = |p: &Page| p.columns.iter().map(|(k, l)| k + l + gap).sum::<i32>() - gap;
        // The widest page's size for every page, so that turning one moves nothing.
        let turn = if all.len() > 1 { format!("{} of {}", at + 1, all.len()) } else { String::new() };
        let head_w = self.keys_w(&typed) + if all.len() > 1 { self.air(24) + self.ui_w(&turn, small) + self.air(8) + self.keys_w("C-h") } else { 0 };
        let inner = all.iter().map(across).max().unwrap_or(0).max(head_w).min(room_w);
        let rows = all.iter().map(|p| p.rows.min(p.to - p.from)).max().unwrap_or(1) as i32;
        let (box_w, box_h) = (inner + 2 * px, head_h + rows * row_h + 2 * py);
        let b = Area { x: (w - box_w) / 2, y: h - status_h - margin - box_h, w: box_w, h: box_h };

        self.floating("which-key", b, 12, &tones, |me, b| {
            let mut y = b.y + py;
            if head_h > 0 {
                me.draw_keys(&typed, b.x + px, y, me.cap_h(), tones.text, &tones);
                if all.len() > 1 {
                    let kw = me.keys_w("C-h");
                    let kx = b.x + b.w - px - kw;
                    let ty = me.mid(y, me.cap_h(), small);
                    let tx = me.ui_right(&turn, kx - me.air(8), ty, tones.third, small);
                    let next = Area { x: tx - me.air(6), y: y - me.air(3), w: kx + kw + 2 * me.air(6) - tx, h: me.cap_h() + 2 * me.air(3) };
                    me.press_row("which-key-page", 0, next, me.radius_in(me.air(8)), Spot::NextPage, &tones);
                    me.draw_keys("C-h", kx, y, me.cap_h(), tones.third, &tones);
                }
                y += head_h;
            }
            let mut x = b.x + px;
            let mut cells = entries[page.from..page.to].iter().enumerate();
            for &(key_w, label_w) in &page.columns {
                for row in 0..page.rows as i32 {
                    let Some((i, (key, label, group))) = cells.next() else { break };
                    let at = Area { x: x - me.air(6), y: y + row * row_h, w: key_w + label_w + 2 * me.air(6), h: row_h };
                    // With nothing pending this is a table somebody asked to read,
                    // and its keys may not follow on from anything.
                    if !typed.is_empty() {
                        let r = me.radius_in(me.air(8));
                        me.press_row("which-key", page.from + i, at, r, Spot::Keys(key.to_string()), &tones);
                    }
                    me.draw_keys(key, x, at.y, row_h, tones.text, &tones);
                    let ty = me.mid(at.y, row_h, ui);
                    let end = me.ui_text(label, x + key_w, ty, if *group { tones.text } else { tones.second }, ui);
                    if *group {
                        me.ui_text(" ›", end, ty, tones.third, ui);
                    }
                }
                x += key_w + label_w + gap;
            }
        });
    }
}
