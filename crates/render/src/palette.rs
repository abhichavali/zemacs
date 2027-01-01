//! The palette: what `M-x`, a file finder, a search of the project or a question
//! opens. One surface with the words typed at the top, the candidates under a
//! hairline, and past another one, where there is anything to see, what the chosen
//! candidate is.
//!
//! `completion-style` says where it is. `center` floats it near the top of the
//! window, over a page that has stepped back a little; `bottom` docks the same
//! thing above the status strip, as wide as the window and with no preview.
//!
//! What a row says is worked out by [`entry`], with no window and no font: which
//! part of a candidate is its name, which is a note on it, which are the keys that
//! do the same. Only the rows on screen are ever looked at.

use super::*;
use zemacs_core::{Key, Prompt, PromptKind};

/// Rows of a list with no preview beside it.
const ROWS: usize = 12;

/// The words being typed, a size up from the list's: they are the subject.
const TYPED: Ui = Ui { pct: 120, bold: false, italic: false };

/// Whether the open prompt is drawn in a palette (its input included) rather than on
/// the status strip, which then has no need to repeat it.
///
/// A question with no candidate list, a `read-string` or the yes-or-no guard in
/// front of a discard, gets the centered one too when that is the style: on the
/// strip it was one line high in the corner of whichever window was focused. `:` and
/// `/` stay on the strip. `/` moves the buffer under it as you type, and a panel over
/// the match would hide the one thing an incremental search exists to show.
pub(crate) fn popup_draws_input(editor: &Editor) -> bool {
    let Some(p) = editor.prompt.as_ref() else {
        return false;
    };
    let style = editor.settings.completion_style;
    let asking = matches!(p.kind, PromptKind::Lisp { .. } | PromptKind::Confirm);
    style != CompletionStyle::Minibuffer
        && (p.completes() || (style == CompletionStyle::Center && asking))
}

/// What a stretch of a row is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    Text,
    Second,
    Third,
}

/// A stretch of a candidate, in characters of it, and whether it stands clear of
/// the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub from: usize,
    pub to: usize,
    pub ink: Ink,
    pub apart: bool,
}

/// A candidate as a row: its parts from left to right, which need not be the order
/// they have in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub parts: Vec<Part>,
    /// The keys that do the same, for the row's far end.
    pub keys: String,
    /// The name its icon is looked up by.
    pub file: Option<String>,
    /// It is code, and stays in the coding font.
    pub code: bool,
}

