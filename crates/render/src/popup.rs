//! The floating surfaces: what they have in common, and the small ones.
//!
//! Every one of them is [`Renderer::floating`], a panel in the look's shape that
//! fades in where it stands, drawn in one set of [`Tones`]. Keys are keycaps, the
//! chosen row is a block that travels, and whatever can be pressed says so with a
//! [`Spot`] as it is drawn, so that the mouse is aimed at the picture and not at a
//! second copy of its arithmetic.
//!
//! Here are completion at the cursor with its documentation, the right-click menu,
//! the hover box and the notice. The picker is `palette.rs`, which-key is
//! `which_key.rs` and a transient `transient.rs`.

use super::*;

/// What a floating surface is drawn in, from the theme.
#[derive(Clone, Copy)]
pub(crate) struct Tones {
    /// The panel's ground, and the line round it.
    pub ground: Color,
    pub edge: Color,
    /// Text at its three strengths, and the accent.
    pub text: Color,
    pub second: Color,
    pub third: Color,
    pub accent: Color,
    /// A hairline inside the panel.
    pub rule: Color,
    /// The ground of the chosen row, and of the one under the pointer.
    pub chosen: Color,
    pub hover: Color,
    /// A keycap, and the line round that.
    pub cap: Color,
    pub cap_edge: Color,
    /// What which-key writes a key, a command and a group of more keys in.
    pub key: Color,
    pub does: Color,
    pub group: Color,
}

/// How much of the text's colour is in the ground of what the pointer is on, in a
/// keycap and in the line round one; and how much of the accent in what is chosen.
/// Pages (`scene_paint.rs`) mix theirs with the same, since a button there and a row
/// here are one kind of thing.
pub(crate) const HOVER: f32 = 0.06;
pub(crate) const CAP: f32 = 0.08;
pub(crate) const CAP_EDGE: f32 = 0.20;
pub(crate) const CHOSEN: f32 = 0.17;

impl Tones {
    /// `lift` is how much lighter than the theme's panel this one is, for a panel
    /// that stands on another.
    pub(crate) fn of(editor: &Editor, lift: f32) -> Self {
        Self::on(editor, popup_bg(editor, lift))
    }

    /// The same on a ground that is no panel's: the modeline's, a chosen row's.
    pub(crate) fn on(editor: &Editor, ground: [f32; 3]) -> Self {
        let fg = editor.settings.foreground;
        let at = |t: f32| rgb(mix(ground, fg, t));
        let accent = accent(editor);
        Tones {
            ground: rgb(ground),
            edge: rgb(editor.theme.color(HlKind::PopupBorder, mix(ground, fg, 0.16))),
            text: rgb(fg),
            second: rgb(quiet(editor, ground, 1.0)),
            third: rgb(quiet(editor, ground, 0.72)),
            accent: rgb(accent),
            rule: rgb(mix(ground, divider_shade(editor), 0.9)),
            chosen: rgb(chosen_ground(editor, ground)),
            hover: at(HOVER),
            cap: at(CAP),
            cap_edge: at(CAP_EDGE),
            key: rgb(editor.theme.color(HlKind::Constant, fg)),
            does: rgb(editor.theme.color(HlKind::Function, fg)),
            group: rgb(editor.theme.color(HlKind::Keyword, fg)),
        }
    }
}

/// The bar under the chosen row: the theme's own selection, as far from `ground` as it
/// takes to be seen on it.
pub(crate) fn chosen_ground(editor: &Editor, ground: [f32; 3]) -> [f32; 3] {
    let accent = accent(editor);
    let bar = editor.theme.color(HlKind::Region, mix(ground, accent, CHOSEN));
    let far: f32 = (0..3).map(|i| (bar[i] - ground[i]).abs()).sum();
    if far < 0.16 { mix(bar, accent, 0.16) } else { bar }
}

/// Words that are not what is being read: the theme's own colour for a comment, as
/// far towards the text as it takes to be read on `ground`.
pub(crate) fn quiet(editor: &Editor, ground: [f32; 3], t: f32) -> [f32; 3] {
    let fg = editor.settings.foreground;
    mix(ground, editor.theme.color(HlKind::Comment, mix(ground, fg, 0.62)), t)
}

/// Something in a floating surface that the pointer can be on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    /// The panel itself, by its name. Nothing to press, and nothing under it to
    /// press either.
    Panel(&'static str),
    /// A row of the open prompt's list, counted from the first match.
    Candidate(usize),
    /// A row of the completion at the cursor.
    Completion(usize),
    /// What typing these keys does, as a keymap spells them.
    Keys(String),
    /// The next page of which-key.
    NextPage,
    /// The notice's way out.
    CloseNotice,
}

