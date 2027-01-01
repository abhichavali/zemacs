//! A page, painted: its boxes, its words, the rows of its lists, and what the
//! pointer and the keyboard are on.
//!
//! What a box looks like is in one place, [`Renderer::draw_skin`], and every part
//! of it goes through the kit, so that a theme with square corners or no shadows
//! has them on every page. What is under the pointer is worked out here and not in
//! Lisp, from the tag under it: pointing at a button lays nothing out and asks the
//! image nothing.

use super::*;
use crate::art::{self, Around};
use crate::scroll_bar::Extent;
use kit::Moving;
use std::rc::Rc;
use std::time::{Duration, Instant};
use zemacs_core::frame::WindowId;
use zemacs_core::look::TabStyle;
use zemacs_gui::{ink, Bevel, Block, Corners, Ground, Hit, List, NodeId, Skin, Strip};

/// How long the pointer rests on a thing before it is told what the thing is.
pub(crate) const REST: Duration = Duration::from_millis(550);

/// The scroll bar of the text in a page's text area, which is none of its regions'.
pub const TEXT_BAR: usize = usize::MAX;

/// What the scenes on screen remember from one frame to the next.
#[derive(Default)]
pub(crate) struct Scenes {
    /// The last few laid out, latest last: one for each window showing one, and
    /// what they were laid out for.
    pub(crate) laid: Vec<(scene::LaidFor, Rc<Layout>)>,
    /// The rows of lists that have been on screen, by the scene's build, the list,
    /// the row and the width.
    rows: HashMap<(u64, NodeId, u32, i32), Rc<Layout>>,
    /// What the button went down on, while it is.
    pressed: Option<(WindowId, Hit)>,
    /// Where each region of each page is drawn, short of where it is going.
    glides: HashMap<(WindowId, usize), Glide>,
    /// What the pointer rests on, since when, and what to say about it: the words
    /// and the box they are about.
    rest: Option<(WindowId, NodeId, Instant)>,
    /// Whether the pointer is on something that floats over the panes, by the last
    /// frame: they are painted after the pages.
    pub(crate) covered: bool,
    pub(crate) tip: Option<(std::sync::Arc<str>, Area)>,
    /// The height of the text area of the page being laid out, which its [`Measure`]
    /// answers with; how wide each buffer's came out last, in a window that wide; and
    /// where each window has it, with whether there is more text than that shows.
    pub(crate) area_h: i32,
    pub(crate) wide: HashMap<(BufferId, i32), i32>,
    pub(crate) holes: HashMap<WindowId, (Area, bool)>,
    /// The slide of the text in it, from its window's last frame.
    pub(crate) slide: Option<slide::Slide>,
}

impl Scenes {
    /// Every size on every page may be another.
    pub(crate) fn forget(&mut self) {
        self.laid.clear();
        self.rows.clear();
    }

    /// Where a window has the text of its buffer, if it shows a page with a place for it.
    pub(crate) fn hole(&self, window: WindowId) -> Option<Area> {
        self.holes.get(&window).map(|(area, _)| *area)
    }

    /// After a frame: a page that was not in it is not on its way anywhere, and would
    /// ask for frames until it was looked at again.
    pub(crate) fn end(&mut self, now: Instant) {
        self.glides.retain(|_, g| g.at == now);
    }

    pub(crate) fn gliding(&self) -> bool {
        self.glides.values().any(|g| g.off != 0.0)
    }

    pub(crate) fn settle(&mut self) {
        self.glides.values_mut().for_each(|g| (g.off, g.vel) = (0.0, 0.0));
    }

    pub(crate) fn px(&self, window: WindowId) -> i32 {
        self.glides.get(&(window, 0)).map_or(0, |g| g.off.round() as i32)
    }
}

/// A page scrolled by a key, on its way: the spring of `slide.rs`, for a page that
/// has one height and no rows to count.
struct Glide {
    /// The layout it is in, and how far that had been scrolled.
    stamp: u64,
    to: i32,
    off: f32,
    vel: f32,
    at: Instant,
}

impl Glide {
    /// `grown` is for a region at its end under which something has arrived.
    fn step(&mut self, stamp: u64, to: i32, view: i32, ms: u32, now: Instant, grown: bool) -> i32 {
        let moved = to - std::mem::replace(&mut self.to, to);
        let dt = if self.off == 0.0 { 1.0 / 120.0 } else { now.duration_since(self.at).as_secs_f32() };
        self.at = now;
        // Another page, or this one with other things on it: there is no way there
        // to follow. But for a few more lines at the end of one, which come up into
        // sight as they would from a hand.
        let other = std::mem::replace(&mut self.stamp, stamp) != stamp;
        if ms == 0 || (other && !(grown && (0..view / 2).contains(&moved))) {
            (self.off, self.vel) = (0.0, 0.0);
            return to;
        }
        self.off = (self.off + moved as f32).clamp(-view as f32, view as f32);
        let w = 10_000.0 / ms as f32;
        let mut c = self.vel + w * self.off;
        if c * self.off <= 0.0 {
            c = 0.0;
            self.vel = -w * self.off;
        }
        let e = (-w * dt).exp();
        self.off = (self.off + c * dt) * e;
        self.vel = (self.vel - w * c * dt) * e;
        if self.off.abs() < 0.5 {
            (self.off, self.vel) = (0.0, 0.0);
        }
        to - self.off.round() as i32
    }
}

/// The colours a page is painted in: the theme's faces, and the inks made out of
/// its ground and its text. A drawing's are the same: see `art::Around`.
pub(crate) struct Inks<'e> {
    editor: &'e Editor,
    pub(crate) inks: [[f32; 3]; ink::NAMES.len()],
    pub(crate) accent: [f32; 3],
}

impl<'e> Inks<'e> {
    pub(crate) fn new(editor: &'e Editor) -> Self {
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        // Darker than the page where there is anywhere darker to go.
        let sunken = if (0.05..0.66).contains(&luma(bg)) { mix(bg, [0.0; 3], 0.22) } else { mix(bg, fg, 0.045) };
        // Knocked out to the page, where that can be read.
        let on = legible(bg, accent, 4.5);
        let inks = [
            fg,
            quiet(editor, bg),
            faint(editor, bg),
            bg,
            mix(bg, popup_bg(editor, 0.0), 0.55),
            sunken,
            modeline_bg(editor, true),
            divider_shade(editor),
            on,
        ];
        Inks { editor, inks, accent }
    }

