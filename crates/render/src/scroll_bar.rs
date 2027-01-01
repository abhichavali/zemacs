//! The scroll bar: a slim thumb over the right edge of a window, there while it
//! has something to say.
//!
//! It lies over the page and takes no room from it, so nothing about the layout
//! knows it exists. A page (`scene_paint.rs`) says how far through it is in pixels and
//! a text in lines; what is drawn, and what a drag means, is one fraction of the
//! way down either. The lists in the floating panels have the same thumb, beside
//! their rows, for as long as the panel is up.

use super::*;
use std::time::{Duration, Instant};
use zemacs_core::frame::WindowId;
use zemacs_core::look::{Motion, ScrollBar};

/// How long it stays after the view has stopped.
const STAYS: Duration = Duration::from_millis(900);

/// One scroll bar: the window it is in, and which of the things that scroll there it
/// is for. A text has one, number 0; a page has as many as it has parts that scroll.
pub type BarId = (WindowId, usize);
/// How wide it is when nobody is near it, and how far in from the edge, in points.
const SLIM: i32 = 4;
const INSET: i32 = 2;

/// How much of something a window shows, in any one unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Extent {
    /// How far down the top of the window is, and how far down it can go.
    pub at: f32,
    pub most: f32,
    /// How much fits in the window.
    pub shown: f32,
}

impl Extent {
    /// A text of `lines`, with `top` the line at the top of the window and
    /// `into` how much of that one is above the edge. `past` is whether the last
    /// line may go as far up as the first.
    ///
    /// ponytail: in lines of the buffer and not in rows of the screen, so in a
    /// text that is folded or wrapped unevenly the thumb moves a little faster in
    /// some parts than in others. Counting rows means laying the whole file out,
    /// once an edit.
    pub(crate) fn of_text(lines: usize, top: usize, into: f32, shown: usize, past: bool) -> Option<Extent> {
        if top == 0 && lines <= shown.max(1) {
            return None;
        }
        let most = if past { lines.saturating_sub(1) } else { lines.saturating_sub(shown) };
        let at = top as f32 + into.clamp(0.0, 1.0);
        Some(Extent { at, most: (most as f32).max(at), shown: shown as f32 })
    }

    /// A page of `height` pixels in a window that shows `shown` of them.
    pub(crate) fn of_page(height: i32, scroll: i32, shown: i32) -> Option<Extent> {
        let most = height - shown;
        (most > 0 && shown > 0).then(|| Extent { at: scroll.clamp(0, most) as f32, most: most as f32, shown: shown as f32 })
    }

    /// Where the thumb goes in `track` pixels: how far down, and how long. No
    /// shorter than `least`, since a hand has to find it in a file of any length.
    pub(crate) fn thumb(&self, track: i32, least: i32) -> Option<(i32, i32)> {
        if track < 2 * least || self.most <= 0.0 {
            return None;
        }
        let part = self.shown / (self.shown + self.most);
        let long = ((track as f32 * part) as i32).clamp(least, track);
        let down = (track - long) as f32 * (self.at / self.most).clamp(0.0, 1.0);
        Some((down.round() as i32, long))
    }
}

/// Where the last frame had a bar, for the pointer. There whether or not
/// it could be seen, since going near it is how it is made to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    bar: BarId,
    /// What takes a press, from the edge of the window in.
    zone: Area,
    /// The run of the thumb, and the thumb: from, how long.
    track: (i32, i32),
    thumb: (i32, i32),
    /// [`Extent::most`], which is how far a drag to the end of the track goes.
    most: f32,
}

/// The scroll bars of one frame.
#[derive(Default)]
pub(crate) struct Bars {
    /// What each showed last, and when that changed.
    seen: HashMap<BarId, ((BufferId, u32, u32), Option<Instant>)>,
    placed: Vec<Placed>,
    held: Option<BarId>,
}

impl Bars {
    pub(crate) fn begin(&mut self) {
        self.placed.clear();
    }

    /// Forget the windows that were not drawn.
    pub(crate) fn end(&mut self) {
        let placed = &self.placed;
        self.seen.retain(|b, _| placed.iter().any(|p| p.bar == *b));
    }
}

/// Take hold of a thumb: where in it, from its top. Outside it is by its middle,
/// so a press on the track brings the thumb to the pointer and goes on as a drag.
pub(crate) fn grip((from, long): (i32, i32), y: i32) -> i32 {
    if (from..from + long).contains(&y) { y - from } else { long / 2 }
}