/// The caps a key sequence is drawn as, one to a key: `C-x`, `f`, and `esc` for
/// what a keymap calls `<esc>`.
pub(crate) fn caps(keys: &str) -> impl Iterator<Item = &str> {
    keys.split(' ')
        .filter(|k| !k.is_empty())
        .map(|k| k.strip_prefix('<').and_then(|k| k.strip_suffix('>')).filter(|k| !k.is_empty()).unwrap_or(k))
}

/// Most rows of completion at the cursor. More would hide the code being written.
const POINT_ROWS: usize = 10;

/// Widest a name gets there, in cells. A candidate is an identifier; past this it
/// is a signature, and the box has stopped floating over the code and started
/// replacing it.
const POINT_COLS: usize = 48;

/// The same for its documentation, which is prose.
const DOC_COLS: usize = 56;

/// Rows of a notice: enough to read an answer in, short enough that the code you
/// asked about stays visible.
const NOTICE_ROWS: i32 = 14;

impl Renderer {
    // --- what they share ----------------------------------------------------

    /// The thinnest line there is on this display.
    pub(crate) fn hair(&self) -> i32 {
        (self.pt(1) / 2).max(1)
    }

    /// Where a line of `ui` starts in a row `h` tall whose top is `y`.
    pub(crate) fn mid(&self, y: i32, h: i32, ui: Ui) -> i32 {
        y + (h - self.ui_h(ui)) / 2
    }

    /// Where a line of `ui` starts so as to stand on the baseline of the
    /// [`Ui::body`] line at `y`.
    pub(crate) fn beside(&self, y: i32, ui: Ui) -> i32 {
        y + self.ui_ascent(Ui::body()) - self.ui_ascent(ui)
    }

    /// How tall a row of one line of the editor's own words is.
    pub(crate) fn row_h(&self) -> i32 {
        self.ui_h(Ui::body()) + self.air(8)
    }

    /// Whether the pointer is in `a`.
    pub(crate) fn over(&self, a: Area) -> bool {
        self.pointer.is_some_and(|(x, y)| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h)
    }

    /// Say that `a` can be pressed.
    pub(crate) fn spot(&mut self, a: Area, spot: Spot) {
        self.spots.push((a, spot));
    }

    /// A panel at `a`, and in it whatever `draw` draws: fading in, and rising the
    /// last few points into its place. What is in it is right from the first frame.
    pub(crate) fn floating(
        &mut self,
        name: &'static str,
        a: Area,
        lift: i32,
        tones: &Tones,
        draw: impl FnOnce(&mut Self, Area),
    ) {
        let t = self.entrance(Moving::Panel(name));
        let up = (self.pt(6) as f32 * (1.0 - t)).round() as i32;
        let a = Area { y: a.y + up, ..a };
        self.faded(t, |me| {
            me.spot(a, Spot::Panel(name));
            me.surface(a, tones.ground, tones.edge, lift);
            draw(me, a);
        });
    }

    /// The chosen row's ground, on its way from the row that was chosen before.
    /// `top` and `end` are the list's, which a springy look must not leave.
    pub(crate) fn chosen_row(&mut self, list: &'static str, row: Area, (top, end): (i32, i32), r: i32, tones: &Tones) {
        let y = top + self.toward(Moving::Row(list), (row.y - top) as f32).round() as i32;
        self.fill_rounded(row.x, y.min(end - row.h).max(top), row.w, row.h, r, tones.chosen);
    }

    /// Row `i` of `list`, which can be pressed: lit while the pointer is on it.
    pub(crate) fn press_row(&mut self, list: &'static str, i: usize, row: Area, r: i32, spot: Spot, tones: &Tones) {
        self.spot(row, spot);
        if self.over(row) {
            let t = self.entrance(Moving::Hover(list, i as u64));
            self.faded(t, |me| me.fill_rounded(row.x, row.y, row.w, row.h, r, tones.hover));
        }
    }

    /// How tall a keycap is, and how wide one with `key` on it.
    pub(crate) fn cap_h(&self) -> i32 {
        self.ui_h(Ui::small()) + self.pt(2)
    }

    fn cap_w(&self, key: &str) -> i32 {
        (self.ui_w(key, Ui::small()) + self.pt(10)).max(self.cap_h())
    }

    /// How wide [`Renderer::draw_keys`] draws `keys`.
    pub(crate) fn keys_w(&self, keys: &str) -> i32 {
        let w: i32 = caps(keys).map(|k| self.cap_w(k) + self.pt(3)).sum();
        (w - self.pt(3)).max(0)
    }

