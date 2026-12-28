//! The modeline: its segments, its bevel, and the chrome colours (strip,
//! accent, panels, divider) derived from the theme.

use super::*;

impl Renderer {
    // --- modeline ---------------------------------------------------------

    /// One window's modeline, drawn into `rect`.
    ///
    /// Takes its rectangle rather than deriving one from the window because
    /// Emacs draws a modeline per *window*, not per frame: this is called once
    /// per pane with the rect the layout hands it. `is_active` is the
    /// mode-line / mode-line-inactive distinction: only the window holding the
    /// cursor gets the bright face.
    ///
    /// The 3D look is Emacs's `:box` attribute, nothing cleverer: a lit edge
    /// along the top and left, a shadowed one along the bottom and right, over
    /// a background lighter than the buffer's. Two tones on opposite edges read
    /// as a light source above-left, which is the whole trick — see [`bevel`]
    /// for the sunken case.
    pub(crate) fn draw_modeline(&mut self, editor: &Editor, buf: &Buffer, rect: Area, is_active: bool) {
        let set = &editor.settings;
        let bg = modeline_bg(editor, is_active);
        let relief = relief(set);

        self.fill(rect.x, rect.y, rect.w, rect.h, rgb(bg));
        let (lit, dark) = (rgb(highlight_shade(bg)), rgb(shadow_shade(bg)));
        for (e, is_lit) in bevel(rect, relief) {
            self.fill(e.x, e.y, e.w, e.h, if is_lit { lit } else { dark });
        }

        // Text sits inside the box and centred in whatever height is left, so
        // changing the relief or the padding moves the whole label with it.
        let inset = bevel_width(rect, relief) + PAD;
        let x = rect.x + inset;
        let y = rect.y + ((rect.h - self.line_h) / 2).max(0);
        let cols = ((rect.w - 2 * inset).max(0) / self.cell_w) as usize;

        // A prompt takes over the active strip, so it gets full contrast and a
        // caret regardless of how dim an inactive modeline would otherwise be.
        // ponytail: it lands on the *focused* pane's modeline, which may be at
        // the top of the window while the popup grows from the bottom. Ceiling:
        // a split with the prompt open. Upgrade path: an echo area of its own,
        // reserved out of `content_area`.
        let prompting = is_active && editor.prompt.is_some() && !popup::popup_draws_input(editor);
        let color = rgb(if prompting {
            set.foreground
        } else {
            modeline_fg(editor, is_active)
        });
        // A prompt replaces the whole strip — what is being typed matters more
        // than where the cursor used to be.
        // One line, so it scrolls sideways to keep the caret in view.
        if let (true, Some(p)) = (prompting, editor.prompt.as_ref()) {
            let line: Vec<char> = p.line().chars().collect();
            let caret = p.label.chars().count() + p.cursor();
            let start = (caret + 1).saturating_sub(cols.max(1));
            let shown: String = line[start.min(line.len())..].iter().take(cols).collect();
            self.draw_str(&shown, x, y, color);
            let cx = x + (caret - start) as i32 * self.cell_w;
            self.fill(cx, y, 2, self.line_h, rgb(set.foreground));
            return;
        }

        // What a pane's modeline says. The active pane gets the editor's status
        // line — mode, position, messages, and the prompt while one is open. The
        // others get only their own buffer, because every other field in that
        // line describes the focused window and would be the same lie repeated
        // in every pane.
        // Inside the bevel, not over it: a pill that painted the full height
        // would cut the lit and shadowed edges wherever it fell, which is the
        // one place on the strip where a missing pixel row is obvious.
        let bw = bevel_width(rect, relief);
        let strip = Strip {
            ground: rgb(bg),
            y: rect.y + bw,
            h: (rect.h - 2 * bw).max(0),
        };

        let (left, right) = modeline::segments(editor, buf, is_active);
        // The right group is placed from the edge inwards, so the position and
        // the mode stay put as the file name and the status message change
        // length.
        let right = right_kept(&right, cols, |s| &s.text);
        let right_cols: usize = right.iter().map(|s| str_cells(&s.text)).sum();
        let left_budget = cols.saturating_sub(right_cols + 1);
        self.draw_segments(left.iter(), x, y, left_budget, color, strip, editor);
        let rx = rect.x + rect.w - inset - right_cols as i32 * self.cell_w;
        self.draw_segments(right.into_iter(), rx, y, right_cols, color, strip, editor);
    }