    fn ink(&self, id: FaceId) -> [f32; 3] {
        self.inks[usize::from(id - ink::TEXT)]
    }

    /// The colour `face` has where the page is not what is behind it. A theme with a
    /// black bar over a white page has buttons of that black, and the page's words on
    /// one are the white: taken only as far as they can be read they would be a grey,
    /// which says that the button cannot be pressed.
    fn on(&self, face: Option<FaceId>, ground: [f32; 3]) -> [f32; 3] {
        let (own, page) = (self.of(face), self.ink(ink::PAGE));
        let words = face.is_none_or(|f| f == ink::TEXT);
        if words && contrast(own, ground) < 4.0 && contrast(page, ground) >= 4.5 {
            return page;
        }
        if ground == page { own } else { legible(own, ground, 4.0) }
    }

    /// A number naming no face falls back to the pane's foreground rather than to
    /// a face picked for it: the number arrived from arithmetic in Lisp. On a run
    /// that is the right answer outright; on a block's background it paints the
    /// foreground colour, which is wrong and *loudly* wrong, which is the point.
    fn of(&self, face: Option<FaceId>) -> [f32; 3] {
        let fg = self.editor.settings.foreground;
        match face {
            None => fg,
            Some(id) if usize::from(id.wrapping_sub(ink::TEXT)) < self.inks.len() => self.ink(id),
            Some(id) => match HlKind::from_face_id(id) {
                Some(HlKind::Accent) => self.accent,
                Some(kind) => crate::git_marks::face_color(&self.editor.theme, kind, fg),
                None => fg,
            },
        }
    }
}

/// One page, while it is painted.
struct Page<'a> {
    editor: &'a Editor,
    scene: &'a Scene,
    layout: &'a Layout,
    window: WindowId,
    active: bool,
    inks: Inks<'a>,
    /// How far each region is drawn scrolled.
    scrolled: Vec<i32>,
    hot: Option<Hit>,
    pressed: Option<Hit>,
    /// The item the keyboard is on, with a row of it for a list.
    chosen: Option<(NodeId, usize)>,
    /// The named part of it that is being read.
    reading: Option<&'a std::sync::Arc<str>>,
    win: &'a Window,
    /// The grounds painted so far and where, in order. What is behind a box is the
    /// last of them that it is on.
    grounds: Vec<(Area, [f32; 3])>,
    strips: u64,
    around: Around<'a>,
}

/// The boxes with a `style` that what is being drawn is inside of: where the last
/// frame of each is, what of it can be seen, and how it is to be put down. `art.rs`.
type Open = Vec<(usize, Area, art::Styled)>;

impl Page<'_> {
    fn under(&self, x: i32, y: i32) -> [f32; 3] {
        self.grounds.iter().rev().find(|(a, _)| on(*a, x, y)).map_or(self.inks.ink(ink::PAGE), |(_, c)| *c)
    }
}

/// Whether a point is in `a`.
fn on(a: Area, x: i32, y: i32) -> bool {
    x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
}

/// The skin of a box that has a style, and that.
fn style_of<'a>(scene: &'a Scene, f: &SceneFrame) -> Option<(&'a zemacs_paint::Style, &'a Skin)> {
    match scene.node(f.node)? {
        Node::Block(Block { skin: Some(skin), .. }) => Some((skin.style.as_deref()?, skin)),
        _ => None,
    }
}

fn boxed(r: zemacs_gui::Rect) -> Area {
    Area { x: r.x, y: r.y, w: r.w, h: r.h }
}

/// And back.
fn unboxed(a: Area) -> zemacs_gui::Rect {
    zemacs_gui::Rect { x: a.x, y: a.y, w: a.w, h: a.h }
}

impl Renderer {
    // --- what the pointer does --------------------------------------------

    /// The button went down on the page under the pointer, or came up. Answers what
    /// it went down on, if that is still what it is on.
    pub fn press_scene(&mut self, editor: &Editor, frame_index: usize, down: bool) -> Option<(WindowId, Hit)> {
        let under = self.pointer.and_then(|(x, y)| self.scene_hit(editor, frame_index, x, y));
        let under = under.filter(|(_, h)| h.tag.is_some());
        match down {
            true => self.scenes.pressed = under,
            false => return self.scenes.pressed.take().filter(|p| Some(*p) == under),
        }
        under
    }

    /// Whether a point is in the part of a window's page that is its buffer's own text,
    /// and whether the wheel has any of that text to move.
    pub fn in_text_area(&self, window: WindowId, x: i32, y: i32) -> bool {
        self.scenes.hole(window).is_some_and(|a| on(a, x, y))
    }

    pub fn text_area_scrolls(&self, window: WindowId, x: i32, y: i32) -> bool {
        self.in_text_area(window, x, y) && self.scenes.holes.get(&window).is_some_and(|(_, more)| *more)
    }

    /// The wheel moved a region to `to`: it is there, and does not glide.
    pub fn scene_moved(&mut self, window: WindowId, region: usize, to: i32) {
        if let Some(g) = self.scenes.glides.get_mut(&(window, region)) {
            (g.to, g.off, g.vel) = (to, 0.0, 0.0);
        }
    }

    /// What of a page is at this point of a frame, whichever window it is in.
    pub fn scene_hit(&mut self, editor: &Editor, frame_index: usize, x: i32, y: i32) -> Option<(WindowId, Hit)> {
        let frame = editor.frames.get(frame_index)?;
        let pane = frame.pane_at(self.content_area(), x, y)?;
        let buf = editor.buffer_by_id(frame.window(pane.window)?.buffer)?;
        let scene = buf.scene.as_ref().filter(|_| buf.video.is_none())?;
        let (pane_area, rim) = (area_of(pane.rect), self.rim(&editor.settings));
        let whole = above_modeline(pane_area, rim);
        let zoom = frame.window(pane.window)?.zoom;
        let layout = self.page_layout(editor, buf, scene, zoom, area_rect(scene_area(pane_area, rim, scene)));
        Some((pane.window, zemacs_gui::hit(&layout, scene, unboxed(whole), x, y)?))
    }