    /// The cap itself. Its line is a hair whatever the look's border is: a thick one
    /// round something this small is most of it.
    pub(crate) fn keycap(&mut self, a: Area, cap: Color, edge: Color) {
        let r = self.radius().min(self.pt(4));
        let line = if self.look.border == 0 { 0 } else { self.hair() };
        if line > 0 {
            self.fill_rounded(a.x, a.y, a.w, a.h, r, edge);
        }
        self.fill_rounded(a.x + line, a.y + line, a.w - 2 * line, a.h - 2 * line, (r - line).max(0), cap);
    }

    /// `keys` as keycaps, in the middle of a row `h` tall. Answers the x after them.
    pub(crate) fn draw_keys(&mut self, keys: &str, x: i32, y: i32, h: i32, ink: Color, tones: &Tones) -> i32 {
        let (tall, small) = (self.cap_h(), Ui::small());
        let top = y + (h - tall) / 2;
        let mut at = x;
        for key in caps(keys) {
            let w = self.cap_w(key);
            let tx = at + (w - self.ui_w(key, small)) / 2;
            self.ui_text(key, tx, self.mid(top, tall, small), if ink == tones.text { tones.key } else { ink }, small.bold());
            at += w + self.pt(3);
        }
        (at - self.pt(3)).max(x)
    }

    // --- completion at the cursor ---------------------------------------------

    /// Candidates for the word being typed, in a box hanging off the caret, with
    /// their names under that word.
    ///
    /// Nothing behind it is dimmed: the code around the cursor is what you are
    /// choosing against. It yields to an open prompt, and needs a caret on screen.
    pub(crate) fn draw_completion_at_point(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let (Some(c), Some(caret)) = (editor.completion(), self.caret) else {
            return;
        };
        if c.rows.is_empty() || editor.prompt.is_some() {
            return;
        }
        let tones = Tones::of(editor, 0.03);
        let (cw, small) = (self.cell_w, Ui::small());
        let row_h = self.line_h.max(self.cap_h()) + self.air(4);
        let (edge, pad) = (self.air(4), self.air(6));
        let right = if c.rows.len() > POINT_ROWS { edge.max(self.lane()) } else { edge };
        let chip = self.cap_h();
        // Every column is sized against the whole list and not the rows on screen,
        // so that going down it does not shuffle the layout under the selection.
        // The image sends a hundred of them at most.
        let parsed: Vec<Row<'_>> = c.rows.iter().map(|s| Row::parse(s)).collect();
        let name_w = parsed.iter().map(|r| str_cells(r.label)).max().unwrap_or(0).clamp(1, POINT_COLS) as i32 * cw;
        let detail_w = parsed.iter().map(|r| self.ui_w(r.detail, small)).max().unwrap_or(0).min(POINT_COLS as i32 / 2 * cw);
        let gap = if detail_w > 0 { self.air(16) } else { 0 };
        let before = edge + pad / 2 + chip + pad;
        let box_w = (before + name_w + gap + detail_w + pad + right).min(w.max(1));
        let typed = editor.buffer.cursor.saturating_sub(c.at);
        let x = caret.x - typed as i32 * caret.cw - before;
        let (b, shown) = point_popup(caret, x, box_w, (w, h - status_h), row_h, edge, c.rows.len().min(POINT_ROWS));
        if shown == 0 {
            return;
        }
        let word = editor.buffer.slice_string(c.at.min(editor.buffer.cursor), editor.buffer.cursor);

        let mut placed = b;
        self.floating("completion", b, 8, &tones, |me, b| {
            placed = b;
            let r = me.radius_in(edge);
            let (first, rows) = c.visible(shown);
            let row_at = |i: usize| Area { x: b.x + edge, y: b.y + edge + i as i32 * row_h, w: b.w - edge - right, h: row_h };
            let list = (b.y + edge, b.y + b.h - edge);
            if (first..first + rows.len()).contains(&c.selected) {
                me.chosen_row("completion", row_at(c.selected - first), list, r, &tones);
            }
            for i in 0..rows.len() {
                let (row, at) = (&parsed[first + i], row_at(i));
                me.press_row("completion", first + i, at, r, Spot::Completion(first + i), &tones);
                me.kind_chip(editor, row, at.x + pad / 2, at.y + (row_h - chip) / 2, chip, &tones);

                let y = at.y + (row_h - me.line_h) / 2;
                let nx = b.x + before;
                let room = b.w - before - pad - right;
                let name = truncate(row.label, (room / cw.max(1)).max(0) as usize);
                // The part already typed is the part that matched.
                let hit = common_start(&name, &word);
                let mid = me.draw_weighted(&name[..hit], nx, y, tones.accent, true);
                let end = me.draw_str(&name[hit..], mid, y, tones.text);
                // The detail is what gives when there is no room: half a type can
                // still be recognised, and half a name cannot.
                let left = nx + room - end - gap;
                let detail = me.ui_fit(row.detail, left.max(0), small);
                let dy = y + me.ascent - me.ui_ascent(small);
                me.ui_right(&detail, nx + room, dy, tones.second, small);
            }
            me.draw_list_bar(b, list, first, rows.len(), c.rows.len(), tones.text);
        });
        let up = b.y < caret.y;
        let deep = if up { placed.y + placed.h } else { h - status_h - placed.y };
        self.draw_completion_doc(editor, c, placed, (w, deep), up);
    }