    /// Draw modeline segments left to right, stopping at `cols`.
    ///
    /// `default` is the strip's own foreground; a segment naming a face takes
    /// that face's colour, which is what lets the theme drive the modeline
    /// through the `set-syntax-color` it already has.
    ///
    /// `strip` is needed only by the filled segments — see [`Strip`].
    #[allow(clippy::too_many_arguments)]
    fn draw_segments<'a>(
        &mut self,
        segments: impl Iterator<Item = &'a modeline::Segment>,
        x: i32,
        y: i32,
        cols: usize,
        default: Color,
        strip: Strip,
        editor: &Editor,
    ) {
        let mut x = x;
        let mut left = cols;
        for seg in segments {
            if left == 0 {
                return;
            }
            let text = truncate(&seg.text, left);
            // Cells, matching what `truncate` measured — a character count here
            // would let a segment of combining marks underflow `left`.
            //
            // `saturating_sub` and an assertion rather than a bare `-`, because
            // this subtraction is only safe if `truncate` never answers wider
            // than its budget, and that is a promise made in another function.
            // It was once broken — `str_cells` and `char_cells` disagreed about
            // a tab — and the symptom was the editor *panicking* in a modeline,
            // which is a bad way to learn about an off-by-one. The invariant is
            // restored and tested at both ends; this keeps a future regression a
            // failing test rather than a crash in someone's session.
            let used = str_cells(&text);
            debug_assert!(used <= left, "truncate({:?}, {left}) gave {used}", seg.text);
            left = left.saturating_sub(used);
            // The face answers for weight and slant here too, and the segment's
            // own `bold` stacks with it rather than being replaced: that flag is
            // the modeline's *structural* emphasis — the buffer name is bold
            // because it is the buffer name — while the theme's is a claim about
            // the face, and both are true at once. There is no tri-state to
            // resolve on this side, since a segment cannot say "upright".
            let (color, style) = match seg.face {
                Some(kind) => (
                    rgb(editor.theme.color(kind, editor.settings.foreground)),
                    editor.theme.style(kind),
                ),
                None => (default, FaceStyle::default()),
            };
            // A filled segment swaps the two: the face becomes a block the
            // height of the whole strip, and the ink becomes the strip. Full
            // height rather than the text row, so the pill meets the bevel at
            // both edges and reads as part of the bar rather than as a label
            // floating in it — which also means it is drawn from the strip's own
            // top, not from `y`, which has already been centred.
            let color = if seg.filled && !text.is_empty() {
                let w = used as i32 * self.cell_w;
                self.fill(x, strip.y, w, strip.h, color);
                strip.ground
            } else {
                color
            };
            // Through `draw_run` rather than `draw_weighted`, because italic is
            // a face out of the on-demand map and only the [`Cut`] path can name
            // one. At `pct` 100 the two advance identically — `scaled(cw, 100)`
            // is `cw` — so the strip is measured exactly as it was.
            x = self.draw_run(
                &text,
                x,
                y,
                color,
                Cut {
                    pct: 100,
                    bold: seg.bold || style.bold,
                    italic: style.italic,
                    family: Family::Mono,
                },
            );
        }
    }
}

// --- modeline appearance ---------------------------------------------------
//
// Every knob Emacs exposes on `mode-line` lives behind one of the functions
// below, so wiring a real setting to it later is a one-line change to the
// body. None of them are customisable *today*: the only paths from Lisp into
// the renderer are `Settings` (font size, fg/bg, line numbers, tab width,
// completion style) and `EditorCommand::SetSyntaxColor`, whose face names come
// from `HlKind::from_name` — and there is no modeline face in `HlKind`. So
// these read what exists and derive the rest.

/// The segments of the right group a strip of `cols` has room for: all of them, or
/// what is left of them once the widest have gone, one at a time, until the other
/// group has a third, and enough for the mode and the start of a name. Whole
/// segments, since half a percentage is worse than none, and the widest first,
/// which is the list of minor modes and never the position. A floating window is
/// often narrow enough to need it: without this its strip said nothing at all.
pub(crate) fn right_kept<T>(right: &[T], cols: usize, text: impl Fn(&T) -> &str) -> Vec<&T> {
    let mut kept: Vec<_> = right.iter().map(|s| (str_cells(text(s)), s)).collect();
    let room = (cols * 2 / 3).min(cols.saturating_sub(14));
    while kept.iter().map(|(w, _)| w).sum::<usize>() > room {
        // The first of two as wide, being the further from the edge.
        let widest = (0..kept.len()).rev().max_by_key(|&i| kept[i].0).unwrap_or(0);
        kept.remove(widest);
    }
    kept.into_iter().map(|(_, s)| s).collect()
}

