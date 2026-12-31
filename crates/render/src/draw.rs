//! The draw primitives: the frame digest every one of them folds into, the
//! clip, fills, rounded panels and strokes, glyph and image blits, and the
//! textures (glyphs, corner masks, images) they draw from.

use super::*;
use crate::cursor::Ink;

impl Renderer {
    // --- primitives -------------------------------------------------------

    /// Fold one draw call's parameters into this frame's digest. FNV-1a: an xor
    /// and a multiply per word, four words per call. A full screen is three or
    /// four thousand calls, so the whole frame's digest costs tens of
    /// microseconds against a 16 ms budget — and buys back a 16 ms present.
    ///
    /// It does not have to be collision-proof, only cheap and total: every
    /// parameter that reaches the canvas goes in, so two frames with the same
    /// digest drew the same picture short of a 64-bit accident.
    #[inline]
    pub(crate) fn mark(&mut self, words: [u64; 4]) {
        let mut h = self.drawn;
        for w in words {
            h = (h ^ w).wrapping_mul(FNV_PRIME);
        }
        self.drawn = h;
    }

    /// Confine every following draw to `a`. Nothing else in the renderer knows
    /// about pane boundaries — this is what keeps a long line, a wide selection
    /// or an overhanging glyph inside the window it belongs to.
    pub(crate) fn set_clip(&mut self, a: Area) {
        let r = Rect::new(a.x, a.y, a.w.max(0) as u32, a.h.max(0) as u32);
        self.canvas.set_clip_rect(Some(r));
        // In the digest even though it draws nothing: it decides what the calls
        // after it are *allowed* to draw, so two frames whose panes moved can
        // otherwise issue the identical list of blits.
        self.mark([TAG_CLIP, pack(a.x, a.y), pack(a.w, a.h), 0]);
    }

    pub(crate) fn clear_clip(&mut self) {
        self.canvas.set_clip_rect(None);
        self.mark([TAG_CLIP, 0, 0, 1]);
    }

    /// Blit an overlay image into the row whose top-left is `(x, y)`.
    ///
    /// Uploaded once and kept — the id is a hash of the job that produced the
    /// pixels, so previewing the same equation again is a cache hit rather than
    /// a second texture. Straight (unpremultiplied) alpha, which is what
    /// [`BlendMode::Blend`] expects and what `zemacs-latex` promises.
    ///
    /// Vertical placement is the whole point of `Image::depth`, and there is now
    /// one rule for every size: **the image's baseline lands on the baseline of
    /// the last row it needs**. `$x_1$` is shorter than the ascent, needs one
    /// row, and so hangs its `depth` pixels below the text baseline exactly as
    /// the surrounding descenders do. A display equation needs several, and
    /// claims them *upward* from that baseline — which is safe only because
    /// [`Renderer::draw_document`] has grown the line it starts on to hold them,
    /// so upward means into rows the fragment owns rather than over the text
    /// above. Before rows could vary in height this had to hang from the top of
    /// its single row and hope the fragment's own blank source lines caught it.
    ///
    /// ponytail: no *horizontal* reflow. Nothing to the right of an image moves,
    /// so an image wider than the cells its substitution reserved paints over
    /// the text after it — which is only ever a rounding cell, since the
    /// reservation is `ceil(width / cell_w)`. The clip rect keeps it inside the
    /// pane. Upgrade path is a per-line table of cell advances.
    pub(crate) fn draw_image(&mut self, editor: &Editor, id: ImageId, p: &Picture, x: i32, y: i32) {
        let Some(image) = editor.image(id) else {
            return;
        };
        let rows = image_rows(p.h, p.depth, self.line_h, self.ascent) as i32;
        let iy = y + (rows - 1) * self.line_h + self.ascent + p.depth as i32 - p.h as i32;
        self.blit_image(id, image, x, iy, p.w, p.h);
    }

