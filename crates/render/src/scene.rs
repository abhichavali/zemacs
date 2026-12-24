//! Scenes: measuring for `crates/gui` through the faces already open, the
//! one-slot layout cache, and the painter.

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

/// Everything that would move a box if it changed, in one number.
///
/// The scene itself — every node, every run, every byte of text, and the scroll
/// offset, since layout is what applies it — plus the viewport it is being laid
/// out in and the point size the body is open at, because a resize and a
/// font-size change both relayout a document that did not itself change.
///
/// A hash rather than a comparison against a kept copy, for the space: a
/// curriculum's arena is the document, and holding two of them to notice that
/// one equals the other costs more than measuring it again would have.
fn scene_key(scene: &Scene, viewport: zemacs_core::Rect, point_size: u16) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    scene.hash(&mut h);
    (viewport.x, viewport.y, viewport.w, viewport.h, point_size).hash(&mut h);
    h.finish()
}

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

/// Advance of `text` in `font`, or the grid's own arithmetic when there is no
/// face to ask.
///
/// `None` is a face [`open_face`] refused — a font file that will not open at
/// that point size — and the fallback is deliberately the *body* metric scaled,
/// not zero: a paragraph measured at zero wraps every word onto one line and
/// stacks the whole document in one place, which is a great deal harder to
/// recognise as a missing font than text that is merely spaced like the grid.
///
/// One face for the whole string, which is why [`Measure::advance`] hands it one
/// character at a time: the face is a per-character answer once a symbol the
/// prose font lacks can be substituted into the mono one. That costs nothing —
/// the sum below is already per character — and it keeps the rule below the one
/// rule rather than two.
pub(crate) fn advance_in(font: Option<&Font>, cell_w: i32, text: &str, pct: u16) -> i32 {
    match font {
        // Summed per character, *not* `size_of` of the whole string, and the
        // difference is not pedantry. `draw_text_frame` blits one glyph at a
        // time and steps the pen by this same function asked one character at a
        // time, so the only measure that can agree with what lands on screen is
        // the one added up the same way. `size_of` of a whole string is narrower
        // than its own characters summed whenever a face has side bearings the
        // shaper would tuck together — a sheared italic most of all — and the
        // symptom is not a loose line but a *broken* one: the run measures short,
        // the next piece is placed at that short width, and an italic quote
        // renders its neighbour as `sidesrather`.
        //
        // A proportional face makes this class of bug the *norm* rather than the
        // exception — kerning pairs and side bearings are what a text face is
        // for — so the rule hardens into an invariant here: **this function is
        // defined as the sum of its characters' advances, and the draw loop is
        // defined as stepping by this function per character.** Neither can be
        // rewritten in terms of a whole string without rewriting the other in
        // the same edit, and `a_prose_face_measures_a_string_as_exactly_the_sum
        // _of_its_characters` is the assertion of it against a real font.
        Some(f) => {
            let mut buf = [0u8; 4];
            text.chars()
                .map(|c| f.size_of(c.encode_utf8(&mut buf)).map_or(0, |(w, _)| w as i32))
                .sum()
        }
        // Cells rather than characters, so a wide character still measures two
        // of them — the same rule `draw_weighted` follows on the grid.
        None => str_cells(text) as i32 * scaled(cell_w, pct),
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
        Some(f) => (f.recommended_line_spacing().max(1), f.ascent().max(0)),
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
    /// Summed one character at a time **through the same substitution the
    /// painter uses**, because the face is a per-character answer: a `□` in a
    /// paragraph of Charter is set in the coding face, and measuring the run as
    /// one string in one face would reserve Charter's `.notdef` for it and then
    /// blit the coding face's box into that space. [`advance_in`] is still the definition of "the
    /// sum of a string's characters in one face" and is still what does the
    /// arithmetic; this loop is what decides which face each character's turn
    /// belongs to, and [`Renderer::glyph_face`] is where that is decided.
    fn advance(&self, text: &str, style: Style) -> i32 {
        let cut = scene_cut(style);
        let key = self.cut_key(cut);
        // Found once for the run rather than per character: a substitution is a
        // handful of symbols in a page of prose, and everything else wants this
        // same font.
        let named = self.face_font(key);
        let mut buf = [0u8; 4];
        let mut w = 0;
        for c in text.chars() {
            let face = self.glyph_face(key, c);
            let font = if face == key { named } else { self.face_font(face) };
            w += advance_in(font, self.cell_w, c.encode_utf8(&mut buf), cut.pct);
        }
        w
    }

    /// The run's own face and no substitution, deliberately: the line box is a
    /// property of the paragraph, and letting one borrowed glyph vote on it would
    /// let a single checkbox change the leading of the text around it.
    fn line(&self, style: Style) -> (i32, i32) {
        let cut = scene_cut(style);
        let font = self.face_font(self.cut_key(cut));
        line_in(font, self.line_h, self.ascent, cut.pct)
    }
}

impl Renderer {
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
            let Some(Node::Text { runs, .. }) = scene.node(id) else {
                continue;
            };
            for r in runs {
                let Run::Text { style, .. } = r else { continue };
                let key = self.cut_key(scene_cut(*style));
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
                for k in [key, key.mono()] {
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
        let prose = self.prose_path.clone();
        for key in want {
            let file = face_file(key, &path, prose.as_deref());
            cached_face(&mut self.faces, file, key);
        }
    }

    /// The text rectangle a scene in frame `frame_index`'s current pane is
    /// drawn in, or `None` when that frame or pane is not there.
    ///
    /// The one place the viewport is decided, so that the paint, the wheel and
    /// the hit test cannot disagree about it. They would otherwise disagree by
    /// a padding and a modeline, which is a click landing in the paragraph
    /// above the one under the pointer.
    ///
    /// **No measure.** `doc_rect` takes `settings.text_width` for a document
    /// and zero here, for the reason the dashboard takes zero: a scene sets its
    /// own measure — that is what a `Block`'s `pad`, `width` and `align` are —
    /// and narrowing the pane underneath it would be the setting reaching past
    /// the document it is about, then the document centring itself inside the
    /// result.
    fn scene_viewport(&self, editor: &Editor, frame_index: usize) -> Option<zemacs_core::Rect> {
        let frame = editor.frames.get(frame_index)?;
        let pane = frame
            .panes(self.content_area())
            .into_iter()
            .find(|p| p.window == frame.current)?;
        let status_h = modeline_h(self.line_h, &editor.settings);
        Some(area_rect(doc_rect(area_of(pane.rect), status_h, 0)))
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
    pub fn scene_layout(
        &mut self,
        editor: &Editor,
        frame_index: usize,
    ) -> Option<(&Layout, zemacs_core::Rect)> {
        let scene = editor.buffer.scene.as_ref()?;
        let viewport = self.scene_viewport(editor, frame_index)?;
        let fresh = self.take_scene_layout(scene, viewport);
        Some((&self.scenes.insert(fresh).1, viewport))
    }

    /// The cached layout for `scene` in `viewport`, laid out again if what is
    /// in the cache was measured for something else — **taken out of the cache
    /// rather than borrowed from it**, because [`Renderer::draw_scene`] needs
    /// `&mut self` and a layout borrowed *from* self cannot be passed *to* it.
    /// Every caller puts it back.
    ///
    /// # How it decides the layout is stale
    ///
    /// By fingerprinting the scene's contents — see [`scene_key`] — rather than
    /// by a revision somebody has to remember to bump. Core says out loud that
    /// installing a scene deliberately does *not* move `Editor::revision`,
    /// because a scene is typeset rather than edited and the syntax spans that
    /// built its runs must survive; and a curriculum re-renders its whole page
    /// when one problem's state changes, so "same node count, same root, same
    /// buffer" is precisely the case that has to come out *different*. A
    /// content hash is the only test that cannot be fooled by that, and it is
    /// the same argument the frame digest makes one screen over: a fingerprint
    /// of what is actually there beats a list of fields to keep in step.
    ///
    /// The cost is one FNV walk of the arena per frame per scene pane, against
    /// a relayout that is a font call per word of the whole document — hashing
    /// a page is cheaper than measuring a paragraph of it.
    fn take_scene_layout(&mut self, scene: &Scene, viewport: zemacs_core::Rect) -> (u64, Layout) {
        let key = scene_key(scene, viewport, self.point_size);
        match self.scenes.take() {
            Some(hit) if hit.0 == key => hit,
            _ => (key, self.layout_scene(scene, viewport)),
        }
    }

    /// One pane's scene, laid out and painted where [`Renderer::draw_document`]
    /// would have painted its text.
    ///
    /// The colour resolver is where a `FaceId` stops being an integer: it is an
    /// index into the same `face-list` an `HlKind` names, so a scene follows a
    /// theme change for free and `crates/gui` still holds no dependency on
    /// core. `None` is the pane's own foreground — the only reading available,
    /// since there is no face that spells "default" — and it reaches here only
    /// from a run's style, because `draw_scene` never asks about a background
    /// or a fill the document left unset.
    pub(crate) fn draw_pane_scene(&mut self, editor: &Editor, scene: &Scene, doc: Area) {
        let viewport = area_rect(doc);
        let laid = self.take_scene_layout(scene, viewport);

        let fg = editor.settings.foreground;
        let theme = &editor.theme;
        // A number naming no face falls back to the pane's foreground rather
        // than to a face picked for it, on the same terms `HlKind::from_face_id`
        // answers `None`: the number arrived from arithmetic in Lisp. On a run
        // that is the right answer outright; on a block's background it paints
        // the foreground colour, which is wrong and *loudly* wrong, which is the
        // point — a colour quietly substituted is a bug you find by squinting.
        let colour = |face: Option<FaceId>| match face.and_then(HlKind::from_face_id) {
            Some(kind) => rgb(crate::git_marks::face_color(theme, kind, fg)),
            None => rgb(fg),
        };
        let image = |id: ImageId| editor.image(id);
        self.draw_scene(scene, &laid.1, viewport, &colour, &image);

        self.scenes = Some(laid);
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
        let viewport = zemacs_gui::Rect {
            x: viewport.x,
            y: viewport.y,
            w: viewport.w,
            h: viewport.h,
        };
        zemacs_gui::layout(scene, viewport, &*self)
    }

    /// Paint a laid-out scene into `area`.
    ///
    /// `layout` is the answer [`Renderer::layout_scene`] gave for this scene,
    /// and `area` is the viewport it was given — a [`zemacs_gui::Frame`]'s rect
    /// is absolute in that viewport, with the scene's scroll already taken out,
    /// so painting it against a different one moves the whole document. A layout
    /// belonging to a *different scene* is not a panic either way: every id is
    /// looked up and a miss is skipped.
    ///
    /// `colour` resolves a [`FaceId`] — an index into the same `face-list` that
    /// names an `HlKind` — to a real colour, and `None` asks for the pane's own
    /// foreground, which is what a run with no face of its own is set in. It is
    /// a parameter rather than a `&Theme` so that everything below this line is
    /// paintable against `crates/gui` alone: the scene model deliberately holds
    /// an integer instead of a `HlKind`, and resolving it here would put the
    /// dependency back that the integer was chosen to avoid.
    ///
    /// `image` resolves an [`ImageId`] to its pixels, for the first sighting
    /// only — after that the texture cache answers. Same shape and same reason:
    /// the bitmap belongs to whoever produced it, and the renderer holds the
    /// upload rather than the source.
    ///
    /// Everything is clipped to `area`, and the clip in force on the way in is
    /// put back on the way out, so this can be called from inside a pane's own
    /// clip without stealing it.
    pub fn draw_scene<'i>(
        &mut self,
        scene: &Scene,
        layout: &Layout,
        area: zemacs_core::Rect,
        colour: &dyn Fn(Option<FaceId>) -> Color,
        image: &dyn Fn(ImageId) -> Option<&'i Image>,
    ) {
        let area = area_of(area);
        if area.w <= 0 || area.h <= 0 {
            return; // SDL dislikes an empty clip, and there is nowhere to draw
        }
        // Reading the clip is not a draw call and is deliberately not folded
        // into the digest: it changes no pixel, and the `set_clip` /
        // `clear_clip` that restore it are marked by those primitives.
        let restore = self.canvas.clip_rect();
        self.set_clip(area);

        // The scroll offset is already inside every rect below — the layout
        // engine applies it once, by starting the root above the viewport — so
        // a wheel notch normally moves the fills and the glyphs and the digest
        // moves with them. It is folded in anyway because "normally" is not
        // "always": the cull below drops every frame outside the pane, so a
        // scene scrolled past its own end draws *nothing*, and two different
        // offsets that both draw nothing would hash the same and the window
        // would never be put up again. The frame count comes along for the case
        // where the scene changed into one that happens to paint the same.
        self.mark([
            TAG_SCENE,
            u64::from(scene.scroll as u32),
            layout.frames.len() as u64,
            pack(area.w, area.h),
        ]);

        for f in &layout.frames {
            let r = f.rect;
            // Vertically outside the pane, which for a scrolled document is most
            // of it. Culled here rather than left to the clip because a
            // curriculum is thousands of frames and every one of them would
            // otherwise be a command SDL builds, queues and throws away. Two
            // scenes that are both entirely off-screen draw nothing and hash the
            // same, which is correct: they show the same picture.
            if r.h <= 0 || r.y + r.h <= area.y || r.y >= area.y + area.h {
                continue;
            }
            let Some(node) = scene.node(f.node) else {
                continue;
            };
            match node {
                Node::Block(b) => {
                    if let Some(face) = b.background {
                        self.fill(r.x, r.y, r.w, r.h, colour(Some(face)));
                    }
                    if let Some(face) = b.border {
                        self.stroke(r.x, r.y, r.w, r.h, colour(Some(face)));
                    }
                }
                Node::Rect { fill, .. } => {
                    if let Some(face) = fill {
                        self.fill(r.x, r.y, r.w, r.h, colour(Some(*face)));
                    }
                }
                // A figure. `depth` is inert at block level — there is no
                // baseline in a column of boxes to hang from — so the box is
                // exactly the rect layout gave it.
                Node::Image { image: id, .. } => {
                    if let Some(pixels) = image(*id) {
                        let (w, h) = (r.w.max(0) as u32, r.h.max(0) as u32);
                        self.blit_image(*id, pixels, r.x, r.y, w, h);
                    }
                }
                Node::Text { runs, .. } => self.draw_text_frame(runs, f, colour, image),
            }
        }

        match restore {
            sdl3::render::ClippingRect::Some(p) => self.set_clip(Area {
                x: p.x(),
                y: p.y(),
                w: p.width() as i32,
                h: p.height() as i32,
            }),
            // A clip admitting nothing, which is not the same as no clip. It
            // cannot arise from anything in this crate — the pane loop skips a
            // pane dragged to nothing rather than clipping it away — so this
            // arm exists to keep the match total and honest.
            sdl3::render::ClippingRect::Zero => self.set_clip(Area {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }),
            sdl3::render::ClippingRect::None => self.clear_clip(),
        }
    }

    /// One paragraph: every piece of every line, at the offset and on the
    /// baseline the layout engine recorded.
    fn draw_text_frame<'i>(
        &mut self,
        runs: &[Run],
        f: &SceneFrame,
        colour: &dyn Fn(Option<FaceId>) -> Color,
        image: &dyn Fn(ImageId) -> Option<&'i Image>,
    ) {
        for line in &f.lines {
            let baseline = f.rect.y + line.y + line.baseline;
            for p in &line.pieces {
                let left = f.rect.x + p.x;
                // A piece naming a run that is not there is arithmetic somebody
                // got wrong, and the same rule applies as to a dangling node id:
                // draw the rest of the document rather than take the frame down.
                let Some(run) = runs.get(p.run) else {
                    debug_assert!(false, "piece names run {} of {}", p.run, runs.len());
                    continue;
                };
                match run {
                    // On the baseline, hanging `depth` below it — which is the
                    // whole of why `depth` exists, and the difference between
                    // `$x_1$` sitting in the sentence and floating above it.
                    Run::Image {
                        image: id,
                        width,
                        height,
                        depth,
                        ..
                    } => {
                        let above = height.saturating_sub(*depth);
                        let top = baseline - i32::try_from(above).unwrap_or(i32::MAX);
                        if let Some(pixels) = image(*id) {
                            self.blit_image(*id, pixels, left, top, *width, *height);
                        }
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
                        let cut = scene_cut(*style);
                        let key = self.cut_key(cut);
                        // The blit is from the top-left of the glyph's own box,
                        // and the box's baseline is `ascent` down from there.
                        let ascent = self.face_ascent(key, cut.pct);
                        let c = colour(style.face);
                        let mut x = left;
                        for ch in s.chars() {
                            // ponytail: one `advance` per character, so the pen
                            // steps by exactly what the layout engine measured
                            // and a piece cannot end somewhere other than where
                            // its `width` said. That is a font call per visible
                            // character per frame — cheap against the blit next
                            // to it, and it assumes advances add, which the
                            // wrapper already assumes for the same fonts.
                            //
                            // The prose family is where that assumption stops
                            // being free: a text face has kerning pairs, and a
                            // pen stepped per glyph sets "AV" a pixel or two
                            // wider than a shaper would. Ceiling: prose that is
                            // very slightly loose in the pairs a designer
                            // tightened — never a piece that overruns its
                            // neighbour, because the *measure* is the same sum.
                            // Upgrade path is one shaped run per piece, which
                            // needs a shaper this editor does not have; the
                            // measure would have to move with it in the same
                            // edit or the sum and the shape disagree and the
                            // overlap comes back.
                            let mut buf = [0u8; 4];
                            let w = self.advance(ch.encode_utf8(&mut buf), *style);
                            // Resolved here rather than left to `draw_glyph`,
                            // because a substituted character is rasterised by a
                            // *different* face and SDL_ttf puts the baseline of a
                            // glyph texture that face's own ascent below its top.
                            // Blitting every glyph against the run's ascent would
                            // hang each `□` the difference between two faces'
                            // ascents below the line it belongs to — which reads
                            // as a checkbox that has fallen off the sentence, not
                            // as a font substitution. The measure above went
                            // through the same call, so the two cannot disagree
                            // about which face this is.
                            let face = self.glyph_face(key, ch);
                            let top = baseline
                                - if face == key {
                                    ascent
                                } else {
                                    self.face_ascent(face, cut.pct)
                                };
                            self.draw_glyph_in(ch, x, top, c, face, 0);
                            x += w;
                        }
                    }
                }
            }
        }
    }
}