    /// What kind of thing a candidate is: a letter on a square of its kind's own
    /// colour, which is the one part of a row that is read without reading it.
    fn kind_chip(&mut self, editor: &Editor, row: &Row<'_>, x: i32, y: i32, side: i32, tones: &Tones) {
        let color = editor.theme.color(row.kind, editor.settings.foreground);
        let ui = Ui::small().bold();
        let r = self.radius().min(self.pt(4));
        let faint = Color { a: 46, ..rgb(color) };
        self.fill_rounded(x, y, side, side, r, faint);
        let mark = self.ui_fit(row.badge(), side, ui);
        let ink = if row.kind == HlKind::Default { tones.second } else { rgb(color) };
        self.ui_text(&mark, x + (side - self.ui_w(&mark, ui)) / 2, self.mid(y, side, ui), ink, ui);
    }

    /// The documentation of the chosen candidate, in a second box beside the first.
    ///
    /// Beside the list and never above or below it: the two have to read as one object
    /// ([`beside`]). It has its own height, up to `deep`, since a candidate with a
    /// paragraph to it is the ordinary case, and grows away from the caret: down from
    /// the list's top, or `up` from its foot where the list stands over the line being
    /// typed.
    ///
    /// In the coding font, since it starts with a signature, and coloured through
    /// `doc_spans`, which the app fills in: see [`Completion::doc_spans`]. Only down to
    /// the first gap, where there is one. That much is a signature, and in the prose
    /// after it a parser finds keywords that are only words.
    fn draw_completion_doc(&mut self, editor: &Editor, c: &Completion, list: Area, (w, deep): (i32, i32), up: bool) {
        if c.doc.is_empty() {
            return;
        }
        let tones = Tones::of(editor, 0.01);
        let (cw, lh) = (self.cell_w, self.line_h);
        let (px, py) = (self.air(12), self.air(8));
        let cols = c.doc.iter().map(|s| str_cells(s)).max().unwrap_or(0).clamp(1, DOC_COLS) as i32;
        let Some((x, box_w)) = beside(list, cols * cw + 2 * px, 20 * cw + 2 * px, w, self.pt(6)) else {
            return;
        };
        let cols = ((box_w - 2 * px) / cw.max(1)).max(1);
        let room = ((deep - 2 * py) / lh.max(1)).max(0) as usize;
        let signature = c.doc.iter().position(|l| l.trim().is_empty()).unwrap_or(c.doc.len());
        // Each row with where it starts in the lines joined by newlines, which is what
        // the parser was handed and so what `doc_spans` are offsets into.
        let mut rows: Vec<(usize, &str, bool)> = Vec::new();
        let mut at = 0;
        for (i, line) in c.doc.iter().enumerate() {
            for (from, to) in wrap_typed(line, cols, |s| str_cells(s) as i32) {
                rows.push((at + line[..from].chars().count(), line[from..to].trim_end(), i < signature));
            }
            at += line.chars().count() + 1;
        }
        rows.truncate(POINT_ROWS.min(room));
        if rows.is_empty() {
            return;
        }
        let box_h = 2 * py + rows.len() as i32 * lh;
        let y = if up { list.y + list.h - box_h } else { list.y };
        let b = Area { x, y, w: box_w, h: box_h };
        let fg = editor.settings.foreground;
        self.floating("completion-doc", b, 8, &tones, |me, b| {
            let mut si = 0usize;
            let spans = c.doc_spans.as_deref().unwrap_or(&[]);
            for (i, &(at, text, code)) in rows.iter().enumerate() {
                let (next, runs) = spans_for_line(spans, si, at, at + text.chars().count());
                si = next;
                let style = |i: usize| {
                    let run = runs.iter().find(|&&(s, e, _)| code && (s..e).contains(&i));
                    (run.map_or(tones.second, |&(_, _, k)| rgb(editor.theme.color(k, fg))), false)
                };
                me.draw_styled(text, b.x + px, b.y + py + i as i32 * lh, style);
            }
        });
    }

