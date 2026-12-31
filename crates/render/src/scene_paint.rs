//! A page, painted: its boxes, its words, the rows of its lists, and what the
//! pointer and the keyboard are on.
//!
//! What a box looks like is in one place, [`Renderer::draw_skin`], and every part
//! of it goes through the kit, so that a theme with square corners or no shadows
//! has them on every page. What is under the pointer is worked out here and not in
//! Lisp, from the tag under it: pointing at a button lays nothing out and asks the
//! image nothing.

use super::*;
use kit::Moving;
use std::rc::Rc;
use std::time::{Duration, Instant};
use zemacs_core::frame::WindowId;
use zemacs_core::look::TabStyle;
use zemacs_gui::{ink, Block, Corners, Ground, Hit, List, NodeId, Skin, Strip};

/// How long the pointer rests on a thing before it is told what the thing is.
const REST: Duration = Duration::from_millis(550);

/// What the scenes on screen remember from one frame to the next.
#[derive(Default)]
pub(crate) struct Scenes {
    /// The last few laid out, latest last: one for each window showing one, and
    /// what they were laid out for.
    pub(crate) laid: Vec<(scene::LaidFor, Rc<Layout>)>,
    /// The rows of lists that have been on screen, by the scene's build, the list,
    /// the row and the width.
    rows: HashMap<(u64, NodeId, u32, i32), Rc<Layout>>,
    /// Where the pointer is, in this window's pixels.
    pointer: Option<(i32, i32)>,
    /// What the button went down on, while it is.
    pressed: Option<(WindowId, Hit)>,
    /// Where each region of each page is drawn, short of where it is going.
    glides: HashMap<(WindowId, usize), Glide>,
    /// What the pointer rests on, since when, and what to say about it: the words
    /// and the box they are about.
    rest: Option<(WindowId, NodeId, Instant)>,
    tip: Option<(std::sync::Arc<str>, Area)>,
}

