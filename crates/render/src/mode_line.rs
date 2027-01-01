//! The modeline: the seven things it can be made of, what stands on it, the message
//! that comes and goes between its two groups, and the prompt that is typed there.
//!
//! Which parts there is room for and where each goes is `strip.rs`, which a click asks
//! as well, and the colours are `chrome.rs`. Here is only how they look: the theme's
//! own bar, a solid block of the mode's colour at the end of it with the letters cut
//! out, and words.

use super::*;
use super::scene_paint::REST;
use std::time::Instant;
use zemacs_core::look::{ModelineScope, ModelineStyle as Made};

/// What the strip is set in. Smaller than a panel's words: it is on screen all day
/// and read a few times an hour.
const WORDS: Ui = Ui::small();

/// What a prompt is typed in there, which *is* being read.
const TYPED: Ui = Ui::body();

/// What a modeline remembers from one frame to the next.
#[derive(Default)]
pub(crate) struct Kept {
    /// The message: which it is, since when, whether it is still up, and whether it is
    /// about something that went wrong.
    message: u64,
    since: Option<Instant>,
    up: bool,
    trouble: bool,
    /// The part the pointer is on, and since when it has been.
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

/// Everything about one strip that its parts are drawn from.
struct Strip<'a> {
    editor: &'a Editor,
    made: Made,
    active: bool,
    /// The bar, and what is inside its edges.
    bar: Area,
    inner: Area,
    ink: Letters,
}

impl Renderer {
    /// How tall a pane's own modeline is in this window: the one number everything above
    /// it starts from. Nothing, where the frame has one for all of them.
    pub(crate) fn status_h(&self, set: &Settings) -> i32 {
        match set.look.modeline_scope {
            ModelineScope::Window => modeline_h(self.ui_h(WORDS), self.density, set),
            ModelineScope::Frame => 0,
        }
    }

    /// How much of the window the frame's own modeline takes, and how much a pane's head
    /// does: nothing of either, where every pane has a modeline.
    pub(crate) fn measure_foot(&mut self, set: &Settings) {
        self.foot_h = match set.look.modeline_scope {
            ModelineScope::Window => 0,
            ModelineScope::Frame => modeline_h(self.ui_h(WORDS), self.density, set),
        };
        self.head_h = if self.foot_h == 0 { 0 } else { self.ui_h(WORDS) + 2 * self.air(4) };
    }

    /// Where the frame's own modeline is, when it has one.
    pub(crate) fn foot_area(&self) -> Option<Area> {
        let whole = area_of(self.window_area());
        (self.foot_h > 0).then(|| modeline_rect(whole, self.foot_h))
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
        let st = self.strip_of(editor, rect, is_active);
        // A prompt takes over the active strip: what is being typed matters more
        // than where the cursor used to be.
        //
        // ponytail: it lands on the *focused* pane's modeline, which may be at
        // the top of the window while the popup grows from the bottom. Ceiling:
        // a split with the prompt open. Upgrade path: `modeline-scope' "frame",
        // whose one strip is where Emacs has its echo area.
        let prompt = editor.prompt.as_ref().filter(|_| is_active && !popup_draws_input(editor));
        self.draw_strip_bar(&st);
        if let Some(p) = prompt {
            return self.draw_strip_prompt(&st, p);
        }
        let (parts, blocks) = self.strip_parts(editor, buf, &st);
        let over = self.part_under(&st, &parts, &blocks);
        // From the middle out, so that a slope lies over the block it leans on.
        let split = blocks.partition_point(|b| !b.right);
        for i in (0..split).rev().chain(split..blocks.len()) {
            let ink = self.draw_strip_block(&st, &parts, &blocks, i);
            for n in blocks[i].parts.clone() {
                if over == Some(n) && does_something(buf, &parts[n]) {
                    self.raise(&st, &parts[n], &blocks[i], ink.ground);
                }
                self.draw_part(&st, &parts[n], ink);
            }
        }
        if let Some(n) = over {
            self.rest_on_part(&st, buf, &parts[n]);
        }
    }

