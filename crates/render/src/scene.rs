//! Scenes: measuring for `crates/gui` through the faces already open, and the
//! layouts kept. What is then painted is `scene_paint.rs`.

use super::*;

// --- scenes ----------------------------------------------------------------
//
// A scene is the other thing a window can show: a tree laid out in pixels by
// `crates/gui` rather than a grid of cells counted here. See `docs/gui.org`.
//
// **A scene adds no second font stack.** Everything below measures and paints
// through the `Face` cache the overlays already opened — same `SCALE_STEPS`,
// same `MAX_FACES`, same `MAX_FACE_GLYPHS`, same digest. The only thing that is
// new is that a scene asks the *font* how wide a string is instead of
// multiplying a cell width, which is the whole point of it: the grid's answer is
// arithmetic and a scene's has to be the truth, because there is no column for a
// wrong answer to be corrected against.
//
// A scene does add a second font *file*. Prose in the coding font is a grid of
// cells wearing a different hat, and a page is the one thing here that is not a
// grid — so `Family` picks between the monospace face and one proportional one,
// and that is the whole of the difference. It is a second file and not a second
// stack: one more bit in `FaceKey`, one more doubling of a closed `MAX_FACES`,
// the same `cached_face` door, the same failure-is-cached rule. Nothing a
// document can write opens a third.

/// Everything that would move a box if it changed: the page, by its stamp, which
/// is a new number after every change to it, the box it is in, and the size the body
/// is open at. The look's part of it is [`Renderer::sync`]'s to notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LaidFor {
    stamp: u64,
    viewport: zemacs_core::Rect,
    point_size: u16,
    /// How tall the text in its text area is. That changes with a letter that begins a
    /// line and not with every one, and the page is laid out again only then.
    area: i32,
}

/// The sizes of an application's words, in percent of the editor's own: closed for
/// [`SCALE_STEPS`]'s reason, and finer than those because a page of an application
/// is told apart by sizes that a document would have as one.
pub(crate) const PAGE_STEPS: [u16; 8] = [80, 88, 94, 100, 108, 120, 140, 180];

/// The [`Cut`] a scene [`Style`] asks for.
///
/// The snap is [`scale_step`], exactly as an overlay's `scale` is snapped, and
/// it is what keeps the face cache's key space closed: a scene is written by
/// hand in Lisp and would otherwise open a face per distinct percentage anybody
/// ever typed. `size: 0` is a legal `u16` and no type size at all, and snaps to
/// the body — [`scale_step`] answers the nearest step, and nothing is nearer to
/// nothing than 100.
pub(crate) fn scene_cut(style: Style) -> Cut {
    Cut {
        pct: scale_step(style.size),
        bold: style.bold,
        italic: style.italic,
        // Straight through, and the only field that needs no snapping: there
        // are two families and a document cannot name a third.
        family: style.family,
    }
}

/// [`scene_cut`], for a style that may be an application's: its size is of `ui-size`,
/// here `ui`, and one of [`PAGE_STEPS`].
pub(crate) fn page_cut(style: Style, ui: i32) -> Cut {
    if !style.chrome {
        return scene_cut(style);
    }
    let step = PAGE_STEPS.into_iter().min_by_key(|s| s.abs_diff(style.size)).unwrap_or(100);
    Cut { pct: (ui * i32::from(step) / 100) as u16, ..scene_cut(style) }
}

/// The next part of `text` that is measured and drawn in one go, given the face
/// each character is set in: a word or the blanks after one, and only as far as
/// one face goes.
///
/// The blanks are kept apart because that is where `crates/gui` cuts a run to
/// wrap it. It measures the parts and draws several as one piece, and the two
/// come out the same width only if the piece is taken apart again where they met.
pub(crate) fn stretch(text: &str, face: impl Fn(char) -> FaceKey) -> Option<(FaceKey, &str)> {
    let of = |c: char| (face(c), c.is_whitespace());
    let first = of(text.chars().next()?);
    let end = text.char_indices().find(|&(_, c)| of(c) != first).map_or(text.len(), |(at, _)| at);
    Some((first.0, &text[..end]))
}

/// How far one [`stretch`] moves the pen in `face`, or the grid's own arithmetic
/// when there is no face to ask.
///
/// A proportional face sets it as a word ([`Face::word_width`]). A monospace one
/// is cells, as it is on the grid, so that the columns of a listing stand under
/// each other; cells rather than characters, since a wide one still takes two.
///
/// `None` is a face [`open_face`] refused, a font file that will not open at that
/// point size, and the fallback is deliberately the *body* metric scaled, not
/// zero: a paragraph measured at zero wraps every word onto one line and stacks
/// the whole document in one place, which is a great deal harder to recognise as
/// a missing font than text that is merely spaced like the grid.
pub(crate) fn advance_in(face: Option<&Face>, prose: bool, cell_w: i32, text: &str, pct: u16) -> f32 {
    match face {
        Some(f) if prose => f.word_width(text),
        Some(f) => (str_cells(text) as i32 * f.advance) as f32,
        None => (str_cells(text) as i32 * scaled(cell_w, pct)) as f32,
    }
}

