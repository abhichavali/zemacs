//! The strip along the top of a frame: its tabs, or the name of what is in it.
//!
//! On macOS it is the window's title bar as well (`titlebar.rs`), so it is there
//! whatever `tab-bar` says, with room at its left for the lights.
//!
//! What the pointer is over is answered from the places the last frame drew the tabs
//! at, scrolled and shortened as they were, and not from a second layout: see
//! [`Renderer::tab_at`].

use super::*;
use zemacs_core::look::{TabBar, TabStyle};
use zemacs_core::tabs::Tab;

/// The strip as it was last drawn, in pixels of the window.
#[derive(Default)]
pub(crate) struct TabStrip {
    tabs: Vec<Place>,
    /// Between these the tabs are drawn, and nothing of one outside them.
    room: (i32, i32),
    /// How far the row has been moved to the left, where it is wider than its room.
    scroll: i32,
    /// The one that `scroll` was last made to show.
    current: Option<BufferId>,
    /// How far in the window's own buttons reach. See `titlebar.rs`.
    lights: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    buffer: BufferId,
    tab: Area,
    close: Area,
}

/// How wide each tab is in `room` pixels: what it would like, or no more than the
/// widest that lets them all in, or `least` for as many as there are.
fn share(wants: &[i32], room: i32, least: i32) -> Vec<i32> {
    let (mut left, mut n) = (room, wants.len() as i32);
    let mut sorted = wants.to_vec();
    sorted.sort_unstable();
    // The narrow ones have what they want, and the rest divide what that leaves.
    let mut cap = i32::MAX;
    for want in sorted {
        if want * n > left {
            cap = left / n;
            break;
        }
        (left, n) = (left - want, n - 1);
    }
    wants.iter().map(|&w| w.min(cap.max(least))).collect()
}

/// Where a row `total` wide has to be moved to in `room`, from `scroll`, for the
/// stretch `from..to` of it to be seen.
fn reveal(scroll: i32, (from, to): (i32, i32), total: i32, room: i32) -> i32 {
    scroll.min(from).max(to - room).clamp(0, (total - room).max(0))
}

impl Renderer {
    /// How tall the strip is: a line of the editor's own words with air round it, and
    /// never too short for the window's buttons to stand in.
    pub(crate) fn strip_h(&self) -> i32 {
        (self.ui_h(Ui::body()) + 2 * self.air(10)).max(self.pt(30))
    }

    /// The whole of the window, which is what a popup is laid out in.
    pub fn window_area(&self) -> zemacs_core::Rect {
        // `output_size` only fails on a dead renderer, which is not something a
        // hit test can do anything about — an empty area yields no panes.
        let (w, h) = self.canvas.output_size().unwrap_or((0, 0));
        zemacs_core::Rect::new(0, 0, w as i32, h as i32)
    }

    /// The tab at a point, and whether it is on what closes it.
    pub fn tab_at(&self, x: i32, y: i32) -> Option<(BufferId, bool)> {
        let within = |a: Area| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h;
        let (from, to) = self.strip.room;
        if x < from || x >= to {
            return None;
        }
        self.strip.tabs.iter().find(|p| within(p.tab)).map(|p| (p.buffer, within(p.close)))
    }

    /// Where each tab was drawn, left to right, and the cross on it.
    pub fn tab_places(&self) -> Vec<(BufferId, zemacs_core::Rect, zemacs_core::Rect)> {
        self.strip.tabs.iter().map(|p| (p.buffer, area_rect(p.tab), area_rect(p.close))).collect()
    }

    /// Whether a point is on the strip at all.
    pub fn on_strip(&self, y: i32) -> bool {
        y >= 0 && y < self.strip_h()
    }

    /// Where `buffer`'s tab, in hand at `x`, would go: past each one whose middle the
    /// pointer has crossed. None when that is where it is.
    ///
    /// Its middle and not its edge: after trading places with a wider one, the
    /// pointer is on that one still, and would trade back.
    pub fn tab_goes(&self, buffer: BufferId, x: i32) -> Option<usize> {
        let tabs = &self.strip.tabs;
        let at = tabs.iter().position(|p| p.buffer == buffer)?;
        let middle = |p: &Place| p.tab.x + p.tab.w / 2;
        let to = match x < tabs[at].tab.x {
            true => tabs[..at].iter().position(|p| x < middle(p)).unwrap_or(at),
            false => at + tabs[at + 1..].iter().take_while(|p| x > middle(p)).count(),
        };
        (to != at).then_some(to)
    }

