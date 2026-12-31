//! The cursor: its shapes, how it gets from one place to another, and what it
//! does when it is left alone.
//!
//! It is drawn after the text and over it, and the characters under it are then
//! drawn again in the ground's colour with only the cursor's own shape to show
//! in. So a block is readable wherever it is, on a character or halfway between
//! two of them. For that the drawing primitives note what they put down, on the
//! rows where a cursor may be ([`Carets::noting`]), and nothing about a row's
//! layout is worked out twice.
//!
//! The move is one of the drawing alone. Core's point jumps, as it always has,
//! and the character a key typed is there in the first frame: only the mark for
//! where you are arrives over the next two or three.

use super::*;
use std::time::{Duration, Instant};
use zemacs_core::frame::WindowId;
use zemacs_core::look::{CursorBlink, CursorStyle};

/// How long a cursor rests before it begins to blink, so that it is steady all
/// the while somebody types.
const REST: Duration = Duration::from_millis(500);

/// Half of a blink, which is macOS's own.
const HALF: Duration = Duration::from_millis(530);

/// How long it blinks before it stays on. Something that never stops is something
/// that is never drawn for nothing, and an editor left open is left open for hours.
const BLINKS_FOR: Duration = Duration::from_secs(10);

/// How far on a move is in its first frame, so that a key is answered with a
/// cursor that has set off.
const FIRST: Duration = Duration::from_millis(8);

/// Something the primitives put down, to put down again in another colour.
#[derive(Clone, Debug)]
pub(crate) enum Ink {
    Glyph(char, FaceKey),
    Box(char, (i32, i32)),
    /// Operators drawn as one, how far apart their cells are, and their cut.
    Run(Box<str>, i32, Cut),
    Word(Box<str>, FaceKey),
    Icon(std::sync::Arc<str>, i32),
    Picture(ImageId, (i32, i32)),
}

/// Where a cursor is: the box of the character it is on, as tall as the letters
/// and not as the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    pub at: Area,
    /// Whether it is point, and not another cursor.
    pub point: bool,
}

/// What a move is between, and from where.
struct Track {
    window: WindowId,
    buffer: BufferId,
    pane: Area,
    top: (usize, usize, i32),
    point: usize,
    /// Where it is, and how far from there it was drawn when it set off.
    real: (i32, i32),
    from: (f32, f32),
    start: Instant,
}

pub(crate) struct Carets {
    spots: Vec<Spot>,
    ink: Vec<(Ink, i32, i32)>,
    /// Whether the primitives are to note what they draw.
    pub noting: bool,
    /// Whether that is on every row, since a cursor on its way may be on any.
    wide: bool,
    track: Option<Track>,
    /// Whether it was last drawn short of where it is going.
    pub moving: bool,
    /// What it was resting on, and since when.
    rest: Option<((WindowId, usize, u64, Mode), Instant)>,
    /// Whether the window has the keyboard, as the app says.
    pub attended: bool,
}

impl Default for Carets {
    fn default() -> Self {
        Carets {
            spots: Vec::new(),
            ink: Vec::new(),
            noting: false,
            wide: false,
            track: None,
            moving: false,
            rest: None,
            attended: true,
        }
    }
}

impl Carets {
    /// Something drawn at `x`, `y`. Asked of `noting` first, at every place that
    /// draws: this is on the way of every character of a page.
    pub(crate) fn note(&mut self, ink: Ink, x: i32, y: i32) {
        self.ink.push((ink, x, y));
    }
}

impl Track {
    /// How far from its place it is drawn at `now`.
    fn off(&self, now: Instant, ms: u32) -> (f32, f32) {
        let t = now.duration_since(self.start).as_secs_f32() * 1000.0 / ms.max(1) as f32;
        let left = (1.0 - t.clamp(0.0, 1.0)).powi(3);
        (self.from.0 * left, self.from.1 * left)
    }
}