    /// Upload if this is the first sighting, then blit into `(x, y, w, h)`.
    ///
    /// The whole of the texture cache's use, shared by the cell grid above and
    /// by [`Renderer::draw_scene`] below. Where the box comes from is the
    /// caller's business — a grid works it out from `line_h` and `ascent`, a
    /// scene was handed it by the layout engine — but the cache, the failure
    /// contract and the digest fold are one thing and belong in one place.
    pub(crate) fn blit_image(&mut self, id: ImageId, image: &Image, x: i32, y: i32, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return; // SDL rejects an empty destination and there is nothing to see
        }
        // Split borrows: the cache needs `&mut images` while uploading needs the
        // creator, and blitting needs `&mut canvas`.
        let Renderer {
            images,
            textures,
            canvas,
            ..
        } = self;
        let slot = images
            .entry(id)
            .or_insert_with(|| image_texture(textures, image));
        let Some(tex) = slot else { return };
        let solid = (self.alpha * 255.0) as u8;
        tex.set_alpha_mod(solid);
        let _ = canvas.copy(tex, None, Rect::new(x, y, w, h));
        self.mark([id, pack(x, y), pack(w as i32, h as i32), u64::from(solid)]);
        self.draws += 1;
        if self.carets.noting {
            self.carets.note(Ink::Picture(id, (w as i32, h as i32)), x, y);
        }
    }

    /// An image that has been drawn already, over whatever has covered it since.
    pub(crate) fn blit_again(&mut self, id: ImageId, a: Area) {
        let Renderer { images, canvas, .. } = self;
        let Some(Some(tex)) = images.get(&id) else { return };
        let _ = canvas.copy(tex, None, Rect::new(a.x, a.y, a.w as u32, a.h as u32));
        self.mark([id, pack(a.x, a.y), pack(a.w, a.h), 256]);
        self.draws += 1;
    }

    /// The icon at `path`, `px` square, in `color`. Nothing at all when there is
    /// no such file: the cells under it are blanks, and stay blank.
    pub(crate) fn draw_icon(&mut self, path: &std::sync::Arc<str>, x: i32, y: i32, px: i32, color: Color) {
        self.draw_icon_turned(path, x, y, px, color, 0.0);
    }

    /// [`Renderer::draw_icon`] turned `degrees` about its middle, which is what a
    /// spinner is.
    pub(crate) fn draw_icon_turned(
        &mut self,
        path: &std::sync::Arc<str>,
        x: i32,
        y: i32,
        px: i32,
        color: Color,
        degrees: f64,
    ) {
        let color = self.tint(color);
        let Renderer { icons, textures, canvas, carets, .. } = self;
        let px = px.max(1) as u32;
        if carets.noting {
            carets.note(Ink::Icon(path.clone(), px as i32), x, y);
        }
        let slot = icons.entry((path.clone(), px)).or_insert_with(|| {
            let mut mask = zemacs_figure::icon(std::path::Path::new(&**path), px).ok()?;
            let surface = Surface::from_data(&mut mask, px, px, px * 4, PixelFormat::ABGR8888).ok()?;
            let mut tex = textures.create_texture_from_surface(&surface).ok()?;
            tex.set_blend_mode(BlendMode::Blend);
            Some(tex)
        });
        let Some(tex) = slot else { return };
        tex.set_color_mod(color.r, color.g, color.b);
        tex.set_alpha_mod(color.a);
        let to = Rect::new(x, y, px, px);
        let _ = match degrees {
            0.0 => canvas.copy(tex, None, to),
            _ => canvas.copy_ex(tex, None, to, degrees, None, false, false),
        };
        let named = path.bytes().fold(FNV_SEED, |h, b| (h ^ u64::from(b)).wrapping_mul(FNV_PRIME));
        self.mark([named, pack(x, y), u64::from(px), bits(color) ^ (degrees.to_bits().rotate_left(7))]);
        self.draws += 1;
    }

    /// [`Renderer::fill`] with its corners taken off.
    ///
    /// Three rectangles and four blits. The rectangles are the box minus its
    /// corner squares — a full-width band through the middle, and a narrowed
    /// band at the top and at the bottom — and the four blits are the quadrants
    /// of one cached alpha mask, tinted to `color` on the way down. The mask is
    /// the only antialiased thing in this renderer that is not a glyph, and it
    /// is antialiased for the same reason: a stair-stepped curve at this size is
    /// not a rounded corner, it is a chipped one.
    ///
    /// Falls back to a square [`Renderer::fill`] when the radius is zero, when
    /// the box is too small to hold one, or when the mask will not upload. A
    /// panel that draws square is a panel that draws.
    pub(crate) fn fill_rounded(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
        self.fill_round_ends(x, y, w, h, radius, color, (true, true));
    }

    /// [`Renderer::fill_rounded`] with the two top corners, or the two bottom
    /// ones, left square: a box that is painted a line of text at a time.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_round_ends(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        color: Color,
        (top, bottom): (bool, bool),
    ) {
        // Tinted by `fill`, for the parts that go through it, and here for the
        // corners, which do not.
        let ink = self.tint(color);
        if w <= 0 || h <= 0 {
            return;
        }
        if !top && !bottom {
            return self.fill(x, y, w, h, color);
        }
        // Never more than half the shorter side, or the two corners on that side
        // would overlap and the bands between them would have negative width.
        let r = radius.min(w / 2).min(h / 2);
        if r <= 0 {
            return self.fill(x, y, w, h, color);
        }

        // Split borrows, as `blit_image` does: the cache needs `&mut corners`
        // and the blit needs `&mut canvas`.
        let Renderer {
            corners,
            textures,
            canvas,
            ..
        } = self;
        let Some(tex) = corners.entry(r).or_insert_with(|| corner_texture(textures, r)) else {
            return self.fill(x, y, w, h, color);
        };
        tex.set_color_mod(ink.r, ink.g, ink.b);
        tex.set_alpha_mod(ink.a);
        let rw = r as u32;
        for (on, sx, sy, dx, dy) in [
            (top, 0, 0, x, y),                       // top-left
            (top, r, 0, x + w - r, y),               // top-right
            (bottom, 0, r, x, y + h - r),            // bottom-left
            (bottom, r, r, x + w - r, y + h - r),    // bottom-right
        ] {
            if !on {
                continue;
            }
            let _ = canvas.copy(tex, Rect::new(sx, sy, rw, rw), Rect::new(dx, dy, rw, rw));
        }
        self.draws += 4;
        // The colour goes in the digest by hand. `fill` folds its own in, but
        // these four blits do not go through `fill` — and a parameter that
        // reaches the canvas without reaching `mark` does not produce a wrong
        // pixel, it produces a frame that is never presented. See `mark`.
        self.mark([
            pack(x, y),
            pack(w, h),
            r as u64,
            bits(ink),
        ]);

        // The three bands, after the corners so their own `mark` calls fold in
        // too — and it does not matter which order the pixels land in, since
        // none of these four regions overlaps another.
        self.fill(x, y + r, w, h - 2 * r, color);
        for (round, y) in [(top, y), (bottom, y + h - r)] {
            let inset = if round { r } else { 0 };
            self.fill(x + inset, y, w - 2 * inset, r, color);
        }
    }

    /// A floating box: a rounded panel with a one-pixel rounded border.
    ///
    /// Two fills rather than a fill and a [`Renderer::stroke`], because a stroke
    /// is four straight rectangles and would leave four square tabs sticking out
    /// past a rounded fill's corners. Painting the border colour at the full
    /// size and the panel colour one pixel inside it gives a border that follows
    /// the curve, antialiased, for the price of one extra rounded fill — and it
    /// is the same trick as knocking a glyph out of a pill: the outline is what
    /// is left of the larger shape.
    pub(crate) fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, fill: Color, border: Color) {
        let r = self.radius().min(w / 2).min(h / 2);
        self.framed(Area { x, y, w, h }, r, fill, border);
    }

    pub(crate) fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        let color = self.tint(color);
        self.canvas.set_draw_color(color);
        let _ = self.canvas.fill_rect(Rect::new(x, y, w as u32, h as u32));
        self.mark([TAG_FILL, pack(x, y), pack(w, h), bits(color)]);
        self.draws += 1;
    }

    /// A hairline around `(x, y, w, h)`, as four fills — the outline three
    /// popups and a scene's `Block::border` all wanted, drawn once.
    ///
    /// Inside the rect rather than around it, so a border on a block flush with
    /// the pane's edge is visible rather than clipped away. It takes no part in
    /// layout — see `Block::border` — so a child pushed in only by `pad` may run
    /// under it, which is the ceiling that field already writes down.
    pub(crate) fn stroke(&mut self, x: i32, y: i32, w: i32, h: i32, c: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill(x, y, w, 1, c);
        self.fill(x, y + h - 1, w, 1, c);
        self.fill(x, y, 1, h, c);
        self.fill(x + w - 1, y, 1, h, c);
    }

    /// Returns the x just past the last cell, so callers can chain / place a bar.
    pub(crate) fn draw_str(&mut self, s: &str, x: i32, y: i32, color: Color) -> i32 {
        self.draw_weighted(s, x, y, color, false)
    }

    /// `draw_str`, optionally in the bold face. Returns the x just past the
    /// last cell. Bold is *metrically* the same — the cell width never changes,
    /// so a bold run cannot shift the columns after it.
    ///
    /// A wide character advances two cells and a combining mark none, exactly as
    /// in the document: a buffer named `日本語.txt` has to measure the same on the
    /// modeline as it does in the switcher, or one of them wraps early.
    ///
    /// The body cut of [`Renderer::draw_run`] and nothing else. `scaled(cw, 100)`
    /// is `cw`, so the chrome steps by exactly the cells it always did; what it
    /// buys is that chrome and document text reach the glyph cache by one road.
    pub(crate) fn draw_weighted(&mut self, s: &str, x: i32, y: i32, color: Color, bold: bool) -> i32 {
        self.draw_run(s, x, y, color, Cut { bold, ..Cut::plain(100) })
    }

    /// `draw_str`, but `x` is where the text should *end*. Same glyph path.
    pub(crate) fn draw_right(&mut self, s: &str, x: i32, y: i32, color: Color) {
        let w = str_cells(s) as i32 * self.cell_w;
        self.draw_str(s, x - w, y, color);
    }

    /// One character of chrome in the body face — a terminal cell, a line of a
    /// docstring. [`Renderer::draw_str`] for the callers that already own the
    /// column.
    pub(crate) fn draw_char(&mut self, c: char, x: i32, y: i32, color: Color) {
        self.draw_glyph(c, x, y, color, Cut::plain(100));
    }

    // --- typeset text -----------------------------------------------------

    /// One glyph in whatever face `cut` names.
    ///
    /// The cut names a face; [`Renderer::glyph_face`] says whether *this
    /// character* is really set in it, and is the same call the measure makes.
    ///
    /// Resolving a face costs an integer multiply and a clamp per glyph, and
    /// every character of every frame comes through here now that the chrome does
    /// too. That is a few thousand cycles across a whole screenful, against a
    /// `copy` per glyph on the line below it — which is the trade that makes one
    /// road to the cache affordable rather than merely tidy.
    ///
    /// Box drawing and block elements are the one range no face draws: they fill
    /// the cell and the whole of a row taller than the font, so that `│` meets
    /// the `│` below it. See [`Renderer::draw_box`].
    pub(crate) fn draw_glyph(&mut self, c: char, x: i32, y: i32, color: Color, cut: Cut) {
        if is_box(c) {
            let cell = (scaled(self.cell_w, cut.pct), scaled(self.line_h, cut.pct));
            return self.draw_box(c, (x, y), cell, color);
        }
        let key = self.glyph_face(self.cut_key(cut), c);
        let y = y + self.lead * i32::from(cut.pct) / 100;
        self.draw_glyph_in(c, x, y, color, key);
    }

    /// [`Renderer::draw_glyph`] with the face already resolved, and the one
    /// place a glyph reaches the canvas.
    ///
    /// Two callers need the split form. `draw_text_frame` places the blit against
    /// the resolved face's *own* ascent, so it asks first and passes the answer
    /// down rather than asking twice; everything else comes through `draw_glyph`.
    ///
    /// **Which face holds the cut is decided by [`Renderer::body_face`], the same
    /// function [`Renderer::face_font`] asks when it is deciding which handle
    /// *measures* the character.** That is not tidiness: the test was once
    /// written out twice, against `(pct, bold, italic)`, and a family added
    /// underneath one copy and not the other set prose in the monospace face
    /// while spacing it in the proportional one — every glyph a Menlo glyph,
    /// stepped by a Charter advance, with a hole after every `m` and no gap at
    /// all between some words. Two copies of "which face is this" is exactly one
    /// copy too many, and there is now one blit as well as one answer.
    ///
    /// The body cuts are fields and everything else is opened on demand, which is
    /// the whole of the three-way shape this used to be spelled out as. The map's
    /// two bounds are enforced here and in [`cached_face`]; see [`Renderer::faces`].
    pub(crate) fn draw_glyph_in(&mut self, c: char, x: i32, y: i32, color: Color, key: FaceKey) {
        if c == ' ' || c == '\t' {
            return;
        }
        if self.carets.noting {
            self.carets.note(Ink::Glyph(c, key), x, y);
        }
        // Asked before the destructure below, because it reads the renderer whole
        // and that borrow has to be finished before the fields are split out.
        let body = self.body_face(key);
        let color = self.tint(color);
        // Split borrows: the cache needs `&mut` on a face while rasterising needs
        // `&` on its font, and blitting needs `&mut canvas`.
        let Renderer {
            body: plain,
            bold,
            faces,
            symbols,
            symbol_paths,
            font_path,
            prose_path,
            ui_path,
            textures,
            canvas,
            ..
        } = self;
        let path = face_file(key, font_path, prose_path.as_deref(), ui_path.as_deref());
        let Some(face) = face_mut(body, plain, bold, faces, path, key) else {
            return;
        };
        // Emptied rather than evicted one by one: there is no access order to
        // evict by without keeping one, and a face that has drawn this many
        // distinct characters is a document whose repertoire is the whole cache
        // anyway. Costs a re-rasterisation of what is on screen, once.
        if body.is_none() && face.glyphs.len() >= MAX_FACE_GLYPHS && !face.glyphs.contains_key(&c) {
            face.glyphs.clear();
        }
        // The face the key names may simply not have this character, and asking
        // is the whole of the terminal-icon fix: SDL_ttf answers a missing glyph
        // with a tofu box rather than with a refusal, so a face that is never
        // asked draws one and nobody downstream can tell. See [`symbol_face`],
        // and [`SYMBOL_CANDIDATES`] for what Claude Code's `⏺` and `⎿` were
        // landing on before there was a chain to fall through to.
        //
        // The ASCII gate is [`substituted`]'s, kept for [`substituted`]'s
        // reason: this runs for every visible character of every frame, and
        // [`Font::has`] is a C call into FreeType's character map. It is sound
        // here on a narrower argument than the one written there — the monospace
        // face is what *every cell of every buffer* is drawn in, so a font
        // without printable ASCII is not a font this editor can be set in at
        // all, and the gate hides nothing that was ever going to be legible.
        let mine = c.is_ascii() || face.font.has(c);
        // A symbol out of another file stands on this face's baseline. Each font
        // puts its own a different way down its line, and set from the same top
        // a bullet floated a fifth of a line above the word after it.
        let ascent = face.font.ascent();
        let size = if key.proportional() { key.point_size } else { symbol_size(key.point_size, face.space) };
        let (y, tex) = if mine {
            (y, face.glyph(textures, c))
        } else {
            match symbol_face(symbols, symbol_paths, size, c) {
                Some(face) => (y + ascent - face.font.ascent(), face.glyph(textures, c)),
                None => (y, None),
            }
        };
        // Nothing anywhere has it, or the upload failed. A blank cell, which is
        // what the whole of this used to be.
        let Some(Glyph { tex, w, h, lean, rise }) = tex else {
            return;
        };
        tex.set_color_mod(color.r, color.g, color.b);
        tex.set_alpha_mod(color.a);
        let _ = canvas.copy(&*tex, None, Rect::new(x - *lean, y - *rise, *w, *h));
        // The key and not only the character, and that is what lets one word
        // shape serve all three faces: a glyph's pixels are a function of the
        // face it came out of, and only the *body* size is implied by the frame
        // seed. Two frames differing only in a heading's scale, or in which
        // family a substituted symbol landed in, would otherwise hash the same
        // and the second would never be presented.
        self.mark([
            TAG_GLYPH ^ u64::from(c),
            pack(x, y),
            pack(i32::from(key.point_size), i32::from(key.style)),
            bits(color),
        ]);
        self.draws += 1;
    }

    /// One word of typeset text in the proportional face `key` names, its top left
    /// at `x`, `y`. Answers how far it moves the pen, [`Face::word_width`].
    pub(crate) fn draw_word(&mut self, word: &str, x: i32, y: i32, color: Color, key: FaceKey) -> f32 {
        if self.carets.noting {
            self.carets.note(Ink::Word(word.into(), key), x, y);
        }
        let held = self.body_face(key);
        let color = self.tint(color);
        // Split borrows, as in [`Renderer::draw_glyph_in`].
        let Renderer { body, bold, faces, font_path, prose_path, ui_path, textures, canvas, .. } = self;
        let path = face_file(key, font_path, prose_path.as_deref(), ui_path.as_deref());
        let Some(face) = face_mut(held, body, bold, faces, path, key) else {
            return 0.0;
        };
        let (space, width) = (face.space.round() as i32, face.word_width(word));
        let Some((tex, w, h)) = face.word(textures, word) else {
            return width;
        };
        tex.set_color_mod(color.r, color.g, color.b);
        tex.set_alpha_mod(color.a);
        // One blank to the left: the texture opens with one, see [`Face::word`].
        let _ = canvas.copy(&*tex, None, Rect::new(x - space, y, *w, *h));
        for part in word.as_bytes().chunks(16) {
            let mut text = [0u8; 16];
            text[..part.len()].copy_from_slice(part);
            let text = u128::from_le_bytes(text);
            self.mark([TAG_RUN, text as u64, (text >> 64) as u64, part.len() as u64]);
        }
        self.mark([
            TAG_RUN,
            pack(x, y),
            pack(i32::from(key.point_size), i32::from(key.style)),
            bits(color),
        ]);
        self.draws += 1;
        width
    }

    /// [`Renderer::draw_weighted`] for a typeset run: draws `s` at `pct` of body
    /// size and answers the x just past it.
    ///
    /// Advances by the *arithmetic* cell width rather than by the face's own,
    /// for the same reason bold does not measure itself: layout is a grid, and a
    /// run that measured itself would put the column its neighbour starts in out
    /// of the renderer's hands. A face opened at 150% of the point size has an
    /// advance within a pixel of 150% of the cell, so the visible effect is
    /// slightly loose or tight tracking on a scaled line — never a wrong column.
    pub(crate) fn draw_run(&mut self, s: &str, x: i32, y: i32, color: Color, cut: Cut) -> i32 {
        let cw = scaled(self.cell_w, cut.pct);
        let mut x = x;
        for c in s.chars() {
            self.draw_glyph(c, x, y, color, cut);
            x += char_cells(c) as i32 * cw;
        }
        x
    }
}

