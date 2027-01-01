//! The modeline: a bar of the text's own cells with a solid block at each end, the mode's
//! and the position's, and what is said between them; and the prompt that is typed there.
//!
//! Which parts there is room for and where each goes is `strip.rs`, which a click asks
//! as well, and the colours are `chrome.rs`.

use super::scene_paint::REST;
use super::*;
use std::time::Instant;
use zemacs_core::look::{ModelineScope, ModelineStyle};

/// The part the pointer is on and since when it has been, this frame and the last.
#[derive(Default)]
pub(crate) struct Kept {
    rest: Option<(u64, Instant)>,
    rested: Option<(u64, Instant)>,
}

/// What of a modeline is under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct StripHit {
    pub window: zemacs_core::frame::WindowId,
    /// The template it was drawn from and what it said, which is what a click is told.
    pub template: String,
    pub text: String,
    /// The command a fact was given, or nothing.
    pub command: String,
    /// Whether a click on it does anything.
    pub clicks: bool,
}

/// The strip its parts are drawn onto.
#[derive(Clone, Copy)]
struct Strip {
    active: bool,
    bar: Area,
    /// What is inside the box round it. A block fills the height of this and not of the
    /// bar: one that painted over the lit and the shadowed edges would cut them, which is
    /// the one place on the strip where a missing row of pixels is obvious.
    inner: Area,
    ink: Letters,
    /// Whether its blocks end at a slant.
    slant: bool,
}

impl Renderer {
    /// How tall a pane's own modeline is in this window: the one number everything above
    /// it starts from. Nothing, where the frame has one for all of them.
    pub(crate) fn status_h(&self, set: &Settings) -> i32 {
        match set.look.modeline_scope {
            ModelineScope::Window => modeline_h(self.line_h, self.density, set),
            ModelineScope::Frame => 0,
        }
    }

    /// How much of the window the frame's own modeline takes, and how much a pane's head
    /// does: nothing of either, where every pane has a modeline.
    pub(crate) fn measure_foot(&mut self, set: &Settings) {
        let own = set.look.modeline_scope == ModelineScope::Frame;
        self.foot_h = if own { modeline_h(self.line_h, self.density, set) } else { 0 };
        self.head_h = if own { self.line_h + set.modeline_pad / 2 } else { 0 };
    }

    /// Where the frame's own modeline is, when it has one.
    pub(crate) fn foot_area(&self) -> Option<Area> {
        let whole = area_of(self.window_area());
        (self.foot_h > 0).then(|| modeline_rect(whole, self.foot_h))
    }

    /// What a surface that floats at the bottom of the frame keeps clear of: the
    /// modeline and, where the panes are cards, the gap under it.
    pub(crate) fn foot(&self, set: &Settings) -> i32 {
        let (whole, area) = (area_of(self.window_area()), area_of(self.content_area()));
        whole.h - area.y - area.h + self.status_h(set)
    }

