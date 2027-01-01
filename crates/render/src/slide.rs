//! The slide: a pane whose view was moved by a key is drawn on its way there.
//!
//! Core's view jumps, as it always has, and everything that asks where it is
//! (Lisp, clicks, `viewport_lines`) is answered with where it is going. What
//! lags is the drawing: each pane remembers how many pixels short of the real
//! top it last drew, and draws from there while that runs down to nothing. So
//! there is no old picture anywhere to go stale: every frame lays out the text
//! as it is now, from a top a little way off.
//!
//! The wheel is not smoothed here. It already moves the view by pixels.

use super::*;
use crate::scroll_bar::Extent;
use std::time::Instant;
use zemacs_core::frame::WindowId;
use zemacs_core::rows::{rows_back, rows_between, rows_fwd};

/// How far a slide that starts from rest moves in its first frame. Not the time
/// since the last frame, which on an idle editor is however long it was idle,
/// and not zero, which would answer a key with a frame in which nothing moved.
const FIRST: f32 = 1.0 / 120.0;

/// A wrapped line's rows above point's that [`Renderer::pin_cursor`] will draw
/// out of sight.
const PIN_ROWS: i32 = 64;

/// What a pane showed: a slide only makes sense between two views of the same
/// buffer, laid out in the same pane at the same size.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub buffer: BufferId,
    pub pane: Pane,
    /// Pixels in a row: see [`zemacs_core::unit`].
    pub row_h: i32,
    pub top: (usize, usize),
    pub px: (usize, usize, i32),
}

impl View {
    pub(crate) fn of(win: &Window, buf: &Buffer) -> Self {
        let row_h = zemacs_core::unit(buf, win.view.pane.line_h);
        View { buffer: win.buffer, pane: win.view.pane, row_h, top: (win.view.scroll, win.view.scroll_row), px: win.view.scroll_px }
    }

    fn sub(&self) -> i32 {
        sub_row_px(self.top.0, self.top.1, self.px)
    }
}

pub(crate) struct Slide {
    /// The real view as of the last frame.
    view: View,
    /// Pixels from the top that is drawn down to the real one, and their rate
    /// of change in pixels a second.
    off: f32,
    vel: f32,
    /// The top that is drawn: line, row of it, pixel of that. `None` at rest.
    drawn: Option<(usize, usize, i32)>,
    at: Instant,
}

impl Slide {
    pub(crate) fn new(view: View, now: Instant) -> Self {
        Slide { view, off: 0.0, vel: 0.0, drawn: None, at: now }
    }

    pub(crate) fn settle(&mut self) {
        (self.off, self.vel, self.drawn) = (0.0, 0.0, None);
    }

    /// The offset in whole pixels, which is what is drawn; 0 at rest.
    pub(crate) fn px(&self) -> i32 {
        self.off.round() as i32
    }