/// Width of the modeline's 3D border in pixels — Emacs's `:box :line-width`.
/// Positive raises the strip, negative sinks it (see [`bevel`]), 0 is flat.
///
/// Set from Lisp with `(set-modeline-relief n)`.
pub(crate) fn relief(settings: &Settings) -> i32 {
    settings.modeline_relief
}

/// Vertical breathing room around the modeline's text, on top of the glyph
/// height and the box. `(set-modeline-pad n)`.
fn modeline_pad(settings: &Settings) -> i32 {
    settings.modeline_pad
}

/// The strip's own background. Derived from the theme rather than fixed, so it
/// stays a *lighter shade of the buffer* on a light theme instead of turning
/// into a grey bar — and so the bevel shades below have something to push off.
///
/// The derived shade is the *fallback*: `(set-syntax-color "modeline" r g b)`
/// overrides it, and leaving it unset keeps the strip tracking the theme.
pub(crate) fn modeline_bg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let (kind, t) = if is_active {
        (HlKind::Modeline, 0.14)
    } else {
        (HlKind::ModelineInactive, 0.06)
    };
    let derived = mix(editor.settings.background, editor.settings.foreground, t);
    editor.theme.color(kind, derived)
}

/// Text colour on the strip. Inactive windows get a dimmer label, which is most
/// of what separates them at a glance. `"modeline-text"` overrides it.
///
/// Both bars, which it did not used to be: the face was consulted when active
/// and ignored when not, so a theme could colour the focused strip and watch
/// every other one stay a grey it had not chosen. Dimming is the *relationship*
/// between the two bars, not a licence to pick the second colour — so an
/// inactive strip is now the theme's own text sunk 45% of the way back into the
/// bar it sits on, which keeps the contrast the derived pair had and keeps the
/// hue the theme asked for.
pub(crate) fn modeline_fg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let derived = mix(
        editor.settings.background,
        editor.settings.foreground,
        if is_active { 0.92 } else { 0.55 },
    );
    let text = editor.theme.color(HlKind::ModelineText, derived);
    match is_active {
        true => text,
        false => mix(modeline_bg(editor, false), text, 0.55),
    }
}

/// The colour the *editor's own* chrome accents with: the bar down the side of
/// a selected completion row, an LSP kind chip, the dashboard's rule, the arrow
/// at the end of a truncated line.
///
/// Every one of those reached for `HlKind::Function` before this existed, and
/// it mostly worked — a function name is the accent colour in a good many
/// themes — but "mostly" was doing real work there, and in the themes where it
/// was wrong there was nothing to say so with. `accent` is the theme saying
/// which colour it meant, and `function` stays the fallback because that is
/// what every theme shipped before today was implicitly choosing.
pub(crate) fn accent(editor: &Editor) -> [f32; 3] {
    let function = editor
        .theme
        .color(HlKind::Function, editor.settings.foreground);
    editor.theme.color(HlKind::Accent, function)
}

/// The fill of a floating panel — completion, corfu, which-key, the context
/// menu, a tooltip.
///
/// One face for surfaces that used to mix their own shade five different ways
/// (0.07, 0.09, 0.11, 0.13), and `elevation` is what is left of that: a panel
/// stacked on top of another panel still has to be told apart from it, so the
/// ratio survives as a nudge *relative to the base* rather than as five
/// unrelated constants. A theme sets `popup` once and the whole stack moves
/// with it.
pub(crate) fn popup_bg(editor: &Editor, elevation: f32) -> [f32; 3] {
    let bg = editor.settings.background;
    let base = editor.theme.color(HlKind::Popup, mix(bg, editor.settings.foreground, 0.07));
    mix(base, editor.settings.foreground, elevation)
}

/// The 1px stroke around a panel. `t` is how much of the accent is in it: a
/// panel that is the thing you are looking at gets more, a tooltip that is
/// merely explaining something gets none.
pub(crate) fn popup_border(editor: &Editor, t: f32) -> [f32; 3] {
    let derived = mix(editor.settings.background, accent(editor), t);
    editor.theme.color(HlKind::PopupBorder, derived)
}

