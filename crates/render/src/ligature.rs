//! Programming ligatures: `!=`, `->` and `<!--` drawn the way the font draws
//! them together rather than one character at a time.
//!
//! The grid stays the grid. A run of `n` operators covers exactly the `n` cells
//! its characters always had, so wrapping, the cursor, clicks and the selection
//! know nothing about any of this: it is a different texture over the same
//! cells, and turning `Settings::ligatures` off changes pixels and no numbers.
//!
//! Only the document comes through here. Terminals, the modeline, popups and
//! scenes draw character by character: a terminal's child has laid its own
//! cells out, and the rest are labels rather than code.
//!
//! ponytail: operators only, so a font that also joins letters (`www`, `fi`,
//! the `x` in `0xFF`) draws those apart. Widening it is [`is_operator`] plus a
//! cache that can hold words, which is most of a shaped-text renderer.

use super::*;

/// The longest run drawn as one string, in cells. Past it is a rule or a row of
/// boxes rather than an operator, and it is drawn character by character
/// instead of in pieces, because a font asked for sixteen `=` and then two
/// draws the two as an equality sign on the end of the rule.
pub(crate) const MAX_RUN: usize = 16;

/// Run textures one [`Face`] will cache, emptied rather than evicted on
/// [`MAX_FACE_GLYPHS`]'s terms. This one holds for the body face too: what it
/// bounds is distinct *strings*, which a document has no natural end of, where
/// its characters are an alphabet. Far more than one screen of code shows at
/// once, so a redraw does not empty the cache it is drawing from.
pub(crate) const MAX_FACE_RUNS: usize = 512;

/// The characters a font joins. ASCII punctuation, less the four no coding font
/// has a ligature for and code is full of: leaving `",` and `')` out is what
/// keeps the cache to operators rather than to every way a call can end.
fn is_operator(c: char) -> bool {
    c.is_ascii_punctuation() && !matches!(c, '"' | '\'' | ',' | '`')
}

/// The operators that start at column `at` of a row: the column just past the
/// last of them, and whether they may be drawn as one.
///
/// Not when a caret is among them. You are then editing these characters, and
/// one glyph standing for three of them cannot show which one you are on. The
/// *whole* group comes apart rather than splitting at the caret, or `!==` would
/// turn into `!` and an equality sign as the cursor went over it. A bar caret
/// is on the boundary to the left of its column, so one in front of the first
/// operator is beside the group and leaves it joined, as one after the last is.
pub(crate) fn operators(
    row: &[(char, usize)],
    at: usize,
    block: bool,
    caret_at: impl Fn(usize) -> bool,
) -> (usize, bool) {
    let n = row[at..].iter().take_while(|cell| is_operator(cell.0)).count();
    let end = at + n;
    let join = (2..=MAX_RUN).contains(&n) && !(at + usize::from(!block)..end).any(caret_at);
    (end, join)
}

/// The operators of one row of the document, gathered as the draw loop reaches
/// them and handed back a run at a time.
///
/// Gathered rather than looked ahead to, because a cell's colour and cut come
/// out of a walk along the highlight spans that only goes forwards. It is a
/// buffer on the stack, so a row with nothing to join allocates nothing.
#[derive(Default)]
pub(crate) struct Operators {
    /// The group being walked: what [`operators`] said about it, and the column
    /// the loop is on.
    end: usize,
    join: bool,
    col: usize,
    /// Characters not handed back yet, and where and in what they are drawn.
    text: [u8; MAX_RUN],
    len: usize,
    x: i32,
    ink: Option<(Color, Cut)>,
}

impl Operators {
    /// Whether the cell at `col` is drawn with its neighbours, and so belongs in
    /// [`Operators::gather`]. Asked of every cell, in order.
    pub(crate) fn hold(
        &mut self,
        row: &[(char, usize)],
        col: usize,
        block: bool,
        caret_at: impl Fn(usize) -> bool,
    ) -> bool {
        if col >= self.end {
            (self.end, self.join) = operators(row, col, block, caret_at);
        }
        self.col = col;
        self.join && col < self.end
    }

