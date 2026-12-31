//! The window and the frame loop: opening the window, [`Renderer::sync`] with
//! the settings, [`Renderer::render`], presenting or saving the frame, and
//! whether anything changed since the last one.

use super::*;
use std::sync::Arc;
use zemacs_core::frame::{Button, BUTTONS};

impl Renderer {
    /// The SDL render backend actually in use — `"metal"` on macOS, `"opengl"`
    /// or `"vulkan"` elsewhere.
    ///
    /// SDL3 has no "ask for acceleration" flag to check the result of: it picks
    /// the best driver it has and falls back to `"software"` only when there is
    /// nothing else. So this went from confirming a request to reporting what
    /// happened, which is the only thing it was ever read for.
    pub fn backend(&self) -> String {
        self.canvas.renderer_name.clone()
    }

    /// `sdl` is created (and the event pump owned) by the app.
    pub fn new(sdl: &sdl3::Sdl, title: &str, width: u32, height: u32) -> anyhow::Result<Self> {
        Self::open(sdl, title, width, height, false)
    }

    /// [`Renderer::new`], optionally with the window not yet on screen. A
    /// restart into a new build opens its windows hidden and shows them once
    /// the session is back and drawn, so what appears is the editor you left
    /// rather than a dashboard that turns into it.
    pub fn open(
        sdl: &sdl3::Sdl,
        title: &str,
        width: u32,
        height: u32,
        hidden: bool,
    ) -> anyhow::Result<Self> {
        let video = sdl.video().map_err(|e| anyhow::anyhow!("SDL video init: {e}"))?;
        let mut builder = video.window(title, width, height);
        builder.position_centered().resizable().high_pixel_density();
        if hidden {
            builder.hidden();
        }
        let window = builder.build()?;
        // `into_canvas` in SDL3 is infallible-by-panic; the fallible spelling is
        // what keeps the `?` this function is built on.
        let mut canvas = sdl3::render::create_renderer(window, None)?;
        // **Vsync is off by default in SDL3** and is no longer part of creating
        // the renderer. Without this the editor spins at unbounded frame rate
        // and `present` stops pacing the loop — see the note on `present`, which
        // is only true because of this line.
        if !unsafe { sdl3::sys::render::SDL_SetRenderVSync(canvas.raw(), 1) } {
            // Not fatal: a display or driver that refuses vsync still draws.
            // The loop's own timeout keeps it from becoming a busy spin.
            eprintln!("zemacs: vsync unavailable, falling back to the frame timer");
        }
        canvas.set_blend_mode(BlendMode::Blend);

        let textures: &'static TextureCreator<WindowContext> =
            Box::leak(Box::new(canvas.texture_creator()));

        let font_path = find_font()?;
        let prose_path = find_prose_font()?;
        let symbol_paths = find_symbol_fonts();
        // Matches `Settings::default().font_size`; `sync` fixes it up on frame one.
        let density = dpi_scale(&canvas);
        let point_size = scale_point_size(18.0, density);
        let body = open_face(&font_path, FaceKey::body(point_size, false))?;
        let bold = open_face(&font_path, FaceKey::body(point_size, true))?;
        let (cell_w, line_h) = metrics(&body.font);

        let ascent = body.font.ascent();

        Ok(Self {
            canvas,
            textures,
            body,
            bold,
            faces: HashMap::new(),
            symbols: HashMap::new(),
            images: HashMap::new(),
            corners: HashMap::new(),
            boxes: HashMap::new(),
            icons: HashMap::new(),
            scenes: None,
            font_path,
            prose_path,
            ui_path: find_ui_font(),
            look: zemacs_core::Look::default(),
            density,
            shade: Color::RGB(0, 0, 0),
            glow: Color::RGB(255, 255, 255),
            alpha: 1.0,
            motions: Motions::new(),
            blurs: HashMap::new(),
            pieces: HashMap::new(),
            grounds: Default::default(),
            sheet: Area { x: 0, y: 0, w: 0, h: 0 },
            carets: Default::default(),
            bars: Default::default(),
            symbol_paths,
            point_size,
            drawn: FNV_SEED,
            shown: None, // nothing on screen yet, so frame one always presents
            draws: 0,
            cell_w,
            line_h,
            stage: None,
            line_pct: 100,
            lead: 0,
            ascent,
            caret: None,
            slides: HashMap::new(),
            films: HashMap::new(),
            pictures: Vec::new(),
            placed: Vec::new(),
        })
    }