    /// One modeline, drawn into `rect`.
    ///
    /// Takes its rectangle rather than deriving one from the window because Emacs draws
    /// a modeline per *window*: this is called once per pane with the rect the layout
    /// hands it, or once with the frame's. `is_active` is the mode-line /
    /// mode-line-inactive distinction: only the window holding the cursor gets the
    /// bright face.
    pub(crate) fn draw_modeline(&mut self, editor: &Editor, buf: &Buffer, rect: Area, is_active: bool) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let set = &editor.settings;
        let st = self.strip_of(editor, rect, is_active);
        self.fill(rect.x, rect.y, rect.w, rect.h, rgb(st.ink.ground));
        if set.look.modeline == ModelineStyle::Line {
            self.fill(rect.x, rect.y, rect.w, self.pt(1), rgb(divider_shade(editor)));
        }
        // Towards white and black themselves and not as far as the ground is light: this
        // is the one box in the window that was asked for by name.
        let (lit, dark) = (mix(st.ink.ground, [1.0; 3], 0.40), mix(st.ink.ground, [0.0; 3], 0.50));
        self.draw_edges(rect, relief(set, self.density), lit, dark);
        // A prompt takes over the active strip: what is being typed matters more
        // than where the cursor used to be.
        //
        // ponytail: it lands on the *focused* pane's modeline, which may be at
        // the top of the window while the popup grows from the bottom. Ceiling:
        // a split with the prompt open. Upgrade path: `modeline-scope' "frame",
        // whose one strip is where Emacs has its echo area.
        match editor.prompt.as_ref().filter(|_| is_active && !popup_draws_input(editor)) {
            Some(p) => self.draw_strip_prompt(&st, p),
            None => self.draw_parts(editor, buf, &st, self.strip_parts(editor, buf, &st)),
        }
    }

    /// What is over a pane in place of a modeline of its own: whose it is, and whether
    /// that is saved. They are the config's own parts for it, on the same ground.
    pub(crate) fn draw_pane_head(&mut self, editor: &Editor, buf: &Buffer, rect: Area, is_active: bool) {
        let st = self.strip_of(editor, rect, is_active);
        self.fill(rect.x, rect.y, rect.w, rect.h, rgb(st.ink.ground));
        self.draw_parts(editor, buf, &st, self.head_parts(editor, buf, &st));
    }

    /// The strip `rect` is.
    fn strip_of(&self, editor: &Editor, rect: Area, active: bool) -> Strip {
        let set = &editor.settings;
        let b = bevel_width(rect, relief(set, self.density));
        let inner = Area { x: rect.x + b, y: rect.y + b, w: rect.w - 2 * b, h: rect.h - 2 * b };
        let ground = match set.look.modeline {
            ModelineStyle::Line => set.background,
            _ => modeline_bg(editor, active),
        };
        let mut ink = Letters::on(editor, ground, active);
        // The bar's words are in the colour the theme or the config gave them, and tabs
        // ask for more than that: a name in bold is read where a small one is not.
        let said = editor.theme.color(HlKind::ModelineText, mix(set.background, set.foreground, 0.92));
        if active && contrast(said, ground) >= 3.0 {
            ink.strong = said;
        }
        Strip { active, bar: rect, inner, ink, slant: set.look.modeline == ModelineStyle::Slant }
    }

    /// What of the strip there is room for, placed in pixels of the window. The
    /// pointer asks for the same thing, so neither can be wrong about the other.
    fn strip_parts<'a>(&self, editor: &'a Editor, buf: &Buffer, st: &Strip) -> Vec<Piece<'a>> {
        let (mut left, mut right) = modeline::drawn(editor, buf, st.active);
        if st.active && self.panel_says_it(editor) {
            only_what_was_typed(&mut left, &mut right, &editor.typed_keys());
        }
        self.lay_parts(st, left, right)
    }

    fn head_parts<'a>(&self, editor: &'a Editor, buf: &Buffer, st: &Strip) -> Vec<Piece<'a>> {
        let (left, right) = modeline::drawn(editor, buf, false);
        let names = |t: &str| codes(t).next().is_some() && codes(t).all(|c| "bf+r".contains(c));
        self.lay_parts(st, left.into_iter().chain(right).filter(|(t, _)| names(t)).collect(), Vec::new())
    }

    fn lay_parts<'a>(&self, st: &Strip, left: Said<'a>, right: Said<'a>) -> Vec<Piece<'a>> {
        let parts = |side: Said<'a>| side.into_iter().map(|(t, s)| Piece::new(t, s)).collect();
        lay_strip(parts(left), parts(right), st.inner.x + PAD, st.inner.w - 2 * PAD, self.cell_w)
    }

    /// Whether the message is the one which-key sends with its rows, for a window with
    /// no room for the panel, and the panel is there after all.
    fn panel_says_it(&self, editor: &Editor) -> bool {
        editor.which_key.first().is_some_and(|row| editor.status.contains(row.as_str()))
            && self.which_key_rows(editor, area_of(self.window_area()).h, self.foot(&editor.settings)) > 0
    }

    /// The 3D look is Emacs's `:box` attribute, nothing cleverer: a lit edge
    /// along the top and left, a shadowed one along the bottom and right, over
    /// a background lighter than the buffer's. Two tones on opposite edges read
    /// as a light source above-left, which is the whole trick; see [`bevel`]
    /// for the sunken case.
    pub(crate) fn draw_bevel(&mut self, a: Area, relief: i32, ground: [f32; 3]) {
        self.draw_edges(a, relief, highlight_shade(ground), shadow_shade(ground));
    }

    fn draw_edges(&mut self, a: Area, relief: i32, lit: [f32; 3], dark: [f32; 3]) {
        for (e, is_lit) in bevel(a, relief) {
            self.fill(e.x, e.y, e.w, e.h, rgb(if is_lit { lit } else { dark }));
        }
    }

    // --- its parts --------------------------------------------------------

    fn draw_parts(&mut self, editor: &Editor, buf: &Buffer, st: &Strip, parts: Vec<Piece>) {
        let over = self.part_under(st, &parts);
        for (i, p) in parts.iter().enumerate() {
            self.draw_part(editor, st, p, over == Some(i) && does_something(buf, p));
        }
        if let Some(n) = over {
            self.rest_on_part(editor, st, buf, &parts[n]);
        }
    }

    /// One part: words in its face, or a block of its face with the words cut out. One
    /// that is `raised` is under the pointer and can be pressed, and comes up out of the
    /// bar as Emacs' does: `mode-line-highlight` is a button's `:box`.
    fn draw_part(&mut self, editor: &Editor, st: &Strip, p: &Piece, raised: bool) {
        let cell = self.cell_w;
        // The face answers for weight and slant as well, and the segment's own `bold`
        // stacks with it rather than being replaced: that flag is the modeline's
        // *structural* emphasis — the buffer name is bold because it is the buffer name —
        // while the theme's is a claim about the face, and both are true at once.
        let style = p.face.map_or_else(FaceStyle::default, |kind| editor.theme.style(kind));
        let hue = p.face.map(|kind| editor.theme.color(kind, editor.settings.foreground));
        let (from, w) = p.span(cell);
        let block = Area { x: from, w, ..st.inner };
        let color = if p.filled {
            let cut = Letters::cut(editor, hue.unwrap_or(st.ink.strong), st.ink.ground);
            self.draw_end_block(st, block, rgb(cut.ground));
            if raised {
                self.draw_bevel(block, self.pt(1), cut.ground);
            }
            cut.strong
        } else {
            if raised {
                let half = cell / 2;
                let a = Area { x: p.x - half, w: p.w as i32 * cell + 2 * half, ..st.inner };
                self.fill(a.x, a.y, a.w, a.h, rgb(st.ink.lifted(0.07)));
                self.draw_bevel(a, self.pt(1), st.ink.ground);
            }
            hue.map_or(st.ink.strong, |c| legible(c, st.ink.ground, least_of(p.face)))
        };
        let y = st.bar.y + ((st.bar.h - self.line_h) / 2).max(0);
        if let Some(path) = &p.icon {
            let d = (cell * 3 / 2).min(st.inner.h);
            self.draw_icon(path, p.x, st.inner.y + (st.inner.h - d) / 2, d, rgb(color));
        }
        let x = p.words(cell);
        let text = cut_to(&p.text, p.w.saturating_sub(((x - p.x) / cell.max(1)) as usize));
        let cut = Cut { pct: 100, bold: p.bold || style.bold, italic: style.italic, family: Family::Mono };
        self.draw_run(&text, x, y, rgb(color), cut);
    }

    /// The block of a filled part, and where the strip is a slanted one the slope it ends
    /// at, which leans over the blank beside it.
    fn draw_end_block(&mut self, st: &Strip, a: Area, color: Color) {
        self.fill(a.x, a.y, a.w, a.h, color);
        if st.slant {
            let w = self.cell_w;
            match a.x + a.w / 2 < st.bar.x + st.bar.w / 2 {
                true => self.draw_shape(Shape::SlopeEnd, Area { x: a.x + a.w, w, ..a }, color),
                false => self.draw_shape(Shape::SlopeStart, Area { x: a.x - w, w, ..a }, color),
            }
        }
    }

    // --- the pointer ------------------------------------------------------

    /// Before a frame: what the pointer rested on in the last one.
    pub(crate) fn settle_rest(&mut self) {
        self.modeline.rested = self.modeline.rest.take();
    }

    /// Which part the pointer is on, when it is on this strip and on nothing over it.
    fn part_under(&self, st: &Strip, parts: &[Piece]) -> Option<usize> {
        let (x, y) = self.pointer.filter(|_| !self.scenes.covered)?;
        let on = y >= st.bar.y && y < st.bar.y + st.bar.h;
        let p = on.then(|| part_at(parts, x, self.cell_w)).flatten()?;
        parts.iter().position(|q| std::ptr::eq(p, q))
    }

    /// The pointer stays on a part, which then says what it is in words.
    fn rest_on_part(&mut self, editor: &Editor, st: &Strip, buf: &Buffer, p: &Piece) {
        let name = p.template.bytes().fold(FNV_SEED, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        let key = name ^ p.fact.unwrap_or(0) as u64 ^ ((st.bar.x as u64) << 32) ^ ((st.bar.y as u64) << 48);
        let now = self.motions.now();
        let since = self.modeline.rested.filter(|(was, _)| *was == key).map_or(now, |(_, at)| at);
        self.modeline.rest = Some((key, since));
        match REST.checked_sub(now.duration_since(since)) {
            Some(left) if !left.is_zero() => self.wake_in(left),
            _ => {
                let Some(help) = modeline::help(editor, buf, st.active, p.template, p.fact) else { return };
                self.scenes.tip = Some((help.into(), Area { x: p.x, y: st.bar.y, w: p.w as i32 * self.cell_w, h: st.bar.h }));
            }
        }
    }

    /// The part of `buf`'s strip in `rect` at `x`. `head` is whether it is the strip over
    /// a pane and not the one under it.
    pub(crate) fn strip_part_at(&self, editor: &Editor, buf: &Buffer, rect: Area, active: bool, head: bool, x: i32) -> Option<StripHit> {
        let st = self.strip_of(editor, rect, active);
        let parts = if head { self.head_parts(editor, buf, &st) } else { self.strip_parts(editor, buf, &st) };
        let p = part_at(&parts, x, self.cell_w)?;
        Some(StripHit {
            window: 0,
            template: p.template.to_string(),
            text: p.text.clone(),
            command: p.fact.and_then(|i| buf.facts.get(i)).map_or_else(String::new, |f| f.command.clone()),
            clicks: does_something(buf, p),
        })
    }

    // --- the prompt -------------------------------------------------------

    /// A prompt typed in the strip: `:` and `/`, and every other in the `minibuffer`
    /// style. One line, so it scrolls sideways to keep the caret in view.
    fn draw_strip_prompt(&mut self, st: &Strip, p: &zemacs_core::Prompt) {
        let (x, w) = (st.inner.x + PAD, (st.inner.w - 2 * PAD).max(0));
        let y = st.bar.y + ((st.bar.h - self.line_h) / 2).max(0);
        let cols = ((w / self.cell_w.max(1)) as usize).max(1);
        let line: Vec<char> = p.line().chars().collect();
        let caret = p.label.chars().count() + p.cursor();
        // Cells and not characters: a wide one takes two.
        let cells = |s: &[char]| s.iter().map(|&c| char_cells(c)).sum::<usize>();
        let (mut start, mut before) = (0, cells(&line[..caret]));
        while start < caret && before + 1 > cols {
            before -= char_cells(line[start]);
            start += 1;
        }
        let shown = truncate_end(&line[start..], cols);
        let ink = rgb(st.ink.strong);
        self.draw_str(&shown, x, y, ink);
        self.fill(x + before as i32 * self.cell_w, y, self.pt(1), self.line_h, ink);
    }
}

