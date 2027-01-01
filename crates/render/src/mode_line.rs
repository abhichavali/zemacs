//! The modeline: the seven things it can be made of, what stands on it, the
//! prompt that is typed there, and the chrome colours (strip, accent, panels,
//! divider) derived from the theme.
//!
//! Which parts there is room for and where each goes is `strip.rs`, which a click
//! asks as well. Here is only how they look.

use super::*;
use zemacs_core::look::ModelineStyle as Made;

/// What the strip is set in. Smaller than a panel's words: it is on screen all day
/// and read a few times an hour.
const WORDS: Ui = Ui::small();

/// What a prompt is typed in there, which *is* being read.
const TYPED: Ui = Ui::body();

/// What stands on one ground: the part that matters, and the rest.
#[derive(Clone, Copy)]
struct Ink {
    ground: [f32; 3],
    strong: [f32; 3],
    quiet: [f32; 3],
}

impl Ink {
    fn on(ground: [f32; 3], text: [f32; 3], active: bool) -> Self {
        // A window that has not got the keyboard has a strip that steps back: the
        // same words, all of them nearer the ground.
        let (strong, quiet) = if active { (1.0, 0.66) } else { (0.62, 0.48) };
        Ink {
            ground,
            strong: legible(mix(ground, text, strong), ground, if active { 5.0 } else { 3.0 }),
            quiet: legible(mix(ground, text, quiet), ground, if active { 3.6 } else { 2.4 }),
        }
    }
}

/// Everything about one strip that its parts are drawn from.
struct Strip<'a> {
    editor: &'a Editor,
    made: Made,
    active: bool,
    /// The bar, and what is inside its edges.
    bar: Area,
    inner: Area,
    ink: Ink,
    /// Its bottom corners are the window's own, and the window is a card.
    round: bool,
}

impl Renderer {
    /// How tall a modeline is in this window: the one number everything above it
    /// starts from. See [`modeline_h`].
    pub(crate) fn status_h(&self, set: &Settings) -> i32 {
        modeline_h(self.ui_h(WORDS), self.density, set)
    }