    /// Take one held cell, and give `draw` every run it completes: the one
    /// before it when the colour or the cut changes here, because a texture has
    /// one of each, and the one it ends when it is the last of its group.
    pub(crate) fn gather(
        &mut self,
        c: char,
        x: i32,
        ink: (Color, Cut),
        mut draw: impl FnMut(&str, i32, (Color, Cut)),
    ) {
        if self.ink != Some(ink) {
            self.finish(&mut draw);
        }
        if self.len == 0 {
            (self.x, self.ink) = (x, Some(ink));
        }
        self.text[self.len] = c as u8;
        self.len += 1;
        if self.col + 1 == self.end {
            self.finish(&mut draw);
        }
    }

    fn finish(&mut self, draw: &mut impl FnMut(&str, i32, (Color, Cut))) {
        let text = std::str::from_utf8(&self.text[..self.len]).unwrap_or_default();
        if let (false, Some(ink)) = (text.is_empty(), self.ink) {
            draw(text, self.x, ink);
        }
        self.len = 0;
    }
}

impl Renderer {
    /// One run of operators, its first cell at `x` and its cells `cw` apart: as
    /// the font joins them, or as [`Renderer::draw_glyph`] draws them when it
    /// does not.
    ///
    /// The texture is stretched from the face's own advance to `cw`. They are
    /// the same number at the body size, where this is an exact copy; a scaled
    /// line or a zoomed pane rounds the cell and the font separately and can
    /// land a pixel apart, which over a run is a pixel per character. Stretching
    /// puts that error inside the glyph instead of in the column after it.
    pub(crate) fn draw_operators(&mut self, run: &str, x: i32, y: i32, cw: i32, (color, cut): (Color, Cut)) {
        let key = self.cut_key(cut);
        let held = self.body_face(key);
        let lead = self.lead * i32::from(cut.pct) / 100;
        let ink = self.tint(color);
        // Split borrows, as in `draw_glyph_in`.
        let Renderer { body, bold, faces, font_path, prose_path, ui_path, textures, canvas, carets, .. } = self;
        let path = face_file(key, font_path, prose_path.as_deref(), ui_path.as_deref());
        let joined = match face_mut(held, body, bold, faces, path, key) {
            Some(face) if run.len() > 1 => {
                let advance = face.advance;
                face.run(textures, run).map(|t| (t, advance))
            }
            _ => None,
        };
        let Some(((tex, w, h), advance)) = joined else {
            for (i, c) in run.chars().enumerate() {
                self.draw_glyph(c, x + i as i32 * cw, y, color, cut);
            }
            return;
        };
        tex.set_color_mod(ink.r, ink.g, ink.b);
        tex.set_alpha_mod(ink.a);
        // One cell to the left: the texture opens with a blank, see `run_texture`.
        let w = *w as i32 * cw / advance;
        let _ = canvas.copy(&*tex, None, Rect::new(x - cw, y + lead, w as u32, *h));
        if carets.noting {
            carets.note(crate::cursor::Ink::Run(run.into(), cw, cut), x, y);
        }
        // The characters whole, and the cell as well as what a glyph folds in:
        // it is the one thing here that decides pixels and is not in the others.
        let mut text = [0u8; MAX_RUN];
        text[..run.len()].copy_from_slice(run.as_bytes());
        let text = u128::from_le_bytes(text);
        self.mark([TAG_RUN, text as u64, (text >> 64) as u64, cw as u64]);
        self.mark([
            TAG_RUN,
            pack(x, y),
            pack(i32::from(key.point_size), i32::from(key.style)),
            bits(ink),
        ]);
        self.draws += 1;
    }
}

/// What a font with ligatures has at least one of. Every font that joins
/// operators joins an arrow or a comparison, so the common ones stand for all.
const PROBES: [&str; 12] = ["->", "=>", "!=", "==", "===", ">=", "::", "//", "&&", "||", "|>", "<!--"];