/// How far down what is scrolled goes, from 0 to 1, with the thumb held `grip`
/// from its top and the pointer at `y`.
pub(crate) fn fraction(track: (i32, i32), long: i32, grip: i32, y: i32) -> f32 {
    let run = (track.1 - long).max(1) as f32;
    ((y - grip - track.0) as f32 / run).clamp(0.0, 1.0)
}

/// How far down from the corner of a panel rounded by `r` a vertical line `d` in from
/// its side has to start to be inside it.
pub(crate) fn corner_inset(r: i32, d: i32) -> i32 {
    if d >= r {
        return 0;
    }
    let (r, d) = (r as f32, d.max(0) as f32);
    (r - (r * r - (r - d) * (r - d)).sqrt()).ceil() as i32
}

impl Renderer {
    /// The scroll bar under the pointer, and where in the thumb a press there takes
    /// hold, for [`Renderer::bar_fraction`].
    pub fn bar_at(&self, x: i32, y: i32) -> Option<(BarId, i32)> {
        // The last is the one on top.
        let p = self.bars.placed.iter().rev().find(|p| {
            let z = p.zone;
            (z.x..z.x + z.w).contains(&x) && (z.y..z.y + z.h).contains(&y)
        })?;
        Some((p.bar, grip(p.thumb, y)))
    }

    /// How far down what it scrolls a bar's thumb is dragged to: from 0 to 1, and in
    /// the lines (or the pixels of a page) that the thumb was drawn by.
    pub fn bar_fraction(&self, bar: BarId, grip: i32, y: i32) -> Option<(f32, f32)> {
        let p = self.bars.placed.iter().find(|p| p.bar == bar)?;
        let part = fraction(p.track, p.thumb.1, grip, y);
        Some((part, part * p.most))
    }

    /// Whose thumb the hand has, which keeps it lit wherever the pointer goes.
    pub fn hold_bar(&mut self, bar: Option<BarId>) {
        self.bars.held = bar;
    }

    /// How far in from the edge a bar takes the pointer.
    fn bar_reach(&self, w: i32) -> i32 {
        self.pt(12).min(w / 4)
    }

    /// Whether the pointer at `(x, y)` is a bar's over `page`, and not what is under it.
    pub(crate) fn in_bar(&self, page: Area, x: i32, y: i32) -> bool {
        let right = page.x + page.w;
        self.look.scroll_bar != ScrollBar::Never
            && (right - self.bar_reach(page.w)..right).contains(&x)
            && (page.y..page.y + page.h).contains(&y)
    }

    /// Bar number `which` of a window, over `page`: the part of its pane above the
    /// modeline, or of a page the part that scrolls.
    pub(crate) fn draw_bar(&mut self, editor: &Editor, win: &Window, which: usize, page: Area, extent: Option<Extent>) {
        let bar = (win.id, which);
        let when = self.look.scroll_bar;
        let Some(extent) = extent.filter(|_| when != ScrollBar::Never) else { return };
        let inset = self.pt(INSET);
        // A card's corner bends in over the end of the track, by half its radius
        // where the thumb is. The other end stops at the modeline.
        let top = inset + if self.look.pane_gap > 0 { self.radius() / 2 } else { 0 };
        let track = Area { y: page.y + top, h: page.h - top - inset, ..page };
        let Some((down, long)) = extent.thumb(track.h, self.pt(24)) else { return };
        let right = page.x + page.w;
        let reach = self.bar_reach(page.w);
        self.bars.placed.push(Placed {
            bar,
            zone: Area { x: right - reach, w: reach, ..page },
            track: (track.y, track.h),
            thumb: (track.y + down, long),
            most: extent.most,
        });

        let now = self.motions.now();
        let shows = (win.buffer, extent.at.to_bits(), extent.shown.to_bits());
        let moved = match self.bars.seen.get(&bar) {
            // Another buffer in the window, or a window of another size, is not
            // somebody scrolling.
            Some((was, moved)) if (was.0, was.2) == (shows.0, shows.2) => if was.1 == shows.1 { *moved } else { Some(now) },
            _ => None,
        };
        self.bars.seen.insert(bar, (shows, moved));

        let held = self.bars.held == Some(bar);
        let near = held
            || self.bars.held.is_none()
                && self.pointer.is_some_and(|(x, y)| self.in_bar(page, x, y));
        let left = moved.and_then(|at| STAYS.checked_sub(now.duration_since(at))).filter(|d| !d.is_zero());
        let up = when == ScrollBar::Always || near || left.is_some();
        if let (true, false, ScrollBar::Auto) = (up, near, when) {
            self.wake_in(left.unwrap_or_default());
        }
        let still = self.look.motion == Motion::None;
        let ms = |ms: u32| if still { 0 } else { ms };
        let shown = self.toward_in(Moving::Bar(bar), f32::from(u8::from(up)), ms(if up { 90 } else { 260 }));
        let wide = self.toward_in(Moving::Hover("scroll-bar", (win.id as u64) << 16 | which as u64), f32::from(u8::from(near)), ms(110));
        if shown <= 0.01 {
            return;
        }
        let (slim, full) = (self.pt(SLIM), self.pt(8));
        let w = slim + ((full - slim) as f32 * wide).round() as i32;
        let r = if self.radius() == 0 { 0 } else { w / 2 };
        let solid = if held { 0.62 } else { 0.30 + 0.16 * wide };
        let c = rgba(editor.settings.foreground, (solid * 255.0) as u8);
        self.faded(shown, |s| s.fill_rounded(right - inset - w, track.y + down, w, long, r, c));
    }