/// FNV-1a's constants, and tags that keep one kind of draw call from colliding
/// with another. A glyph's tag carries the code point in its low bits — every
/// scalar value is below `TAG_GLYPH`, so the xor cannot reach the tag above it.
pub(crate) const FNV_SEED: u64 = 0xcbf2_9ce4_8422_2325;

const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

pub(crate) const TAG_GLYPH: u64 = 1 << 24;

pub(crate) const TAG_FRAME: u64 = 1 << 25;

pub(crate) const TAG_CLEAR: u64 = 1 << 26;

const TAG_FILL: u64 = 1 << 27;

const TAG_CLIP: u64 = 1 << 28;

pub(crate) const TAG_RUN: u64 = 1 << 29;

pub(crate) const TAG_SCENE: u64 = 1 << 30;
/// A film's picture: its serial number stands for the pixels.
pub(crate) const TAG_FILM: u64 = 1 << 31;

pub(crate) const TAG_BLUR: u64 = 1 << 32;
/// One of the shapes chrome is cut from: [`Stamp`].
pub(crate) const TAG_STAMP: u64 = 1 << 33;

pub(crate) const TAG_GROUND: u64 = 1 << 34;

/// Two coordinates in one word, so a draw call is four folds rather than six.
#[inline]
pub(crate) fn pack(a: i32, b: i32) -> u64 {
    (u64::from(a as u32) << 32) | u64::from(b as u32)
}