    /// Re-open the font when `settings.font_size` or `settings.font_path`
    /// changes, or the window moves to a display with a different scale factor.
    /// Resizes need no work: the canvas tracks the window, so this is a no-op
    /// for them.
    ///
    /// A font that will not open leaves the one on screen alone and reports the
    /// path, rather than propagating: `sync` runs at the top of every frame, so
    /// returning `Err` here would take the editor down over a typo in a picker.
    /// Refusing in place is also what makes the font preview safe to hold a key
    /// down through — a file in one of the font directories that SDL_ttf cannot
    /// parse is a candidate you scroll past, not the end of the session.
    pub fn sync(&mut self, editor: &Editor) -> anyhow::Result<()> {
        let set = &editor.settings;
        self.density = dpi_scale(&self.canvas);
        self.shade = rgb(mix(set.background, [0.0; 3], 0.85));
        self.glow = rgb(accent(editor));
        (self.grounds.bg, self.grounds.fg) = (set.background, set.foreground);
        self.grounds.accent = accent(editor);
        let want = scale_point_size(set.font_size * set.look.font_scale as f32 / 100.0, self.density);
        let prose = match &set.prose_path {
            Some(p) => Some(PathBuf::from(p)),
            None => find_prose_font()?,
        };
        let ui = match set.look.ui_face {
            zemacs_core::look::UiFace::Mono => None,
            zemacs_core::look::UiFace::Serif => prose.clone(),
            zemacs_core::look::UiFace::Sans => set.ui_path.as_ref().map(PathBuf::from).or_else(find_ui_font),
        };
        // These two are only ever in the map, so letting go of what is in it is all
        // a change of either takes.
        if (&prose, &ui, set.look.ui_size) != (&self.prose_path, &self.ui_path, self.look.ui_size) {
            (self.prose_path, self.ui_path) = (prose, ui);
            self.faces.clear();
            self.scenes = None;
        }
        self.look = set.look;
        let path = match editor.settings.font_path.as_deref() {
            Some(p) => PathBuf::from(p),
            None => find_font()?,
        };
        let pct = (editor.settings.line_spacing + self.look.leading()).clamp(85, 230);
        if want == self.point_size && path == self.font_path && pct == self.line_pct {
            return Ok(());
        }
        // Both faces before either is installed: a family with a regular but no
        // bold would otherwise leave the two fields set from different fonts.
        let opened = open_face(&path, FaceKey::body(want, false))
            .and_then(|body| Ok((body, open_face(&path, FaceKey::body(want, true))?)));
        let (body, bold) = match opened {
            Ok(pair) => pair,
            Err(e) => {
                // Remembered as the current path anyway, so this complains once
                // rather than on all sixty frames a second.
                self.font_path = path.clone();
                eprintln!("zemacs: cannot open font {}: {e}", path.display());
                return Ok(());
            }
        };
        // Replaced whole rather than re-opened and then emptied: a `Face` is a
        // font *and* the textures rasterised out of it, so handing the field a
        // new one is what throws the stale glyphs away. That is the invariant
        // written on [`Face`], spent here.
        self.body = body;
        self.bold = bold;
        self.font_path = path;
        self.point_size = want;
        // The scaled faces are stale doubly: their *point sizes* were derived
        // from the old one, so both the fonts and their glyphs are wrong. A
        // family change invalidates them for the plainer reason.
        self.faces.clear();
        // The symbol chain goes with them, and only for the first of those two
        // reasons: the *files* are unaffected by which font the editor is set
        // in, but every face in here is open at a point size derived from the
        // old body size, and a glyph rasterised at it is the wrong number of
        // pixels. This is also what keeps the map's bound honest — see the
        // field, whose "between two clears" is this line.
        self.symbols.clear();
        let (cell_w, natural) = metrics(&self.body.font);
        self.cell_w = cell_w;
        // The row grows and most glyphs do not, which is what centres text in
        // it. Box drawing and block elements are the exception, made for the row
        // in `draw_box`: otherwise a TUI's borders stop joining past 100 and
        // every frame in a terminal looks dashed.
        self.line_pct = pct;
        self.line_h = (natural * pct / 100).max(1);
        // Less than nothing in a compact look, whose rows are shorter than the
        // font asks for: the text stays in the middle of them.
        self.lead = (self.line_h - natural) / 2;
        self.ascent = self.body.font.ascent() + self.lead;
        // Images are rasterised to match the *text*, so a font change makes
        // every one of them the wrong size — but they are core's, produced by
        // whoever asked for them, so this only drops the uploads. The next
        // preview renders at the new size and the stale entries are unreachable.
        self.images.clear();
        self.icons.clear();
        Ok(())
    }

    /// This frame's window, for the one thing SDL3 made per-window that the app
    /// still decides: text input. Handing the window out beats handing the
    /// *policy* in — the app knows which mode is current, and this crate would
    /// have to be told about modes to do it here.
    pub fn window(&self) -> &sdl3::video::Window {
        self.canvas.window()
    }