    /// `text` in the coding font with each character's colour and weight from
    /// `style(index)`, drawn as runs of equal style so that a row is a few blits and
    /// not one to a glyph.
    pub(crate) fn draw_styled(&mut self, text: &str, x: i32, y: i32, style: impl Fn(usize) -> (Color, bool)) -> i32 {
        let chars: Vec<char> = text.chars().collect();
        let (mut x, mut at) = (x, 0);
        while at < chars.len() {
            let s = style(at);
            let end = (at + 1..chars.len()).find(|&i| style(i) != s).unwrap_or(chars.len());
            let piece: String = chars[at..end].iter().collect();
            x = self.draw_weighted(&piece, x, y, s.0, s.1);
            at = end;
        }
        x
    }

    // --- the right-click menu -----------------------------------------------

    /// Where the right-click menu sits, and each of its rows. The drawing and
    /// [`Renderer::context_menu_row`] both ask here, so that what is pressed is what
    /// is seen.
    pub(crate) fn menu_layout(&self, menu: &ContextMenu, w: i32, h: i32) -> (Area, Vec<Area>) {
        let ui = Ui::body();
        let (edge, pad, row_h) = (self.air(4), self.air(8), self.ui_h(ui) + self.air(6));
        let label = menu.items.iter().map(|i| self.ui_w(i.label, ui)).max().unwrap_or(0);
        let keys = menu.items.iter().map(|i| self.keys_w(&i.keys)).max().unwrap_or(0);
        let gap = if keys > 0 { self.air(24) } else { 0 };
        let box_w = 2 * (edge + pad) + label.max(self.pt(96)) + gap + keys;
        let rule = |i: &zemacs_core::MenuItem| if i.ruled { self.air(4) * 2 + self.hair() } else { 0 };
        let box_h = 2 * edge + menu.items.iter().map(|i| row_h + rule(i)).sum::<i32>();
        let (x, y) = pointer_origin((menu.x, menu.y), box_w, box_h, w, h);
        let mut at = y + edge;
        let rows = menu
            .items
            .iter()
            .map(|i| {
                at += rule(i) + row_h;
                Area { x: x + edge, y: at - row_h, w: box_w - 2 * edge, h: row_h }
            })
            .collect();
        (Area { x, y, w: box_w, h: box_h }, rows)
    }

    /// The menu under the pointer. It is there at once, whatever the look's motion:
    /// it was asked for, and the hand is already on its way down it.
    pub(crate) fn draw_context_menu(&mut self, editor: &Editor, w: i32, h: i32) {
        let Some(menu) = &editor.context_menu else {
            return;
        };
        let tones = Tones::of(editor, 0.04);
        let (b, rows) = self.menu_layout(menu, w, h);
        let (pad, ui) = (self.air(8), Ui::body());
        self.spot(b, Spot::Panel("menu"));
        self.surface(b, tones.ground, tones.edge, 8);
        for (i, (item, row)) in menu.items.iter().zip(rows).enumerate() {
            if item.ruled {
                let hair = self.hair();
                self.fill(row.x, row.y - self.air(4) - hair, row.w, hair, tones.rule);
            }
            if menu.hover == Some(i) && !item.off {
                self.fill_rounded(row.x, row.y, row.w, row.h, self.radius_in(row.x - b.x), tones.chosen);
            }
            let y = self.mid(row.y, row.h, ui);
            self.ui_text(item.label, row.x + pad, y, if item.off { tones.third } else { tones.text }, ui);
            let kx = row.x + row.w - pad - self.keys_w(&item.keys);
            self.draw_keys(&item.keys, kx, row.y, row.h, if item.off { tones.third } else { tones.second }, &tones);
        }
    }

    // --- the hover box --------------------------------------------------------