impl Face {
    /// Whether the font joins operators at all, asked of the body face once, so
    /// that one without ligatures is not looked at a run at a time for nothing.
    /// On first use rather than in `open_face`: it is a millisecond when the
    /// answer is no, and most faces are never asked.
    pub(crate) fn ligates(&self) -> bool {
        *self.ligates.get_or_init(|| PROBES.iter().any(|run| joins(&self.font, run)))
    }

    /// The texture for a run the font joins, made on first sighting. `None` is a
    /// run it draws as its characters, `();` in most of them, cached like any
    /// other answer.
    fn run(
        &mut self,
        textures: &'static TextureCreator<WindowContext>,
        run: &str,
    ) -> Option<&mut (Texture<'static>, u32, u32)> {
        let font = &self.font;
        bounded(&mut self.runs, MAX_FACE_RUNS, run, || run_texture(textures, font, run)).as_mut()
    }
}

/// The entry for `run`, made if it is missing, in a cache that never holds more
/// than `most`.
pub(crate) fn bounded<'a, V>(
    cache: &'a mut HashMap<Box<str>, V>,
    most: usize,
    run: &str,
    make: impl FnOnce() -> V,
) -> &'a mut V {
    if !cache.contains_key(run) {
        if cache.len() >= most {
            cache.clear();
        }
        cache.insert(run.into(), make());
    }
    cache.get_mut(run).expect("inserted above")
}

/// `run` as one texture, or `None` when the font does nothing with it.
///
/// Rendered behind a blank. SDL_ttf moves a whole string right by however far
/// its first glyph leans out to the left, which is a couple of pixels on an
/// italic `/`: harmless to that one character, and everything after it off its
/// column in a run. A blank leans nowhere, so the run starts one advance in.
fn run_texture(
    textures: &'static TextureCreator<WindowContext>,
    font: &Font,
    run: &str,
) -> Option<(Texture<'static>, u32, u32)> {
    if !joins(font, run) {
        return None;
    }
    text_texture(textures, font, &format!(" {run}"))
}

/// Whether the font draws `run` differently from its characters one by one.
///
/// Asked of the *glyphs* it picks and not of the pixels. Drawing both ways and
/// comparing says yes to fonts with no ligatures at all, since a `#` whose ink
/// leans a pixel out of its cell is cut there on its own and not beside
/// another; and "a font without ligatures looks exactly as it did" is the one
/// promise this must not nearly keep.
pub(crate) fn joins(font: &Font, run: &str) -> bool {
    let mut buf = [0u8; 4];
    let apart: Vec<u32> = run.chars().flat_map(|c| shaped(font, c.encode_utf8(&mut buf))).collect();
    shaped(font, run) != apart
}

/// The glyphs SDL_ttf draws `text` with, by index in the font.
fn shaped(font: &Font, text: &str) -> Vec<u32> {
    use sdl3::ttf::sys::{TTF_CreateText, TTF_DestroyText, TTF_UpdateText};
    // SAFETY: the font outlives the call, and SDL_ttf copies the text. A text
    // object needs no engine to be laid out, only to be drawn. `ops` is
    // `num_ops` long once `TTF_UpdateText` has answered true, and freed by
    // `TTF_DestroyText`, after the indices are copied out. Every operation is a
    // glyph copy: the other kind is an underline or a strikethrough, which are
    // styles `open_face` never sets.
    unsafe {
        let laid = TTF_CreateText(std::ptr::null_mut(), font.raw(), text.as_ptr().cast(), text.len());
        if laid.is_null() {
            return Vec::new();
        }
        let mut glyphs = Vec::new();
        if TTF_UpdateText(laid) {
            let data = &*(*laid).internal;
            glyphs.extend((0..data.num_ops as usize).map(|i| (*data.ops.add(i)).copy.glyph_index));
        }
        TTF_DestroyText(laid);
        glyphs
    }
}