    /// Move the row under the wheel, by so many pixels to the left.
    pub fn scroll_tabs(&mut self, by: i32) {
        self.strip.scroll += by; // held to what there is by the next frame
    }

    /// The strip, and after it what the window's own title bar is told of it.
    pub(crate) fn draw_strip(&mut self, editor: &Editor, frame_index: usize) {
        let whole = area_of(self.window_area());
        let frame = &editor.frames[frame_index];
        let h = self.strip_h();
        let ground = chrome(editor);
        let bar = Area { h, ..whole };
        self.fill(bar.x, bar.y, bar.w, bar.h, rgb(ground));

        let tabs = match self.look.tab_bar {
            TabBar::Never => Vec::new(),
            TabBar::Always => editor.tabs(frame),
            TabBar::Auto => Some(editor.tabs(frame)).filter(|t| t.len() > 1).unwrap_or_default(),
        };
        // Joined to the page by a line, unless the page is a card with a gap of its own.
        let joined = self.look.pane_gap == 0;
        if joined {
            let line = rgb(divider_shade(editor));
            self.fill(bar.x, h - self.pt(1), bar.w, self.pt(1), line);
        }
        self.strip.tabs.clear();
        match tabs.is_empty() {
            true => self.draw_title(editor, frame, bar),
            false => self.draw_tabs(editor, frame_index, bar, &tabs),
        }

        let to_points = |x: i32| x as f32 / self.density;
        let (from, to) = self.strip.room;
        let taken: Vec<(f32, f32)> = self
            .strip
            .tabs
            .iter()
            .map(|p| (to_points(p.tab.x.max(from)), to_points((p.tab.x + p.tab.w).min(to))))
            .filter(|(a, b)| a < b)
            .collect();
        let lights = titlebar::keep(self.native_window(), to_points(h), &taken, ground);
        self.set_lights((lights * self.density).round() as i32);
    }

    /// The window's buttons have come or gone, with full screen: the strip is drawn
    /// round where they were, and has to be drawn once more.
    fn set_lights(&mut self, lights: i32) {
        if std::mem::replace(&mut self.strip.lights, lights) != lights {
            self.wake_in(std::time::Duration::ZERO);
        }
    }

    /// The name of what the frame shows, in the middle and quiet. The start screen has
    /// its own on it.
    fn draw_title(&mut self, editor: &Editor, frame: &zemacs_core::Frame, bar: Area) {
        self.strip.current = None;
        let shown = frame.window(frame.current).and_then(|w| editor.buffer_by_id(w.buffer));
        let Some(buf) = shown.filter(|b| b.kind != BufferKind::Dashboard) else { return };
        let on = Letters::on(editor, chrome(editor), true);
        let quiet = rgb(on.quiet);
        let tab = editor.tab(buf);
        let ui = Ui::body();
        let edge = (self.strip.lights + self.pt(12)).max(self.pt(12));
        let name = self.ui_fit(&tab.label, bar.w - 2 * edge, ui);
        let w = self.ui_w(&name, ui);
        let (x, y) = (bar.x + (bar.w - w) / 2, bar.y + (bar.h - self.ui_h(ui)) / 2);
        let after = self.ui_text(&name, x, y, quiet, ui);
        if tab.unsaved {
            self.draw_dot(after + self.pt(7), bar, rgb(on.unsaved(editor)));
        }
    }

    /// The dot of something not saved, in the middle of a bar.
    fn draw_dot(&mut self, x: i32, bar: Area, color: Color) {
        let d = self.pt(6);
        self.fill_rounded(x, bar.y + (bar.h - d) / 2, d, d, d / 2, color);
    }