    /// The window to move, size or show — what a restart puts back.
    pub fn window_mut(&mut self) -> &mut sdl3::video::Window {
        self.canvas.window_mut()
    }

    /// This window's SDL id, so the app can route events to the right frame.
    pub fn window_id(&self) -> u32 {
        self.canvas.window().id()
    }

    /// The `NSWindow`, for what only AppKit can do with one, which is to drag a
    /// file out of it. Null where there is none: another system, or the dummy
    /// driver under `--control`.
    pub fn native_window(&self) -> *mut std::ffi::c_void {
        use sdl3::sys::{properties::SDL_GetPointerProperty, video::*};
        // Safe for as long as the window lives, which is as long as `self` does.
        unsafe {
            let known = SDL_GetWindowProperties(self.canvas.window().raw());
            SDL_GetPointerProperty(known, SDL_PROP_WINDOW_COCOA_WINDOW_POINTER, std::ptr::null_mut())
        }
    }

    /// Name the OS window: the dock, the Window menu, ⌘`. Called every frame,
    /// so it goes through to the window server only when the name changes.
    pub fn set_title(&mut self, title: &str) {
        if self.canvas.window().title() != title {
            let _ = self.canvas.window_mut().set_title(title);
        }
    }

    /// The rectangle the window tree is laid out in — exactly what gets handed
    /// to [`zemacs_core::Frame::panes`], and what the app hit-tests dividers
    /// against. The whole drawable: every pane carries its own modeline, so
    /// nothing is reserved at frame level.
    pub fn content_area(&self) -> zemacs_core::Rect {
        // `output_size` only fails on a dead renderer, which is not something a
        // hit test can do anything about — an empty area yields no panes.
        let (w, h) = self.canvas.output_size().unwrap_or((0, 0));
        zemacs_core::Rect::new(0, 0, w as i32, h as i32)
    }

    /// An SDL mouse position (logical window coordinates) in the pixel space
    /// [`Renderer::content_area`] and the panes use.
    ///
    /// The canvas is `allow_highdpi`, so on a Retina display the drawable is
    /// twice the window and the two spaces are a factor of two apart. Skipping
    /// this puts every divider grab and pane click in the wrong half of the
    /// window.
    pub fn to_pixels(&self, x: i32, y: i32) -> (i32, i32) {
        scale_point(dpi_scale(&self.canvas), x, y)
    }