#[inline]
pub(crate) fn bits(c: Color) -> u64 {
    u64::from(u32::from_be_bytes([c.r, c.g, c.b, c.a]))
}

/// How a glyph's coverage is made to look like the text of a native Mac app:
/// every stroke [`WIDER`] of a pixel wider on each side, and then the partly
/// covered pixels lifted by [`LIFT`], where 1.0 is not at all.
///
/// FreeType hands back the coverage of the bare outline, and so does CoreText
/// with its smoothing off: the two lay down the same ink to within a percent.
/// CoreText as applications use it widens the strokes first, which is why the
/// same font looks thin here without this. It used to be done with a gamma of
/// 1.45 alone. That only brightens the grey pixels at a stroke's edge, so the
/// stroke stays thin and its edge goes hard.
///
/// Fitted against CoreText over thirty glyphs of JetBrains Mono, regular and
/// bold, at 16 to 48 pixels. At 32, which is 16 points on a Retina display, the
/// difference from it went from 0.23 to 0.14 for light text on dark and from 0.18
/// to 0.09 for dark on light.
///
/// ponytail: one pair of numbers for both, though CoreText widens light text more
/// than dark. Telling them apart means a glyph cached per polarity.
const WIDER: f32 = 0.16;
const LIFT: f32 = 1.15;