    // --- the page ----------------------------------------------------------

    /// One pane's page, laid out and painted where [`Renderer::draw_document`]
    /// would have painted its text.
    ///
    /// It is laid out in `area`, and `whole` is the pane down to its modeline. A
    /// document that is scrolled goes under the edge of the window, over the margin
    /// its first line starts below, and what a box on it casts may fall into the
    /// margins at its sides. Nothing of it paints the page's own ground, which is the
    /// theme's backdrop and drawn already.
    pub(crate) fn draw_pane_scene(&mut self, editor: &Editor, win: &Window, scene: &Scene, area: Area, whole: Area, active: bool) {
        if area.w <= 0 || area.h <= 0 {
            return; // SDL dislikes an empty clip, and there is nowhere to draw
        }
        let window = win.id;
        let viewport = area_rect(area);
        let Some(buf) = editor.buffer_by_id(win.buffer) else { return };
        let layout = self.page_layout(editor, buf, scene, win.zoom, viewport);
        let now = self.motions.now();
        let ms = editor.settings.scroll_animation;
        let scrolled: Vec<i32> = (0..layout.regions.len())
            .map(|n| {
                let to = layout.scrolled(scene, n);
                let grown = layout.regions[n].stick && to == layout.furthest(n);
                let new = || Glide { stamp: scene.stamp(), to, off: 0.0, vel: 0.0, at: now };
                let glide = self.scenes.glides.entry((window, n)).or_insert_with(new);
                glide.step(scene.stamp(), to, layout.regions[n].view.h, ms, now, grown)
            })
            .collect();
        let everything = unboxed(whole);
        // Nothing lights up behind something that has the pointer for itself.
        let free = editor.prompt.is_none() && editor.context_menu.is_none() && !self.scenes.covered;
        let hot = self.pointer.filter(|&(x, y)| free && on(whole, x, y)).and_then(|(x, y)| {
            let over = editor.frames.iter().find_map(|f| {
                f.window(window)?;
                Some(f.pane_at(self.content_area(), x, y)?.window == window)
            });
            let barred = layout.regions.iter().enumerate().any(|(n, r)| {
                let at = if layout.page { whole } else { boxed(r.view) };
                r.parent.is_none() && layout.furthest(n) > 0 && self.in_bar(at, x, y)
            });
            zemacs_gui::hit(&layout, scene, everything, x, y).filter(|_| over == Some(true) && !barred)
        });
        let mut page = Page {
            editor,
            scene,
            layout: &layout,
            window,
            active,
            inks: Inks::new(editor),
            pressed: self.scenes.pressed.filter(|(w, _)| *w == window).map(|(_, h)| h),
            hot,
            chosen: scene.selected.and_then(|n| scene.item(n)),
            reading: layout.reading(scene).filter(|_| scene.has_links()),
            win,
            grounds: Vec::new(),
            scrolled,
            strips: 0,
            around: Around::new(editor),
        };

        let restore = self.canvas.clip_rect();
        // Folded in though what moves is drawn somewhere else for it: two places
        // that both show nothing would be one picture.
        self.mark([TAG_SCENE, u64::from(scene.scroll as u32), layout.frames.len() as u64, pack(area.w, area.h)]);
        let mut within = None;
        let (mut off, mut view) = (0, whole);
        let mut open = Open::new();
        for (n, f) in layout.frames.iter().enumerate() {
            if self.close_styles(&page, &mut open, n) {
                within = None;
            }
            if within != Some(f.region) {
                within = Some(f.region);
                let at = |n: usize| page.scrolled.get(n).copied().unwrap_or(0);
                off = layout.offset(f.region, &at);
                view = boxed(layout.view(f.region, everything, &at));
                self.set_clip(view);
            }
            let r = Area { y: f.rect.y - off, ..boxed(f.rect) };
            // Vertically outside what is seen, which for a scrolled document is most
            // of it. Culled here rather than left to the clip because a curriculum
            // is thousands of frames and every one of them would otherwise be a
            // command SDL builds, queues and throws away.
            // A little more of a styled box than shows, for a shadow that does.
            let more = if style_of(scene, f).is_some() { self.pt(64) } else { 0 };
            if r.h <= 0 || r.y + r.h + more <= view.y || r.y - more >= view.y + view.h {
                // Counted though it is not drawn, so that the ones after it keep
                // their numbers.
                if let Some(Node::Block(Block { skin: Some(Skin { strip: Some(_), .. }), .. })) = scene.node(f.node) {
                    page.strips += 1;
                }
                continue;
            }
            self.open_style(&mut page, &mut open, f, r, view);
            self.draw_node(&mut page, f, r, view);
        }
        self.close_styles(&page, &mut open, usize::MAX);
        self.draw_bars(&page, win, whole);

        match restore {
            sdl3::render::ClippingRect::Some(p) => {
                self.set_clip(Area { x: p.x(), y: p.y(), w: p.width() as i32, h: p.height() as i32 })
            }
            // A clip admitting nothing, which is not the same as no clip. It
            // cannot arise from anything in this crate — the pane loop skips a
            // pane dragged to nothing rather than clipping it away — so this
            // arm exists to keep the match total and honest.
            sdl3::render::ClippingRect::Zero => self.set_clip(Area { x: 0, y: 0, w: 0, h: 0 }),
            sdl3::render::ClippingRect::None => self.clear_clip(),
        }
    }

    /// Begin what a box's `style` says of it, if it has one: all that is drawn until
    /// it closes is on that box.
    fn open_style(&mut self, page: &mut Page, open: &mut Open, f: &SceneFrame, r: Area, view: Area) {
        if let Some((style, skin)) = style_of(page.scene, f) {
            let radius = self.corner(skin.corners, r);
            let under = page.under(r.x + r.w / 2, r.y + r.h / 2);
            let (styled, ground) = self.begin_style(style, f.node, r, radius, i32::from(skin.lift), under, &page.around);
            open.push((f.end, view, styled));
            page.grounds.extend(ground.map(|g| (r, g)));
        }
    }