    /// One window's modeline, drawn into `rect`.
    ///
    /// Takes its rectangle rather than deriving one from the window because
    /// Emacs draws a modeline per *window*, not per frame: this is called once
    /// per pane with the rect the layout hands it. `is_active` is the
    /// mode-line / mode-line-inactive distinction: only the window holding the
    /// cursor gets the bright face.
    pub(crate) fn draw_modeline(&mut self, editor: &Editor, buf: &Buffer, rect: Area, is_active: bool) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let st = self.strip_of(editor, rect, is_active);
        // A prompt takes over the active strip: what is being typed matters more
        // than where the cursor used to be.
        //
        // ponytail: it lands on the *focused* pane's modeline, which may be at
        // the top of the window while the popup grows from the bottom. Ceiling:
        // a split with the prompt open. Upgrade path: an echo area of its own,
        // reserved out of `content_area`.
        let prompt = editor.prompt.as_ref().filter(|_| is_active && !popup_draws_input(editor));
        self.draw_strip_bar(&st);
        if let Some(p) = prompt {
            return self.draw_strip_prompt(&st, p);
        }
        let (parts, blocks) = self.strip_parts(editor, buf, &st);
        // From the middle out, so that a slope lies over the block it leans on.
        let split = blocks.partition_point(|b| !b.right);
        for i in (0..split).rev().chain(split..blocks.len()) {
            let ink = self.draw_strip_block(&st, &parts, &blocks, i);
            for p in &parts[blocks[i].parts.clone()] {
                self.draw_part(&st, p, ink);
            }
        }
    }

    /// The strip in the room `rect` a pane keeps for it.
    fn strip_of<'a>(&self, editor: &'a Editor, rect: Area, active: bool) -> Strip<'a> {
        let set = &editor.settings;
        let made = set.look.modeline;
        let room = strip_room(set, self.density);
        let bar = bar_in(rect, room);
        let relief = bevel_width(bar, set.modeline_relief);
        let (top, all) = match made {
            Made::Flat | Made::Line => (room.edge, relief),
            _ => (0, room.edge + relief),
        };
        let inner = Area { x: bar.x + all, y: bar.y + top + all, w: bar.w - 2 * all, h: bar.h - top - 2 * all };
        let ink = match made {
            // Words on the page are written in the page's ink. The theme's colour
            // for them was chosen against a bar that is not there.
            Made::Line | Made::Bare => Ink::on(set.background, mix(set.background, set.foreground, 0.92), active),
            _ => {
                let bg = modeline_bg(editor, active);
                // The active bar's text and not the idle one's, which is dimmed
                // already: `Ink` does that for every colour on the strip alike.
                Ink::on(bg, modeline_fg(editor, true), active)
            }
        };
        let round = set.look.pane_gap > 0;
        Strip { editor, made, active, bar, inner, ink, round }
    }

    /// What of the strip there is room for, placed in pixels of the window. The
    /// pointer asks for the same thing, so neither can be wrong about the other.
    fn strip_parts<'a>(&self, editor: &'a Editor, buf: &Buffer, st: &Strip) -> (Vec<Piece<'a>>, Vec<Block>) {
        let (mut left, mut right) = modeline::drawn(editor, buf, st.active);
        if st.active && self.panel_says_it(editor) {
            only_what_was_typed(&mut left, &mut right, &editor.typed_keys());
        }
        let gaps = self.strip_gaps(st.made);
        let (from, room) = self.strip_span(st);
        let few = self.air(100).min(room * 3 / 10);
        let mut measure = |p: &Piece| {
            let w = self.part_w(p);
            let least = if p.is('b') || p.is('f') {
                w.min(self.air(80))
            } else if p.is('s') {
                w.min(few)
            } else {
                w
            };
            (w, least)
        };
        let (left, right) = (parts(&left, &mut measure), parts(&right, &mut measure));
        let (mut parts, mut blocks) = lay_strip(left, right, room, gaps);
        for p in &mut parts {
            p.x += from;
            if p.w < p.full {
                p.text = self.ui_fit(&p.text, p.w, self.part_ui(p));
            }
        }
        blocks.iter_mut().for_each(|b| b.x += from);
        (parts, blocks)
    }

    /// Whether the message is the one which-key sends with its rows, for a window with
    /// no room for the panel, and the panel is there after all.
    fn panel_says_it(&self, editor: &Editor) -> bool {
        editor.which_key.first().is_some_and(|row| editor.status.contains(row.as_str()))
            && self.which_key_rows(editor, area_of(self.window_area()).h, self.foot(&editor.settings)) > 0
    }

    /// What a surface that floats at the bottom of the frame keeps clear of: the
    /// modeline and, where the panes are cards, the gap under it.
    pub(crate) fn foot(&self, set: &Settings) -> i32 {
        let (whole, area) = (area_of(self.window_area()), area_of(self.content_area()));
        whole.h - area.y - area.h + self.status_h(set)
    }

    /// The gaps between the parts, by what the strip is made of.
    fn strip_gaps(&self, made: Made) -> Gaps {
        let word = self.air(5);
        let (block, pad, chip) = match made {
            Made::Flat | Made::Island => (2, 8, 12),
            Made::Line => (16, 0, 0),
            Made::Bare => (18, 0, 0),
            Made::Bevel => (3, 8, 8),
            Made::Pills => (5, 9, 9),
            // The slope is in the block it ends.
            Made::Slant => return Gaps { word, block: 0, pad: self.air(9) + self.slope() / 2, chip: self.air(9) + self.slope() / 2 },
        };
        Gaps { word, block: self.air(block), pad: self.air(pad), chip: self.air(chip) }
    }

    /// Where the parts may be: the x they start at, and how wide.
    fn strip_span(&self, st: &Strip) -> (i32, i32) {
        let inset = match st.made {
            Made::Flat => 0,
            Made::Line | Made::Bare => self.air(12),
            Made::Bevel => self.air(3),
            Made::Island => self.air(6),
            Made::Pills | Made::Slant => 0,
        };
        (st.inner.x + inset, (st.inner.w - 2 * inset).max(0))
    }

    /// How far a slope leans.
    fn slope(&self) -> i32 {
        self.air(9)
    }

    // --- the bar ----------------------------------------------------------

    /// What the parts stand on, and nothing where they stand on the page.
    fn draw_strip_bar(&mut self, st: &Strip) {
        let (set, bar) = (&st.editor.settings, st.bar);
        let ground = rgb(st.ink.ground);
        let relief = set.modeline_relief;
        match st.made {
            Made::Bare | Made::Pills => {}
            Made::Line => {
                let line = mix(set.background, divider_shade(st.editor), if st.active { 1.0 } else { 0.55 });
                self.fill(bar.x, bar.y, bar.w, st.inner.y - bar.y - bevel_width(bar, relief), rgb(line));
                self.draw_bevel(bar, relief, set.background);
            }
            Made::Flat | Made::Slant => {
                let r = if st.round { self.radius() } else { 0 };
                self.fill_round_ends(bar.x, bar.y, bar.w, bar.h, r, ground, (false, true));
                if st.made == Made::Flat {
                    // The least that separates two grounds that are nearly one.
                    let edge = st.inner.y - bar.y - bevel_width(bar, relief);
                    self.fill(bar.x, bar.y, bar.w, edge, rgb(mix(st.ink.ground, set.foreground, 0.09)));
                }
                self.draw_bevel(bar, relief, st.ink.ground);
            }
            Made::Bevel => {
                self.fill(bar.x, bar.y, bar.w, bar.h, ground);
                let own = strip_room(set, self.density).edge;
                self.draw_bevel(bar, if relief == 0 { own } else { relief }, st.ink.ground);
            }
            Made::Island => {
                let r = self.radius().min(bar.h / 2);
                if st.active {
                    self.cast(bar, r, 5);
                }
                let line = mix(st.ink.ground, set.foreground, if st.active { 0.16 } else { 0.08 });
                self.framed(bar, r, ground, rgb(line));
                let b = self.pt(self.look.border);
                let within = Area { x: bar.x + b, y: bar.y + b, w: bar.w - 2 * b, h: bar.h - 2 * b };
                self.draw_raised(within, (r - b).max(0), relief, st.ink.ground);
            }
        }
    }

    /// The 3D look is Emacs's `:box` attribute, nothing cleverer: a lit edge
    /// along the top and left, a shadowed one along the bottom and right, over
    /// a background lighter than the buffer's. Two tones on opposite edges read
    /// as a light source above-left, which is the whole trick; see [`bevel`]
    /// for the sunken case.
    pub(crate) fn draw_bevel(&mut self, a: Area, relief: i32, ground: [f32; 3]) {
        let (lit, dark) = (rgb(highlight_shade(ground)), rgb(shadow_shade(ground)));
        for (e, is_lit) in bevel(a, relief) {
            self.fill(e.x, e.y, e.w, e.h, if is_lit { lit } else { dark });
        }
    }

    /// [`Renderer::draw_bevel`] on a rounded box, ground and all: the lit shape
    /// shows along two sides from under the ground, and the dark one from under both.
    fn draw_raised(&mut self, a: Area, r: i32, relief: i32, ground: [f32; 3]) {
        let n = bevel_width(a, relief);
        if n == 0 {
            return;
        }
        let (mut near, mut far) = (rgb(highlight_shade(ground)), rgb(shadow_shade(ground)));
        if relief < 0 {
            std::mem::swap(&mut near, &mut far);
        }
        self.fill_rounded(a.x, a.y, a.w, a.h, r, far);
        self.fill_rounded(a.x, a.y, a.w - n, a.h - n, r, near);
        self.fill_rounded(a.x + n, a.y + n, a.w - 2 * n, a.h - 2 * n, (r - n).max(0), rgb(ground));
    }

    // --- its parts --------------------------------------------------------

    /// What block `i` stands on, drawn, and the ink for what is written on it.
    fn draw_strip_block(&mut self, st: &Strip, parts: &[Piece], blocks: &[Block], i: usize) -> Ink {
        let (b, set) = (&blocks[i], &st.editor.settings);
        let first = &parts[b.parts.start];
        // The colour a filled part was given: the mode's, nearly always.
        let hue = first.filled.then(|| part_hue(st.editor, first)).flatten();
        // How tall a chip is, and a pill: the row of words and a little.
        let fresh = self.freshness(&parts[b.parts.clone()]);
        // Tinted with it, and written in it: a block of the colour itself was the
        // loudest thing in the window. The tint is of the page and not of the bar,
        // which has a hue of its own in many themes: yellow in purple is mud.
        let tinted = |c: [f32; 3]| {
            let fill = if st.active { c } else { mix(set.background, c, 0.35) };
            let ink = mix(set.background, [0.0; 3], 0.3);
            Ink { ground: fill, strong: ink, quiet: ink }
        };
        match st.made {
            Made::Flat | Made::Island => {
                let Some(c) = hue else { return st.ink };
                let ink = tinted(c);
                let a = Area { x: b.x, y: st.bar.y, w: b.w, h: st.bar.h };
                let r = 0;
                self.fill_rounded(a.x, a.y, a.w, a.h, r, rgb(ink.ground));
                ink
            }
            Made::Line => {
                let Some(c) = hue else { return st.ink };
                let ink = legible(c, st.ink.ground, 4.0);
                // A stretch of the line itself in the colour, over the word.
                if st.active {
                    let h = self.pt(2).max(st.inner.y - st.bar.y);
                    self.fill(b.x, st.bar.y, b.w, h, rgb(ink));
                }
                Ink { strong: ink, quiet: ink, ..st.ink }
            }
            Made::Bare => {
                let Some(c) = hue else { return st.ink };
                let ink = legible(c, st.ink.ground, 4.0);
                Ink { strong: ink, quiet: ink, ..st.ink }
            }
            Made::Bevel => {
                // A well: the same light, falling into the bar instead of on it.
                let a = Area { x: b.x, y: st.inner.y + self.pt(2), w: b.w, h: st.inner.h - 2 * self.pt(2) };
                let sunk = sunk(st.ink.ground);
                let ink = match hue {
                    Some(c) => tinted(c),
                    None => Ink { ground: sunk, ..st.ink },
                };
                self.faded(fresh, |r| {
                    r.fill(a.x, a.y, a.w, a.h, rgb(ink.ground));
                    r.draw_bevel(a, -r.pt(1), st.ink.ground);
                });
                ink
            }
            Made::Pills => {
                let (a, r) = (st.inner, self.radius().min(st.inner.h / 2));
                let ink = match hue {
                    Some(c) => tinted(c),
                    None => st.ink,
                };
                let line = mix(ink.ground, hue.unwrap_or(set.foreground), if hue.is_some() { 0.35 } else { 0.10 });
                let a = Area { x: b.x, w: b.w, ..a };
                self.faded(fresh, |s| {
                    s.framed(a, r, rgb(ink.ground), rgb(line));
                    s.draw_raised(a, r, set.modeline_relief, ink.ground);
                });
                ink
            }
            Made::Slant => {
                let ends = if b.right { i + 1 == blocks.len() } else { i == 0 };
                let ink = match hue {
                    // The one look whose blocks *are* its picture, so the mode's is
                    // the colour itself.
                    Some(c) if st.active && ends => {
                        let ink = legible(set.background, c, 4.5);
                        Ink { ground: c, strong: ink, quiet: ink }
                    }
                    Some(c) => tinted(c),
                    None => {
                        // Lighter towards the ends of the strip, and the middle is
                        // the bar's own: what is there comes and goes.
                        let near = if b.right { blocks.len() - 1 - i } else { i };
                        let step = match near {
                            0 => 0.16,
                            1 => 0.08,
                            _ => 0.0,
                        };
                        let step = if first.is('s') || first.is('k') || first.is('N') { 0.0 } else { step };
                        Ink { ground: mix(st.ink.ground, set.foreground, step), ..st.ink }
                    }
                };
                self.draw_slanted(st, b, ink.ground, ends);
                ink
            }
        }
    }

    /// A block of the slanted strip. The left group's lean on what comes after
    /// them and the right group's on what comes before, and the slope of each is
    /// half of the block's padding, so the words stand in the middle of the shape.
    fn draw_slanted(&mut self, st: &Strip, b: &Block, ground: [f32; 3], ends: bool) {
        if ground == st.ink.ground {
            return;
        }
        let (s, c) = (self.slope(), rgb(ground));
        let (y, h) = (st.inner.y, st.inner.h);
        // Down into the corner of the window at the strip's own ends.
        let r = if st.round && ends { self.radius().min(h / 2) } else { 0 };
        let corner = Area { y, h, x: if b.right { b.x + b.w - 2 * r } else { b.x }, w: 2 * r };
        self.fill_round_ends(corner.x, corner.y, corner.w, corner.h, r, c, (false, true));
        // And on under the slope of its neighbour, or the bar would show in the half
        // of that box the slope leaves clear.
        let under = if ends { -r } else { s / 2 };
        let half = s / 2;
        if b.right {
            let x = b.x - half;
            self.draw_shape(Shape::SlopeStart, Area { x, y, w: s, h }, c);
            self.fill(x + s, y, b.w + half - s + under, h, c);
        } else {
            self.fill(b.x - under, y, b.w - half + under, h, c);
            self.draw_shape(Shape::SlopeEnd, Area { x: b.x + b.w - half, y, w: s, h }, c);
        }
    }

    /// How far a block that came with a message has come up. The rest are there.
    fn freshness(&mut self, parts: &[Piece]) -> f32 {
        let Some(p) = parts.iter().find(|p| p.is('s')) else { return 1.0 };
        // By its words and not its numbers, so that a count going up is one message
        // and not a hundred.
        let said = p.text.bytes().filter(|b| !b.is_ascii_digit());
        let said = said.fold(FNV_SEED, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        // It can be read from the first frame; what is left to come is weight.
        0.3 + 0.7 * self.entrance(Moving::Message(said)).clamp(0.0, 1.0)
    }

    fn part_ui(&self, p: &Piece) -> Ui {
        if p.bold { WORDS.bold() } else { WORDS }
    }

    /// The sign in front of a part's words, and the room it takes with its gap.
    fn part_sign(&self, p: &Piece) -> Option<(Shape, i32)> {
        p.is('B').then(|| (Shape::Branch, self.sign() + self.air(3)))
    }

    /// The side of a sign: as tall as the words' capitals and a little.
    fn sign(&self) -> i32 {
        self.ui_h(WORDS) * 3 / 5
    }

    /// The dot of an unsaved file.
    fn dot(&self) -> i32 {
        (self.ui_h(WORDS) * 3 / 11).max(4)
    }

    fn part_w(&self, p: &Piece) -> i32 {
        match p.text.as_str() {
            "●" => self.dot(),
            "◈" => self.sign(),
            _ if p.is('k') => self.keys_w(pressed(&p.text)),
            // A place in the file is as wide as its widest digits, so that going
            // down a line does not move what stands beside it.
            _ if counts(p) => {
                let wide: String = p.text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
                self.ui_count_w(&wide, self.part_ui(p)).max(self.ui_count_w(&p.text, self.part_ui(p)))
            }
            text => self.part_sign(p).map_or(0, |(_, w)| w) + self.ui_w(text, self.part_ui(p)),
        }
    }

    fn draw_part(&mut self, st: &Strip, p: &Piece, ink: Ink) {
        let color = part_color(st, p, ink);
        let mid = st.inner.y + st.inner.h / 2;
        let ui = self.part_ui(p);
        let y = st.inner.y + (st.inner.h - self.ui_h(ui)) / 2;
        match p.text.as_str() {
            "●" => {
                let d = self.dot();
                self.fill_rounded(p.x, mid - d / 2, d, d, d / 2, rgb(color));
            }
            "◈" => {
                let d = self.sign();
                self.draw_shape(Shape::Padlock, Area { x: p.x, y: mid - d / 2 - self.pt(1) / 2, w: d, h: d }, rgb(color));
            }
            _ if p.is('k') => {
                let tones = Tones::on(st.editor, ink.ground);
                self.draw_keys(pressed(&p.text), p.x, st.inner.y, st.inner.h, rgb(ink.strong), &tones);
            }
            text if counts(p) => {
                // In the middle of the room its widest digits would have.
                let x = p.x + (p.w - self.ui_count_w(text, ui)) / 2;
                self.ui_count(text, x, y, rgb(color), ui);
            }
            text => {
                let mut x = p.x;
                if let Some((shape, w)) = self.part_sign(p) {
                    let d = self.sign();
                    self.draw_shape(shape, Area { x, y: mid - d / 2, w: d, h: d }, rgb(color));
                    x += w;
                }
                let fresh = self.freshness(std::slice::from_ref(p));
                self.faded(fresh, |r| r.ui_text(text, x, y, rgb(color), ui));
            }
        }
    }

    // --- the prompt -------------------------------------------------------

    /// A prompt typed in the strip: `:` and `/`, and every other in the
    /// `minibuffer` style. What asks is in the editor's own words and what is
    /// typed in the coding font, in cells, scrolled sideways to keep the caret in
    /// view.
    fn draw_strip_prompt(&mut self, st: &Strip, p: &zemacs_core::Prompt) {
        let accent = accent(st.editor);
        let (mut from, mut room) = self.strip_span(st);
        let mut ink = Ink::on(st.ink.ground, st.editor.settings.foreground, true);
        match st.made {
            Made::Pills => {
                let r = self.radius().min(st.inner.h / 2);
                let line = mix(ink.ground, accent, 0.55);
                self.framed(st.inner, r, rgb(ink.ground), rgb(line));
                (from, room) = (from + self.air(12), room - 2 * self.air(12));
            }
            Made::Bevel => {
                let a = Area { y: st.inner.y + self.pt(2), h: st.inner.h - 2 * self.pt(2), x: from, w: room };
                ink.ground = sunk(ink.ground);
                self.fill(a.x, a.y, a.w, a.h, rgb(ink.ground));
                self.draw_bevel(a, -self.pt(1), st.ink.ground);
                (from, room) = (from + self.air(8), room - 2 * self.air(8));
            }
            Made::Slant => (from, room) = (from + self.air(12), room - 2 * self.air(12)),
            _ => {}
        }
        // One character that asks is a key, and is set as what was typed. A
        // question is words.
        let label = p.label.trim();
        let hue = legible(accent, ink.ground, 4.0);
        let code_y = st.inner.y + (st.inner.h - self.code_h(TYPED)) / 2;
        let mut x = from;
        if label.chars().count() == 1 {
            x = self.code_text(label, x, code_y, rgb(hue), TYPED.bold()) + self.pt(3);
        } else if !label.is_empty() {
            let y = st.inner.y + (st.inner.h - self.ui_h(TYPED)) / 2;
            let label = self.ui_fit(label, room / 2, TYPED);
            x = self.ui_text(&label, x, y, rgb(ink.quiet), TYPED) + self.air(8);
        }
        let cell = self.code_cell(TYPED).max(1);
        let cols = ((from + room - x) / cell).max(1) as usize;
        let typed: Vec<char> = p.text.chars().collect();
        // Cells and not characters: a wide one takes two.
        let cells = |s: &[char]| s.iter().map(|&c| char_cells(c)).sum::<usize>();
        let mut start = 0;
        while cells(&typed[start..p.cursor()]) + 1 > cols {
            start += 1;
        }
        let mut end = start;
        while end < typed.len() && cells(&typed[start..=end]) <= cols {
            end += 1;
        }
        let shown: String = typed[start..end].iter().collect();
        self.code_text(&shown, x, code_y, rgb(ink.strong), TYPED);
        let at = x + cells(&typed[start..p.cursor()]) as i32 * cell;
        let w = self.pt(2);
        self.fill_rounded(at - w / 2, code_y, w, self.code_h(TYPED), w / 2, rgb(hue));
    }

    // --- the pointer ------------------------------------------------------

    /// The part of `buf`'s strip in `rect` at `x`: its template and what it says.
    pub(crate) fn strip_part_at(&self, editor: &Editor, buf: &Buffer, rect: Area, active: bool, x: i32) -> Option<(String, String)> {
        let st = self.strip_of(editor, rect, active);
        let (parts, blocks) = self.strip_parts(editor, buf, &st);
        part_at(&parts, &blocks, x).map(|p| (p.template.to_string(), p.text.clone()))
    }
}