/// How `text`, a candidate of a prompt of `kind`, is read. `name_n` is how many
/// characters of it name it, `skip` how many every candidate starts with and none
/// need repeat, and `prefix` how many number it.
pub(crate) fn entry(kind: PromptKind, text: &str, name_n: usize, skip: usize, prefix: usize) -> Entry {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let part = |from: usize, to: usize, ink, apart| Part { from: from.min(n), to: to.min(n).max(from.min(n)), ink, apart };
    // Without the blanks at either end of a stretch.
    let trim = |mut from: usize, mut to: usize| {
        while from < to && chars[from].is_whitespace() {
            from += 1;
        }
        while to > from && chars[to - 1].is_whitespace() {
            to -= 1;
        }
        (from, to)
    };
    let find = |from: usize, what: char| (from..n).find(|&i| chars[i] == what);
    // Where the last name in the path `from..to` starts. A directory's own slash is
    // at the end of its name and not in front of one.
    let base = |from: usize, to: usize| {
        (from..to.saturating_sub(1)).rev().find(|&i| chars[i] == '/').map_or(from, |i| i + 1)
    };
    let string = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
    let whole = || Entry { parts: vec![part(0, n, Ink::Text, false)], ..Entry::default() };

    let mut e = match kind {
        PromptKind::Command => {
            let (mut from, mut to) = trim(name_n, n);
            let mut keys = String::new();
            // The keys come last, in brackets. A docstring may end in a bracket too,
            // so every word in this one has to be a key.
            if to > from && chars[to - 1] == ')' {
                if let Some(open) = (from..to).rev().find(|&i| chars[i] == '(') {
                    let inside = string(open + 1, to - 1);
                    if !inside.is_empty() && inside.split(' ').all(|k| Key::from_token(k).is_some()) {
                        keys = inside;
                        (from, to) = trim(from, open);
                    }
                }
            }
            Entry { parts: vec![part(0, name_n, Ink::Text, false), part(from, to, Ink::Second, true)], keys, ..Entry::default() }
        }
        PromptKind::Buffer => {
            let (from, to) = trim(name_n, n);
            Entry {
                parts: vec![part(0, name_n, Ink::Text, false), part(from, to, Ink::Second, true)],
                file: Some(string(0, name_n.min(n))),
                ..Entry::default()
            }
        }
        PromptKind::Line => Entry {
            parts: vec![part(0, prefix, Ink::Third, false), part(prefix, n, Ink::Text, false)],
            code: true,
            ..Entry::default()
        },
        // `path:line:text`, split at the same two colons the app opens the hit by. The
        // text is what the search is for, so the directory gives way to it.
        PromptKind::Grep => match find(0, ':').and_then(|a| Some((a, find(a + 1, ':')?))) {
            Some((a, b)) => {
                let name = base(0, a);
                let (from, to) = trim(b + 1, n);
                Entry {
                    parts: vec![
                        part(name, a, Ink::Second, false),
                        part(a, b, Ink::Third, false),
                        part(from, to, Ink::Text, true),
                        part(0, name.saturating_sub(1), Ink::Third, true),
                    ],
                    file: Some(string(0, a)),
                    code: true,
                    ..Entry::default()
                }
            }
            None => Entry { code: true, ..whole() },
        },
        _ if matches!(kind, PromptKind::File | PromptKind::ProjectFile) || text.starts_with('/') || text.starts_with("~/") => {
            let name = base(skip.min(n), n);
            Entry {
                parts: vec![part(name, n, Ink::Text, false), part(skip, name.saturating_sub(1), Ink::Second, true)],
                file: Some(string(name, n)),
                ..Entry::default()
            }
        }
        // A picker of the image's. What it puts after a tab, or after a run of
        // blanks, is about the candidate and not its name.
        PromptKind::Lisp { .. } => {
            let tab = find(0, '\t').unwrap_or(n);
            let (start, _) = trim(0, tab);
            let wide = (start + 1..tab).find(|&i| chars[i] == ' ' && chars.get(i + 1) == Some(&' ')).unwrap_or(tab);
            // `[function]`, at the end of a name.
            let kind = match chars[..wide].last() {
                Some(']') => (0..wide).rev().find(|&i| chars[i] == '[').filter(|&i| i > start && chars[i - 1] == ' '),
                _ => None,
            };
            let name = trim(start, kind.unwrap_or(wide)).1;
            let mut parts = vec![part(start, name, Ink::Text, false)];
            for (from, to) in [(kind.unwrap_or(wide), wide), (wide, tab), (tab, n)] {
                let (from, mut to) = trim(from, to);
                while to > from && chars[to - 1] == ':' {
                    to -= 1;
                }
                parts.push(part(from, to, Ink::Second, true));
            }
            Entry { parts, ..Entry::default() }
        }
        _ => whole(),
    };
    e.parts.retain(|p| p.to > p.from);
    e
}

/// Where the rows of `text` start and end, in bytes, when it is set `w` pixels wide
/// and broken at blanks where it can be. The caret past a full last row starts one.
pub(crate) fn wrap_typed(text: &str, w: i32, measure: impl Fn(&str) -> i32) -> Vec<(usize, usize)> {
    let (mut rows, mut start, mut used, mut blank) = (Vec::new(), 0, 0, None);
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let cw = measure(&text[i..end]);
        if used + cw > w && i > start {
            let cut = blank.filter(|&b| b > start).unwrap_or(i);
            rows.push((start, cut));
            (start, blank) = (cut, None);
            used = measure(&text[start..i]);
        }
        used += cw;
        if c.is_whitespace() {
            blank = Some(end);
        }
    }
    rows.push((start, text.len()));
    rows
}