/// Line height and ascent for `font`, or the body's own scaled, on the same
/// terms as [`advance_in`].
///
/// The ascent is the number that puts a 200% word, an inline equation and the
/// body text around them on one baseline, and it is also where a glyph texture
/// is blitted *from*: SDL_ttf renders a string with its baseline this far down,
/// so `baseline - ascent` is the top-left the blit wants. Getting it from the
/// same call layout got its metrics from is what stops the two disagreeing.
pub(crate) fn line_in(font: Option<&Font>, line_h: i32, ascent: i32, pct: u16) -> (i32, i32) {
    match font {
        Some(f) => (f.line_spacing().max(1), f.ascent().max(0)),
        None => (scaled(line_h, pct), scaled(ascent, pct)),
    }
}

/// The two questions `crates/gui` asks a font, answered by the faces this
/// renderer already has open.
///
/// # The `&self` in `advance`
///
/// `Measure` takes `&self` and the face cache is a `&mut` structure, and the two
/// are reconciled by a **pre-pass**: [`Renderer::layout_scene`] opens every face
/// the scene's runs name *before* handing itself to the layout engine, so
/// measuring is a pure read of a map that is already populated. The alternatives
/// were a `RefCell` around `faces` — which would put a runtime borrow on
/// [`Renderer::draw_glyph_in`], the hottest path there is, to serve a call that
/// happens once per relayout — and a separate struct borrowing the fonts, which
/// would have to be `pub` and would therefore put `sdl3::ttf::Font` in this
/// crate's public API. The pre-pass costs one walk of the arena and changes
/// nothing about how a glyph is drawn.
///
/// And it degrades rather than fails: a style whose face is not in the map is
/// measured on the body metric rather than at zero, so a caller who skipped the
/// pre-pass gets a document spaced like the grid instead of a document collapsed
/// into a single point.
impl Measure for Renderer {
    /// Summed a [`stretch`] at a time **through the same substitution the painter
    /// uses**, because the face is a per-character answer: a `□` in a paragraph of
    /// Charter is set in the coding face, and measuring the run as one string in
    /// one face would reserve Charter's `.notdef` for it and then blit the coding
    /// face's box into that space. [`Renderer::glyph_face`] is where that is
    /// decided, and [`Renderer::draw_run_at`] walks the same stretches.
    fn advance(&self, text: &str, style: Style) -> f32 {
        let cut = self.page_cut(style);
        let key = self.cut_key(cut);
        let (mut rest, mut w) = (text, 0.0);
        while let Some((face, part)) = stretch(rest, |c| self.glyph_face(key, c)) {
            w += advance_in(self.face(face), face.proportional(), self.cell_w, part, cut.pct);
            rest = &rest[part.len()..];
        }
        w
    }

    /// The run's own face and no substitution, deliberately: the line box is a
    /// property of the paragraph, and letting one borrowed glyph vote on it would
    /// let a single checkbox change the leading of the text around it.
    fn line(&self, style: Style) -> (i32, i32) {
        let cut = self.page_cut(style);
        let font = self.face_font(self.cut_key(cut));
        line_in(font, self.line_h, self.ascent, cut.pct)
    }

    fn pt(&self, n: i32) -> i32 {
        Renderer::pt(self, n)
    }

    fn air(&self, n: i32) -> i32 {
        Renderer::air(self, n)
    }

    /// Counted before the page is laid out: see [`Renderer::page_layout`].
    fn area(&self, _: u16) -> i32 {
        self.scenes.area_h
    }
}

/// How many rows the text of `buf` takes, `width` pixels wide, if that is no more than
/// `most`, and `most` if it is. The empty line after a last newline is one of them, since
/// that is where the next letter goes.
fn text_rows(m: Metrics, buf: &Buffer, set: &Settings, width: i32, most: usize) -> usize {
    let wrap = zemacs_core::wraps(buf, set);
    let mut rows = 0;
    for line in 0..buf.len_lines() {
        rows += line_rows(m, buf, line, width, wrap, set.tab_width);
        if rows >= most {
            return most;
        }
    }
    rows
}

impl Renderer {
    /// [`page_cut`], at the size the look has the editor's own words.
    pub(crate) fn page_cut(&self, style: Style) -> Cut {
        page_cut(style, self.look.ui_size)
    }