    /// Draw frame `frame_index` of the editor. Writes `viewport_lines` and
    /// `wrap_cols` back — per window, and on the editor from the focused pane —
    /// because only the renderer knows how many lines actually fit or how many
    /// cells a line has before it wraps, and core needs both: one to clamp
    /// scrolling, the other so `j` and `k` can move by visual line.
    ///
    /// The app calls `Editor::sync_focused_window` first, so every window's
    /// `cursor`/`scroll` is live and no pane needs a special case.
    ///
    /// `terminals` is one live grid per terminal buffer on screen, and it is a
    /// *list* for the reason this used to be a single `Option<&Screen>` and
    /// should not have been: a terminal's colour is in the grid and not in the
    /// buffer text, so a pane given no grid falls through to the text path and
    /// draws the flattening — which is the same characters with every attribute
    /// already thrown away. One grid meant only the session with the keyboard
    /// had one, so a terminal beside the file you were editing, or either half
    /// of a two-terminal split, quietly turned grey.
    ///
    /// `films` is the picture each film is at, by the film's id, on the same terms.
    ///
    /// Drawing only — [`Renderer::present`] puts it on screen. They are separate
    /// because the canvas is vsynced, so `present` parks the thread for most of
    /// a frame, and the editor lock must not be held across that or every Lisp
    /// primitive would queue behind the display.
    pub fn render(
        &mut self,
        editor: &mut Editor,
        frame_index: usize,
        terminals: &[(BufferId, Screen)],
        films: Vec<(u64, Arc<zemacs_video::Frame>)>,
    ) -> anyhow::Result<()> {
        self.sync(editor)?; // cheap no-op; makes an app-side `sync` call optional
        // Before anything is drawn, and after `sync` has had its say about a font
        // change: a preview core has finished with must not keep its pixels in
        // VRAM for the rest of the session. See [`evict_images`].
        evict_images(&mut self.images, editor);
        self.pictures = films;
        self.placed.clear();
        // Start this frame's digest from the two things that move *every* glyph
        // rather than one of them: the size the font is open at, and the size of
        // the canvas they land on. A resize that happens to leave the same
        // characters at the same coordinates is otherwise indistinguishable.
        let (out_w, out_h) = self.canvas.output_size().unwrap_or((0, 0));
        self.drawn = FNV_SEED;
        self.draws = 0;
        self.motions.begin(std::time::Instant::now());
        self.bars.begin();
        self.open_ui_faces();
        // Per frame, not per session: a caret from the frame before is a caret
        // for a scroll position and a window layout that no longer exist.
        self.caret = None;
        self.mark([
            TAG_FRAME,
            pack(out_w as i32, out_h as i32),
            u64::from(self.point_size),
            frame_index as u64,
        ]);
        // The one thing core cannot work out for itself: how big the em really
        // is once the display's scale factor is in. Parked here rather than
        // asked for, exactly as `viewport_lines` is, and read by the LaTeX
        // primitive so a preview is the size of the text it sits in.
        //
        // The focused window's only: two windows on displays of different
        // scale would otherwise trade the value every frame. And a *change* is
        // said to Lisp, because a preview is rasterised at the em it was made
        // at and stays that size — made before the first frame (at the unscaled
        // default, half height on Retina), or before a zoom, it was wrong until
        // the cursor walked into it. `org-latex.lisp' re-typesets on this.
        if frame_index == editor.focus_frame {
            let px = f32::from(self.point_size);
            if px != editor.font_px {
                editor.font_px = px;
                editor.pending_hooks.push("em-changed-hook".into());
            }
        }

        let area = area_of(self.content_area());
        let status_h = modeline_h(self.line_h, &editor.settings);
        let rim = self.rim(&editor.settings);
        let focused = frame_index == editor.focus_frame;

        let bg = editor.settings.background;
        self.canvas.set_draw_color(rgb(bg));
        self.canvas.clear();
        self.mark([TAG_CLEAR, 0, 0, bits(rgb(bg))]);
        self.draws += 1;

        // Layout once, then two passes: the first needs `&mut editor` to park
        // the row counts, the second only `&`.
        let title_h = self.line_h + 2 * PADV;
        let Some(frame) = editor.frames.get_mut(frame_index) else {
            return Ok(());
        };
        frame.title_h = title_h;
        frame.area = area_rect(area);
        let current = frame.current;
        let panes = frame.panes(area_rect(area));
        let dividers = frame.dividers(area_rect(area));

        for p in &panes {
            let pane = area_of(p.rect);
            // This pane's own body size. A window's `zoom` multiplies the
            // editor's font size for *this* pane and no other, so the cell and
            // the row below are the units this window works in — and every
            // number handed back to core has to be in them, or `j` and the
            // click map would answer for a pane nobody is looking at.
            //
            // 100 for every unzoomed window, where `scaled` is the identity and
            // all of this is exactly what it was.
            let zoom = editor.frames[frame_index]
                .window(p.window)
                .map_or(100, |w| w.zoom.max(100));
            let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
            let rows = doc_lines(pane, rim, line_h);
            // Wrapping breaks the one-row-per-line assumption this used to be a
            // division by, so the lines have to be laid out to be counted.
            let laid_out = editor.frames[frame_index]
                .window(p.window)
                .map(|w| (w.buffer, (w.view.scroll, w.view.scroll_row)))
                .and_then(|(id, scroll)| {
                    let buf = editor.buffer_by_id(id)?;
                    let set = &editor.settings;
                    let doc = doc_rect(pane, rim, measure_px(buf, set, cell_w));
                    let text_w = doc.w - gutter_w(buf, set, cell_w);
                    let cols = visible_cols(text_w, cell_w);
                    // The same `Metrics` the draw pass builds for this pane, so
                    // the count and the drawing spend rows on the same lines.
                    let m = Metrics { editor, cell_w, line_h, ascent: self.ascent };
                    // Everything core needs to count rows the way this pane
                    // spends them — see `zemacs_core::rows`.
                    let measured = Pane { rows, text_w, cell_w, line_h, ascent: self.ascent };
                    Some((visible_lines(m, buf, scroll, rows, text_w, set), cols, measured))
                });
            // `cols` goes back too, and it is not decoration: `j` and `k` move
            // by *visual* line, and where a visual line breaks is this number.
            // Core has no other way to learn it — the width of a cell is a font
            // fact and the gutter's width is a layout one.
            //
            // ponytail: it is the *body* line's column count. A line an overlay
            // has scaled or given a prefix to breaks earlier than this says, so
            // `j` over a wrapped heading steps by the wrong visual line. Ceiling:
            // a heading long enough to wrap, which a heading rarely is. Upgrade
            // path is the one core already needs for the same reason — see the
            // note on `visible_lines` in the draw loop — handing core the overlay
            // list so it can lay a line out the way the renderer does.
            let (lines, cols, measured) = laid_out.unwrap_or((rows, 0, Pane::default()));
            if let Some(w) = editor.frames[frame_index].window_mut(p.window) {
                w.view.pane = measured;
                w.view.viewport_lines = lines;
                w.view.wrap_cols = cols;
            }
            // Core clamps scrolling against this one, and it belongs to
            // whichever window is being typed into.
            if focused && p.window == current {
                // Said out loud, because a numbered equation is typeset at the
                // width of the text and its number is at the end of that.
                if editor.view.pane.text_w != measured.text_w {
                    editor.pending_hooks.push("text-width-changed-hook".into());
                }
                editor.view.pane = measured;
                editor.view.viewport_lines = lines;
                editor.view.wrap_cols = cols;
                // The box `scene_viewport` lays a scene out in, for the same pane.
                let doc = doc_rect(pane, rim, 0);
                editor.viewport_px = (doc.w, doc.h);
                editor.viewport_cols = visible_cols(doc.w, self.cell_w);
            }
        }

        let editor = &*editor;
        let mut slides = std::mem::take(&mut self.slides);
        let frame = &editor.frames[frame_index];
        let (floating, tiled): (Vec<_>, Vec<_>) = panes.iter().partition(|p| frame.is_floating(p.window));
        for p in &tiled {
            self.draw_pane(editor, frame, p, terminals, status_h, focused, &mut slides);
        }

        let div_c = rgb(divider_shade(editor));
        for d in &dividers {
            // A hairline down the middle of the strip rather than the strip
            // itself: `d.rect` is sized to be *grabbed*, and a seam that wide
            // reads as a second bar beside the modeline.
            let r = area_of(d.rect);
            if r.w < r.h {
                self.fill(r.x + r.w / 2, r.y, 1, r.h, div_c);
            } else {
                self.fill(r.x, r.y + r.h / 2, r.w, 1, div_c);
            }
        }

        // Over the seams and lowest first, each with the whole of its own ground:
        // a pane paints only its text, and what is under a float must not show
        // through it.
        for p in &floating {
            let Some(f) = frame.floats.iter().find(|f| f.window == p.window) else { continue };
            let r = frame.float_rect(f, area_rect(area));
            self.draw_float(editor, frame, r, p, focused);
            self.draw_pane(editor, frame, p, terminals, status_h, focused, &mut slides);
            self.stroke(r.x, r.y, r.w, r.h, self.float_edge(editor, focused && p.window == current));
        }
        // Where the one in hand would go.
        if let Some((_, r)) = frame.docking {
            let c = rgb(accent(editor));
            self.fill(r.x, r.y, r.w, r.h, Color::RGBA(c.r, c.g, c.b, 56));
            for i in 0..2 {
                self.stroke(r.x + i, r.y + i, r.w - 2 * i, r.h - 2 * i, c);
            }
        }

        // Ace labels: one big letter per pane, drawn over everything so it is
        // readable whatever is underneath. Only on the focused frame, since
        // that is the one whose next keystroke will pick.
        if focused {
            if let Some(labels) = &editor.ace {
                let bg = rgb(editor.theme.color(HlKind::Keyword, editor.settings.foreground));
                let fg = rgb(editor.settings.background);
                for pane in &panes {
                    let Some((label, _)) = labels.iter().find(|(_, id)| *id == pane.window) else {
                        continue;
                    };
                    let r = area_of(pane.rect);
                    let (w, h) = (self.cell_w * 3, self.line_h + PADV * 2);
                    let (x, y) = (r.x + r.w / 2 - w / 2, r.y + r.h / 2 - h / 2);
                    self.fill(x, y, w, h, bg);
                    self.draw_str(
                        &label.to_string(),
                        x + self.cell_w,
                        y + PADV,
                        fg,
                    );
                }
            }
        }

        // The prompt and its popup belong to the editor, not to a pane, so they
        // are drawn once over everything — and only on the frame that owns the
        // keyboard, or every open frame would show the same M-x box.
        if focused {
            // Under everything else here: it is the one surface that stays up
            // while you work, so whatever you summon next lands on top of it.
            self.draw_notice(editor, area.w, area.h, status_h);
            self.draw_which_key(editor, area.w, area.h, status_h);
            self.draw_transient(editor, area.w, area.h, status_h);
            // corfu, between the two: over the document (it floats), under the
            // minibuffer's box (which is modal and dims everything anyway).
            self.draw_completion_at_point(editor, area.w, area.h, status_h);
            self.draw_completion(editor, area.w, area.h, status_h);
            // Last, and therefore on top of all of them: a menu the pointer
            // opened is the most recent thing you asked for.
            self.draw_context_menu(editor, area.w, area.h);
        }
        // ...and the hover box is outside that block, because it is the one
        // surface here that belongs to a frame the keyboard is *not* in: pointing
        // at a window does not focus it, so a mark hovered in a second frame has
        // to draw in that second frame. `Tooltip::frame` is what says which.
        self.draw_tooltip(editor, frame_index, area.w, area.h);

        self.motions.end();
        self.bars.end();
        let placed = &self.placed;
        self.films.retain(|id, _| placed.iter().any(|p| p.film == *id));
        Ok(())
    }