    /// What the pointer is resting on, in a box beside it: a diagnostic's message
    /// when you hover the mark in the gutter.
    ///
    /// It came without being asked for and there is nothing in it to choose, so it
    /// is the quietest of them: close to the page, and never in the pointer's way.
    pub(crate) fn draw_tooltip(&mut self, editor: &Editor, frame_index: usize, w: i32, h: i32) {
        let Some(tip) = editor.tooltip.as_ref().filter(|t| t.frame == frame_index) else {
            return;
        };
        let ui = Ui::body();
        let (px, py) = (self.air(10), self.air(6));
        let lh = self.ui_h(ui) + self.air(2);
        // A line of prose much longer than this is harder to read than the same
        // words on two.
        let widest = (self.ui_h(ui) * 24).min(w - 2 * px).max(1);
        let lines = wrap_by(tip.text.trim(), widest, |s| self.ui_w(s, ui));
        let fits = ((h - 2 * py) / lh).clamp(0, POINT_ROWS as i32) as usize;
        let lines = &lines[..lines.len().min(fits)];
        if lines.is_empty() || tip.text.trim().is_empty() {
            return;
        }
        let text_w = lines.iter().map(|s| self.ui_w(s, ui)).max().unwrap_or(0);
        let (box_w, box_h) = (text_w + 2 * px, lines.len() as i32 * lh + 2 * py);
        // Clear of the arrow that summoned it, which would sit on the first word.
        let gap = self.pt(14);
        let (x, y) = pointer_origin((tip.x + gap, tip.y + gap), box_w, box_h, w, h);
        let tones = Tones::of(editor, 0.04);
        let t = self.entrance(Moving::Panel("tooltip"));
        let b = Area { x, y, w: box_w, h: box_h };
        self.faded(t, |me| {
            me.surface(b, tones.ground, tones.edge, 4);
            for (i, line) in lines.iter().enumerate() {
                me.ui_text(line, b.x + px, b.y + py + i as i32 * lh + me.air(1), tones.text, ui);
            }
        });
    }

    // --- the image's notice ---------------------------------------------------

    /// The [`Notice`](zemacs_core::Notice), as a toast in the bottom right corner,
    /// which slides in from the side.
    ///
    /// It shows the end of a text that is taller than it, because the caller is a
    /// stream and the newest words are the ones being waited for; a thumb says there
    /// is more above. Wrapped again in every frame that draws it: a reply is a few
    /// kilobytes, and its words have been measured before.
    pub(crate) fn draw_notice(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let Some(n) = editor.notice.as_ref() else {
            return;
        };
        let (ui, head) = (Ui::body(), Ui::body().bold());
        let (px, py, margin) = (self.air(14), self.air(12), self.pt(12));
        let lh = self.ui_h(ui) + self.air(3);
        let cw = self.cell_w.max(1);
        let most = w - 2 * margin - 2 * px;
        let widest = if n.code { 72 * cw } else { self.ui_h(ui) * 28 }.min(most).max(cw);

        // Every line of it, and whether it is code.
        let mut lines: Vec<(String, bool)> = Vec::new();
        for (line, code) in notice_lines(n.text.trim_end(), n.code) {
            match code {
                true => lines.extend(cut_cells(&line, (widest / cw) as usize).into_iter().map(|l| (l, true))),
                false => lines.extend(wrap_by(&line, widest, |s| self.ui_w(s, ui)).into_iter().map(|l| (l, false))),
            }
        }
        let height = |code: bool, me: &Self| if code { me.line_h } else { lh };
        let title_h = if n.title.trim().is_empty() { 0 } else { self.ui_h(head) + self.air(6) };
        let most_h = (NOTICE_ROWS * lh).min(h - status_h - 2 * margin - 2 * py - title_h);
        let (mut body_h, mut from) = (0, lines.len());
        while from > 0 && body_h + height(lines[from - 1].1, self) <= most_h {
            from -= 1;
            body_h += height(lines[from].1, self);
        }
        if from == lines.len() && title_h == 0 {
            return;
        }
        let close = self.ui_h(Ui::small());
        let line_w = |(l, code): &(String, bool)| if *code { str_cells(l) as i32 * cw } else { self.ui_w(l, ui) };
        let text_w = lines.iter().map(line_w).max().unwrap_or(0);
        let title = self.ui_fit(n.title.trim(), widest - 2 * close, head);
        let inner = text_w.max(self.ui_w(&title, head) + 2 * close).max(self.pt(160)).min(most.max(1));
        let (box_w, box_h) = (inner + 2 * px, title_h + body_h + 2 * py);

        let t = self.entrance(Moving::Panel("notice"));
        let off = (self.pt(28) as f32 * (1.0 - t)).round() as i32;
        let b = Area { x: (w - margin - box_w).max(0) + off, y: h - status_h - margin - box_h, w: box_w, h: box_h };
        let tones = Tones::of(editor, 0.02);
        self.faded(t, |me| {
            me.spot(b, Spot::Panel("notice"));
            me.surface(b, tones.ground, tones.edge, 12);
            // The way out, for a hand that is on the mouse.
            let side = close + me.pt(6);
            let x_at = Area { x: b.x + b.w - me.air(8) - side, y: b.y + me.air(8), w: side, h: side };
            me.press_row("notice", 0, x_at, me.radius().min(me.pt(4)), Spot::CloseNotice, &tones);
            let cross = "×";
            let cx = x_at.x + (side - me.ui_w(cross, ui)) / 2;
            me.ui_text(cross, cx, me.mid(x_at.y, side, ui), if me.over(x_at) { tones.text } else { tones.third }, ui);

            let mut y = b.y + py;
            if title_h > 0 {
                me.ui_text(&title, b.x + px, y, tones.text, head);
                y += title_h;
            }
            let top = y;
            for (line, code) in &lines[from..] {
                match code {
                    true => {
                        me.draw_str(line, b.x + px, y, tones.text);
                    }
                    false => {
                        me.ui_text(line, b.x + px, y + me.air(1), tones.text, ui);
                    }
                }
                y += height(*code, me);
            }
            me.draw_list_bar(b, (top, y), from, lines.len() - from, lines.len(), tones.text);
        });
    }
}