    /// One frame: take in where the view is now, then move closer to it.
    ///
    /// The motion is a critically damped spring rather than a curve with a
    /// start and an end, because a held key moves the target every 30 ms. A
    /// spring carries its speed over from one press to the next, where a curve
    /// would start again and pulse.
    pub(crate) fn step(
        &mut self,
        to: View,
        ms: u32,
        now: Instant,
        last: usize,
        rows_of: impl Fn(usize) -> usize,
    ) {
        let from = std::mem::replace(&mut self.view, to);
        let dt = match self.off == 0.0 {
            true => FIRST,
            false => now.duration_since(self.at).as_secs_f32(),
        };
        self.at = now;
        if ms == 0 || (from.buffer, from.pane, from.row_h) != (to.buffer, to.pane, to.row_h) {
            return self.settle();
        }
        // The wheel stamps `scroll_px` each time it moves the view. Compared with
        // the last frame's rather than only tested for a match, because the top
        // of a file matches the zeroes it starts with.
        let wheel = to.px != from.px && (to.px.0, to.px.1) == to.top;
        let h = to.row_h;
        if to.top != from.top && !wheel {
            // Past a screenful the two views share no line for the eye to
            // follow, and a blur in between says less than the jump.
            let Some(n) = rows_between(&rows_of, last, from.top, to.top, to.pane.rows) else {
                return self.settle();
            };
            let far = (to.pane.rows as i32 * h) as f32;
            self.off += (n as i32 * h + to.sub() - from.sub()) as f32;
            self.off = self.off.clamp(-far, far);
        }
        // Ten time constants, which for a screenful is within a pixel or so.
        let w = 10_000.0 / ms as f32;
        let mut c = self.vel + w * self.off;
        if c * self.off <= 0.0 {
            c = 0.0; // too fast to stop in time (the view turned back): no overshoot
            self.vel = -w * self.off;
        }
        let e = (-w * dt).exp();
        self.off = (self.off + c * dt) * e;
        self.vel = (self.vel - w * c * dt) * e;
        if self.px() == 0 {
            return self.settle();
        }
        let total = to.sub() - self.px();
        let (rows, mut px) = (total.div_euclid(h), total.rem_euclid(h));
        let n = rows.unsigned_abs() as usize;
        let top = match rows < 0 {
            true => rows_back(&rows_of, to.top, n),
            false => rows_fwd(&rows_of, last, to.top, n),
        };
        // An edit can leave less text on that side than there was left to cross.
        // Then the end of it is as far off as the view can be drawn.
        let got = rows_between(&rows_of, last, to.top, top, n).map_or(rows, |g| g as i32);
        if got != rows {
            px = 0;
            self.off = (to.sub() - got * h) as f32;
        }
        self.drawn = Some((top.0, top.1, px));
    }

    /// `win` with the top that is drawn this frame, or `None` at rest.
    pub(crate) fn window(&self, win: &Window) -> Option<Window> {
        self.drawn.map(|at| showing(win, at))
    }
}

/// `win` with `at` for its top: a line, a row of it and a pixel of that.
fn showing(win: &Window, at: (usize, usize, i32)) -> Window {
    let view = Viewport { scroll: at.0, scroll_row: at.1, scroll_px: at, ..win.view };
    Window { view, ..win.clone() }
}

impl Renderer {
    /// Whether anything was last drawn short of where it is going, a pane's view
    /// or a panel or the cursor, so the loop owes it another frame whether or not
    /// the editor changes. So is a frame whose time has come: [`Renderer::due`].
    pub fn sliding(&self) -> bool {
        self.moving()
            || self.due().is_some_and(|at| Instant::now() >= at)
    }

    /// How many pixels short of its real top a window was last drawn, positive
    /// on the way down the file.
    pub fn slide_px(&self, window: WindowId) -> i32 {
        self.slides.get(&window).map_or_else(|| self.scenes.px(window), Slide::px)
    }

    /// Whether something is on its way and not merely waiting for its time.
    pub fn moving(&self) -> bool {
        self.slides.values().any(|s| s.off != 0.0)
            || self.scenes.gliding()
            || self.motions.moving()
            || self.carets.moving
    }

    /// End every slide where it was going.
    pub fn finish_slides(&mut self) {
        self.motions.settle();
        self.studio.settle();
        self.scenes.settle();
        self.settle_cursor();
        self.slides.values_mut().for_each(Slide::settle);
    }