/// Take the message off a strip whose message is which-key's list, and leave the keys
/// `typed` so far, once: on the strip's own part for them, or where the message was if
/// it has none.
pub(crate) fn only_what_was_typed<'a>(left: &mut Said<'a>, right: &mut Said<'a>, typed: &str) {
    let keyed = left.iter().chain(right.iter()).any(|(t, _)| t.contains("%k"));
    for side in [left, right] {
        side.retain_mut(|(template, segment)| {
            if !template.contains("%s") {
                return true;
            }
            segment.text = format!("  {typed}");
            !keyed && !typed.is_empty()
        });
    }
}

/// One side of what `modeline::drawn` answers.
pub(crate) type Said<'a> = Vec<(&'a str, modeline::Segment)>;

/// Whether a part is a number that goes with the cursor.
fn counts(p: &Piece) -> bool {
    p.is('l') || p.is('c') || p.is('p')
}

/// The keys in what `%k` says, which has them in brackets: a cap says as much.
fn pressed(text: &str) -> &str {
    text.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or(text)
}

/// The face a part was given, as a colour.
fn part_hue(editor: &Editor, p: &Piece) -> Option<[f32; 3]> {
    p.face.map(|kind| editor.theme.color(kind, editor.settings.foreground))
}

/// What a part is written in. The theme says the hue and not the weight: a bold
/// `type` is a claim about code, and here it made every word shout.
fn part_color(st: &Strip, p: &Piece, ink: Ink) -> [f32; 3] {
    let Some(hue) = part_hue(st.editor, p).filter(|_| !p.filled) else {
        return if p.bold || p.filled { ink.strong } else { ink.quiet };
    };
    match (st.active, p.text.as_str()) {
        (true, "●") => hue,
        (true, _) => legible(hue, ink.ground, 3.6),
        // Work that is not on disk is worth a glance from the next window over.
        (false, "●") => mix(ink.ground, hue, 0.8),
        (false, _) => ink.quiet,
    }
}