/// How much a word in `face` has to stand out from the bar. A theme's faces were chosen
/// against its page, and on a bar that is black where that is white half of them are the
/// bar's own colour. What is beside the point is dim on purpose, and may be dimmer.
pub(crate) fn least_of(face: Option<HlKind>) -> f32 {
    if face == Some(HlKind::Comment) { 2.5 } else { 3.0 }
}

/// `text` in `cols` cells. Of a path it is the end that says which it is.
pub(crate) fn cut_to(text: &str, cols: usize) -> String {
    if str_cells(text) <= cols || !text.starts_with(['/', '~']) {
        return truncate(text, cols);
    }
    let mut left = cols.saturating_sub(1);
    let fits = |c: &char| left.checked_sub(char_cells(*c)).map(|l| left = l).is_some();
    let end: Vec<char> = text.chars().rev().take_while(fits).collect();
    std::iter::once('…').chain(end.into_iter().rev()).collect()
}

/// As many of `line`'s characters as `cols` cells hold.
fn truncate_end(line: &[char], cols: usize) -> String {
    let mut left = cols;
    line.iter().take_while(|&&c| left.checked_sub(char_cells(c)).map(|l| left = l).is_some()).collect()
}

/// Under the which-key panel the message is the same list again, and the strip has the
/// keys `typed` so far where that was.
pub(crate) fn only_what_was_typed<'a>(left: &mut Said<'a>, right: &mut Said<'a>, typed: &str) {
    let message = |template: &str| codes(template).any(|c| c == 's');
    let has = left.iter().chain(right.iter()).any(|(t, _)| message(t));
    for side in [left, right] {
        side.retain_mut(|(template, segment)| {
            if message(template) {
                segment.text = format!("  {typed}-");
                return !typed.is_empty();
            }
            !has || !codes(template).any(|c| c == 'k')
        });
    }
}

/// One side of what `modeline::drawn` answers.
pub(crate) type Said<'a> = Vec<(&'a str, modeline::Segment)>;

/// Whether a click on a part is answered, which is what makes it a thing to press. What
/// the answer is, `%modeline-click` has in Lisp; a part with no code in it is a word.
fn does_something(buf: &Buffer, p: &Piece) -> bool {
    match p.fact {
        Some(i) => buf.facts.get(i).is_some_and(|f| !f.command.is_empty()),
        None => codes(p.template).any(|c| "bf+rsBMnlcp".contains(c)),
    }
}