    /// One window's contents and its modeline, inside its own rectangle.
    #[allow(clippy::too_many_arguments)]
    fn draw_pane(
        &mut self,
        editor: &Editor,
        frame: &zemacs_core::frame::Frame,
        p: &zemacs_core::frame::Pane,
        terminals: &[(BufferId, Screen)],
        status_h: i32,
        focused: bool,
        slides: &mut HashMap<zemacs_core::frame::WindowId, slide::Slide>,
    ) {
        let pane = area_of(p.rect);
        if pane.w <= 0 || pane.h <= 0 {
            return; // a frame dragged to nothing; SDL dislikes empty clips
        }
        let Some(win) = frame.window(p.window) else {
            return;
        };
        let Some(buf) = editor.buffer_by_id(win.buffer) else {
            return;
        };
        let active = focused && p.window == frame.current;
        // Everything inside a pane is clipped to it, so a long line, a
        // selection or an overhanging glyph cannot paint into its
        // neighbour. Cheaper than teaching every primitive about the pane.
        self.set_clip(pane);
        let rim = self.rim(&editor.settings);
        // What the text is on. One page across a whole window whose panes touch,
        // so that the light on it runs on from one to the next; a pane that
        // stands clear of the others, or floats, is a page of its own.
        let apart = frame.is_floating(p.window) || self.look.pane_gap > 0;
        self.sheet = if apart { pane } else { area_of(frame.area) };
        if self.look.backdrop != zemacs_core::look::Backdrop::Plain {
            self.draw_ground(pane, self.sheet);
        }
        // The text's part of it. A tall last row must not reach the modeline,
        // which some looks draw as words on this same ground.
        let page = Area { h: (pane.h - modeline_rect(pane, status_h).h).max(0), ..pane };
        self.set_clip(page);
        // A scene is asked for; a buffer's *kind* is merely what it is. So
        // the page wins over both special-cased renderers below, and the
        // dashboard in particular: it is the one buffer live at startup, so
        // a config that installs a page from `init.lisp` installs it there,
        // and matching on kind first meant that page was stored and silently
        // never drawn. A scene on a terminal is the same argument — you
        // asked for it over the grid.
        if let Some(video) = &buf.video {
            let area = video::screen(pane, status_h);
            self.draw_video(editor, video, p.window, area, area);
        } else if let Some(scene) = &buf.scene {
            self.draw_pane_scene(editor, win, scene, doc_rect(pane, rim, 0), page);
        } else {
            // This pane's *own* grid, by buffer id — not "the" terminal.
            let grid = terminals
                .iter()
                .find(|(id, _)| *id == buf.id)
                .map(|(_, screen)| screen);
            match (buf.kind, grid) {
                // Neither of these takes the measure. The dashboard centres
                // its own art in whatever it is given, and a terminal's
                // width is a fact the child process has already been told —
                // narrowing either would be the setting reaching past the
                // documents it is about.
                (BufferKind::Dashboard, _) => {
                    self.draw_dashboard(editor, doc_rect(pane, rim, 0))
                }
                // A terminal is drawn from its live grid rather than from
                // the rope, because per-cell colour and the block cursor are
                // both gone by the time the grid has been flattened into
                // text. The rope is still what the buffer switcher reads.
                (BufferKind::Terminal, Some(screen)) => {
                    let (bg, fg) = (editor.settings.background, editor.settings.foreground);
                    self.draw_terminal(screen, doc_rect(pane, rim, 0), rgb(bg), rgb(fg), active);
                }
                _ => {
                    let slide = slides.remove(&p.window);
                    self.draw_sliding(editor, buf, win, slide, pane, rim, active)
                }
            }
        }
        self.set_clip(pane);
        self.draw_modeline(editor, buf, modeline_rect(pane, status_h), active);
        self.clear_clip();
    }