/// How much of a cursor that has rested for `rest` there is, and when that will
/// be different.
pub(crate) fn blink(style: CursorBlink, rest: Duration) -> (f32, Option<Duration>) {
    if style == CursorBlink::Steady || rest >= REST + BLINKS_FOR {
        return (1.0, None);
    }
    let Some(gone) = rest.checked_sub(REST) else { return (1.0, Some(REST - rest)) };
    match style {
        CursorBlink::Fade => {
            let t = gone.as_secs_f32() / (2.0 * HALF.as_secs_f32());
            let on = 0.5 + 0.5 * (t * std::f32::consts::TAU).cos();
            // Held at both ends a little, as a breath is. Thirty steps a second
            // is what a fade this slow takes to look like one.
            (((on - 0.5) * 1.3 + 0.5).clamp(0.0, 1.0), Some(Duration::from_millis(33)))
        }
        _ => {
            let halves = gone.as_micros() / HALF.as_micros();
            let next = HALF * (halves as u32 + 1);
            (if halves % 2 == 0 { 0.0 } else { 1.0 }, Some(next - gone))
        }
    }
}

impl Renderer {
    /// Say whether the application has the keyboard. A cursor in a window that
    /// does not is hollow, and does not blink.
    pub fn set_attended(&mut self, attended: bool) {
        self.carets.attended = attended;
    }

    /// Begin a frame of the active pane: forget the last one's, and see whether
    /// point has moved in a way it may be followed.
    pub(crate) fn seek_cursor(&mut self, win: &Window, drawn: &Window, pane: Area, alone: bool) {
        let (ms, now) = (self.look.cursor_ms, self.motions.now());
        let top = (drawn.view.scroll, drawn.view.scroll_row, sub_row_px(drawn.view.scroll, drawn.view.scroll_row, drawn.view.scroll_px));
        let c = &mut self.carets;
        // Only within one view of one buffer. Where the text moves as well, the
        // cursor goes with the text it is on, or it would lag behind both.
        let same = |t: &Track| (t.window, t.buffer, t.pane, t.top) == (win.id, win.buffer, pane, top);
        if !alone || ms == 0 || !c.track.as_ref().is_some_and(same) {
            c.track = None;
        }
        c.wide = c.track.as_ref().is_some_and(|t| t.point != win.cursor || t.off(now, ms) != (0.0, 0.0));
        c.track.get_or_insert(Track {
            window: win.id,
            buffer: win.buffer,
            pane,
            top,
            point: win.cursor,
            real: (i32::MIN, 0),
            from: (0.0, 0.0),
            start: now,
        });
    }

    /// Begin a page of the active pane: [`Renderer::draw_document`] draws it once,
    /// and once more for a row that is held in sight, and that one is then the row
    /// the cursor is on.
    pub(crate) fn begin_page(&mut self) {
        self.carets.spots.clear();
        self.carets.ink.clear();
    }

    /// Note what is drawn from here on if a cursor may be over it.
    pub(crate) fn note_row(&mut self, on_cursor: bool) {
        self.carets.noting = on_cursor || self.carets.wide;
    }

    pub(crate) fn note_cursor(&mut self, at: Area, point: bool) {
        self.carets.spots.push(Spot { at, point });
    }

    /// The box of a cursor in a row whose type goes at `ty`: as tall as the
    /// letters, which leaves the air a loose line spacing puts between the rows.
    pub(crate) fn caret_box(&self, x: i32, ty: i32, w: i32, pct: u16) -> Area {
        // In a compact row the letters are taller than the row is.
        let lead = self.lead.max(0) * i32::from(pct) / 100;
        Area { x, y: ty + lead, w, h: self.line_h * i32::from(pct) / 100 - 2 * lead }
    }

    /// Draw the active pane's cursors over its text, `doc` being where that is.
    pub(crate) fn draw_cursors(&mut self, editor: &Editor, win: &Window, pane: Area, doc: Area) {
        self.carets.noting = false;
        self.carets.moving = false;
        let (spots, ink) = (std::mem::take(&mut self.carets.spots), std::mem::take(&mut self.carets.ink));
        // A page of things says where you are by lighting the row, and has none until
        // point is off its beginning. Then it comes up where it is, from nowhere.
        if spots.is_empty() {
            (self.carets.spots, self.carets.ink, self.carets.track) = (spots, ink, None);
            return self.begin_page();
        }
        let set = &editor.settings;
        let color = rgb(editor.theme.color(HlKind::Cursor, mix(set.background, set.foreground, 0.85)));
        let ground = rgb(set.background);
        let style = match editor.mode {
            Mode::Insert => CursorStyle::Bar,
            _ => self.look.cursor,
        };
        let lit = self.pulse(editor, win);
        let text = Area { x: pane.x, y: doc.y.min(pane.y + pane.h), w: pane.w, h: doc.h };
        for spot in &spots {
            let mut at = spot.at;
            if spot.point {
                let (dx, dy) = self.travel(win, (at.x, at.y), doc);
                (at.x, at.y) = (at.x + dx, at.y + dy);
            }
            self.within(text, |r| r.faded(lit, |r| r.draw_caret(style, at, color, r.carets.attended, |r| r.ink_again(&ink, at, ground))));
        }
        // Its room is worth keeping: this is every frame of a held key.
        self.carets.spots = spots;
        self.carets.ink = ink;
        self.begin_page();
    }