/// The contrast of two colours as WCAG 2 has it: 1 for the same one twice, 21 for
/// black on white.
pub(crate) fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let light = |c: [f32; 3]| {
        let c = c.map(|v| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color`, taken as far towards black or white as it must be to be read on
/// `ground`: a theme's faces were chosen against its page, and a chip or a bar is
/// not that.
pub(crate) fn legible(color: [f32; 3], ground: [f32; 3], least: f32) -> [f32; 3] {
    if contrast(color, ground) >= least {
        return color;
    }
    let far = if contrast([1.0; 3], ground) > contrast([0.0; 3], ground) { [1.0; 3] } else { [0.0; 3] };
    (1..10).map(|i| mix(color, far, i as f32 / 10.0)).find(|&c| contrast(c, ground) >= least).unwrap_or(far)
}

// --- modeline appearance ---------------------------------------------------
//
// The colours the strip and the rest of the chrome are drawn in, all of them taken
// or derived from the theme's.

/// The strip's own background. Derived from the theme rather than fixed, so it
/// stays a *lighter shade of the buffer* on a light theme instead of turning
/// into a grey bar — and so the bevel shades below have something to push off.
///
/// The derived shade is the *fallback*: `(set-syntax-color "modeline" r g b)`
/// overrides it, and leaving it unset keeps the strip tracking the theme.
pub(crate) fn modeline_bg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let (kind, t) = if is_active {
        (HlKind::Modeline, 0.14)
    } else {
        (HlKind::ModelineInactive, 0.06)
    };
    let _ = kind;
    let derived = mix(editor.settings.background, editor.settings.foreground, 0.14);
    let bar = editor.theme.color(HlKind::Modeline, derived);
    if is_active || t == 0.0 { bar } else { mix(editor.settings.background, bar, 0.45) }
}

/// Text colour on the strip. Inactive windows get a dimmer label, which is most
/// of what separates them at a glance. `"modeline-text"` overrides it.
///
/// Both bars, which it did not used to be: the face was consulted when active
/// and ignored when not, so a theme could colour the focused strip and watch
/// every other one stay a grey it had not chosen. Dimming is the *relationship*
/// between the two bars, not a licence to pick the second colour — so an
/// inactive strip is now the theme's own text sunk 45% of the way back into the
/// bar it sits on, which keeps the contrast the derived pair had and keeps the
/// hue the theme asked for.
pub(crate) fn modeline_fg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let derived = mix(
        editor.settings.background,
        editor.settings.foreground,
        if is_active { 0.92 } else { 0.55 },
    );
    let text = editor.theme.color(HlKind::ModelineText, derived);
    match is_active {
        true => text,
        false => mix(modeline_bg(editor, false), text, 0.55),
    }
}

/// The colour the *editor's own* chrome accents with: the bar down the side of
/// a selected completion row, an LSP kind chip, the dashboard's rule, the arrow
/// at the end of a truncated line.
///
/// Every one of those reached for `HlKind::Function` before this existed, and
/// it mostly worked — a function name is the accent colour in a good many
/// themes — but "mostly" was doing real work there, and in the themes where it
/// was wrong there was nothing to say so with. `accent` is the theme saying
/// which colour it meant, and `function` stays the fallback because that is
/// what every theme shipped before today was implicitly choosing.
pub(crate) fn accent(editor: &Editor) -> [f32; 3] {
    let function = editor
        .theme
        .color(HlKind::Function, editor.settings.foreground);
    editor.theme.color(HlKind::Accent, function)
}

/// The fill of a floating panel — completion, corfu, which-key, the context
/// menu, a tooltip.
///
/// One face for surfaces that used to mix their own shade five different ways
/// (0.07, 0.09, 0.11, 0.13), and `elevation` is what is left of that: a panel
/// stacked on top of another panel still has to be told apart from it, so the
/// ratio survives as a nudge *relative to the base* rather than as five
/// unrelated constants. A theme sets `popup` once and the whole stack moves
/// with it.
pub(crate) fn popup_bg(editor: &Editor, elevation: f32) -> [f32; 3] {
    let bg = editor.settings.background;
    let base = editor.theme.color(HlKind::Popup, mix(bg, editor.settings.foreground, 0.07));
    mix(base, editor.settings.foreground, elevation)
}

/// The 1px stroke around a panel. `t` is how much of the accent is in it: a
/// panel that is the thing you are looking at gets more, a tooltip that is
/// merely explaining something gets none.
pub(crate) fn popup_border(editor: &Editor, t: f32) -> [f32; 3] {
    let derived = mix(editor.settings.background, accent(editor), t);
    editor.theme.color(HlKind::PopupBorder, derived)
}

/// What a floating panel is drawn in, for the one panel that macOS draws: the
/// card a file is dragged out on. Its fill, its edge and the accent.
pub fn panel_colors(editor: &Editor) -> [[f32; 3]; 3] {
    [popup_bg(editor, 0.03), popup_border(editor, 0.35), accent(editor)]
}

/// The lit edge: the strip's background pushed toward white.
///
/// Toward *white* rather than by a fixed amount, because a light theme's
/// modeline is already near the top of the range and adding a constant would
/// clip both edges to the same colour, flattening the bevel. And further the
/// lighter it is: what is an edge on a grey bar is a white wire on a black one.
/// ponytail: hardcoded; wants a settable highlight shade.
pub(crate) fn highlight_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [1.0; 3], 0.18 + 0.60 * lightness(base))
}

/// The shadowed edge — [`highlight_shade`] toward black, by the same measure the
/// other way about: a dark bar has little further down to go, and half of black on
/// a white one is a rule drawn round it. ponytail: hardcoded; wants a settable
/// shadow shade.
pub(crate) fn shadow_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [0.0; 3], 0.55 - 0.27 * lightness(base))
}

/// The floor of a well in a raised bar.
fn sunk(ground: [f32; 3]) -> [f32; 3] {
    mix(ground, [0.0; 3], 0.14 - 0.09 * lightness(ground))
}

fn lightness(c: [f32; 3]) -> f32 {
    (0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]).clamp(0.0, 1.0)
}

/// The bar between two panes. Pushed further toward the foreground than either
/// modeline shade (0.14 active, 0.06 idle) so it reads as a seam rather than as
/// more chrome, and derived from the theme for the same reason [`modeline_bg`]
/// is — on a light theme a fixed grey would be the darkest thing on screen.
///
/// Settable now, by the upgrade path the note that used to be here named: the
/// `divider` face, with the old ratio as its fallback.
pub(crate) fn divider_shade(editor: &Editor) -> [f32; 3] {
    let settings = &editor.settings;
    let derived = mix(settings.background, settings.foreground, 0.22);
    editor.theme.color(HlKind::Divider, derived)
}

/// Bevel width actually used for `rect` — the requested relief, clamped so the
/// facing edges of a very short or narrow strip cannot overlap and paint the
/// whole thing shadow-coloured.
pub(crate) fn bevel_width(rect: Area, relief: i32) -> i32 {
    relief.abs().min(rect.w.max(0) / 2).min(rect.h.max(0) / 2)
}

/// The four edges of `rect`'s 3D border as `(edge, is_highlight)`, for a relief
/// of `relief` pixels. Empty when the relief is 0 or the rect is too small to
/// hold one.
///
/// Positive relief lights the top and left and shadows the bottom and right —
/// a surface tilted toward a light source above and to the left, i.e. raised.
/// Negative swaps them, which is the same surface tilted away: pressed in.
/// Emacs's `:box` `:line-width` has exactly this sign convention.
pub(crate) fn bevel(rect: Area, relief: i32) -> Vec<(Area, bool)> {
    let n = bevel_width(rect, relief);
    if n == 0 {
        return Vec::new();
    }
    let lit = relief > 0;
    vec![
        (Area { h: n, ..rect }, lit),                                  // top
        (Area { y: rect.y + rect.h - n, h: n, ..rect }, !lit),         // bottom
        (Area { w: n, ..rect }, lit),                                  // left
        (Area { x: rect.x + rect.w - n, w: n, ..rect }, !lit),         // right
    ]
}