    /// The outline of a float: the accent while it has the keyboard.
    fn float_edge(&self, editor: &Editor, active: bool) -> Color {
        match active {
            true => rgb(mix(editor.settings.background, accent(editor), 0.75)),
            false => rgb(popup_border(editor, 0.45)),
        }
    }

    /// What a float is drawn on: its shadow, its ground, and the title bar it
    /// is dragged by, with a dot when its file is not saved and the buttons.
    fn draw_float(
        &mut self,
        editor: &Editor,
        frame: &zemacs_core::frame::Frame,
        r: zemacs_core::Rect,
        p: &zemacs_core::frame::Pane,
        focused: bool,
    ) {
        let active = focused && p.window == frame.current;
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        self.drop_shadow(r.x, r.y, r.w, r.h);
        self.fill(r.x, r.y, r.w, r.h, rgb(bg));
        self.fill(r.x, r.y, r.w, frame.title_h, rgb(popup_bg(editor, if active { 0.10 } else { 0.04 })));
        let buf = frame.window(p.window).and_then(|w| editor.buffer_by_id(w.buffer));
        let color = rgb(if active { accent(editor) } else { mix(bg, fg, 0.55) });
        let mut x = r.x + PAD;
        if buf.is_some_and(|b| b.modified && b.path.is_some()) {
            x = self.draw_str("● ", x, r.y + PADV, color);
        }
        let end = r.x + r.w - BUTTONS.len() as i32 * frame.title_h;
        let name = truncate(&buf.map(|b| b.name()).unwrap_or_default(), ((end - x) / self.cell_w.max(1)).max(0) as usize);
        self.draw_weighted(&name, x, r.y + PADV, color, active);

        for button in BUTTONS {
            let b = frame.button_rect(r, button);
            let over = frame.hover == Some((p.window, button));
            let danger = editor.theme.color(HlKind::Error, [0.8, 0.25, 0.25]);
            let (ground, ink) = match (over, button) {
                (true, Button::Close) => (Some(danger), bg),
                (true, _) => (Some(popup_bg(editor, 0.24)), fg),
                (false, _) => (None, mix(bg, fg, 0.55)),
            };
            if let Some(ground) = ground {
                self.fill(b.x, b.y, b.w, b.h, rgb(ground));
            }
            self.draw_button(button, frame.full == Some(p.window), b, rgb(ink));
        }
    }