    fn draw_tabs(&mut self, editor: &Editor, frame_index: usize, bar: Area, tabs: &[Tab]) {
        let frame = &editor.frames[frame_index];
        let style = self.look.tab_style;
        let (ground, page) = (chrome(editor), editor.settings.background);
        // What is written on the strip, and on a tab that is the page come up into it.
        let on = Letters::on(editor, ground, true);
        let fg = on.strong;
        let paper = match style {
            TabStyle::Flat | TabStyle::Box | TabStyle::Folder => Letters::on(editor, page, true),
            TabStyle::Underline | TabStyle::Pill => on,
        };
        let hue = legible(accent(editor), paper.ground, 3.0);
        let rule = divider_shade(editor);
        let current = frame.window(frame.current).map(|w| w.buffer);
        let joined = self.look.pane_gap == 0;

        // --- how wide each is ---
        let ui = Ui::body();
        let (icon, cross) = (self.icon_px(), self.pt(16));
        let (pad, gap) = (self.air(12), self.pt(6));
        // The cross stands closer to the end of a tab than its icon to the start.
        let tail = gap + cross + self.air(6);
        let small = Ui::small();
        let wants: Vec<i32> = tabs
            .iter()
            .map(|t| {
                let icon = if t.icon.is_some() { icon + gap } else { 0 };
                let detail = if t.detail.is_empty() { 0 } else { gap + self.ui_w(&t.detail, small) };
                (pad + icon + self.ui_w(&t.label, ui) + detail + tail).min(self.pt(240))
            })
            .collect();
        // Tabs that are boxes of their own stand apart, and the others touch.
        let apart = match style {
            TabStyle::Flat | TabStyle::Underline => 0,
            TabStyle::Folder => self.pt(2),
            TabStyle::Pill | TabStyle::Box => self.pt(5),
        };
        // The first is over the edge of the page, or beside the window's buttons. And
        // where those are, some of the bar is left to take the window by.
        let edge = self.pt(self.look.pane_gap.max(if apart > 0 { 8 } else { 0 }));
        let from = match self.strip.lights {
            0 => edge,
            lights => lights + self.pt(12),
        };
        let to = bar.w - if self.strip.lights > 0 { self.pt(56) } else { edge };
        let room = (to - from).max(0);
        // A name of a dozen letters is never cut: past that the strip moves along, and a
        // row of tabs that all say `mo…' is no use at any length.
        let least = pad + icon + gap + self.pt(100) + tail;
        let widths = share(&wants, room - apart * (tabs.len() as i32 - 1), least);
        let mut starts = Vec::with_capacity(widths.len());
        let mut total = 0;
        for w in &widths {
            starts.push(total);
            total += w + apart;
        }
        total -= apart;

        // --- which of them can be seen ---
        let at = tabs.iter().position(|t| Some(t.buffer) == current);
        let was = std::mem::replace(&mut self.strip.current, current);
        self.strip.scroll = match at {
            Some(i) if was != current => reveal(self.strip.scroll, (starts[i], starts[i] + widths[i]), total, room),
            _ => reveal(self.strip.scroll, (self.strip.scroll, self.strip.scroll), total, room),
        };
        self.strip.room = (from, to);
        let left = from - self.strip.scroll;

        // --- the shape of one ---
        let line = self.pt(1);
        let (top, foot) = match style {
            TabStyle::Flat | TabStyle::Underline if joined => (0, bar.h),
            // A slab, where there is no page for it to be part of.
            TabStyle::Flat => (self.pt(5), bar.h - self.pt(1)),
            TabStyle::Folder => (self.pt(5), bar.h),
            TabStyle::Underline => (0, bar.h),
            TabStyle::Pill | TabStyle::Box => {
                let tall = (self.ui_h(ui) + 2 * self.air(5)).min(bar.h - self.pt(6));
                ((bar.h - tall) / 2, (bar.h - tall) / 2 + tall)
            }
        };
        let radius = match style {
            TabStyle::Flat if !joined => self.radius_in(self.pt(2)),
            TabStyle::Flat | TabStyle::Underline => 0,
            TabStyle::Pill => (foot - top) / 2,
            TabStyle::Box | TabStyle::Folder => self.radius().min((foot - top) / 2),
        };
        let place = |x: i32, w: i32| Area { x, y: top, w, h: foot - top };

        self.set_clip(Area { x: from, y: bar.y, w: room, h: bar.h });
        // Where each has got to: a tab that has been moved slides to its new place.
        let xs: Vec<i32> = tabs
            .iter()
            .zip(&starts)
            .map(|(t, &x)| left + self.toward(Moving::Tab(t.buffer as u64), x as f32).round() as i32)
            .collect();

        // The one under the pointer, and a line between two that touch.
        for (i, tab) in tabs.iter().enumerate() {
            let a = place(xs[i], widths[i]);
            let over = frame.hover_tab.is_some_and(|(b, _)| b == tab.buffer) && Some(i) != at;
            let t = self.toward(Moving::Hover("tab", tab.buffer as u64), if over { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
            let resting = match style {
                TabStyle::Box => 0.045,
                _ => 0.0,
            };
            let lit = resting + 0.07 * t;
            if lit > 0.005 && Some(i) != at {
                let c = Color::RGBA((fg[0] * 255.0) as u8, (fg[1] * 255.0) as u8, (fg[2] * 255.0) as u8, (lit * 255.0) as u8);
                self.fill_round_ends(a.x, a.y, a.w, a.h, radius, c, (true, style != TabStyle::Folder));
            }
            let touching = matches!(style, TabStyle::Flat | TabStyle::Folder) && Some(i) != at && Some(i + 1) != at;
            if touching && i + 1 < tabs.len() {
                let tall = self.ui_h(ui);
                self.fill(a.x + a.w + apart / 2, (top + foot - tall) / 2, line, tall, rgb(mix(ground, fg, 0.18)));
            }
        }

        // The mark of the current one, which goes from tab to tab.
        if let Some(i) = at {
            let x = left + self.toward(Moving::TabMark(0), starts[i] as f32).round() as i32;
            let w = self.toward(Moving::TabMark(1), widths[i] as f32).round() as i32;
            self.draw_mark(style, place(x, w), radius, [ground, page, rule, hue], joined);
        }

        for (i, tab) in tabs.iter().enumerate() {
            let a = place(xs[i], widths[i]);
            let here = Some(i) == at;
            let shown = here || frame.windows.iter().any(|w| w.buffer == tab.buffer);
            let letters = if here { paper } else { on };
            let Letters { ground: base, strong, quiet } = letters;
            let ink = rgb(if shown { strong } else { quiet });
            let middle = |h: i32| a.y + (a.h - h) / 2;
            let mut x = a.x + pad;
            if let Some(path) = &tab.icon {
                let c = rgb(if here { hue } else { quiet });
                self.draw_icon(path, x, middle(icon), icon, c);
                x += icon + gap;
            }
            let end = a.x + a.w - tail;
            let name = self.ui_fit(&tab.label, end - x, ui);
            let y = middle(self.ui_h(ui));
            x = self.ui_text(&name, x, y, ink, ui) + gap;
            // All of it, or enough of it to be read.
            if !tab.detail.is_empty() && end - x >= self.ui_w(&tab.detail, small).min(self.pt(30)) {
                let detail = self.ui_fit(&tab.detail, end - x, small);
                // On the same line as the name, which is what `y` is the top of.
                let y = y + (self.ui_h(ui) - self.ui_h(small)) * 3 / 4;
                self.ui_text(&detail, x, y, rgb(quiet), small);
            }

            // The dot, which becomes the cross that would lose what it is about.
            let hover = frame.hover_tab.filter(|(b, _)| *b == tab.buffer);
            let c = Area { x: end + gap, y: middle(cross), w: cross, h: cross };
            if hover.is_some_and(|(_, close)| close) {
                self.fill_rounded(c.x, c.y, c.w, c.h, self.radius_in(self.pt(4)).min(cross / 2), rgb(mix(base, strong, 0.16)));
            }
            if hover.is_some() || (here && !tab.unsaved) {
                let px = self.pt(8);
                let ink = if hover.is_some_and(|(_, close)| close) { strong } else { quiet };
                self.stamp(Stamp::Cross(px), None, c.x + (cross - px) / 2, c.y + (cross - px) / 2, rgb(ink));
            } else if tab.unsaved {
                let d = self.pt(6);
                self.draw_dot(c.x + (cross - d) / 2, a, rgb(letters.unsaved(editor)));
            }
            // All of the strip's height, so that the top edge of the screen is a tab.
            let tab_area = Area { y: 0, h: bar.h, ..a };
            self.strip.tabs.push(Place { buffer: tab.buffer, tab: tab_area, close: c });
        }
        self.clear_clip();

        // A row that goes on past its room fades out there.
        let more = [(self.strip.scroll > 0, from), (self.strip.scroll < total - room, to)];
        for (i, (goes_on, x)) in more.into_iter().enumerate() {
            let (n, step) = (12, self.pt(2));
            for k in (0..n).filter(|_| goes_on) {
                let alpha = (255 * (n - k) / n) as u8;
                let c = rgb(ground);
                let x = if i == 0 { x + k * step } else { x - (k + 1) * step };
                self.fill(x, bar.y, step, bar.h - if joined { line } else { 0 }, Color::RGBA(c.r, c.g, c.b, alpha));
            }
        }
    }

    /// The current tab's ground, in each of the five ways there are.
    fn draw_mark(&mut self, style: TabStyle, a: Area, radius: i32, [ground, page, rule, hue]: [[f32; 3]; 4], joined: bool) {
        match style {
            // The page itself, come up into the strip: over the line between them.
            TabStyle::Flat if joined => {
                self.fill(a.x, a.y, a.w, a.h, rgb(page));
                let line = rgb(rule);
                self.fill(a.x - self.pt(1), a.y, self.pt(1), a.h, line);
                self.fill(a.x + a.w, a.y, self.pt(1), a.h, line);
            }
            TabStyle::Flat => self.fill_rounded(a.x, a.y, a.w, a.h, radius, rgb(page)),
            TabStyle::Underline => {
                let thick = self.pt(2);
                self.fill(a.x, a.y + a.h - thick, a.w, thick, rgb(hue));
            }
            TabStyle::Pill => self.fill_rounded(a.x, a.y, a.w, a.h, radius, rgb(mix(ground, hue, 0.22))),
            TabStyle::Box => {
                let (fill, line) = (rgb(page), rgb(rule));
                self.fill_rounded(a.x, a.y, a.w, a.h, radius, fill);
                self.outline(a, radius, self.pt(self.look.border.max(1)), line);
            }
            TabStyle::Folder => {
                let c = rgb(page);
                self.fill_round_ends(a.x, a.y, a.w, a.h, radius, c, (true, false));
                // It widens into the page at its foot, where there is a page to.
                if joined && radius > 0 {
                    let y = a.y + a.h - radius;
                    self.stamp(Stamp::Outside(radius), Some((1, 1)), a.x - radius, y, c);
                    self.stamp(Stamp::Outside(radius), Some((0, 1)), a.x + a.w, y, c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_that_do_not_fit_are_shortened_from_the_longest() {
        assert_eq!(share(&[100, 60, 200], 400, 50), [100, 60, 200]);
        assert_eq!(share(&[100, 60, 200], 300, 50), [100, 60, 140]);
        assert_eq!(share(&[100, 60, 200], 240, 50), [90, 60, 90]);
        // And no further than a name can be read at: the row is scrolled then.
        assert_eq!(share(&[100, 60, 200], 90, 50), [50, 50, 50]);
        assert!(share(&[], 90, 50).is_empty());
    }

    #[test]
    fn the_row_moves_no_more_than_it_takes_to_show_a_tab() {
        assert_eq!(reveal(0, (100, 200), 1000, 300), 0);
        assert_eq!(reveal(0, (400, 500), 1000, 300), 200);
        assert_eq!(reveal(600, (400, 500), 1000, 300), 400);
        // Nothing past the last one, and nowhere to go when they all fit.
        assert_eq!(reveal(900, (900, 1000), 1000, 300), 700);
        assert_eq!(reveal(50, (0, 100), 200, 300), 0);
    }
}