/// `None` when the font has no glyph for `c` — cached so we don't retry it.
pub(crate) fn glyph_texture(
    textures: &'static TextureCreator<WindowContext>,
    font: &Font,
    c: char,
) -> Option<Glyph> {
    // Render as a one-char *string* rather than via `render_char`: the string
    // path applies the glyph's left bearing for us, so blitting at the cell
    // origin lines up, all but for a glyph that reaches out of its own box.
    // SDL_ttf moves that one in until it fits, and [`Glyph`] says how far.
    let mut buf = [0u8; 4];
    let (tex, w, h) = text_texture(textures, font, c.encode_utf8(&mut buf))?;
    let (lean, rise) = font.overhang(c);
    Some(Glyph { tex, w, h, lean, rise })
}

/// A string rasterised white, for [`glyph_texture`] and for a run of operators.
pub(crate) fn text_texture(
    textures: &'static TextureCreator<WindowContext>,
    font: &Font,
    text: &str,
) -> Option<(Texture<'static>, u32, u32)> {
    let surface = font.white(text)?;
    // A known layout to walk: SDL_ttf picks its own, and the alpha byte is
    // not in the same place in all of them.
    let mut surface = surface.convert_format(PixelFormat::ARGB8888).ok()?;
    widen_strokes(&mut surface);

    let mut tex = textures.create_texture_from_surface(&surface).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    Some((tex, surface.width(), surface.height()))
}