    /// Put down the boxes whose last frame was before number `n`, and say whether
    /// there were any: the clip is then theirs.
    fn close_styles(&mut self, page: &Page, open: &mut Open, n: usize) -> bool {
        let mut any = false;
        while let Some((_, view, styled)) = open.pop_if(|(end, ..)| *end <= n) {
            self.set_clip(view);
            self.end_style(styled, &page.around);
            any = true;
        }
        any
    }

    /// One node at `r`, of which `view` is what can be seen.
    fn draw_node(&mut self, page: &mut Page, f: &SceneFrame, r: Area, view: Area) {
        let Some(node) = page.scene.node(f.node) else { return };
        match node {
            Node::Block(b) => self.draw_block(page, b, f, r),
            Node::Rect { fill, .. } => {
                if let Some(face) = fill {
                    self.fill(r.x, r.y, r.w, r.h, rgb(page.inks.of(Some(*face))));
                }
            }
            // A figure. `depth` is inert at block level — there is no baseline in
            // a column of boxes to hang from — so the box is exactly the rect
            // layout gave it.
            Node::Image { image: id, .. } => {
                if let Some(pixels) = page.editor.image(*id) {
                    self.blit_image(*id, pixels, r.x, r.y, r.w.max(0) as u32, r.h.max(0) as u32);
                }
            }
            Node::Text { runs, .. } => self.draw_words(page, f.runs.as_deref().unwrap_or(runs), runs, f, r),
            Node::List(list) => self.draw_list(page, list, f, r, view),
            Node::Canvas { canvas, .. } => self.draw_canvas(canvas, f.node, r, &page.around),
            Node::TextArea { hint, .. } => self.draw_text_area(page, hint, r, view),
        }
    }

    /// The text of the buffer that shows the page, at `r`: the grid of cells it is in a
    /// window of its own, cursor, selection and all.
    fn draw_text_area(&mut self, page: &Page, hint: &str, r: Area, view: Area) {
        let (editor, win) = (page.editor, page.win);
        let Some(buf) = editor.buffer_by_id(win.buffer) else { return };
        let seen = boxed(unboxed(r).within(unboxed(view)));
        if seen.w <= 0 || seen.h <= 0 {
            return;
        }
        self.set_clip(seen);
        if buf.len_chars() == 0 {
            let style = Style { family: Family::Ui, chrome: true, face: Some(ink::TERTIARY), ..Style::default() };
            let (h, ascent) = self.line(style);
            let line = scaled(self.line_h, win.zoom.max(100)).min(r.h);
            let x = (r.x + self.pt(6)) as f32;
            self.draw_run_at(hint, x, r.y + (line - h) / 2 + ascent, rgb(page.inks.ink(ink::TERTIARY)), style);
        }
        let slide = self.scenes.slide.take();
        self.draw_sliding(editor, buf, win, slide, r, Rim::NONE, page.active);
        self.set_clip(view);
    }

    // --- boxes -------------------------------------------------------------

    /// The radius of a box that is this kind of thing and this large.
    fn corner(&self, corners: Corners, r: Area) -> i32 {
        let most = (r.w / 2).min(r.h / 2);
        match corners {
            Corners::Square => 0,
            Corners::Card => self.radius().min(most),
            Corners::Control => self.radius_in(self.pt(3)).min(most),
            Corners::Pill if self.radius() == 0 => 0,
            Corners::Pill => most,
        }
    }

    /// Everything a [`Skin`] says about how a box looks, and nothing else does. What
    /// is on the box is then on the ground this leaves in `page`.
    ///
    /// One with a `style` was painted when the box was begun, by `open_style`, since
    /// what is in the box may be faded and turned with it.
    fn draw_skin(&mut self, page: &mut Page, skin: &Skin, r: Area, down: bool) {
        let radius = self.corner(skin.corners, r);
        // A square control is Emacs' `:box' whatever the look; in a bevelled one what is
        // read out of a page is sunk, and a card stands out by `framed`.
        let control = skin.corners == Corners::Control && radius == 0 && skin.background.is_some();
        let sunken = skin.background == Some(ink::SUNKEN);
        let edge = match skin.bevel {
            None if skin.border.is_some() && (control || (sunken && self.bevelled())) => {
                Some(if sunken { Bevel::Sunken } else { Bevel::Raised })
            }
            edge => edge,
        };
        // What stands out goes in while it is held down. Two pixels at the least: one
        // of them is a line, and says nothing about the light.
        let n = self.pt(self.look.border.max(1)).max(2);
        let edge = edge.map(|e| if e == Bevel::Sunken || down { -n } else { n });
        if skin.style.is_some() {
            if let Some(n) = edge {
                let on = page.under(r.x + r.w / 2, r.y + r.h / 2);
                self.relief_edges(r, n, rgb(on));
            }
            return;
        }
        let under = page.under(r.x + r.w / 2, r.y + r.h / 2);
        let ground = skin.background.map(|face| match skin.tint {
            0 => page.inks.of(Some(face)),
            // Mixed and not laid on faint, because the line round it is under it.
            tint => mix(under, page.inks.of(Some(face)), f32::from(tint) / 100.0),
        });
        if skin.lift > 0 {
            self.cast(r, radius, i32::from(skin.lift));
        }
        if let Some(n) = edge {
            let on = ground.unwrap_or(under);
            self.relief(r, radius, n, rgb(on));
            page.grounds.push((r, on));
            return;
        }
        match (ground, skin.border) {
            (None, None) if skin.lift == 0 => {}
            // The line of a document's own box: a pixel, on whatever is there.
            (None, Some(line)) if !page.scene.app() => {
                self.stroke(r.x, r.y, r.w, r.h, rgb(page.inks.of(Some(line))));
            }
            (ground, None) => self.fill_rounded(r.x, r.y, r.w, r.h, radius, rgb(ground.unwrap_or(under))),
            (ground, Some(line)) => {
                let line = rgb(page.inks.of(Some(line)));
                self.framed(r, radius, rgb(ground.unwrap_or(under)), line);
            }
        }
        if let Some(ground) = ground {
            page.grounds.push((r, ground));
        }
    }