/// What a floating panel is drawn in, for the one panel that macOS draws: the
/// card a file is dragged out on. Its fill, its edge and the accent.
pub fn panel_colors(editor: &Editor) -> [[f32; 3]; 3] {
    [popup_bg(editor, 0.03), popup_border(editor, 0.35), accent(editor)]
}

/// The lit edge: the strip's background pushed toward white.
///
/// Toward *white* rather than by a fixed amount, because a light theme's
/// modeline is already near the top of the range and adding a constant would
/// clip both edges to the same colour, flattening the bevel.
/// ponytail: hardcoded; wants a settable highlight shade.
pub(crate) fn highlight_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [1.0; 3], 0.40)
}

/// The shadowed edge — [`highlight_shade`] toward black, and deliberately the
/// stronger of the two: a shadow that is weaker than its highlight reads as
/// glow rather than depth. ponytail: hardcoded; wants a settable shadow shade.
pub(crate) fn shadow_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [0.0; 3], 0.50)
}

/// The bar between two panes. Pushed further toward the foreground than either
/// modeline shade (0.14 active, 0.06 idle) so it reads as a seam rather than as
/// more chrome, and derived from the theme for the same reason [`modeline_bg`]
/// is — on a light theme a fixed grey would be the darkest thing on screen.
///
/// Settable now, by the upgrade path the note that used to be here named: the
/// `divider` face, with the old ratio as its fallback.
/// The modeline strip a run of segments is being drawn onto, for the segments
/// that need to know.
///
/// Only the filled ones do: a pill paints its face as a block and knocks its
/// text out to whatever is underneath, so it needs the bar's colour and the
/// bar's vertical extent — neither of which a segment can work out from the `x`
/// and `y` it is handed, since `y` has already been centred in a box whose
/// height nobody passed down.
///
/// Carried as one value rather than three more arguments because the three are
/// one fact, and because a `Copy` struct can be handed to both the left group
/// and the right group without either being able to change it.
#[derive(Clone, Copy)]
struct Strip {
    ground: Color,
    y: i32,
    h: i32,
}

pub(crate) fn divider_shade(editor: &Editor) -> [f32; 3] {
    let settings = &editor.settings;
    let derived = mix(settings.background, settings.foreground, 0.22);
    editor.theme.color(HlKind::Divider, derived)
}

/// Total height of a modeline: one text line, its padding, and the box on both
/// edges. The relief is *added* rather than eaten out of the text row, matching
/// Emacs, where a wider `:box` makes the mode line taller.
pub(crate) fn modeline_h(line_h: i32, settings: &Settings) -> i32 {
    line_h + modeline_pad(settings) + 2 * relief(settings).abs()
}

/// The modeline strip inside `area`: full width, hugging the bottom edge.
///
/// Clamped to `area`, so a window too short for a modeline gets a shorter one
/// (possibly empty) rather than a rectangle with a negative height or a `y`
/// hanging off the top of its own window.
pub(crate) fn modeline_rect(area: Area, h: i32) -> Area {
    let avail = area.h.max(0);
    let h = h.clamp(0, avail);
    Area {
        x: area.x,
        y: area.y + avail - h,
        w: area.w.max(0),
        h,
    }
}

/// Bevel width actually used for `rect` — the requested relief, clamped so the
/// facing edges of a very short or narrow strip cannot overlap and paint the
/// whole thing shadow-coloured.
pub(crate) fn bevel_width(rect: Area, relief: i32) -> i32 {
    relief.abs().min(rect.w.max(0) / 2).min(rect.h.max(0) / 2)
}

/// The four edges of `rect`'s 3D border as `(edge, is_highlight)`, for a relief
/// of `relief` pixels. Empty when the relief is 0 or the rect is too small to
/// hold one.
///
/// Positive relief lights the top and left and shadows the bottom and right —
/// a surface tilted toward a light source above and to the left, i.e. raised.
/// Negative swaps them, which is the same surface tilted away: pressed in.
/// Emacs's `:box` `:line-width` has exactly this sign convention.
pub(crate) fn bevel(rect: Area, relief: i32) -> Vec<(Area, bool)> {
    let n = bevel_width(rect, relief);
    if n == 0 {
        return Vec::new();
    }
    let lit = relief > 0;
    vec![
        (Area { h: n, ..rect }, lit),                                  // top
        (Area { y: rect.y + rect.h - n, h: n, ..rect }, !lit),         // bottom
        (Area { w: n, ..rect }, lit),                                  // left
        (Area { x: rect.x + rect.w - n, w: n, ..rect }, !lit),         // right
    ]
}