    /// How far from its place, `real`, point is drawn in this frame.
    fn travel(&mut self, win: &Window, real: (i32, i32), doc: Area) -> (i32, i32) {
        let (ms, now) = (self.look.cursor_ms, self.motions.now());
        let Some(t) = self.carets.track.as_mut() else { return (0, 0) };
        if t.real.0 == i32::MIN {
            t.real = real;
        } else if t.point != win.cursor {
            // From wherever the last move had got to. A jump the eye could not
            // have followed anyway is one.
            let was = t.off(now, ms);
            let from = ((t.real.0 - real.0) as f32 + was.0, (t.real.1 - real.1) as f32 + was.1);
            let near = from.1.abs() <= doc.h as f32;
            t.from = if near { from } else { (0.0, 0.0) };
            t.start = now.checked_sub(FIRST).unwrap_or(now);
        } else if t.real != real {
            // Something above it grew or shrank, and it goes along.
            t.from = (0.0, 0.0);
        }
        (t.point, t.real) = (win.cursor, real);
        let off = t.off(now, ms);
        let px = (off.0.round() as i32, off.1.round() as i32);
        self.carets.moving = px != (0, 0);
        if !self.carets.moving {
            t.from = (0.0, 0.0);
        }
        px
    }

    /// End a move where it was going.
    pub(crate) fn settle_cursor(&mut self) {
        if let Some(t) = &mut self.carets.track {
            t.from = (0.0, 0.0);
        }
        self.carets.moving = false;
    }

    /// How much of the cursor there is this frame, and the next one asked for.
    fn pulse(&mut self, editor: &Editor, win: &Window) -> f32 {
        let now = self.motions.now();
        let key = (win.id, win.cursor, editor.revision, editor.mode);
        let since = match self.carets.rest {
            Some((was, since)) if was == key && self.carets.attended && !self.carets.moving => since,
            _ => now,
        };
        self.carets.rest = Some((key, since));
        if !self.carets.attended {
            return 1.0;
        }
        let (lit, next) = blink(self.look.cursor_blink, now.duration_since(since));
        if let Some(wait) = next {
            self.wake_in(wait);
        }
        lit
    }

    /// One cursor. `solid` is whether it is where typing goes, and `under` draws
    /// the characters a filled one has covered.
    pub(crate) fn draw_caret(&mut self, style: CursorStyle, at: Area, color: Color, solid: bool, under: impl FnOnce(&mut Self)) {
        let r = match style {
            CursorStyle::Block => 0,
            _ => self.pt(3).min(at.w / 4),
        };
        let line = (self.density * 1.25).round().max(1.0) as i32;
        let thick = self.pt(2);
        match style {
            CursorStyle::Block | CursorStyle::Soft if solid => {
                self.fill_rounded(at.x, at.y, at.w, at.h, r, color);
                self.within(at, under);
            }
            CursorStyle::Block | CursorStyle::Soft | CursorStyle::Outline => {
                let color = if solid { color } else { faint(color, 0.7) };
                self.outline(at, r, line, color);
            }
            CursorStyle::Bar => {
                let color = if solid { color } else { faint(color, 0.5) };
                self.fill_rounded(at.x - thick / 2, at.y, thick, at.h, thick / 2, color);
            }
            CursorStyle::Underline => {
                let color = if solid { color } else { faint(color, 0.5) };
                self.fill_rounded(at.x, at.y + at.h - thick, at.w, thick, thick / 2, color);
            }
        }
    }