/// Where a floating palette goes, and how wide its list is when a preview stands
/// beside it. `u` is a line of the editor's own words, which its width is counted
/// in: a wide window should not make for a long walk from a name to its keys.
///
/// The top does not depend on how many candidates there are, so the words being
/// typed stay where they are while the list under them comes and goes.
pub(crate) fn palette_box(w: i32, avail: i32, u: i32, preview: bool) -> (Area, Option<i32>) {
    let most = w - 2 * u;
    if preview && most >= 50 * u && avail >= 22 * u {
        let bw = (66 * u).min(w * 92 / 100).min(most);
        let bh = (avail * 78 / 100).min(40 * u);
        let y = ((avail - bh) / 3).min(6 * u);
        return (Area { x: (w - bw) / 2, y, w: bw, h: bh }, Some(bw * 42 / 100));
    }
    let bw = (38 * u).min(most).max(1);
    (Area { x: (w - bw) / 2, y: (avail / 9).min(6 * u), w: bw, h: 0 }, None)
}

/// The words being typed, laid out: whatever is asked above them, and how many of
/// the list they match beside them.
struct Asked {
    above: Vec<String>,
    label: String,
    label_w: i32,
    rows: Vec<String>,
    /// Which row the caret is on, and how far along it.
    caret: (usize, i32),
    count: String,
    h: i32,
}

impl Renderer {
    /// The open prompt, in whichever of the two styles is configured. Nothing for
    /// `minibuffer`, for `:` and `/`, and with no prompt: the strip has it.
    pub(crate) fn draw_completion(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let Some(p) = editor.prompt.as_ref().filter(|_| popup_draws_input(editor)) else {
            return;
        };
        let tones = Tones::of(editor);
        let avail = (h - status_h).max(1);
        match editor.settings.completion_style {
            CompletionStyle::Center => self.draw_palette(editor, p, w, h, avail, &tones),
            _ => self.draw_sheet(editor, p, w, avail, &tones),
        }
    }

    fn draw_palette(&mut self, editor: &Editor, p: &Prompt, w: i32, h: i32, avail: i32, tones: &Tones) {
        let listing = p.completes();
        let (row_h, edge) = (self.list_row_h(p), self.air(6));
        let (mut b, split) = palette_box(w, avail, self.ui_h(Ui::body()), listing && p.has_preview_pane());
        let list_w = split.unwrap_or(b.w);
        let asked = self.asked(p, list_w - 2 * self.air(16), listing);
        let hair = self.hair();
        let rows = match split {
            Some(_) => ((b.h - asked.h - hair - 2 * edge) / row_h).max(0) as usize,
            None => {
                let room = ((avail - b.y - asked.h - hair - 3 * edge) / row_h).max(0) as usize;
                let rows = if listing { p.matches.len().clamp(1, ROWS).min(room) } else { 0 };
                b.h = asked.h + if rows > 0 { hair + 2 * edge + rows as i32 * row_h } else { 0 };
                rows
            }
        };

        // The page steps back a little. Towards its own ground and not towards black,
        // which is what makes this right on a light theme too.
        let t = self.entrance(Moving::Panel("palette")).clamp(0.0, 1.0);
        self.fill(0, 0, w, h, rgba(editor.settings.background, (96.0 * t) as u8));
        self.floating("palette", b, 16, tones, |me, b| {
            me.draw_asked(&asked, b.x + me.air(16), b.y, list_w - 2 * me.air(16), tones);
            if rows == 0 {
                return;
            }
            let line = me.pt(me.look.border);
            me.fill(b.x + line, b.y + asked.h, list_w - line, hair, tones.rule);
            let list = Area { x: b.x, y: b.y + asked.h + hair, w: list_w, h: b.h - asked.h - hair };
            me.draw_candidates(editor, p, list, rows, tones);
            if split.is_some() {
                let beside = Area { x: b.x + list_w, y: b.y + line, w: b.w - list_w - line, h: b.h - 2 * line };
                me.fill(beside.x, beside.y, hair, beside.h, tones.rule);
                me.draw_preview(editor, Area { x: beside.x + hair, w: beside.w - hair, ..beside }, tones);
            }
        });
    }