    /// Open every face `scene` will be measured in, so that [`Measure`] can
    /// answer from `&self`.
    ///
    /// Bounded by construction rather than by a cap of its own: [`scene_cut`]
    /// snaps to a [`SCALE_STEPS`] entry, so the keys a whole document can ask
    /// for are the same closed set of at most [`MAX_FACES`] that overlays could
    /// already ask for, and [`cached_face`] is the same door they go through.
    /// A scene therefore cannot widen the cache, only fill it.
    fn open_scene_faces(&mut self, scene: &Scene) {
        // Gathered first and opened after, because the gathering reads `self`
        // (for the body point size and for what is already open) and the
        // opening writes it. At most `MAX_FACES` entries, so the linear
        // `contains` is cheaper than a set.
        let mut want: Vec<FaceKey> = Vec::new();
        for id in 0..scene.len() {
            let Some(Node::Text { runs, fit, .. }) = scene.node(id) else {
                continue;
            };
            let smaller = if *fit { &zemacs_gui::FITS[..] } else { &[] };
            // What a value of a cell is drawn as is a run like any other.
            let cases = runs.iter().flat_map(|r| match r {
                Run::Cell { when, .. } => when.as_slice(),
                _ => &[],
            });
            for r in runs.iter().chain(cases.map(|(_, r)| r)) {
                let Some(style) = r.style() else { continue };
                let sizes = std::iter::once(style).chain(smaller.iter().map(|&pct| style.smaller(pct)));
                let keys = sizes.map(|style| self.cut_key(self.page_cut(style)));
                // The named face *and* the one [`substituted`] can send a
                // character to, because a face that is not open measures on the
                // grid metric: a `□` substituted into a mono face nobody had
                // opened yet would be measured as a cell during layout and as a
                // real glyph a moment later, once the painter's own
                // `cached_face` had opened it — two different widths for one
                // character in one paragraph. Unconditional rather than only for
                // the runs that need it, since finding out would mean walking
                // every character of the document to save opening a face inside
                // the same closed `MAX_FACES` bound. `mono()` of a mono key is
                // itself, and the body cuts are fields rather than entries, so
                // for the common page this adds nothing at all.
                for k in keys.flat_map(|key| [key, key.mono()]) {
                    if self.face_font(k).is_none() && !want.contains(&k) {
                        want.push(k);
                    }
                }
            }
        }
        // Cloned once for the whole pre-pass, not per face: `cached_face` wants
        // the path while it holds `&mut self.faces`, and those are two fields of
        // one struct. Both families, because a document is prose with listings
        // in it and asking which of the two a page needs would be a walk of the
        // arena to save a `PathBuf`.
        let path = self.font_path.clone();
        let (prose, ui) = (self.prose_path.clone(), self.ui_path.clone());
        for key in want {
            let file = face_file(key, &path, prose.as_deref(), ui.as_deref());
            cached_face(&mut self.faces, file, key);
        }
    }

    /// The rectangle `scene` is drawn in if it is what frame `frame_index`'s current
    /// pane shows, or `None` when that frame or pane is not there.
    fn scene_viewport(&self, editor: &Editor, frame_index: usize, scene: &Scene) -> Option<zemacs_core::Rect> {
        let frame = editor.frames.get(frame_index)?;
        let pane = frame
            .panes(self.content_area())
            .into_iter()
            .find(|p| p.window == frame.current)?;
        Some(area_rect(scene_paint::scene_area(area_of(pane.rect), self.rim(&editor.settings), scene)))
    }

    /// The focused pane's scene, laid out where it will be painted, with that
    /// viewport — `None` for a buffer drawn as a grid of cells, which is nearly
    /// all of them.
    ///
    /// For the app: the wheel needs the content height to clamp a scroll
    /// against, and a click needs the frames to hit test. Both focus the pane
    /// they are acting on first, which is what makes `editor.buffer` the buffer
    /// being scrolled or clicked; doing it any other way would leave the wheel
    /// moving one document's page while the keyboard was in another.
    pub fn scene_layout(&mut self, editor: &Editor, frame_index: usize) -> Option<std::rc::Rc<Layout>> {
        let scene = editor.buffer.scene.as_ref()?;
        let viewport = self.scene_viewport(editor, frame_index, scene)?;
        let zoom = editor.frames.get(frame_index).and_then(|f| f.window(f.current)).map_or(100, |w| w.zoom);
        Some(self.page_layout(editor, &editor.buffer, scene, zoom, viewport))
    }