    fn draw_block(&mut self, page: &mut Page, b: &Block, f: &SceneFrame, r: Area) {
        let skin = b.skin.as_ref();
        if let Some(skin) = skin {
            let held = |h: Option<Hit>| b.tag.is_some() && h.is_some_and(|h| h.tag == b.tag);
            self.draw_skin(page, skin, r, held(page.hot) && held(page.pressed));
        }
        let corners = skin.map_or(Corners::Square, |s| s.corners);
        if let Some(tag) = b.tag {
            // A box with a look is lit to its edges. One that is only a place to
            // click has its words at its edge, so the light goes a little past.
            let bare = skin.is_none_or(|s| s.background.is_none() && s.border.is_none() && s.bevel.is_none() && s.style.is_none()) && b.pad.x() == 0;
            let out = if bare { self.pt(6) } else { 0 };
            let lit = Area { x: r.x - out, w: r.w + 2 * out, ..r };
            let radius = match corners {
                Corners::Square => self.corner(Corners::Control, lit),
                c => self.corner(c, lit),
            };
            let is = |h: Option<Hit>| h.is_some_and(|h| h.tag == Some(tag));
            let hot = is(page.hot) && (page.pressed.is_none() || is(page.pressed));
            let key = (page.window as u64) << 40 ^ tag as u64;
            let mut t = self.toward(Moving::Hover("scene", key), f32::from(u8::from(hot))).clamp(0.0, 1.0);
            if hot && is(page.pressed) {
                t = 2.0;
            }
            if t > 0.0 {
                // Of the words' own colour, which on a filled button is not the page's.
                let filled = skin.is_some_and(|s| s.tint == 0 && s.background.is_some_and(|b| b < ink::TEXT));
                let ink = page.inks.ink(if filled { ink::ON_ACCENT } else { ink::TEXT });
                let most = if filled { 0.14 } else { HOVER };
                self.fill_rounded(lit.x, lit.y, lit.w, lit.h, radius, rgba(ink, (255.0 * most * t) as u8));
            }
        }
        if hot_in(page, b, f) {
            self.rest_on(page, b, f.node, r);
        }
        if b.goes.is_some() && b.goes.as_ref() == page.reading {
            let radius = self.corner(Corners::Control, r);
            let bar = chosen_ground(page.editor, page.inks.ink(ink::PAGE));
            self.fill_rounded(r.x, r.y, r.w, r.h, radius, rgb(bar));
            page.grounds.push((r, bar));
        }
        if b.item && page.chosen.is_some_and(|(id, _)| id == f.node) {
            let corners = if corners == Corners::Square { Corners::Control } else { corners };
            let radius = self.corner(corners, r);
            self.chosen_item(page, r, radius);
        }
        if let Some((kind, n)) = skin.and_then(|s| s.strip) {
            self.scene_strip(page, b, f, r, kind, n);
        }
    }

    /// The highlight of the item the keyboard is on, gliding from the last.
    fn chosen_item(&mut self, page: &mut Page, r: Area, radius: i32) {
        let mut at = r;
        // From page coordinates, so that scrolling under it does not move it.
        let off = page.scrolled.first().copied().unwrap_or(0);
        if page.active {
            at.x = self.toward(Moving::Row("scene-x"), r.x as f32).round() as i32;
            at.y = self.toward(Moving::Row("scene-y"), (r.y + off) as f32).round() as i32 - off;
            at.w = self.toward(Moving::Row("scene-w"), r.w as f32).round() as i32;
            at.h = self.toward(Moving::Row("scene-h"), r.h as f32).round() as i32;
        }
        let here = page.inks.ink(ink::PAGE);
        let bar = chosen_ground(page.editor, here);
        let bar = if page.active { bar } else { mix(here, bar, 0.5) };
        self.fill_rounded(at.x, at.y, at.w, at.h, radius, rgb(bar));
        page.grounds.push((r, bar));
    }

    /// What tells the current tab or segment from the others, on its way there.
    fn scene_strip(&mut self, page: &mut Page, b: &Block, f: &SceneFrame, r: Area, kind: Strip, n: u16) {
        let strip = page.strips;
        page.strips += 1;
        let Some(child) = b.children.get(usize::from(n)) else { return };
        let Some(to) = page.layout.frames.iter().skip_while(|g| g.node != f.node).find(|g| g.node == *child) else {
            return;
        };
        let to = Area { y: to.rect.y - f.rect.y + r.y, ..boxed(to.rect) };
        let key = (page.window as u64) << 8 | strip;
        let x = self.toward(Moving::Hover("strip-x", key), (to.x - r.x) as f32).round() as i32 + r.x;
        let w = self.toward(Moving::Hover("strip-w", key), to.w as f32).round() as i32;
        let to = Area { x, w, ..to };
        let style = match kind {
            Strip::Segments => TabStyle::Pill,
            Strip::Tabs => page.editor.settings.look.tab_style,
        };
        // Tabs stand on the line under them. A mark that is round all the way does not.
        let (up, down) = (self.pt(1), self.pt(6));
        let clear = |to: Area| Area { y: to.y + up, h: (to.h - up - down).max(1), ..to };
        match style {
            TabStyle::Pill if kind == Strip::Segments => {
                let ground = page.inks.accent;
                let radius = self.corner(Corners::Control, to);
                self.fill_rounded(to.x, to.y, to.w, to.h, radius, rgb(ground));
                page.grounds.push((to, ground));
            }
            TabStyle::Flat | TabStyle::Underline => {
                let h = self.pt(2);
                self.fill_rounded(to.x, r.y + r.h - h, to.w, h, h / 2, rgb(page.inks.accent));
            }
            TabStyle::Pill => {
                let to = clear(to);
                let radius = self.corner(Corners::Pill, to);
                self.fill_rounded(to.x, to.y, to.w, to.h, radius, rgba(page.inks.accent, 38));
            }
            TabStyle::Box => {
                let to = clear(to);
                let ground = page.inks.ink(ink::CONTROL);
                self.framed(to, self.corner(Corners::Control, to), rgb(ground), rgb(page.inks.accent));
                page.grounds.push((to, ground));
            }
            TabStyle::Folder => {
                let (radius, h) = (self.radius(), r.y + r.h - to.y);
                let ground = page.inks.ink(ink::CONTROL);
                self.fill_round_ends(to.x, to.y, to.w, h, radius, rgb(ground), (true, false));
                page.grounds.push((to, ground));
            }
        }
    }