    /// The `bottom` style: the same surface standing on the status strip, round only
    /// where it does not touch the window.
    fn draw_sheet(&mut self, editor: &Editor, p: &Prompt, whole: i32, avail: i32, tones: &Tones) {
        let (row_h, edge) = (self.list_row_h(p), self.air(6));
        // As wide as the strip it stands on, which panes that are cards bring in from
        // the sides of the window.
        let side = self.pt(self.look.pane_gap);
        let w = (whole - 2 * side).max(1);
        let asked = self.asked(p, w - 2 * self.air(16), true);
        let hair = self.hair();
        // A line of the document stays in sight above it.
        let room = ((avail - self.line_h - asked.h - hair - 2 * edge) / row_h).max(0) as usize;
        let rows = p.matches.len().clamp(1, ROWS).min(room);
        let box_h = (asked.h + if rows > 0 { hair + 2 * edge + rows as i32 * row_h } else { 0 }).min(avail);
        let t = self.entrance(Moving::Panel("palette"));
        self.fill(0, 0, whole, avail, rgba(editor.settings.background, (70.0 * t.clamp(0.0, 1.0)) as u8));
        let up = (self.pt(6) as f32 * (1.0 - t)).round().max(0.0) as i32;
        let b = Area { x: side, y: avail - box_h + up, w, h: box_h };
        self.faded(t, |me| {
            me.set_clip(Area { x: 0, y: 0, w: whole, h: avail });
            me.spot(b, Spot::Panel("palette"));
            let r = me.radius();
            me.cast(b, r, 12);
            let line = me.pt(me.look.border);
            if line > 0 {
                me.fill_round_ends(b.x, b.y, b.w, b.h, r, tones.edge, (true, false));
            }
            me.fill_round_ends(b.x, b.y + line, b.w, b.h - line, (r - line).max(0), tones.ground, (true, false));
            me.draw_asked(&asked, b.x + me.air(16), b.y, w - 2 * me.air(16), tones);
            if rows > 0 {
                me.fill(b.x, b.y + asked.h, b.w, hair, tones.rule);
                let list = Area { x: b.x, y: b.y + asked.h + hair, w, h: b.h - asked.h - hair };
                me.draw_candidates(editor, p, list, rows, tones);
            }
            me.clear_clip();
        });
    }

    /// A row of `p`'s list: as tall as whichever font its candidates are in.
    fn list_row_h(&self, p: &Prompt) -> i32 {
        match p.kind {
            PromptKind::Line | PromptKind::Grep => self.line_h.max(self.ui_h(Ui::body())) + self.air(4),
            _ => self.row_h(),
        }
    }

    /// Lay out what is asked and what has been typed, `w` pixels wide.
    fn asked(&self, p: &Prompt, w: i32, listing: bool) -> Asked {
        let small = Ui::small();
        let label = title_of(&p.label);
        // No count of a list that can be seen whole.
        let long = listing && p.items.len() > ROWS;
        let count = match (long, p.matches.len(), p.items.len()) {
            (false, ..) => String::new(),
            (_, n, all) if n == all => all.to_string(),
            (_, n, all) => format!("{n} / {all}"),
        };
        let count_w = if long { self.ui_w(&count, small) + self.air(12) } else { 0 };
        // A short label is a word in front of what is typed. A question is a sentence
        // of its own, and has a line for it.
        let own_line = p.kind == PromptKind::Confirm || label.contains('?') || self.ui_w(label, TYPED) > w * 2 / 5;
        let (above, label) = match own_line {
            true => (wrap_by(label, w, |s| self.ui_w(s, Ui::body().bold())), String::new()),
            false => (Vec::new(), label.to_string()),
        };
        let label_w = if label.is_empty() { 0 } else { self.ui_w(&label, TYPED) + self.air(10) };
        let room = (w - label_w - count_w).max(self.pt(40));
        let ends = wrap_typed(&p.text, room, |s| self.ui_w(s, TYPED));
        let at = p.text.char_indices().nth(p.cursor()).map_or(p.text.len(), |(b, _)| b);
        let on = ends.iter().rposition(|&(from, _)| from <= at).unwrap_or(0);
        // The rows up to the caret's, so that a pasted page cannot push the list off
        // the window.
        let first = (on + 1).saturating_sub(6);
        let caret_x = self.ui_w(&p.text[ends[on].0..at], TYPED);
        let rows: Vec<String> = ends[first..].iter().take(6).map(|&(a, b)| p.text[a..b].to_string()).collect();
        let above_h = if above.is_empty() { 0 } else { above.len() as i32 * self.ui_h(Ui::body()) + self.air(6) };
        let h = 2 * self.air(11) + above_h + rows.len() as i32 * self.ui_h(TYPED);
        Asked { above, label, label_w, rows, caret: (on - first, caret_x), count, h }
    }