/// Upload an overlay bitmap. `None` records a failure so it is not retried on
/// every frame — the same contract [`glyph_texture`] has for a missing glyph.
///
/// `ABGR8888` is SDL's spelling of *byte order* `R G B A` on a little-endian
/// machine (it is what `SDL_PIXELFORMAT_RGBA32` expands to there), which is the
/// layout `zemacs_latex::Preview` documents. No `widen_strokes`: dvipng already
/// antialiased against the colour it was given, and a gamma meant for a font
/// rasteriser's linear coverage would only smear an equation.
/// The alpha mask a rounded corner is cut with: a white disc of radius `r`,
/// centred in a `2r × 2r` square.
///
/// One texture holds all four corners, because the four corners of a rounded
/// box *are* the four quadrants of one circle — so `fill_rounded` blits four
/// sub-rects of this rather than needing four masks or a rotation the canvas
/// does not offer. White so that `set_color_mod` supplies the colour, exactly as
/// it does for a glyph; the shape lives in the alpha channel alone.
///
/// Coverage is the distance from the centre, clamped across one pixel: a pixel
/// whose centre is a full pixel inside the disc is opaque, one a full pixel
/// outside is clear, and the band between them ramps. Not an exact area
/// integral — the error is a fraction of one pixel on a curve four to eight
/// pixels long — and visibly better than the alternative, which is a staircase.
/// No [`widen_strokes`]: that is tuned for a font rasteriser's stem
/// coverage and would fatten a curve that is already the right weight.
fn corner_texture(
    textures: &'static TextureCreator<WindowContext>,
    r: i32,
) -> Option<Texture<'static>> {
    let side = (r * 2) as u32;
    let mut pixels = corner_mask(r);
    let surface = Surface::from_data(&mut pixels, side, side, side * 4, PixelFormat::ABGR8888).ok()?;
    let mut tex = textures.create_texture_from_surface(&surface).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    Some(tex)
}