/// How many bytes of `name` are what has been `typed`, letter for letter and
/// whatever their case. All or nothing: half a prefix is not one.
pub(crate) fn common_start(name: &str, typed: &str) -> usize {
    let mut rest = name.char_indices();
    for t in typed.chars() {
        match rest.next() {
            Some((_, c)) if c.to_lowercase().eq(t.to_lowercase()) => {}
            _ => return 0,
        }
    }
    rest.next().map_or(name.len(), |(i, _)| i)
}

/// The lines of a notice, and which are code: all of them when the caller said so,
/// and otherwise what a fence or four blanks at the front set apart, as they do in
/// Markdown. A fence is not a line.
pub(crate) fn notice_lines(text: &str, code: bool) -> Vec<(String, bool)> {
    let mut fenced = false;
    let mut out = Vec::new();
    for line in text.split('\n') {
        if !code && line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let code = code || fenced || line.starts_with("    ") || line.starts_with('\t');
        out.push((if code { line.replace('\t', "    ") } else { line.to_string() }, code));
    }
    out
}

/// A line of code cut every `cols` cells: its columns are what it means, so there is
/// no looking for a blank to break at.
pub(crate) fn cut_cells(line: &str, cols: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut used = 0;
    for c in line.chars() {
        let w = char_cells(c);
        if used + w > cols.max(2) {
            out.push(String::new());
            used = 0;
        }
        used += w;
        out.last_mut().expect("one was put there").push(c);
    }
    out
}

/// A box hanging off the caret: its place, and how many rows of `want` it has.
///
/// Below the caret when they all fit there, and otherwise on whichever side has
/// more room, which is what survives a cursor on the last line of the window. Never
/// over the caret's own line. Never off either side: `x` gives and the width does
/// not, because a box that changes width along a line reads as broken.
///
/// No rows at all is an answer. A one-row box shoved into a window with no room
/// would cover the line being typed.
pub(crate) fn point_popup(
    caret: Caret,
    x: i32,
    box_w: i32,
    (w, bottom): (i32, i32),
    row_h: i32,
    pad: i32,
    want: usize,
) -> (Area, usize) {
    let row_h = row_h.max(1);
    let below_y = caret.y + caret.row_h;
    let below = ((bottom - below_y - 2 * pad) / row_h).max(0) as usize;
    let above = ((caret.y - 2 * pad) / row_h).max(0) as usize;
    let rows = want.min(below.max(above));
    let box_h = 2 * pad + rows as i32 * row_h;
    let y = if rows <= below { below_y } else { (caret.y - box_h).max(0) };
    (Area { x: x.min(w - box_w).max(0), y, w: box_w, h: box_h }, rows)
}

/// Where a box goes beside `list`, `gap` from it and from the sides of a window `w`
/// wide, and how wide it is: `want` if either side has that, the right one first, and otherwise as much as
/// the roomier side has. None when that is under `least`, since a box over the list is
/// over the thing it is about.
pub(crate) fn beside(list: Area, want: i32, least: i32, w: i32, gap: i32) -> Option<(i32, i32)> {
    let right = list.x + list.w + gap;
    let (on_right, on_left) = (w - gap - right, list.x - 2 * gap);
    let width = want.min(on_right.max(on_left));
    if width < least.min(want) {
        return None;
    }
    Some(if width <= on_right { (right, width) } else { (list.x - gap - width, width) })
}