    fn draw_asked(&mut self, a: &Asked, x: i32, y: i32, w: i32, tones: &Tones) {
        let (body, small) = (Ui::body(), Ui::small());
        let mut y = y + self.air(11);
        for line in &a.above {
            self.ui_text(line, x, y, tones.text, body.bold());
            y += self.ui_h(body);
        }
        if !a.above.is_empty() {
            y += self.air(6);
        }
        let lh = self.ui_h(TYPED);
        self.ui_text(&a.label, x, y, tones.third, TYPED);
        let tx = x + a.label_w;
        for (i, row) in a.rows.iter().enumerate() {
            self.ui_text(row, tx, y + i as i32 * lh, tones.text, TYPED);
        }
        let thick = self.pt(2);
        self.fill(tx + a.caret.1, y + a.caret.0 as i32 * lh + self.pt(1), thick, lh - 2 * self.pt(1), tones.accent);
        let count_y = y + self.ui_ascent(TYPED) - self.ui_ascent(small);
        self.ui_right(&a.count, x + w, count_y, tones.third, small);
    }

    /// The candidates, `rows` of them, in `b`.
    fn draw_candidates(&mut self, editor: &Editor, p: &Prompt, b: Area, rows: usize, tones: &Tones) {
        let (edge, row_h) = (self.air(6), self.list_row_h(p));
        let right = if p.matches.len() > rows { edge.max(self.lane()) } else { edge };
        let row_at = |i: usize| Area { x: b.x + edge, y: b.y + edge + i as i32 * row_h, w: b.w - edge - right, h: row_h };
        // `visible` has already scrolled the list to hold the chosen one.
        let shown = p.visible(rows);
        if shown.is_empty() {
            let short = p.kind == PromptKind::Grep && p.text.chars().count() < 2;
            let said = if short { "Type to search" } else { "No matches" };
            let at = row_at(0);
            self.ui_text(said, at.x + self.air(10), self.mid(at.y, row_h, Ui::body()), tones.third, Ui::body());
            return;
        }
        let chosen = shown.iter().position(|&(_, _, on)| on);
        let first = p.selected - chosen.unwrap_or(0).min(p.selected);
        let r = self.radius_in(edge);
        let (top, end) = (b.y + edge, b.y + edge + rows as i32 * row_h);
        if let Some(i) = chosen {
            self.chosen_row("palette", row_at(i), (top, end), r, tones);
        }
        let skip = p.shared_dir();
        let lit = tones.on_chosen(editor);
        for (i, &(item, text, on)) in shown.iter().enumerate() {
            let at = row_at(i);
            self.press_row("palette", first + i, at, r, Spot::Candidate(first + i), tones);
            let e = entry(p.kind, text, p.name_of(text).chars().count(), skip, p.prefix);
            self.draw_entry(editor, p, item, text, &e, at, if on { &lit } else { tones });
        }
        self.draw_list_bar(b, (top, end), first, shown.len(), p.matches.len(), tones.text);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_entry(&mut self, editor: &Editor, p: &Prompt, item: usize, text: &str, e: &Entry, row: Area, tones: &Tones) {
        let (body, small, pad) = (Ui::body(), Ui::small(), self.air(10));
        let mut x = row.x + pad;
        let mut end = row.x + row.w - pad;
        if !e.keys.is_empty() {
            let kw = self.keys_w(&e.keys);
            self.draw_keys(&e.keys, end - kw, row.y, row.h, tones.key);
            end -= kw + pad;
        }
        let y = self.mid(row.y, row.h, body);
        if let Some(kind) = e.file.as_deref().and_then(|f| editor.file_kinds.of(f)) {
            let side = self.ui_h(body) * 9 / 10;
            let color = rgb(editor.theme.color(kind.face, editor.settings.foreground));
            let color = if kind.face == HlKind::Default { tones.second } else { color };
            self.draw_icon(&kind.icon, x, row.y + (row.h - side) / 2, side, color);
            x += side + self.air(8);
        }
        let chars: Vec<char> = text.chars().collect();
        let hits = p.match_spans(text);
        // A line of this buffer is drawn in the colours it has in it.
        let runs = if p.kind == PromptKind::Line { line_colours(&editor.buffer, item, p.prefix) } else { Vec::new() };
        let style = |i: usize, ink: Ink| {
            let hit = hits.iter().any(|&(s, e)| i >= s && i < e);
            let run = runs.iter().rev().find(|&&(s, e, _)| i >= s && i < e);
            let color = match (hit, run, ink) {
                (true, ..) => tones.accent,
                (_, Some(&(_, _, k)), _) => rgb(editor.theme.color(k, editor.settings.foreground)),
                (_, _, Ink::Text) => tones.text,
                (_, _, Ink::Second) => tones.second,
                (_, _, Ink::Third) => tones.third,
            };
            (color, hit)
        };
        for (nth, part) in e.parts.iter().enumerate() {
            if part.apart && nth > 0 {
                x += self.air(12);
            }
            let ui = if nth > 0 && !e.code { small } else { body };
            let text = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
            let mut at = part.from;
            // A hit far along a line is brought into sight, which is all a line of a
            // file nobody has open is in the list for.
            let room = ((end - x) / self.cell_w.max(1)).max(0) as usize;
            if let (PromptKind::Grep, Ink::Text, Some(&(s, e))) = (p.kind, part.ink, hits.iter().find(|h| h.0 >= part.from)) {
                if e.min(part.to) > part.from + room.saturating_sub(1) && s < part.to {
                    at = s.saturating_sub(room / 3).max(part.from);
                    x = self.draw_str("…", x, row.y + (row.h - self.line_h) / 2, tones.third);
                }
            }
            let wide = |me: &Self, s: &str, bold: bool| match e.code {
                true => str_cells(s) as i32 * me.cell_w,
                false => me.ui_w(s, if bold { ui.bold() } else { ui }),
            };
            // Where the last piece has to end: short of the row's end by an ellipsis,
            // when there is more of this than the row holds.
            let whole = x + wide(self, &text(at, part.to), false) <= end;
            let last = if whole { end + self.pt(2) } else { end - wide(self, "…", false) };
            while at < part.to {
                let (color, hit) = style(at, part.ink);
                let to = (at + 1..part.to).find(|&i| style(i, part.ink) != (color, hit)).unwrap_or(part.to);
                let mut piece = text(at, to);
                let mut w = wide(self, &piece, hit);
                let cut = x + w > last;
                if cut {
                    let rest = text(at, part.to);
                    piece = match e.code {
                        true => truncate(&rest, ((end - x) / self.cell_w.max(1)).max(0) as usize),
                        false => self.ui_fit(&rest, end - x, if hit { ui.bold() } else { ui }),
                    };
                    w = 0;
                }
                match e.code {
                    true => {
                        self.draw_weighted(&piece, x, row.y + (row.h - self.line_h) / 2, color, hit);
                    }
                    false => {
                        let ui = if hit { ui.bold() } else { ui };
                        self.ui_text(&piece, x, self.beside(y, ui), color, ui);
                    }
                }
                if cut {
                    return;
                }
                x += w;
                at = to;
            }
        }
    }

    /// What the chosen candidate is: the file, the buffer, the line. The app reads it
    /// into [`Editor::preview`]; this only lays it out.
    fn draw_preview(&mut self, editor: &Editor, b: Area, tones: &Tones) {
        let (body, small) = (Ui::body(), Ui::small());
        let fg = editor.settings.foreground;
        let Some(pv) = editor.preview.as_ref().filter(|pv| !pv.lines.is_empty()) else {
            let said = "No preview";
            let x = b.x + (b.w - self.ui_w(said, body)) / 2;
            self.ui_text(said, x, self.mid(b.y, b.h, body), tones.third, body);
            return;
        };
        let pad = self.air(14);
        let head = self.ui_h(TYPED) + 2 * self.air(11);
        let folder = pv.title.ends_with('/');
        let mut x = b.x + pad;
        let y = self.mid(b.y, head, body);
        if let Some(kind) = editor.file_kinds.of(&pv.title) {
            let side = self.ui_h(body) * 9 / 10;
            let icon = kind.icon.clone();
            self.draw_icon(&icon, x, b.y + (head - side) / 2, side, tones.second);
            x += side + self.air(8);
        }
        let title = self.ui_fit(&pv.title, b.x + b.w - pad - x, body);
        self.ui_text(&title, x, y, tones.second, body);

        // Cut at the panel's edge and not with an ellipsis: this is a page seen
        // through a window, and not a list of sentences. Whole lines of it, though,
        // and whole letters.
        let page = Area { x: b.x, y: b.y + head, w: b.w - self.air(6), h: b.h - head - self.air(6) };
        if folder {
            self.set_clip(page);
            let row_h = self.ui_h(body) + self.air(4);
            for (i, line) in pv.lines.iter().take((page.h / row_h).max(0) as usize).enumerate() {
                let ry = page.y + i as i32 * row_h;
                let mut x = b.x + pad;
                if let Some(kind) = editor.file_kinds.of(line) {
                    let side = self.ui_h(body) * 9 / 10;
                    let color = if kind.face == HlKind::Default { tones.second } else { rgb(editor.theme.color(kind.face, fg)) };
                    self.draw_icon(&kind.icon, x, ry + (row_h - side) / 2, side, color);
                    x += side + self.air(8);
                }
                self.ui_text(line, x, self.mid(ry, row_h, body), tones.text, body);
            }
        } else {
            let lh = self.line_h;
            let rows = (page.h / lh).max(0) as usize;
            let start = pv.focus.map_or(pv.first, |f| f.saturating_sub(rows / 3)).max(pv.first);
            let digits = (pv.first + pv.lines.len()).to_string();
            let num_w = self.ui_w(&digits, small);
            let text_x = b.x + pad + num_w + self.air(12);
            let cols = ((page.x + page.w - self.air(4) - text_x) / self.cell_w.max(1)).max(0) as usize;
            let here = pv.focus.filter(|l| (start..start + rows).contains(l));
            if let Some(l) = here {
                let ly = page.y + (l - start) as i32 * lh;
                self.fill_rounded(b.x + self.air(6), ly, b.w - 2 * self.air(6), lh, self.radius_in(self.air(6)), tones.chosen);
            }
            // For a line of wide letters, which are more than a cell each.
            self.set_clip(Area { w: page.w - self.air(4), ..page });
            for (r, l) in (start..pv.first + pv.lines.len()).take(rows).enumerate() {
                let ly = page.y + r as i32 * lh;
                let focus = here == Some(l);
                let ny = ly + self.ascent - self.ui_ascent(small);
                let ink = if focus { tones.accent } else { tones.third };
                self.ui_right(&(l + 1).to_string(), b.x + pad + num_w, ny, ink, small);
                let runs = pv.runs.get(l - pv.first).map(Vec::as_slice).unwrap_or(&[]);
                let style = |i: usize| {
                    let run = runs.iter().rev().find(|&&(s, e, _)| i >= s && i < e);
                    (run.map_or(tones.text, |&(_, _, k)| rgb(editor.theme.color(k, fg))), false)
                };
                let line: String = pv.lines[l - pv.first].chars().take(cols).collect();
                self.draw_styled(&line, text_x, ly, style);
            }
        }
        self.clear_clip();
    }
}

/// The colours line `line` of `buf` has in it, moved along by the `prefix` that
/// numbers it in the list.
///
/// They cost nothing: the buffer is highlighted already, so the list shows the
/// colours the text has behind it by construction, with no parser asked about a line
/// torn out of its context.
///
/// ponytail: a grep hit has none, being out of a file nobody has opened. The app,
/// which links the highlighter, could send them with the hit.
pub(crate) fn line_colours(buf: &Buffer, line: usize, prefix: usize) -> Vec<(usize, usize, HlKind)> {
    if line >= buf.len_lines() {
        return Vec::new();
    }
    let (start, end) = (buf.line_start(line), buf.line_end(line));
    let on_it = buf.highlights.iter().filter(|s| s.end > start && s.start < end);
    on_it.map(|s| (s.start.max(start) - start + prefix, s.end.min(end) - start + prefix, s.kind)).collect()
}

/// A prompt's label as a title: `"Find file: "` is `"Find file"`.
pub(crate) fn title_of(label: &str) -> &str {
    label.trim().trim_end_matches(':').trim_end()
}