    /// [`Renderer::draw_document`], from wherever this pane's slide has got to.
    /// `slide` is the one from its last frame.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_sliding(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        win: &Window,
        slide: Option<Slide>,
        pane: Area,
        rim: Rim,
        active: bool,
    ) {
        let (set, p, now) = (&editor.settings, win.view.pane, Instant::now());
        let m = Metrics { editor, cell_w: p.cell_w, line_h: p.line_h, ascent: p.ascent };
        let wrap = zemacs_core::wraps(buf, set);
        let rows_of = |l| line_rows(m, buf, l, p.text_w, wrap, set.tab_width);
        let last = buf.last_line();

        let mut slide = slide.unwrap_or_else(|| Slide::new(View::of(win, buf), now));
        slide.step(View::of(win, buf), set.scroll_animation, now, last, rows_of);
        let drawn = slide.window(win);
        self.slides.insert(win.id, slide);

        let at = drawn.as_ref().unwrap_or(win);
        if active {
            self.seek_cursor(win, at, pane, editor.other_cursors().next().is_none());
        }
        self.draw_document(editor, buf, at, pane, rim, active);
        if let (true, Some(drawn)) = (active, &drawn) {
            self.pin_cursor(editor, buf, win, drawn, pane, rim, rows_of);
        }
        let doc = doc_rect(pane, rim, 0);
        if active {
            self.draw_cursors(editor, win, pane, doc);
        }

        let sub = sub_row_px(at.view.scroll, at.view.scroll_row, at.view.scroll_px) as f32 / zemacs_core::unit(buf, p.line_h) as f32;
        let into = (at.view.scroll_row as f32 + sub) / rows_of(at.view.scroll).max(1) as f32;
        let past = set.scroll_past_end && !buf.kind.is_generated();
        let extent = match buf.is_sheet() && !past {
            true => sheet_extent(buf, at.view.scroll as f32 + into.clamp(0.0, 1.0), p.rows, rows_of),
            false => Extent::of_text(last + 1, at.view.scroll, into, win.view.viewport_lines, past),
        };
        let bar = if buf.in_page() { scene_paint::TEXT_BAR } else { 0 };
        self.draw_bar(editor, win, bar, Area { h: doc.y + doc.h - pane.y, ..pane }, extent);
    }

    /// Hold the row point is on at the pane's edge until the slide has brought
    /// it inside.
    ///
    /// Point is always in the view the slide is going to, and often not yet in
    /// the one being drawn: with `j` held at the bottom edge its row would stay
    /// most of the way below it for as long as the key was down. So that one row
    /// is drawn again over the text moving under it, where the eye already is.
    #[allow(clippy::too_many_arguments)]
    fn pin_cursor(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        win: &Window,
        drawn: &Window,
        pane: Area,
        rim: Rim,
        rows_of: impl Fn(usize) -> usize,
    ) {
        let h = zemacs_core::unit(buf, win.view.pane.line_h);
        // The live buffer's, which the active pane's is.
        let (line, r0, r1) = editor.cursor_rows();
        let tall = (r1 - r0 + 1) as i32 * h;
        let floor = win.view.pane.rows as i32 * h - tall;
        let y = |w: &Window| {
            let v = View::of(w, buf);
            // Two screens: the slide's reach, and point's within the view. And to
            // the line after a final newline, where Insert may be.
            rows_between(&rows_of, buf.len_lines() - 1, v.top, (line, r0), 2 * win.view.pane.rows)
                .map(|n| n as i32 * h - v.sub())
        };
        let (Some(rest), Some(y)) = (y(win), y(drawn)) else { return };
        // Point cut by the edge of the settled view too (a figure taller than
        // the pane) has no place of its own to be held at.
        //
        // ponytail: nor is it held when it is deep in one long wrapped line,
        // since the rows above it are drawn and clipped away to keep the gutter
        // right. It slides in with the text instead. Upgrade path: a first row
        // for `draw_document` that is not taken for the line's own.
        if !(0..=floor).contains(&rest) || (0..=floor).contains(&y) || r0 as i32 * h > PIN_ROWS * win.view.pane.line_h {
            return;
        }
        let doc = doc_rect(pane, rim, 0);
        let top = doc.y + y.clamp(0, floor);
        // At the bottom, down through the part row under the last whole one:
        // the text sliding by shows there, this row's own copy included.
        let under = if y > floor { doc.y + doc.h - top } else { tall };
        self.draw_ground(Area { x: pane.x, y: top, w: pane.w, h: under }, self.sheet);
        self.set_clip(Area { x: pane.x, y: top, w: pane.w, h: tall });
        // The line from its first row, placed so the row wanted lands at `top`.
        let above = r0 as i32 * h;
        let band = Area { x: pane.x, y: top - above - rim.top, w: pane.w, h: rim.top + above + tall + rim.foot };
        let at = showing(win, (line, 0, 0));
        self.draw_document(editor, buf, &at, band, rim, true);
        self.set_clip(pane);
    }
}