/// Where a box hung off the pointer sits, clamped into the window.
///
/// Flipped rather than shoved when it would run off the bottom or the right: a box
/// whose top left corner is the pointer is the convention, and near an edge every
/// platform hangs it the other way instead of sliding it out from under your hand.
pub(crate) fn pointer_origin(at: (i32, i32), box_w: i32, box_h: i32, w: i32, h: i32) -> (i32, i32) {
    let (px, py) = at;
    (
        if px + box_w <= w { px } else { (px - box_w).max(0) },
        if py + box_h <= h { py } else { (py - box_h).max(0) },
    )
}

/// `text` broken into rows no wider than `w`, by what `measure` says a piece of it
/// is: on its own newlines first, since a server that sent two paragraphs meant two,
/// and then on spaces. A word wider than a row is cut, not allowed to widen it.
///
/// A line's own indentation is kept on every row it wraps to, up to half the box.
pub(crate) fn wrap_by(text: &str, w: i32, measure: impl Fn(&str) -> i32) -> Vec<String> {
    let blank = measure(" ").max(1);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let indent: i32 = para.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
        let indent = if para.trim().is_empty() { 0 } else { indent.min(w / blank / 2).max(0) };
        let room = (w - indent * blank).max(1);
        let lead = " ".repeat(indent as usize);
        let (mut row, mut used) = (lead.clone(), 0);
        for word in para.split_whitespace() {
            let mut word = word;
            let mut wide = measure(word);
            if used > 0 && used + blank + wide > room {
                out.push(std::mem::replace(&mut row, lead.clone()));
                used = 0;
            }
            if used > 0 {
                row.push(' ');
                used += blank;
            }
            while wide > room {
                // The longest start of it that fits, and at least a letter.
                let ends = word.char_indices().map(|(i, c)| i + c.len_utf8());
                let cut = ends.take_while(|&e| measure(&word[..e]) <= room).last();
                let cut = cut.unwrap_or_else(|| word.chars().next().map_or(0, char::len_utf8));
                if cut == word.len() {
                    break;
                }
                row.push_str(&word[..cut]);
                out.push(std::mem::replace(&mut row, lead.clone()));
                word = &word[cut..];
                wide = measure(word);
            }
            row.push_str(word);
            used += wide;
        }
        // Pushed even when empty, so that a blank line between paragraphs stays.
        out.push(if used == 0 { String::new() } else { row });
    }
    out
}

impl<'a> Row<'a> {
    pub(crate) fn parse(s: &'a str) -> Row<'a> {
        let mut f = s.split('\t');
        let (a, b, c) = (f.next().unwrap_or(""), f.next(), f.next());
        match b {
            // Three fields: the first is the kind, a face, and after a slash what
            // to write in the badge when the kind's own letter is not it.
            Some(label) => {
                let (face, mark) = a.split_once('/').map_or((a, None), |(f, m)| (f, Some(m)));
                let kind = HlKind::from_name(face).unwrap_or(HlKind::Default);
                Row { kind, mark, label, detail: c.unwrap_or("") }
            }
            // One field: all label, no claim about what it is.
            None => Row { kind: HlKind::Default, mark: None, label: a, detail: "" },
        }
    }

    /// The letter in the badge. Deliberately a letter and not an icon glyph: an
    /// icon font is not something this editor ships or can assume, and a
    /// missing glyph draws as a box, which is worse than dull.
    pub(crate) fn badge(&self) -> &'a str {
        match self.kind {
            _ if self.mark.is_some() => self.mark.unwrap_or_default(),
            HlKind::Function => "ƒ",
            HlKind::Type => "T",
            HlKind::Keyword => "k",
            HlKind::Constant => "c",
            HlKind::Variable => "v",
            HlKind::String => "\"",
            HlKind::Number => "#",
            HlKind::Comment => "-",
            _ => "·",
        }
    }
}

/// `s` cut to `cols` cells, ellipsised when anything was lost.
///
/// Cells and not bytes or characters: a wide character that would only half fit is
/// dropped rather than cut, since half a glyph is what pushes everything after it
/// one column right.
pub(crate) fn truncate(s: &str, cols: usize) -> String {
    if str_cells(s) <= cols {
        return s.to_string();
    }
    match cols {
        0 => String::new(),
        1 => "…".to_string(),
        n => {
            let mut out = String::new();
            let mut used = 0;
            for c in s.chars() {
                let w = char_cells(c);
                if used + w > n - 1 {
                    break;
                }
                used += w;
                out.push(c);
            }
            out.push('…');
            out
        }
    }
}