/// The pixels of [`corner_texture`], as `RGBA` rows of a `2r × 2r` square.
///
/// Split out from the upload so it can be tested: a mask whose quadrants come
/// out mirrored uploads perfectly happily and draws a panel with four bites
/// taken out of it, which is a bug you can only find by looking at a screen —
/// and only if you happen to have a panel on it.
pub(crate) fn corner_mask(r: i32) -> Vec<u8> {
    let side = (r * 2) as u32;
    let mut pixels = vec![0u8; (side * side * 4) as usize];
    let rf = r as f32;
    for py in 0..side {
        for px in 0..side {
            // Pixel *centres*, which is what puts the disc's edge between
            // samples rather than on one and keeps the ramp symmetric.
            let (dx, dy) = (px as f32 + 0.5 - rf, py as f32 + 0.5 - rf);
            let coverage = (rf - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let i = ((py * side + px) * 4) as usize;
            pixels[i] = 255;
            pixels[i + 1] = 255;
            pixels[i + 2] = 255;
            pixels[i + 3] = (coverage * 255.0).round() as u8;
        }
    }
    pixels
}

fn image_texture(
    textures: &'static TextureCreator<WindowContext>,
    image: &zemacs_core::Image,
) -> Option<Texture<'static>> {
    // `Surface::from_data` borrows, and it wants `&mut` even to read — the copy
    // is one frame's worth of pixels once per image, never per frame.
    let mut pixels = image.rgba.clone();
    let surface = Surface::from_data(
        &mut pixels,
        image.width,
        image.height,
        image.width * 4,
        PixelFormat::ABGR8888,
    )
    .ok()?;
    let mut tex = textures.create_texture_from_surface(&surface).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    Some(tex)
}