    /// How far in from a panel's right edge its rows stop, to leave the bar of a list
    /// a lane of its own whatever the border is: over a row it would lie on the end of
    /// what the row says.
    pub(crate) fn lane(&self) -> i32 {
        self.pt(self.look.border) + self.pt(INSET + SLIM + 1)
    }

    /// The bar of a list in a panel, beside its rows between `top` and `end`: which of
    /// `total` are on screen. Nothing when all of them are.
    ///
    /// It is there as long as the panel is, which is not long, and only says: the list
    /// follows its highlight, so there is no scrolling it by hand.
    pub(crate) fn draw_list_bar(&mut self, panel: Area, (top, end): (i32, i32), first: usize, shown: usize, total: usize, ink: Color) {
        if self.look.scroll_bar == ScrollBar::Never {
            return;
        }
        let (w, in_by) = (self.pt(SLIM), self.pt(self.look.border) + self.pt(INSET));
        // Clear of a round corner, which a line this near the edge would stick out of.
        let corner = corner_inset(self.radius().min(panel.w / 2).min(panel.h / 2), in_by);
        let (top, end) = (top.max(panel.y + corner), end.min(panel.y + panel.h - corner));
        let extent = Extent::of_page(total as i32, first as i32, shown as i32);
        let Some((down, long)) = extent.and_then(|e| e.thumb(end - top, self.pt(24))) else { return };
        let r = if self.radius() == 0 { 0 } else { w / 2 };
        self.fill_rounded(panel.x + panel.w - in_by - w, top + down, w, long, r, Color { a: 76, ..ink });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_fits_has_no_bar_and_a_thumb_says_how_much_is_shown() {
        assert_eq!(Extent::of_text(20, 0, 0.0, 40, false), None);
        assert_eq!(Extent::of_text(20, 0, 0.0, 40, true), None, "even where it could be scrolled");
        assert_eq!(Extent::of_page(300, 0, 400), None);
        let half = Extent::of_text(80, 0, 0.0, 40, false).unwrap();
        assert_eq!(half.thumb(1000, 24), Some((0, 500)));
        let end = Extent::of_text(80, 40, 0.0, 40, false).unwrap();
        assert_eq!(end.thumb(1000, 24), Some((500, 500)), "the end of the text is the end of the track");
        let long = Extent::of_text(100_000, 50_000, 0.0, 40, false).unwrap();
        let (down, thumb) = long.thumb(1000, 24).unwrap();
        assert_eq!(thumb, 24);
        assert!((down - 488).abs() < 3, "{down}");
        assert_eq!(long.thumb(40, 24), None, "no room to move in");
    }

    #[test]
    fn a_thumb_goes_where_the_pointer_takes_it() {
        let page = Extent::of_page(3000, 700, 1000).unwrap();
        let (down, long) = page.thumb(900, 24).unwrap();
        let (track, thumb) = ((10, 900), (10 + down, long));
        // Pressed and not moved, it stays where it is.
        for y in [thumb.0, thumb.0 + 50, thumb.0 + long - 1] {
            let f = fraction(track, long, grip(thumb, y), y);
            assert!((f * page.most - 700.0).abs() < 2.0, "{f}");
        }
        // Pressed beside it, its middle comes to the pointer.
        let y = 700;
        let f = fraction(track, long, grip(thumb, y), y);
        let there = Extent { at: f * page.most, ..page }.thumb(900, 24).unwrap();
        assert!((10 + there.0 + long / 2 - y).abs() <= 1);
        // And off either end is the end.
        assert_eq!(fraction(track, long, 5, -4000), 0.0);
        assert_eq!(fraction(track, long, 5, 4000), 1.0);
    }
}