    // --- lists -------------------------------------------------------------

    /// The rows that can be seen, each laid out the first time it is.
    fn draw_list(&mut self, page: &mut Page, list: &List, f: &SceneFrame, r: Area, view: Area) {
        let h = f.row.max(1);
        let first = ((view.y - r.y) / h).max(0) as usize;
        let last = (((view.y + view.h - r.y) / h + 1).max(0) as usize).min(list.shown.len());
        // Clear of the page's edges and of the rows beside it, as every list's is.
        let inset = |r: Area| Area { y: r.y + 1, h: r.h - 2, ..r };
        let row_at = |n: usize| Area { y: r.y + n as i32 * h, h, ..r };
        if let Some((_, n)) = page.chosen.filter(|(id, _)| *id == f.node) {
            let at = inset(row_at(n));
            self.chosen_item(page, at, self.corner(Corners::Control, at));
        }
        for n in first..last {
            let at = row_at(n);
            if list.tag.is_some() {
                let is = |h: Option<Hit>| h.is_some_and(|h| h.node == f.node && h.row == Some(n));
                let key = (page.window as u64) << 40 ^ u64::from(list.shown[n]);
                let hot = is(page.hot);
                let mut t = self.toward(Moving::Hover("row", key), f32::from(u8::from(hot))).clamp(0.0, 1.0);
                if hot && is(page.pressed) {
                    t = 2.0;
                }
                if t > 0.0 {
                    let (at, ink) = (inset(at), page.inks.ink(ink::TEXT));
                    let radius = self.corner(Corners::Control, at);
                    self.fill_rounded(at.x, at.y, at.w, at.h, radius, rgba(ink, (255.0 * HOVER * t) as u8));
                }
            }
            let row = self.row_layout(page.scene, f.node, list, list.shown[n], at.w, h);
            // One template is drawn as every row, and what moves in it is each row's own.
            let page_id = self.studio.turn_to_row(list.shown[n]);
            let mut open = Open::new();
            for (m, g) in row.frames.iter().enumerate() {
                self.close_styles(page, &mut open, m);
                let to = Area { x: g.rect.x + at.x, y: g.rect.y + at.y, ..boxed(g.rect) };
                self.open_style(page, &mut open, g, to, view);
                self.draw_node(page, g, to, view);
            }
            self.close_styles(page, &mut open, usize::MAX);
            self.studio.turn_back(page_id);
        }
    }

    fn row_layout(&mut self, scene: &Scene, id: NodeId, list: &List, row: u32, w: i32, h: i32) -> Rc<Layout> {
        let key = (scene.built(), id, row, w);
        if let Some(laid) = self.scenes.rows.get(&key) {
            return laid.clone();
        }
        let laid = Rc::new(zemacs_gui::row(scene, list, row, w, h, &*self));
        // Some screenfuls. Beyond that what went by is cheaper to lay out again than
        // to keep.
        if self.scenes.rows.len() > 1500 {
            self.scenes.rows.clear();
        }
        self.scenes.rows.insert(key, laid.clone());
        laid
    }

    /// The bars of what scrolls: each over its own part of the page, so that one beside
    /// a list begins under the head that stays.
    ///
    /// ponytail: none for a part inside another that scrolls, which the wheel turns all
    /// the same. Its bar would have to be cut where the outer one cuts it.
    fn draw_bars(&mut self, page: &Page, win: &Window, whole: Area) {
        for (n, region) in page.layout.regions.iter().enumerate().filter(|(_, r)| r.parent.is_none()) {
            let at = if page.layout.page { whole } else { boxed(region.view) };
            self.set_clip(at);
            let extent = Extent::of_page(region.height, page.scrolled[n], region.view.h);
            self.draw_bar(page.editor, win, n, at, extent);
        }
    }

    // --- what a thing is ----------------------------------------------------

    /// The pointer is on something with a word to say about itself, which it says
    /// once the pointer has stayed.
    fn rest_on(&mut self, page: &Page, b: &Block, id: NodeId, r: Area) {
        let Some(help) = &b.help else { return };
        let now = self.motions.now();
        let since = match self.scenes.rest {
            Some((w, node, at)) if (w, node) == (page.window, id) => at,
            _ => now,
        };
        self.scenes.rest = Some((page.window, id, since));
        match REST.checked_sub(now.duration_since(since)) {
            Some(left) if !left.is_zero() => self.wake_in(left),
            _ => self.scenes.tip = Some((help.clone(), r)),
        }
    }

    /// The words of [`Renderer::rest_on`], over everything, once the panes are drawn.
    pub(crate) fn draw_scene_tip(&mut self, editor: &Editor, w: i32, h: i32) {
        let Some((words, about)) = self.scenes.tip.take() else {
            return;
        };
        if self.scenes.pressed.is_some() {
            return;
        }
        let ui = kit::Ui::small();
        let (px, py) = (self.air(8), self.air(5));
        let (tw, th) = (self.ui_w(&words, ui) + 2 * px, self.ui_h(ui) + 2 * py);
        let gap = self.pt(6);
        let x = (about.x + (about.w - tw) / 2).clamp(gap, (w - tw - gap).max(gap));
        let below = about.y + about.h + gap;
        let y = if below + th > h { about.y - gap - th } else { below };
        let t = self.entrance(Moving::Panel("scene-tip")).clamp(0.0, 1.0);
        let tones = Tones::of(editor);
        self.faded(t, |s| {
            s.surface(Area { x, y, w: tw, h: th }, tones.ground, tones.edge, 4);
            s.ui_text(&words, x + px, y + py, tones.text, ui);
        });
    }