/// Drop the textures for bitmaps core no longer holds.
///
/// The counterpart of [`image_texture`], and the whole of the cache's eviction:
/// core owns the pixels, so core owns the answer to "is this id still a thing",
/// and this asks rather than re-deriving it. That is not tidiness. Core keeps a
/// bitmap alive from three separate roots — a buffer's overlays, a buffer's
/// *scene*, and the dashboard's logo — and any retain written here from a
/// narrower reading of "live" would be *stricter* than core's and would throw
/// away a texture whose bitmap is still on screen. The failure is not a crash:
/// the image simply stops being drawn, which is `Editor::prune_images`'s own
/// warning inherited one crate downstream. So there is exactly one predicate,
/// and it is core's.
///
/// Safe to run whenever, because a cache entry is only ever reachable *through*
/// core: every [`Renderer::blit_image`] caller gets its `&Image` out of
/// `editor.image`, so an id core has dropped can no longer be drawn and its
/// texture is unreachable VRAM. Once a frame is soon enough — a texture outlives
/// its bitmap by at most one frame — and a hash lookup per cached image against
/// a frame that is already uploading and blitting them does not show up.
pub(crate) fn evict_images(cache: &mut HashMap<ImageId, Option<Texture<'static>>>, editor: &Editor) {
    cache.retain(|id, _| editor.has_image(*id));
}

/// Finish a glyph's coverage as [`WIDER`] and [`LIFT`] say.
///
/// Once per texture, on the way into its cache, so this costs nothing per frame.
fn widen_strokes(surface: &mut Surface) {
    static CURVE: OnceLock<[u8; 256]> = OnceLock::new();
    // A table beats a `powf` per pixel, and a glyph is thousands of them.
    let curve = CURVE.get_or_init(|| std::array::from_fn(|i| ((i as f32 / 255.0).powf(1.0 / LIFT) * 255.0).round() as u8));
    let (width, pitch) = (surface.width() as usize, surface.pitch() as usize);
    let _ = surface.with_lock_mut(|pixels: &mut [u8]| {
        for row in pixels.chunks_exact_mut(pitch) {
            widen(&mut row[..width * 4], curve);
        }
    });
}

/// One row of pixels, whose alpha is the last byte of each four: `ARGB8888` is
/// little-endian in memory.
pub(crate) fn widen(row: &mut [u8], curve: &[u8; 256]) {
    let mut left = 0.0;
    for x in (3..row.len()).step_by(4) {
        let here = f32::from(row[x]);
        // The next pixel still has the coverage it came with; the one before has
        // been written over, so that one is carried.
        let right = row.get(x + 4).map_or(0.0, |a| f32::from(*a));
        row[x] = curve[(here + WIDER * (left + right)).min(255.0).round() as usize];
        left = here;
    }
}