    /// The picture on a title bar's button: a cross, a window (two of them, when
    /// the button gives a full one its own size back), and a window put into the
    /// side of a frame. Drawn and not glyphs, which a font may lack or set off
    /// centre.
    fn draw_button(&mut self, button: Button, full: bool, b: zemacs_core::Rect, c: Color) {
        let side = (b.h * 2 / 5).max(6);
        let (x, y) = (b.x + (b.w - side) / 2, b.y + (b.h - side) / 2);
        // A line's weight: a pixel, or two on a display with twice as many.
        let line = (b.h / 24).max(1);
        match button {
            Button::Close => {
                for i in 0..side {
                    self.fill(x + i, y + i, line + 1, line, c);
                    self.fill(x + side - 1 - i, y + i, line + 1, line, c);
                }
            }
            Button::Full if full => {
                let (d, s) = (side / 4, side - side / 4);
                self.outline(x + d, y, s, line, c);
                self.outline(x, y + d, s, line, c);
            }
            Button::Full => self.outline(x, y, side, line, c),
            Button::Dock => {
                self.outline(x, y, side, line, c);
                self.fill(x + side / 2, y, side - side / 2, side, c);
            }
        }
    }

    /// A square of `side` pixels drawn `line` thick.
    fn outline(&mut self, x: i32, y: i32, side: i32, line: i32, c: Color) {
        (0..line).for_each(|i| self.stroke(x + i, y + i, side - 2 * i, side - 2 * i, c));
    }

    /// Put the drawn frame on screen. Blocks until the next vertical blank, so
    /// this is what paces the main loop — and why the caller drops the editor
    /// lock before getting here.
    pub fn present(&mut self) {
        self.canvas.present();
        self.shown = Some(self.drawn);
    }