    /// What is over a pane in place of a modeline of its own: whose it is, and whether
    /// that is saved. They are the config's own parts for it, on the same ground.
    pub(crate) fn draw_pane_head(&mut self, editor: &Editor, buf: &Buffer, rect: Area, is_active: bool) {
        let st = self.head_of(editor, rect, is_active);
        self.fill(rect.x, rect.y, rect.w, rect.h, rgb(st.ink.ground));
        let line = self.pt(1);
        self.fill(rect.x, rect.y + rect.h - line, rect.w, line, rgb(divider_shade(editor)));
        let (parts, blocks) = self.head_parts(editor, buf, &st);
        let over = self.part_under(&st, &parts, &blocks);
        for (i, p) in parts.iter().enumerate() {
            if over == Some(i) && does_something(buf, p) {
                let b = blocks.iter().find(|b| b.parts.contains(&i)).expect("every part is in one");
                self.raise(&st, p, b, st.ink.ground);
            }
            self.draw_part(&st, p, st.ink);
        }
        if let Some(n) = over {
            self.rest_on_part(&st, buf, &parts[n]);
        }
    }

    fn head_of<'a>(&self, editor: &'a Editor, rect: Area, active: bool) -> Strip<'a> {
        let ink = Letters::on(editor, modeline_bg(editor, active), active);
        Strip { editor, made: Made::Flat, active, bar: rect, inner: rect, ink }
    }

    fn head_parts<'a>(&self, editor: &'a Editor, buf: &Buffer, st: &Strip) -> (Vec<Piece<'a>>, Vec<Block>) {
        let (left, right) = modeline::drawn(editor, buf, false);
        let names = |t: &str| codes(t).next().is_some() && codes(t).all(|c| "bf+r".contains(c));
        let said: Said = left.into_iter().chain(right).filter(|(t, _)| names(t)).collect();
        self.lay_parts(st, &said, &[], None)
    }

    /// The strip in the room `rect` is.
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
        let ground = match made {
            Made::Line | Made::Bare => set.background,
            _ => modeline_bg(editor, active),
        };
        Strip { editor, made, active, bar, inner, ink: Letters::on(editor, ground, active) }
    }

    // --- the message ------------------------------------------------------

    /// Look at the message before a frame is drawn: whether it is a new one, and whether
    /// this one has had its time. Asks for the frame that takes it down.
    pub(crate) fn read_message(&mut self, editor: &Editor) {
        let said = &editor.status;
        // Where the string is as well as what it says, and how many there have been, so
        // that saying the same thing again starts its time again.
        let all = fnv(said.as_bytes()) ^ (said.as_ptr() as u64) ^ ((editor.messages.len() as u64) << 48);
        let now = self.motions.now();
        if self.modeline.since.is_none() || self.modeline.message != all {
            (self.modeline.message, self.modeline.since) = (all, Some(now));
            self.modeline.trouble = modeline::is_trouble(said);
        }
        let had = self.modeline.since.map_or(std::time::Duration::ZERO, |at| now.duration_since(at));
        let left = modeline::message_time(editor).map(|time| time.saturating_sub(had));
        self.modeline.up = !said.trim().is_empty() && left.is_none_or(|left| !left.is_zero());
        if let Some(left) = left.filter(|_| self.modeline.up) {
            self.wake_in(left);
        }
        self.modeline.rested = self.modeline.rest.take();
    }

    /// What of the strip there is room for, placed in pixels of the window. The
    /// pointer asks for the same thing, so neither can be wrong about the other.
    fn strip_parts<'a>(&self, editor: &'a Editor, buf: &Buffer, st: &Strip) -> (Vec<Piece<'a>>, Vec<Block>) {
        let (mut left, mut right) = modeline::drawn(editor, buf, st.active);
        let mut up = self.modeline.up;
        if st.active && self.panel_says_it(editor) {
            only_what_was_typed(&mut left, &mut right, &editor.typed_keys());
            up = true;
        }
        let mut said = None;
        for side in [&mut left, &mut right] {
            side.retain_mut(|(template, segment)| {
                let message = codes(template).next().is_some() && codes(template).all(|c| c == 's');
                if message && said.is_none() {
                    said = Some((*template, std::mem::take(segment)));
                }
                !message
            });
        }
        // One line, whatever it was told in; and not what a part says already, which is
        // how `recording @a' comes to be there.
        let said = said.filter(|_| up && st.active).and_then(|(template, mut segment)| {
            segment.text = format!("  {}", segment.text.split_whitespace().collect::<Vec<_>>().join(" "));
            let twice = left.iter().chain(&right).any(|(_, part)| part.text.trim() == segment.text.trim());
            (!twice).then_some((template, segment))
        });
        if said.is_some() {
            // Where a file is stands in the same place, and is there again after it.
            left.retain(|(template, _)| !codes(template).eq("d".chars()));
        }
        self.lay_parts(st, &left, &right, said)
    }

    /// Both groups and a message, measured and put in their places.
    fn lay_parts<'a>(&self, st: &Strip, left: &[(&'a str, modeline::Segment)], right: &[(&'a str, modeline::Segment)], said: Option<(&'a str, modeline::Segment)>) -> (Vec<Piece<'a>>, Vec<Block>) {
        let gaps = self.strip_gaps(st.made);
        let (mut from, mut room) = self.strip_span(st);
        // A name at the end of the bar starts where the letters of a block there would.
        let in_from_end = (gaps.chip - gaps.pad).max(0);
        if matches!(st.made, Made::Flat | Made::Line | Made::Island) {
            let lead = if left.first().is_some_and(|(_, s)| s.filled) { 0 } else { in_from_end };
            (from, room) = (from + lead, (room - lead - in_from_end).max(0));
        }
        let few = self.air(120).min(room * 3 / 10);
        let mut measure = |p: &Piece| {
            let w = self.part_w(p);
            let least = if p.is('b') || p.is('f') || p.is('d') { w.min(self.air(80)) } else { w };
            (w, least)
        };
        let message = said.and_then(|(template, segment)| {
            let mut p = Piece::new(template, &segment)?;
            (p.full, _) = measure(&p);
            p.face = p.face.or(Some(HlKind::Error).filter(|_| self.modeline.trouble));
            Some(p)
        });
        let (left, right) = (parts(left, &mut measure), parts(right, &mut measure));
        let (mut parts, mut blocks) = lay_strip(left, right, room, gaps);
        if let Some(p) = message {
            say(&mut parts, &mut blocks, p, room, few, gaps);
        }
        if st.made == Made::Bevel {
            // What is between the groups is one well from one to the other, and what is
            // said in it comes and goes without the strip changing its shape.
            let split = blocks.partition_point(|b| !b.right);
            let to = blocks.get(split).map_or(room, |b| b.x - gaps.block);
            if let Some(b) = split.checked_sub(1).and_then(|i| blocks.get_mut(i)) {
                if parts[b.parts.start].is('s') || parts[b.parts.start].is('d') {
                    b.w = to - b.x;
                }
            }
        }
        for p in &mut parts {
            p.x += from;
            if p.w < p.full {
                let icon = self.part_icon(p).map_or(0, |w| w);
                let cut = if p.is('d') { self.fit_dir(&p.text, p.w - icon, self.part_ui(p)) } else { self.ui_fit(&p.text, p.w - icon, self.part_ui(p)) };
                p.text = cut;
            }
        }
        blocks.iter_mut().for_each(|b| b.x += from);
        (parts, blocks)
    }

    /// As much of the end of a directory as there is room for: the last of it says which
    /// one, and the first of it is the same for every file there is.
    fn fit_dir(&self, dir: &str, w: i32, ui: Ui) -> String {
        let cuts = dir.match_indices('/').map(|(i, _)| format!("…{}", &dir[i..]));
        cuts.into_iter().find(|s| self.ui_w(s, ui) <= w).unwrap_or_else(|| self.ui_fit(dir, w, ui))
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
            Made::Flat | Made::Line | Made::Island => (2, 8, 12),
            Made::Bare => (18, 0, 0),
            Made::Bevel => (3, 8, 10),
            Made::Pills => (5, 9, 9),
            // The slope is in the block it ends.
            Made::Slant => return Gaps { word, block: 0, pad: self.air(9) + self.slope() / 2, chip: self.air(9) + self.slope() / 2 },
        };
        Gaps { word, block: self.air(block), pad: self.air(pad), chip: self.air(chip) }
    }

    /// Where the parts may be: the x they start at, and how wide.
    fn strip_span(&self, st: &Strip) -> (i32, i32) {
        let inset = match st.made {
            Made::Bare => self.air(12),
            Made::Bevel => self.air(3),
            Made::Flat | Made::Line | Made::Island | Made::Pills | Made::Slant => 0,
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
        let line = divider_shade(st.editor);
        match st.made {
            Made::Bare | Made::Pills => {}
            Made::Flat | Made::Line | Made::Slant => {
                self.fill(bar.x, bar.y, bar.w, bar.h, ground);
                if st.made != Made::Slant {
                    let edge = st.inner.y - bar.y - bevel_width(bar, relief);
                    self.fill(bar.x, bar.y, bar.w, edge, rgb(if st.active { line } else { mix(set.background, line, 0.6) }));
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
    fn draw_strip_block(&mut self, st: &Strip, parts: &[Piece], blocks: &[Block], i: usize) -> Letters {
        let (b, page) = (&blocks[i], st.editor.settings.background);
        let first = &parts[b.parts.start];
        // The colour a filled part was given, which is the mode's. Solid, with the
        // letters cut out of it: it is there to be seen from the corner of an eye.
        let hue = first.filled.then(|| part_hue(st.editor, first).unwrap_or(st.ink.strong));
        let hue = hue.map(|c| if st.active { c } else { mix(page, c, 0.35) });
        let solid = hue.map(|c| Letters::cut(st.editor, c));
        let fresh = self.freshness(&parts[b.parts.clone()]);
        match st.made {
            Made::Flat | Made::Line | Made::Island => {
                let Some(ink) = solid else { return st.ink };
                // As high as the bar, its line and all, and flush with its end.
                let top = if st.made == Made::Flat { st.bar.y + st.inner.x - st.bar.x } else { st.inner.y };
                self.fill(b.x, top, b.w, st.inner.y + st.inner.h - top, rgb(ink.ground));
                ink
            }
            Made::Bare => {
                let Some(c) = hue else { return st.ink };
                let ink = legible(c, st.ink.ground, 4.5);
                Letters { strong: ink, quiet: ink, ..st.ink }
            }
            Made::Bevel => {
                // A well: the same light, falling into the bar instead of on it.
                let a = Area { x: b.x, y: st.inner.y + self.pt(2), w: b.w, h: st.inner.h - 2 * self.pt(2) };
                let ink = solid.unwrap_or(Letters { ground: sunk(st.ink.ground), ..st.ink });
                self.fill(a.x, a.y, a.w, a.h, rgb(ink.ground));
                self.draw_bevel(a, -self.pt(1), st.ink.ground);
                ink
            }
            Made::Pills => {
                let (r, a) = (self.radius().min(st.inner.h / 2), Area { x: b.x, w: b.w, ..st.inner });
                let ink = solid.unwrap_or(st.ink);
                let line = hue.unwrap_or_else(|| divider_shade(st.editor));
                let relief = st.editor.settings.modeline_relief;
                self.faded(fresh, |s| {
                    s.framed(a, r, rgb(ink.ground), rgb(line));
                    s.draw_raised(a, r, relief, ink.ground);
                });
                ink
            }
            Made::Slant => {
                let ends = if b.right { i + 1 == blocks.len() } else { i == 0 };
                let ink = solid.unwrap_or_else(|| {
                    // Lighter towards the ends of the strip, and the middle is the
                    // bar's own: what is there comes and goes.
                    let step = match if b.right { blocks.len() - 1 - i } else { i } {
                        0 => 0.16,
                        1 => 0.08,
                        _ => 0.0,
                    };
                    let passing = "skNd".chars().any(|c| first.is(c));
                    Letters::on(st.editor, st.ink.lifted(if passing { 0.0 } else { step }), st.active)
                });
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
        // On under the slope of its neighbour, or the bar would show in the half of
        // that box the slope leaves clear.
        let under = if ends { 0 } else { s / 2 };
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
        if p.bold || p.is('k') { WORDS.bold() } else { WORDS }
    }

    /// The room the picture in front of a part's words takes, with its gap.
    fn part_icon(&self, p: &Piece) -> Option<i32> {
        let side = match p.icon {
            Some(_) => self.strip_icon(),
            None if p.is('B') => self.sign(),
            None => return None,
        };
        Some(side + if p.text.is_empty() { 0 } else { self.air(4) })
    }

    fn strip_icon(&self) -> i32 {
        self.ui_h(WORDS) * 4 / 5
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
        let ui = self.part_ui(p);
        match p.text.as_str() {
            "●" => self.dot(),
            "◈" => self.sign(),
            // A place in the file is as wide as its widest digits, and no narrower than
            // most of them are, so that going down a line does not move what stands
            // beside it.
            text if counts(p) => {
                let wide: String = text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
                let usual = if p.is('p') && !p.is('l') { "000" } else { "00:00" };
                self.ui_count_w(&wide, ui).max(self.ui_count_w(usual, ui)).max(self.ui_count_w(text, ui))
            }
            // Nor is a block that changes its word with every other key.
            text if p.is('m') && p.filled => self.ui_w(text, ui).max(self.ui_w("NORMAL", ui)),
            text if p.is('k') => self.ui_w(pressed(text), ui),
            text => self.part_icon(p).unwrap_or(0) + self.ui_w(text, ui),
        }
    }

    fn draw_part(&mut self, st: &Strip, p: &Piece, ink: Letters) {
        let color = rgb(part_color(st, p, ink));
        let mid = st.inner.y + st.inner.h / 2;
        let ui = self.part_ui(p);
        let y = st.inner.y + (st.inner.h - self.ui_h(ui)) / 2;
        match p.text.as_str() {
            "●" => {
                let d = self.dot();
                self.fill_rounded(p.x, mid - d / 2, d, d, d / 2, color);
            }
            "◈" => {
                let d = self.sign();
                self.draw_shape(Shape::Padlock, Area { x: p.x, y: mid - d / 2 - self.pt(1) / 2, w: d, h: d }, color);
            }
            text if p.is('k') => {
                self.ui_text(pressed(text), p.x, y, color, ui);
            }
            text if counts(p) => {
                // At the end of the room its widest digits would have.
                let x = p.x + p.w - self.ui_count_w(text, ui);
                self.ui_count(text, x, y, color, ui);
            }
            text if p.filled => {
                let x = p.x + (p.w - self.ui_w(text, ui)) / 2;
                self.ui_text(text, x, y, color, ui);
            }
            text => {
                let mut x = p.x;
                if let Some(w) = self.part_icon(p) {
                    match &p.icon {
                        Some(path) => {
                            let d = self.strip_icon();
                            self.draw_icon(path, x, mid - d / 2, d, color);
                        }
                        None => {
                            let d = self.sign();
                            self.draw_shape(Shape::Branch, Area { x, y: mid - d / 2, w: d, h: d }, color);
                        }
                    }
                    x += w;
                }
                let fresh = self.freshness(std::slice::from_ref(p));
                self.faded(fresh, |r| r.ui_text(text, x, y, color, ui));
            }
        }
    }

    // --- the pointer ------------------------------------------------------

    /// Which part the pointer is on, when it is on this strip and on nothing over it.
    fn part_under(&self, st: &Strip, parts: &[Piece], blocks: &[Block]) -> Option<usize> {
        let (x, y) = self.pointer.filter(|_| !self.scenes.covered)?;
        let on = y >= st.bar.y && y < st.bar.y + st.bar.h;
        let p = on.then(|| part_at(parts, blocks, x)).flatten()?;
        parts.iter().position(|q| std::ptr::eq(p, q))
    }

    /// A part that a click does something to comes up out of the bar under the pointer,
    /// as Emacs' does: `mode-line-highlight` is a button's `:box`.
    fn raise(&mut self, st: &Strip, p: &Piece, b: &Block, ground: [f32; 3]) {
        // As far as the block goes, or halfway to the part beside it.
        let pad = self.air(5);
        let (from, to) = ((p.x - pad).max(b.x), (p.x + p.w + pad).min(b.x + b.w));
        let (from, to) = if p.filled { (b.x, b.x + b.w) } else { (from, to) };
        let a = Area { x: from, y: st.inner.y, w: to - from, h: st.inner.h };
        if !p.filled {
            self.fill(a.x, a.y, a.w, a.h, rgb(Letters { ground, ..st.ink }.lifted(0.07)));
        }
        self.draw_bevel(a, self.pt(1), ground);
    }

    /// The pointer stays on a part, which then says what it is in words.
    fn rest_on_part(&mut self, st: &Strip, buf: &Buffer, p: &Piece) {
        let key = fnv(p.template.as_bytes()) ^ p.fact.unwrap_or(0) as u64 ^ ((st.bar.x as u64) << 32) ^ ((st.bar.y as u64) << 48);
        let now = self.motions.now();
        let since = self.modeline.rested.filter(|(was, _)| *was == key).map_or(now, |(_, at)| at);
        self.modeline.rest = Some((key, since));
        match REST.checked_sub(now.duration_since(since)) {
            Some(left) if !left.is_zero() => self.wake_in(left),
            _ => {
                let Some(help) = modeline::help(st.editor, buf, st.active, p.template, p.fact) else { return };
                self.scenes.tip = Some((help.into(), Area { x: p.x, y: st.bar.y, w: p.w, h: st.bar.h }));
            }
        }
    }

    /// The part of `buf`'s strip in `rect` at `x`. `head` is whether it is the strip over
    /// a pane and not the one under it.
    pub(crate) fn strip_part_at(&self, editor: &Editor, buf: &Buffer, rect: Area, active: bool, head: bool, x: i32) -> Option<StripHit> {
        let (parts, blocks) = match head {
            true => self.head_parts(editor, buf, &self.head_of(editor, rect, active)),
            false => self.strip_parts(editor, buf, &self.strip_of(editor, rect, active)),
        };
        let p = part_at(&parts, &blocks, x)?;
        Some(StripHit {
            window: 0,
            template: p.template.to_string(),
            text: p.text.clone(),
            command: p.fact.and_then(|i| buf.facts.get(i)).map_or_else(String::new, |f| f.command.clone()),
            clicks: does_something(buf, p),
        })
    }

    // --- the prompt -------------------------------------------------------

    /// A prompt typed in the strip: `:` and `/`, and every other in the
    /// `minibuffer` style. What asks is in the editor's own words and what is
    /// typed in the coding font, in cells, scrolled sideways to keep the caret in
    /// view.
    fn draw_strip_prompt(&mut self, st: &Strip, p: &zemacs_core::Prompt) {
        let accent = accent(st.editor);
        let (mut from, mut room) = self.strip_span(st);
        let mut ink = st.ink;
        match st.made {
            Made::Pills => {
                let r = self.radius().min(st.inner.h / 2);
                self.framed(st.inner, r, rgb(ink.ground), rgb(accent));
            }
            Made::Bevel => {
                let a = Area { y: st.inner.y + self.pt(2), h: st.inner.h - 2 * self.pt(2), x: from, w: room };
                ink.ground = sunk(ink.ground);
                self.fill(a.x, a.y, a.w, a.h, rgb(ink.ground));
                self.draw_bevel(a, -self.pt(1), st.ink.ground);
                let lip = self.pt(1);
                (from, room) = (from + lip, room - 2 * lip);
            }
            _ => {}
        }
        // What asks stands where the mode does, in a block like its.
        let label = p.label.trim().trim_end_matches(':').trim_end();
        let label = if label.is_empty() { p.label.trim() } else { label };
        let code_y = st.inner.y + (st.inner.h - self.code_h(TYPED)) / 2;
        let hue = legible(accent, ink.ground, 3.0);
        let mut x = from;
        if !label.is_empty() {
            let (pad, cut) = (self.air(12), Letters::cut(st.editor, accent));
            let label = self.ui_fit(label, room / 2, TYPED.bold());
            let w = self.ui_w(&label, TYPED.bold()) + 2 * pad;
            let (y, h) = if st.made == Made::Bevel { (st.inner.y + self.pt(3), st.inner.h - 2 * self.pt(3)) } else { (st.inner.y, st.inner.h) };
            self.fill(x, y, w, h, rgb(cut.ground));
            let y = st.inner.y + (st.inner.h - self.ui_h(TYPED)) / 2;
            self.ui_text(&label, x + pad, y, rgb(cut.strong), TYPED.bold());
            x += w;
        }
        x += self.air(8);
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

/// The keys in what `%k` says, which has them in brackets: their colour says as much.
fn pressed(text: &str) -> &str {
    text.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or(text)
}

/// The face a part was given, as a colour.
fn part_hue(editor: &Editor, p: &Piece) -> Option<[f32; 3]> {
    p.face.map(|kind| editor.theme.color(kind, editor.settings.foreground))
}

/// What a part is written in. The theme says the hue and not the weight: a bold
/// `type` is a claim about code, and here it made every word shout.
fn part_color(st: &Strip, p: &Piece, ink: Letters) -> [f32; 3] {
    // A key is in the colour keys have everywhere.
    let key = || p.is('k').then(|| st.editor.theme.color(HlKind::Constant, accent(st.editor)));
    let Some(hue) = part_hue(st.editor, p).filter(|_| !p.filled).or_else(key) else {
        // A message is there to be read, and where a file is can wait.
        return if p.bold || p.filled || p.is('s') { ink.strong } else { ink.quiet };
    };
    match (st.active, p.text.as_str()) {
        (true, "●") => legible(hue, ink.ground, 3.0),
        (true, _) => legible(hue, ink.ground, 4.5),
        // Work that is not on disk is worth a glance from the next window over, and so
        // is what a mode thought worth a colour.
        (false, _) => legible(mix(ink.ground, hue, 0.8), ink.ground, 3.0),
    }
}

/// Whether a click on a part is answered, which is what makes it a thing to press. What
/// the answer is, `%modeline-click` has in Lisp; a part with no code in it is a word.
fn does_something(buf: &Buffer, p: &Piece) -> bool {
    match p.fact {
        Some(i) => buf.facts.get(i).is_some_and(|f| !f.command.is_empty()),
        None => codes(p.template).any(|c| "bdf+rsqBMnlcp".contains(c)),
    }
}

/// A string as a number, to tell two of them apart.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_SEED, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}