    /// The layout of `scene`, which `buf` shows, in `viewport`.
    ///
    /// The height of a text area is how many rows the text has in it, and how many it
    /// has goes by how wide the page makes it, which takes a layout to know. So they are
    /// counted for the width it had last, and again in the rare case that it has another.
    pub(crate) fn page_layout(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        scene: &Scene,
        zoom: u16,
        viewport: zemacs_core::Rect,
    ) -> std::rc::Rc<Layout> {
        let Some(Node::TextArea { least, most, .. }) = scene.area().and_then(|id| scene.node(id)) else {
            return self.take_scene_layout(scene, viewport, 0);
        };
        let zoom = zoom.max(100);
        let m = Metrics { editor, cell_w: scaled(self.cell_w, zoom), line_h: scaled(self.line_h, zoom), ascent: self.ascent };
        let key = (buf.id, viewport.w);
        let lay = |r: &mut Self, wide: i32| {
            let rows = text_rows(m, buf, &editor.settings, wide, usize::from(*most)).max(usize::from(*least));
            r.take_scene_layout(scene, viewport, rows as i32 * m.line_h)
        };
        let was = *self.scenes.wide.get(&key).unwrap_or(&viewport.w);
        let laid = lay(self, was);
        let now = laid.area(scene).map_or(was, |r| r.w);
        if now == was {
            return laid;
        }
        if self.scenes.wide.len() > 64 {
            self.scenes.wide.clear(); // windows of sizes long gone
        }
        self.scenes.wide.insert(key, now);
        lay(self, now)
    }

    /// Where the text of a window's buffer is, if that is part of a page, and the
    /// furthest down it can be scrolled: until its last row is the last in the box.
    pub(crate) fn text_box(
        &mut self,
        editor: &Editor,
        frame_index: usize,
        window: zemacs_core::frame::WindowId,
        pane: Area,
        rim: Rim,
    ) -> Option<(Area, (usize, usize))> {
        self.scenes.holes.remove(&window);
        let win = editor.frames.get(frame_index)?.window(window)?;
        let buf = editor.buffer_by_id(win.buffer).filter(|b| b.in_page())?;
        let scene = buf.scene.as_ref()?;
        let viewport = area_rect(scene_paint::scene_area(pane, rim, scene));
        let r = self.page_layout(editor, buf, scene, win.zoom, viewport).area(scene)?;
        let hole = Area { x: r.x, y: r.y, w: r.w, h: r.h };
        let (set, zoom) = (&editor.settings, win.zoom.max(100));
        let m = Metrics { editor, cell_w: scaled(self.cell_w, zoom), line_h: scaled(self.line_h, zoom), ascent: self.ascent };
        let wrap = zemacs_core::wraps(buf, set);
        let rows_of = |l| line_rows(m, buf, l, hole.w, wrap, set.tab_width);
        let last = buf.len_lines() - 1;
        let end = (last, rows_of(last).saturating_sub(1));
        let fits = (hole.h / m.line_h.max(1)) as usize;
        let top = zemacs_core::rows::rows_back(rows_of, end, fits.saturating_sub(1));
        self.scenes.holes.insert(window, (hole, top != (0, 0)));
        Some((hole, top))
    }

    /// The layout of `scene` in `viewport`: the one kept, if nothing has changed.
    ///
    /// A handful are, which is one for each window that shows a page, so that two
    /// side by side do not take turns throwing the other's out.
    fn take_scene_layout(&mut self, scene: &Scene, viewport: zemacs_core::Rect, area: i32) -> std::rc::Rc<Layout> {
        let key = LaidFor { stamp: scene.stamp(), viewport, point_size: self.point_size, area };
        if let Some((_, laid)) = self.scenes.laid.iter().find(|(k, _)| *k == key) {
            return laid.clone();
        }
        self.scenes.area_h = area;
        let laid = std::rc::Rc::new(self.layout_scene(scene, viewport));
        if self.scenes.laid.len() >= 6 {
            self.scenes.laid.remove(0);
        }
        self.scenes.laid.push((key, laid.clone()));
        laid
    }

    /// Lay `scene` out inside `viewport`, measured in the real faces.
    ///
    /// The blessed entry point, because the pre-pass has to happen first and
    /// this is the only place that ordering is written down. Layout is not
    /// incremental — a scene relays out whole when it changes, never per frame —
    /// so this is reached through [`Renderer::take_scene_layout`], which is what
    /// decides whether it needs reaching at all.
    pub fn layout_scene(&mut self, scene: &Scene, viewport: zemacs_core::Rect) -> Layout {
        self.open_scene_faces(scene);
        let viewport = zemacs_gui::Rect { x: viewport.x, y: viewport.y, w: viewport.w, h: viewport.h };
        zemacs_gui::layout(scene, viewport, &*self)
    }
}