    /// The window's current pixels, written to `path` as a PNG.
    ///
    /// **This presents.** Do not call [`Renderer::present`] first — call this
    /// *instead* of it, on the frame you want a picture of. `read_pixels` reads
    /// the backbuffer, and a present is a swap: afterwards the buffer holding
    /// the frame you just showed is not the one you can read. What you get back
    /// is whatever the driver left in the new backbuffer — the frame before
    /// last on a double-buffered GL context, undefined on Metal, and on a
    /// tiling compositor often a clear colour. So the read happens here, before
    /// the swap, and the swap happens here too: the file and the screen come
    /// from the same buffer by construction rather than by the caller getting
    /// two calls in the right order.
    ///
    /// Alpha is dropped. The backbuffer's alpha channel is whatever the last
    /// `set_draw_color` left, not coverage, and a screenshot saved with it
    /// opens as a transparent rectangle in every viewer that honours it.
    ///
    /// Verified headless: under `SDL_VIDEODRIVER=dummy` the only render backend
    /// SDL will build is `"software"`, whose target is an ordinary memory
    /// surface — so the readback is the real frame, exact to the byte, and this
    /// is a working screenshot with no display attached. An accelerated backend
    /// that will not read back errors out naming itself, so a parent process
    /// gets a reason instead of a black rectangle it cannot distinguish from a
    /// hung editor.
    pub fn save_png(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        // `read_pixels` flushes the command list on its way in, so this sees the
        // frame `render` queued even though nothing has touched the GPU yet.
        let shot = self.canvas.read_pixels(None).map_err(|e| {
            anyhow::anyhow!(
                "the {} backend refused a pixel readback ({e}); \
                 screenshot the window some other way",
                self.backend()
            )
        })?;
        // RGB24 is memory order R,G,B on every endianness — which is PNG's row
        // format, so the convert is the whole of the pixel work.
        let shot = shot
            .convert_format(PixelFormat::RGB24)
            .map_err(|e| anyhow::anyhow!("convert the readback to RGB: {e}"))?;
        let (w, h) = (shot.width(), shot.height());
        if w == 0 || h == 0 {
            anyhow::bail!(
                "the {} backend read back a {w}x{h} frame; there is nothing to save",
                self.backend()
            );
        }
        // Surface rows are padded to `pitch`; PNG rows are not.
        let row = w as usize * 3;
        let rgb = shot.with_lock(|px| {
            let pitch = shot.pitch() as usize;
            let mut out = Vec::with_capacity(row * h as usize);
            for y in 0..h as usize {
                out.extend_from_slice(&px[y * pitch..y * pitch + row]);
            }
            out
        });
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let mut enc = png::Encoder::new(file, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&rgb)?;
        self.present();
        Ok(())
    }

    /// Throw the frame just drawn away instead of putting it on screen.
    ///
    /// **The other half of [`Renderer::changed`], and not optional.** Nothing in
    /// `render` talks to the GPU: every `fill` and every glyph blit is appended
    /// to a command list inside SDL, and that list is drained only when the
    /// renderer is *flushed* — which `present` does on its way to the swap.
    /// Skipping the present therefore does not skip the work; it leaves it
    /// queued, and the next frame appends to the same list. Nothing ever drops
    /// it, so an editor sitting still and drawing frames it decides not to show
    /// grows by a whole frame's worth of commands per display frame.
    ///
    /// Measured before this existed, on an untouched window: 3 MB a second, a
    /// 96-byte command per glyph plus the vertex buffer they index — reallocated
    /// ever larger because SDL resets its high-water mark only on a flush. An
    /// idle hour was 11 GB.
    ///
    /// So the list is executed and dropped. That spends the GPU the frame we
    /// just decided nobody wanted, which is a real cost and exactly why this is
    /// not simply a `present`: what a present *also* does is block until the
    /// next vertical blank, and that blank is the 14 ms the skip exists to save.
    pub fn discard(&mut self) {
        // Safe in spite of the signature. `SDL_RenderFlush` takes the renderer
        // and answers a status; `sdl3` marks the entry points it added late as
        // `unsafe` rather than auditing them.
        unsafe { self.canvas.flush_renderer() };
    }

    /// Whether the frame [`Renderer::render`] just drew differs from the one on
    /// screen. False means `present` would block for a vertical blank to put up
    /// a picture identical to the one already there.
    ///
    /// Skipping the present leaves the window showing its last presented frame.
    /// That is not a bet on the back buffer surviving — we clear and redraw the
    /// whole canvas every frame, so nothing is ever *carried over* into a frame;
    /// it is only the front buffer standing still, which is what every
    /// event-driven GUI on every windowing system relies on. What it does assume
    /// is that a window needing repainting says so, hence [`Renderer::invalidate`].
    pub fn changed(&self) -> bool {
        self.shown != Some(self.drawn)
    }

    /// Force the next `present`, whatever was drawn. For when the system, rather
    /// than the editor, is the reason the window needs putting up again: exposed,
    /// resized, un-minimised, moved to another display.
    pub fn invalidate(&mut self) {
        self.shown = None;
    }

    /// Draw calls in the last rendered frame — roughly one per visible character.
    /// Instrumentation only; see the perf report in the app.
    pub fn draw_calls(&self) -> u32 {
        self.draws
    }

    /// Take the keyboard. macOS does not reliably send `FocusGained` for a
    /// window the application opened itself, so a new frame has to ask.
    pub fn focus(&mut self) {
        self.canvas.window_mut().raise();
    }

    /// Advance and line height in pixels — what the app divides a pane by to
    /// tell the shell how many columns and rows it has.
    pub fn cell_size(&self) -> (i32, i32) {
        (self.cell_w, self.line_h)
    }
}

/// A logical (mouse) coordinate in drawable pixels. See
/// [`Renderer::to_pixels`]; split out so it is testable without a window.
pub(crate) fn scale_point(scale: f32, x: i32, y: i32) -> (i32, i32) {
    let at = |v: i32| (v as f32 * scale).round() as i32;
    (at(x), at(y))
}