    // --- words ---------------------------------------------------------------

    /// One paragraph at `r`: every piece of every line, at the offset and on the
    /// baseline the layout engine recorded. `said` is what the node has in the
    /// place of `runs`, which is not the same for a field.
    fn draw_words(&mut self, page: &Page, runs: &[Run], said: &[Run], f: &SceneFrame, r: Area) {
        let mut caret = None;
        for line in &f.lines {
            let baseline = r.y + line.y + line.baseline;
            for (n, p) in line.pieces.iter().enumerate() {
                // A piece naming a run that is not there is arithmetic somebody
                // got wrong, and the same rule applies as to a dangling node id:
                // draw the rest of the document rather than take the frame down.
                let Some(run) = runs.get(p.run) else {
                    debug_assert!(false, "piece names run {} of {}", p.run, runs.len());
                    continue;
                };
                let left = r.x + p.x;
                let hot = p.tag.is_some() && page.hot.is_some_and(|h| h.tag == p.tag);
                match run {
                    // On the baseline, hanging `depth` below it — which is the
                    // whole of why `depth` exists, and the difference between
                    // `$x_1$` sitting in the sentence and floating above it.
                    Run::Image { image: id, width, height, depth, .. } => {
                        let above = height.saturating_sub(*depth);
                        let top = baseline - i32::try_from(above).unwrap_or(i32::MAX);
                        if let Some(pixels) = page.editor.image(*id) {
                            self.blit_image(*id, pixels, left, top, *width, *height);
                        }
                    }
                    Run::Icon { path, style, spin, .. } => {
                        let (h, ascent) = self.line(*style);
                        // Read on what it is on, as the words beside it are.
                        let over = Area { x: left, y: baseline - ascent, w: p.width, h };
                        let c = self.run_ground(page, *style, over);
                        let turn = if *spin { self.turning() } else { 0.0 };
                        self.draw_icon_turned(path, left, baseline - ascent, h, c, turn);
                    }
                    Run::Text { text, style, .. } => {
                        // Byte offsets into UTF-8 that another crate computed.
                        // They *are* character boundaries — `wrap` finds its
                        // segments with `char_indices` and breaks a long word by
                        // `len_utf8` — and this is the assertion of that rather
                        // than the assumption: `get` answers `None` on a
                        // boundary that is not one, so a release build drops a
                        // piece where a `&text[..]` would panic mid-frame.
                        let Some(s) = text.get(p.start..p.end) else {
                            debug_assert!(
                                false,
                                "piece {}..{} is not on a character boundary of {text:?}",
                                p.start, p.end
                            );
                            continue;
                        };
                        let (h, ascent) = self.line(*style);
                        let over = Area { x: left, y: baseline - ascent, w: p.width, h };
                        let colour = self.run_ground(page, *style, over);
                        let lift = ascent * i32::from(style.rise) / 100;
                        let mut x = (left + p.pad.0) as f32;
                        x = self.draw_run_at(s, x, baseline - lift, colour, *style);
                        if hot && style.ground == Ground::None {
                            let y = baseline + self.pt(2);
                            self.fill(left, y, p.width, self.pt(1), colour);
                        }
                        if line.more > 0 && n + 1 == line.pieces.len() {
                            self.draw_run_at("\u{2026}", x, baseline, colour, *style);
                        }
                        let typed = page.scene.field().filter(|f| f.active);
                        if let (Some(Run::Field { .. }), Some(field)) = (said.get(p.run), typed) {
                            let before = text.get(..field.caret).filter(|_| !field.text.is_empty()).unwrap_or("");
                            let at = self.advance(before, *style).round() as i32;
                            caret = Some(Area { x: left + at, w: self.pt(2).max(1), ..over });
                        }
                    }
                    // Text by now: `layout::resolve`.
                    Run::Cell { .. } | Run::Field { .. } | Run::Tally { .. } => {}
                }
            }
        }
        if let Some(c) = caret {
            self.fill(c.x - c.w / 2, c.y, c.w, c.h, rgb(page.inks.accent));
        }
    }

    /// What is behind a run, and the colour its letters are then in.
    fn run_ground(&mut self, page: &Page, style: Style, r: Area) -> Color {
        let own = page.inks.of(style.face);
        let text = page.inks.ink(ink::TEXT);
        let under = |p: &Page| p.under(r.x + r.w / 2, r.y + r.h / 2);
        let small = self.radius().min(self.pt(5));
        match style.ground {
            // On the chosen row, a card or a button, which the theme did not choose it for.
            Ground::None => rgb(page.inks.on(style.face, under(page))),
            Ground::Code => {
                let ground = mix(under(page), text, 0.07);
                self.fill_rounded(r.x, r.y, r.w, r.h, small.min(self.pt(4)), rgb(ground));
                rgb(legible(own, ground, 4.5))
            }
            Ground::Chip => {
                let y = self.pt(2);
                let r = Area { y: r.y - y, h: r.h + 2 * y, ..r };
                // One with no colour of its own is a tag among many, and quieter.
                let plain = style.face.is_none_or(|f| f >= ink::TEXT);
                let ground = if plain { page.inks.ink(ink::CONTROL) } else { own };
                self.fill_rounded(r.x, r.y, r.w, r.h, self.radius().min(r.h / 2), rgb(ground));
                rgb(if plain { page.inks.on(None, ground) } else { legible(page.inks.ink(ink::PAGE), ground, 4.5) })
            }
            Ground::Mark => {
                let ground = mix(under(page), own, 0.28);
                self.fill_rounded(r.x, r.y, r.w, r.h, small.min(self.pt(2)), rgb(ground));
                rgb(legible(own, ground, 4.5))
            }
            Ground::Key => rgb(legible(page.inks.of(Some(HlKind::Constant.face_id())), under(page), 4.5)),
        }
    }