    /// The cursor of a pane that is not the one with the keyboard: where typing
    /// would go if it were.
    pub(crate) fn draw_other_caret(&mut self, at: Area, color: Color) {
        let r = if self.look.cursor == CursorStyle::Block { 0 } else { self.pt(3).min(at.w / 4) };
        self.outline(at, r, self.pt(1), faint(color, 0.35));
    }

    /// Draw what was noted under `at` again, in `color`.
    fn ink_again(&mut self, ink: &[(Ink, i32, i32)], at: Area, color: Color) {
        let (cw, h) = (2 * self.cell_w.max(at.w), 2 * self.line_h.max(at.h));
        for (ink, x, y) in ink {
            let (x, y) = (*x, *y);
            // Roughly: the clip has the last word, and this only saves asking it
            // about a whole page.
            let wide = match ink {
                Ink::Run(s, cw, _) => s.len() as i32 * cw,
                Ink::Word(s, _) => s.len() as i32 * cw,
                Ink::Picture(_, (w, _)) => *w,
                _ => 0,
            };
            let tall = if let Ink::Picture(_, (_, h)) = ink { *h } else { 0 };
            if x > at.x + at.w + cw || x + wide + cw < at.x || y > at.y + at.h + h || y + tall + h < at.y {
                continue;
            }
            match ink {
                Ink::Glyph(c, key) => self.draw_glyph_in(*c, x, y, color, *key),
                Ink::Box(c, cell) => self.draw_box(*c, (x, y), *cell, color),
                Ink::Run(s, cw, cut) => self.draw_operators(s, x, y, *cw, (color, *cut)),
                Ink::Word(s, key) => {
                    self.draw_word(s, x, y, color, *key);
                }
                Ink::Icon(path, px) => self.draw_icon(path, x, y, *px, color),
                Ink::Picture(id, (w, h)) => self.blit_again(*id, Area { x, y, w: *w, h: *h }),
            }
        }
    }
}

fn faint(c: Color, a: f32) -> Color {
    Color { a: (f32::from(c.a) * a) as u8, ..c }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_cursor_blinks_once_it_has_rested_and_stops_when_nobody_is_there() {
        use CursorBlink::*;
        assert_eq!(blink(Steady, MS(3000)), (1.0, None));
        assert_eq!(blink(Blink, MS(0)), (1.0, Some(MS(500))));
        assert_eq!(blink(Blink, MS(500)), (0.0, Some(MS(530))));
        assert_eq!(blink(Blink, MS(1100)), (1.0, Some(MS(460))));
        for style in [Blink, Fade] {
            assert_eq!(blink(style, MS(10_500)), (1.0, None), "and stays on");
            // Every wait ends, and gets to the end of the blinking.
            let (mut t, mut frames) = (MS(0), 0);
            while let (_, Some(wait)) = blink(style, t) {
                assert!(wait > Duration::ZERO);
                (t, frames) = (t + wait, frames + 1);
            }
            assert!(frames < 400, "{frames} frames for ten seconds of it");
        }
        let faded: Vec<f32> = (0..32).map(|i| blink(Fade, MS(500 + i * 33)).0).collect();
        assert_eq!(faded[0], 1.0, "it sets out from where it was");
        assert!(faded.contains(&0.0));
        assert!(faded.windows(2).all(|w| (w[0] - w[1]).abs() < 0.2), "no jumps: {faded:?}");
    }

    #[test]
    fn a_move_is_over_when_its_time_is_and_never_goes_past() {
        let now = Instant::now();
        let t = Track {
            window: 0,
            buffer: 0,
            pane: Area { x: 0, y: 0, w: 9, h: 9 },
            top: (0, 0, 0),
            point: 0,
            real: (100, 100),
            from: (-80.0, 40.0),
            start: now,
        };
        let mut last = 80.0;
        for ms in 0..=60 {
            let (x, y) = t.off(now + MS(ms), 60);
            assert!(x <= 0.0 && -x <= last && y >= 0.0, "{x},{y} after {ms}");
            last = -x;
        }
        assert_eq!(t.off(now + MS(60), 60), (0.0, 0.0));
        assert!(t.off(now + FIRST, 60).0 > -60.0, "a third of the way in its first frame");
    }
}