impl Scenes {
    /// Every size on every page may be another.
    pub(crate) fn forget(&mut self) {
        self.laid.clear();
        self.rows.clear();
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
    fn step(&mut self, stamp: u64, to: i32, view: i32, ms: u32, now: Instant) -> i32 {
        let moved = to - std::mem::replace(&mut self.to, to);
        let dt = if self.off == 0.0 { 1.0 / 120.0 } else { now.duration_since(self.at).as_secs_f32() };
        self.at = now;
        // Another page, or this one with other things on it: there is no way there
        // to follow.
        if ms == 0 || std::mem::replace(&mut self.stamp, stamp) != stamp {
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
/// its ground and its text.
struct Inks<'e> {
    editor: &'e Editor,
    inks: [[f32; 3]; ink::NAMES.len()],
    accent: [f32; 3],
}

impl<'e> Inks<'e> {
    fn new(editor: &'e Editor) -> Self {
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        // Darker than the page where there is anywhere darker to go.
        let sunken = if light(bg) > 0.012 && light(bg) < 0.4 { mix(bg, [0.0; 3], 0.22) } else { mix(bg, fg, 0.045) };
        let on = if contrast(accent, [1.0; 3]) >= 2.6 { [1.0; 3] } else { mix([0.0; 3], bg, 0.15) };
        let inks = [
            fg,
            mix(bg, fg, 0.66),
            mix(bg, fg, 0.45),
            bg,
            mix(bg, fg, 0.035),
            sunken,
            mix(bg, fg, 0.085),
            mix(bg, fg, 0.13),
            on,
        ];
        Inks { editor, inks, accent }
    }

    fn ink(&self, id: FaceId) -> [f32; 3] {
        self.inks[usize::from(id - ink::TEXT)]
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

/// How much light a colour gives off, 0 to 1, as WCAG has it.
fn light(c: [f32; 3]) -> f32 {
    let [r, g, b] = c.map(|v| if v <= 0.04 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// How well one colour is told from another, 1 to 21.
fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `c`, taken towards `fg` as far as it takes to be read on `ground`: a theme's
/// yellow is chosen for its page and not for a tint of itself.
fn legible(c: [f32; 3], ground: [f32; 3], fg: [f32; 3]) -> [f32; 3] {
    (0..=5).map(|n| mix(c, fg, n as f32 * 0.16)).find(|&m| contrast(m, ground) >= 4.2).unwrap_or(fg)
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
    /// The grounds painted so far and where, in order. What is behind a box is the
    /// last of them that it is on.
    grounds: Vec<(Area, [f32; 3])>,
    strips: u64,
}

impl Page<'_> {
    fn under(&self, x: i32, y: i32) -> [f32; 3] {
        self.grounds.iter().rev().find(|(a, _)| on(*a, x, y)).map_or(self.inks.ink(ink::PAGE), |(_, c)| *c)
    }
}

/// Whether a point is in `a`.
fn on(a: Area, x: i32, y: i32) -> bool {
    x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
}

fn boxed(r: zemacs_gui::Rect) -> Area {
    Area { x: r.x, y: r.y, w: r.w, h: r.h }
}

impl Renderer {
    // --- what the pointer does --------------------------------------------

    /// The pointer moved to `at`, or out of the window.
    pub fn point_at(&mut self, at: Option<(i32, i32)>) {
        self.scenes.pointer = at;
    }

    /// The button went down on the page under the pointer, or came up. Answers what
    /// it went down on, if that is still what it is on.
    pub fn press_scene(&mut self, editor: &Editor, frame_index: usize, down: bool) -> Option<(WindowId, Hit)> {
        let under = self.scenes.pointer.and_then(|(x, y)| self.scene_hit(editor, frame_index, x, y));
        let under = under.filter(|(_, h)| h.tag.is_some());
        match down {
            true => self.scenes.pressed = under,
            false => return self.scenes.pressed.take().filter(|p| Some(*p) == under),
        }
        under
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
        let viewport = area_rect(scene_area(area_of(pane.rect), modeline_h(self.line_h, &editor.settings), scene));
        if !on(area_of(viewport), x, y) {
            return None;
        }
        let layout = self.take_scene_layout(scene, viewport);
        Some((pane.window, zemacs_gui::hit(&layout, scene, x, y)?))
    }

    // --- the page ----------------------------------------------------------

    /// One pane's page, laid out and painted where [`Renderer::draw_document`]
    /// would have painted its text.
    ///
    /// Everything is clipped to `area`, and to the region it scrolls in.
    pub(crate) fn draw_pane_scene(&mut self, editor: &Editor, scene: &Scene, area: Area, window: WindowId, active: bool) {
        if area.w <= 0 || area.h <= 0 {
            return; // SDL dislikes an empty clip, and there is nowhere to draw
        }
        let viewport = area_rect(area);
        let layout = self.take_scene_layout(scene, viewport);
        let now = self.motions.now();
        let ms = editor.settings.scroll_animation;
        let scrolled: Vec<i32> = (0..layout.regions.len())
            .map(|n| {
                let to = scene.scrolled(n).clamp(0, layout.furthest(n).max(scene.scrolled(n).min(0)));
                let new = || Glide { stamp: scene.stamp(), to, off: 0.0, vel: 0.0, at: now };
                let glide = self.scenes.glides.entry((window, n)).or_insert_with(new);
                glide.step(scene.stamp(), to, layout.regions[n].view.h, ms, now)
            })
            .collect();
        // Nothing lights up behind something that has the pointer for itself.
        let free = editor.prompt.is_none() && editor.context_menu.is_none();
        let hot = self.scenes.pointer.filter(|&(x, y)| free && on(area, x, y)).and_then(|(x, y)| {
            let over = editor.frames.iter().find_map(|f| {
                f.window(window)?;
                Some(f.pane_at(self.content_area(), x, y)?.window == window)
            });
            zemacs_gui::hit(&layout, scene, x, y).filter(|_| over == Some(true))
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
            grounds: Vec::new(),
            scrolled,
            strips: 0,
        };

        let restore = self.canvas.clip_rect();
        // Folded in though what moves is drawn somewhere else for it: two places
        // that both show nothing would be one picture.
        self.mark([TAG_SCENE, u64::from(scene.scroll as u32), layout.frames.len() as u64, pack(area.w, area.h)]);
        let everything = zemacs_gui::Rect { x: area.x, y: area.y, w: area.w, h: area.h };
        let mut within = None;
        let (mut off, mut view) = (0, area);
        for f in &layout.frames {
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
            if r.h <= 0 || r.y + r.h <= view.y || r.y >= view.y + view.h {
                // Counted though it is not drawn, so that the ones after it keep
                // their numbers.
                if let Some(Node::Block(Block { skin: Some(Skin { strip: Some(_), .. }), .. })) = scene.node(f.node) {
                    page.strips += 1;
                }
                continue;
            }
            self.draw_node(&mut page, f, r, view);
        }
        self.draw_thumbs(&page, area);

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
        }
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
    fn draw_skin(&mut self, page: &mut Page, skin: &Skin, r: Area) {
        let radius = self.corner(skin.corners, r);
        let under = page.under(r.x + r.w / 2, r.y + r.h / 2);
        let ground = skin.background.map(|face| match skin.tint {
            0 => page.inks.of(Some(face)),
            // Mixed and not laid on faint, because the line round it is under it.
            tint => mix(under, page.inks.of(Some(face)), f32::from(tint) / 100.0),
        });
        if skin.lift > 0 {
            self.cast(r, radius, i32::from(skin.lift));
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
            self.draw_skin(page, skin, r);
        }
        let corners = skin.map_or(Corners::Square, |s| s.corners);
        if let Some(tag) = b.tag {
            // A box with a look is lit to its edges. One that is only a place to
            // click has its words at its edge, so the light goes a little past.
            let bare = skin.is_none_or(|s| s.background.is_none() && s.border.is_none()) && b.pad.x() == 0;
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
                let most = if filled { 0.14 } else { 0.065 };
                self.fill_rounded(lit.x, lit.y, lit.w, lit.h, radius, rgba(ink, (255.0 * most * t) as u8));
            }
        }
        if hot_in(page, b, f) {
            self.rest_on(page, b, f.node, r);
        }
        if b.item && page.chosen.is_some_and(|(id, _)| id == f.node) {
            let corners = if corners == Corners::Square { Corners::Control } else { corners };
            let radius = self.corner(corners, r);
            self.draw_chosen(page, r, radius);
        }
        if let Some((kind, n)) = skin.and_then(|s| s.strip) {
            self.scene_strip(page, b, f, r, kind, n);
        }
    }

    /// The highlight of the item the keyboard is on, gliding from the last.
    fn draw_chosen(&mut self, page: &Page, r: Area, radius: i32) {
        let mut at = r;
        // From page coordinates, so that scrolling under it does not move it.
        let off = page.scrolled.first().copied().unwrap_or(0);
        if page.active {
            at.x = self.toward(Moving::Row("scene-x"), r.x as f32).round() as i32;
            at.y = self.toward(Moving::Row("scene-y"), (r.y + off) as f32).round() as i32 - off;
            at.w = self.toward(Moving::Row("scene-w"), r.w as f32).round() as i32;
            at.h = self.toward(Moving::Row("scene-h"), r.h as f32).round() as i32;
        }
        let alpha = if page.active { 40 } else { 22 };
        self.fill_rounded(at.x, at.y, at.w, at.h, radius, rgba(page.inks.accent, alpha));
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
        let line = rgb(page.inks.ink(ink::LINE));
        match style {
            TabStyle::Pill if kind == Strip::Segments => {
                let ground = mix(page.inks.ink(ink::PAGE), [1.0; 3], if light(page.inks.ink(ink::PAGE)) > 0.4 { 1.0 } else { 0.1 });
                let radius = self.corner(Corners::Control, to);
                self.cast(to, radius, 2);
                self.framed(to, radius, rgb(ground), line);
                page.grounds.push((to, ground));
            }
            TabStyle::Flat | TabStyle::Underline => {
                let h = self.pt(2);
                self.fill_rounded(to.x, r.y + r.h - h, to.w, h, h / 2, rgb(page.inks.accent));
            }
            TabStyle::Pill => {
                let radius = self.corner(Corners::Pill, to);
                self.fill_rounded(to.x, to.y, to.w, to.h, radius, rgba(page.inks.accent, 38));
            }
            TabStyle::Box => {
                let ground = rgb(page.inks.ink(ink::CONTROL));
                self.framed(to, self.corner(Corners::Control, to), ground, rgb(page.inks.accent));
            }
            TabStyle::Folder => {
                let (radius, h) = (self.radius(), r.y + r.h - to.y);
                let ground = rgb(page.inks.ink(ink::CONTROL));
                self.fill_round_ends(to.x, to.y, to.w, h, radius, ground, (true, false));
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
            self.draw_chosen(page, at, self.corner(Corners::Control, at));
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
                    self.fill_rounded(at.x, at.y, at.w, at.h, radius, rgba(ink, (13.0 * t) as u8));
                }
            }
            let row = self.row_layout(page.scene, f.node, list, list.shown[n], at.w, h);
            for g in &row.frames {
                let to = Area { x: g.rect.x + at.x, y: g.rect.y + at.y, ..boxed(g.rect) };
                self.draw_node(page, g, to, view);
            }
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

    /// Where a page has got to, along its edge while it moves or is pointed at.
    fn draw_thumbs(&mut self, page: &Page, area: Area) {
        self.set_clip(area);
        for (n, region) in page.layout.regions.iter().enumerate() {
            let far = page.layout.furthest(n);
            if far == 0 || region.parent.is_some() {
                continue;
            }
            let v = boxed(region.view);
            let near = self.scenes.pointer.is_some_and(|(x, y)| on(v, x, y) && on(area, x, y));
            let gliding = self.scenes.glides.get(&(page.window, n)).is_some_and(|g| g.off != 0.0);
            let shown = f32::from(u8::from(near || gliding));
            let key = (page.window as u64) << 8 | n as u64;
            let t = self.toward(Moving::Hover("thumb", key), shown).clamp(0.0, 1.0);
            if t == 0.0 {
                continue;
            }
            let (w, gap) = (self.pt(5), self.pt(3));
            let tall = (v.h - 2 * gap) * v.h / region.height.max(1);
            let tall = tall.max(self.pt(28)).min(v.h);
            let y = v.y + gap + (v.h - 2 * gap - tall) * page.scrolled[n].clamp(0, far) / far;
            let radius = if self.radius() == 0 { 0 } else { w / 2 };
            let ink = rgba(page.inks.ink(ink::TEXT), (52.0 * t) as u8);
            self.fill_rounded(v.x + v.w - w - gap, y, w, tall, radius, ink);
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
        let (ground, line) = (rgb(popup_bg(editor, 0.03)), rgb(popup_border(editor, 0.0)));
        self.faded(t, |s| {
            s.surface(Area { x, y, w: tw, h: th }, ground, line, 4);
            s.ui_text(&words, x + px, y + py, rgb(editor.settings.foreground), ui);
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
                        let c = rgb(page.inks.of(style.face));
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
                        let colour = self.draw_ground(page, *style, over);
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
    fn draw_ground(&mut self, page: &Page, style: Style, r: Area) -> Color {
        let own = page.inks.of(style.face);
        let (text, faint) = (page.inks.ink(ink::TEXT), page.inks.ink(ink::SECONDARY));
        let under = |p: &Page| p.under(r.x + r.w / 2, r.y + r.h / 2);
        let small = self.radius().min(self.pt(5));
        match style.ground {
            Ground::None => rgb(own),
            Ground::Code => {
                let ground = mix(under(page), text, 0.07);
                self.fill_rounded(r.x, r.y, r.w, r.h, small.min(self.pt(4)), rgb(ground));
                rgb(legible(own, ground, text))
            }
            Ground::Chip => {
                let y = self.pt(2);
                let r = Area { y: r.y - y, h: r.h + 2 * y, ..r };
                // One with no colour of its own is a tag among many, and quieter.
                let plain = style.face.is_none_or(|f| f >= ink::TEXT);
                let ground = mix(under(page), if plain { text } else { own }, if plain { 0.075 } else { 0.15 });
                self.fill_rounded(r.x, r.y, r.w, r.h, self.radius().min(r.h / 2), rgb(ground));
                rgb(if plain { mix(faint, text, 0.25) } else { legible(own, ground, text) })
            }
            Ground::Mark => {
                let ground = mix(under(page), own, 0.28);
                self.fill_rounded(r.x, r.y, r.w, r.h, small.min(self.pt(2)), rgb(ground));
                rgb(legible(own, ground, text))
            }
            Ground::Key => {
                let y = self.pt(1);
                let r = Area { y: r.y - y, h: r.h + 2 * y, ..r };
                let under = under(page);
                let on = if contrast(under, text) >= contrast(under, page.inks.ink(ink::PAGE)) { text } else { page.inks.ink(ink::PAGE) };
                self.framed(r, small, rgb(mix(under, on, 0.09)), rgb(mix(under, on, 0.2)));
                rgb(mix(under, on, 0.72))
            }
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

/// The rectangle a page is laid out in, in a pane with a strip `status_h` tall at
/// its foot. An application's page has all of it, and its own margins; a document
/// has the margins a file's text does.
///
/// The one place this is decided, so that the paint, the wheel and the hit test
/// cannot disagree about it. They would otherwise disagree by a padding and a
/// modeline, which is a click landing in the paragraph above the one under the
/// pointer.
pub(crate) fn scene_area(pane: Area, status_h: i32, scene: &Scene) -> Area {
    match scene.app() {
        true => Area { h: (pane.h - status_h).max(0), ..pane },
        // **No measure**, for the reason the dashboard takes none: a scene sets its
        // own, and narrowing the pane underneath it would be the setting reaching
        // past the document it is about.
        false => doc_rect(pane, status_h, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chips_word_can_be_read_on_a_tint_of_itself() {
        let white = [1.0; 3];
        let yellow = [0.93, 0.76, 0.2];
        let ground = mix(white, yellow, 0.15);
        assert!(contrast(yellow, ground) < 2.0, "which it cannot as the theme has it");
        assert!(contrast(legible(yellow, ground, [0.1; 3]), ground) >= 4.2);
        // One that can be is left as it is.
        let blue = [0.0, 0.2, 0.7];
        assert_eq!(legible(blue, mix(white, blue, 0.15), [0.1; 3]), blue);
    }

    #[test]
    fn a_page_glides_to_where_a_key_sent_it_and_not_to_another_page() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut g = Glide { stamp: 1, to: 0, off: 0.0, vel: 0.0, at: start };
        let first = g.step(1, 100, 500, 150, at(0));
        assert!(first > 0 && first < 30, "it has set out: {first}");
        let next = g.step(1, 100, 500, 150, at(40));
        assert!(next > first && next < 100);
        assert_eq!((g.step(1, 100, 500, 150, at(2000)), g.off), (100, 0.0));
        assert_eq!(g.step(2, 0, 500, 150, at(2010)), 0, "a page with other things on it is there at once");
        assert_eq!(g.step(2, 80, 500, 0, at(2020)), 80, "and so is everything with no animation");
    }
}