    /// One piece of one run from `x` on, standing on `baseline`. Answers the x after.
    fn draw_run_at(&mut self, s: &str, mut x: f32, baseline: i32, c: Color, style: Style) -> f32 {
        let cut = self.page_cut(style);
        let key = self.cut_key(cut);
        // The blit is from the top-left of the glyph's own box, and the box's
        // baseline is `ascent` down from there.
        let ascent = self.face_ascent(key, cut.pct);
        let mut rest = s;
        // The stretches the layout engine measured, each moving the pen by what it
        // measured, so a piece cannot end somewhere other than where its `width`
        // said.
        while let Some((face, part)) = stretch(rest, |c| self.glyph_face(key, c)) {
            rest = &rest[part.len()..];
            // Asked of the face it is really in, because SDL_ttf puts the baseline
            // of a texture that face's own ascent below its top. Blitting
            // everything against the run's ascent would hang each `□` the
            // difference between two faces' ascents below its line, which reads as
            // a checkbox that has fallen off the sentence, not as a font
            // substitution.
            let top = baseline - if face == key { ascent } else { self.face_ascent(face, cut.pct) };
            if part.starts_with(char::is_whitespace) {
                x += advance_in(self.face(face), face.proportional(), self.cell_w, part, cut.pct);
            } else if face.proportional() {
                x += self.draw_word(part, x.round() as i32, top, c, face);
            } else {
                for ch in part.chars() {
                    let mut buf = [0u8; 4];
                    let at = x.round() as i32;
                    match self.face(face).map(|f| (f.advance, f.font.line_spacing())) {
                        Some(cell) if is_box(ch) => self.draw_box(ch, (at, top), cell, c),
                        _ => self.draw_glyph_in(ch, at, top, c, face),
                    }
                    x += advance_in(self.face(face), false, self.cell_w, ch.encode_utf8(&mut buf), cut.pct);
                }
            }
        }
        x
    }

    /// How far round a spinner is, in degrees, and the frame after this one asked
    /// for. In steps where the look does not move.
    fn turning(&mut self) -> f64 {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let ms = self.motions.now().duration_since(*START.get_or_init(Instant::now)).as_millis() as u64;
        let step = if self.look.motion == zemacs_core::look::Motion::None { 125 } else { 16 };
        self.wake_in(Duration::from_millis(step));
        (ms / step * step % 1000) as f64 * 0.36
    }
}

/// Whether the pointer is on `b`, or on something in it.
fn hot_in(page: &Page, b: &Block, f: &SceneFrame) -> bool {
    page.hot.is_some_and(|h| h.node == f.node || (b.tag.is_some() && h.tag == b.tag))
}

/// The part of a pane above its modeline.
fn above_modeline(pane: Area, rim: Rim) -> Area {
    Area { h: (pane.h - modeline_rect(pane, rim.foot).h).max(0), ..pane }
}

/// The rectangle a page is laid out in, in a pane with these margins. An application's
/// page has all of the pane, and its own margins; a document has the ones a file's
/// text does.
///
/// The one place this is decided, so that the paint, the wheel and the hit test
/// cannot disagree about it. They would otherwise disagree by a margin and a
/// modeline, which is a click landing in the paragraph above the one under the
/// pointer.
pub(crate) fn scene_area(pane: Area, rim: Rim, scene: &Scene) -> Area {
    match scene.app() {
        true => above_modeline(pane, rim),
        // **No measure**, for the reason the dashboard takes none: a scene sets its
        // own, and narrowing the pane underneath it would be the setting reaching
        // past the document it is about.
        false => doc_rect(pane, rim, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_glides_to_where_a_key_sent_it_and_not_to_another_page() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut g = Glide { stamp: 1, to: 0, off: 0.0, vel: 0.0, at: start };
        let first = g.step(1, 100, 500, 150, at(0), false);
        assert!(first > 0 && first < 30, "it has set out: {first}");
        let next = g.step(1, 100, 500, 150, at(40), false);
        assert!(next > first && next < 100);
        assert_eq!((g.step(1, 100, 500, 150, at(2000), false), g.off), (100, 0.0));
        assert_eq!(g.step(2, 0, 500, 150, at(2010), false), 0, "a page with other things on it is there at once");
        assert_eq!(g.step(2, 80, 500, 0, at(2020), false), 80, "and so is everything with no animation");
        // More at the end of what was being read there, as an answer that is arriving:
        // it comes up, and is not there at once.
        let up = g.step(3, 120, 500, 150, at(2030), true);
        assert!(up > 80 && up < 120, "it has set out: {up}");
        assert_eq!(g.step(4, 900, 500, 150, at(2040), true), 900, "but not a whole page of it");
    }

    #[test]
    fn a_page_left_on_its_way_asks_for_no_more_frames() {
        let now = Instant::now();
        let mut scenes = Scenes::default();
        scenes.glides.insert((1, 0), Glide { stamp: 1, to: 9, off: 5.0, vel: 1.0, at: now });
        scenes.end(now);
        assert!(scenes.gliding());
        scenes.end(now + Duration::from_millis(8));
        assert!(!scenes.gliding());
    }

    /// A white page under a black bar has black buttons, and a theme nobody thought of
    /// has any ground at all.
    #[test]
    fn a_pages_words_are_the_pages_colour_where_its_own_cannot_be_read() {
        let mut ed = Editor::default();
        (ed.settings.background, ed.settings.foreground) = ([0.97, 0.97, 0.95], [0.07; 3]);
        let inks = Inks::new(&ed);
        assert_eq!(inks.on(None, inks.ink(ink::PAGE)), [0.07; 3]);
        assert_eq!(inks.on(Some(ink::TEXT), [0.07; 3]), ed.settings.background);
        // What is quiet on the page is quiet there too, and can be read.
        let quiet = inks.on(Some(ink::SECONDARY), [0.07; 3]);
        assert!(contrast(quiet, [0.07; 3]) >= 4.0 && contrast(quiet, [0.07; 3]) < contrast(ed.settings.background, [0.07; 3]));
        for step in 0..=10 {
            let ground = [step as f32 / 10.0; 3];
            assert!(ground == ed.settings.background || contrast(inks.on(None, ground), ground) >= 3.9, "{ground:?}");
        }
    }
}
