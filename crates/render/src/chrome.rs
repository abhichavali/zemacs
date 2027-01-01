//! The colours of the editor's own furniture, all of them the theme's: the one ground
//! of it, what is written there, the accent, the panels, and the two shades of a raised
//! edge.
//!
//! **The chrome is one material.** The strip of tabs, the modeline of every window, the
//! bar of one that floats and the ground between cards all stand on [`chrome`], so that
//! the window is a page in a frame and not a page between four strips that each chose a
//! colour. It is the theme's own modeline colour and not a grey: a purple theme has
//! purple furniture. The modeline of a window without the keyboard is the same ground
//! sunk towards the page.

use super::*;

/// The contrast of two colours as WCAG 2 has it: 1 for the same one twice, 21 for
/// black on white.
pub(crate) fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let light = |c: [f32; 3]| {
        let c = c.map(|v| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color`, taken as far towards black or white as it must be to be read on
/// `ground`: a theme's faces were chosen against its page, and a chip or a bar is
/// not that.
pub(crate) fn legible(color: [f32; 3], ground: [f32; 3], least: f32) -> [f32; 3] {
    if contrast(color, ground) >= least {
        return color;
    }
    let far = if contrast([1.0; 3], ground) > contrast([0.0; 3], ground) { [1.0; 3] } else { [0.0; 3] };
    (1..10).map(|i| mix(color, far, i as f32 / 10.0)).find(|&c| contrast(c, ground) >= least).unwrap_or(far)
}

/// How light a colour looks, from 0 to 1.
pub(crate) fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// A colour as OKLab has it: how light, and two numbers for the hue and how much of
/// it there is. Equal steps in it look equal, which equal steps of sRGB do not: six
/// percent of white on a black page cannot be seen, and on a grey one is a stripe.
pub(crate) fn oklab(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(|v| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([light, a, b]: [f32; 3]) -> [f32; 3] {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let rgb = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    rgb.map(|v| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }.clamp(0.0, 1.0))
}

/// The one ground of the chrome: the theme's `modeline` face, hue and all.
///
/// Its lightness alone is held, and only against the page. Seventy-five themes chose
/// their bars for a strip one row tall, and from two hundredths of the way to black to
/// a fifth of it: on tabs, bars and modelines together the one is a slab and the other
/// cannot be seen. Most are left as they are. So is a bar of the other kind, which is
/// black on a white page: that is inverse video, and what the theme is about.
///
/// A colour that a config gives the face after its theme is used exactly.
pub(crate) fn chrome(editor: &Editor) -> [f32; 3] {
    if let Some(own) = editor.theme.own(HlKind::Modeline) {
        return own;
    }
    let (page, ink) = (editor.settings.background, editor.settings.foreground);
    held(editor.theme.color(HlKind::Modeline, mix(page, ink, 0.14)), page)
}

fn held(bar: [f32; 3], page: [f32; 3]) -> [f32; 3] {
    let ([light, a, b], [under, ..]) = (oklab(bar), oklab(page));
    let by = light - under;
    let (least, most) = if under > 0.8 { (0.04, 0.13) } else { (0.05, 0.25) };
    match by.abs() {
        d if d >= least && d <= most || d > 0.5 => bar,
        d => from_oklab([under + d.clamp(least, most).copysign(by), a, b]),
    }
}

/// What a modeline stands on: the chrome, sunk towards the page in a window without the
/// keyboard. `modeline-inactive` is for a config that wants to say what that is: a
/// theme's was chosen to go with a bar that the rest of the window did not match.
///
/// Half way is the middle of the grey where the bar is inverse video, and a grey slab
/// is what that is least like: it goes as far as the widest of the others would.
pub(crate) fn modeline_bg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let bar = chrome(editor);
    if is_active {
        return bar;
    }
    let page = editor.settings.background;
    let far = (oklab(bar)[0] - oklab(page)[0]).abs();
    let idle = || mix(page, bar, 0.45 * (0.25 / far).min(1.0));
    editor.theme.own(HlKind::ModelineInactive).unwrap_or_else(idle)
}

/// What stands on one ground of the chrome: the part that matters, and the rest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Letters {
    pub ground: [f32; 3],
    pub strong: [f32; 3],
    pub quiet: [f32; 3],
}

impl Letters {
    /// On a ground of the chrome. The quiet words are in the colour the theme has for
    /// what is beside the point, its comments', and not in a grey of its text. In a
    /// window without the keyboard both are nearer the ground.
    pub(crate) fn on(editor: &Editor, ground: [f32; 3], active: bool) -> Self {
        let fg = editor.settings.foreground;
        // The theme's word for it, where its bar is still the one that was for.
        let said = editor.theme.color(HlKind::ModelineText, fg);
        let text = match [said, fg, editor.settings.background].into_iter().find(|&c| contrast(c, ground) >= 4.5) {
            Some(c) => c,
            None => legible(fg, ground, 4.5),
        };
        let quiet = quiet(editor, ground);
        match active {
            true => Letters { ground, strong: text, quiet },
            false => Letters {
                ground,
                strong: legible(mix(ground, text, 0.68), ground, 4.0),
                quiet: legible(mix(ground, quiet, 0.85), ground, 3.0),
            },
        }
    }

    /// The ground a little nearer what is written on it.
    pub(crate) fn lifted(&self, by: f32) -> [f32; 3] {
        let to = if oklab(self.strong)[0] > oklab(self.ground)[0] { by } else { -by };
        lit(self.ground, to)
    }

    /// The dot of work that is not on disk, which is one colour wherever it is.
    pub(crate) fn unsaved(&self, editor: &Editor) -> [f32; 3] {
        legible(editor.theme.color(HlKind::Warning, accent(editor)), self.ground, 3.0)
    }

    /// Knocked out of a solid block of `block`: in the page's colour, as if the block had
    /// been cut, or in the theme's text where that is the one that can be read there. On a
    /// block half way between them neither can, and the nearer of them goes on until it is.
    pub(crate) fn cut(editor: &Editor, block: [f32; 3]) -> Self {
        let (page, fg) = (editor.settings.background, editor.settings.foreground);
        let clear = |c: &[f32; 3]| contrast(*c, block) >= 4.5;
        let ink = [page, fg].into_iter().find(clear).unwrap_or_else(|| {
            // Black or white, whichever `legible` will go to, and from the one on its way.
            let dark = contrast([0.0; 3], block) >= contrast([1.0; 3], block);
            let from = if (luma(page) < luma(fg)) == dark { page } else { fg };
            legible(from, block, 4.5)
        });
        Letters { ground: block, strong: ink, quiet: ink }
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

/// `c` a share `by` of the way to the lightest it could be, or to the darkest where
/// `by` is less than nothing, and its hue the same: a purple bar has purple edges.
pub(crate) fn lit(c: [f32; 3], by: f32) -> [f32; 3] {
    let [light, a, b] = oklab(c);
    let light = if by < 0.0 { light * (1.0 + by) } else { light + (1.0 - light) * by };
    from_oklab([light, a, b])
}

/// The lit edge: the strip's background pushed toward the light.
///
/// By a share of what is left rather than a fixed amount, because a light theme's
/// modeline is already near the top of the range and adding a constant would
/// clip both edges to the same colour, flattening the bevel. And further the
/// lighter it is: what is an edge on a grey bar is a white wire on a black one.
/// ponytail: hardcoded; wants a settable highlight shade.
pub(crate) fn highlight_shade(base: [f32; 3]) -> [f32; 3] {
    lit(base, 0.18 + 0.60 * lightness(base))
}

/// The shadowed edge — [`highlight_shade`] toward the dark, by the same measure the
/// other way about: a dark bar has little further down to go, and half of black on
/// a white one is a rule drawn round it. ponytail: hardcoded; wants a settable
/// shadow shade.
pub(crate) fn shadow_shade(base: [f32; 3]) -> [f32; 3] {
    lit(base, 0.27 * lightness(base) - 0.45)
}

/// The floor of a well in a raised bar.
pub(crate) fn sunk(ground: [f32; 3]) -> [f32; 3] {
    lit(ground, 0.06 * lightness(ground) - 0.10)
}

fn lightness(c: [f32; 3]) -> f32 {
    (0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]).clamp(0.0, 1.0)
}

/// The bar between two panes. Pushed further toward the foreground than either
/// modeline shade (0.14 active, 0.06 idle) so it reads as a seam rather than as
/// more chrome, and derived from the theme for the same reason [`modeline_bg`]
/// is — on a light theme a fixed grey would be the darkest thing on screen.
///
/// Settable now, by the upgrade path the note that used to be here named: the
/// `divider` face, with the old ratio as its fallback.
pub(crate) fn divider_shade(editor: &Editor) -> [f32; 3] {
    let settings = &editor.settings;
    let derived = mix(settings.background, settings.foreground, 0.22);
    editor.theme.color(HlKind::Divider, derived)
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
