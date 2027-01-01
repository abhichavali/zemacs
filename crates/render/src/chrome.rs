//! The colours of the editor's own furniture, all of them taken or derived from the
//! theme's: the one ground of it, the line at its edge, the accent, the panels, and
//! the two shades of a raised edge.
//!
//! **The chrome is one material.** The strip of tabs, the modeline of every window,
//! the bar of one that floats and the ground behind cards are all [`chrome`], so
//! that the window is a page in a frame and not a page between four strips that each
//! chose a colour. The modeline of the window with the keyboard is one small step
//! further from the page, and the same step in every theme.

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

/// The one ground of the chrome: the page's own colour, a held step away from it.
///
/// Held, because that is what makes it look intended in seventy-five themes. Each
/// chose two colours for a modeline, and they are from two hundredths of the way to
/// white from its page to all of the way: beside a strip of tabs in a third, one of
/// them was a slab and another could not be seen. What is taken from the theme's is
/// its say: which side of the page the chrome is on, how far within the limits, and
/// what hue.
pub(crate) fn chrome(editor: &Editor) -> [f32; 3] {
    chrome_by(editor, 0.0)
}

/// [`chrome`], `more` lightness further from the page than it is.
fn chrome_by(editor: &Editor, more: f32) -> [f32; 3] {
    let (page, ink) = (editor.settings.background, editor.settings.foreground);
    let bar = oklab(editor.theme.first(HlKind::Modeline).unwrap_or(mix(page, ink, 0.14)));
    let idle = oklab(editor.theme.first(HlKind::ModelineInactive).unwrap_or(mix(page, ink, 0.06)));
    let [light, a, b] = oklab(page);
    let by = match light {
        // Nothing is darker than a page with no dark left under it, and nothing to
        // be seen lighter than a white one.
        l if l < 0.2 => (idle[0] - light).abs().clamp(0.045, 0.06),
        l if l > 0.85 => -(idle[0] - light).abs().clamp(0.032, 0.05),
        _ => (idle[0] - light).abs().clamp(0.035, 0.05) * if idle[0] >= light { 1.0 } else { -1.0 },
    };
    // Some of the bar's own hue, and no more than a trace: on a surface this size
    // that is enough for a purple theme to have purple chrome.
    let (da, db) = (bar[1] - a, bar[2] - b);
    let much = (0.014 / da.hypot(db).max(1e-6)).min(0.6);
    from_oklab([light + by + more.copysign(by), a + da * much, b + db * much])
}

/// What a modeline stands on: the chrome, and one step more of it in the window with
/// the keyboard. Unless a config has coloured it since the theme was loaded, which is
/// somebody saying just this: `(set-face "modeline" …)` is then that window's and
/// `"modeline-inactive"` every other's.
pub(crate) fn modeline_bg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let kind = if is_active { HlKind::Modeline } else { HlKind::ModelineInactive };
    editor.theme.own(kind).unwrap_or_else(|| chrome_by(editor, if is_active { 0.022 } else { 0.0 }))
}

/// What is written on it: the editor's own ink, as on the tabs, unless a config has
/// said what.
pub(crate) fn modeline_fg(editor: &Editor) -> [f32; 3] {
    editor.theme.own(HlKind::ModelineText).unwrap_or(editor.settings.foreground)
}

/// The line between the chrome and the page, and round a card.
pub(crate) fn hairline(editor: &Editor) -> [f32; 3] {
    mix(editor.settings.background, editor.settings.foreground, 0.13)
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
/// clip both edges to the same colour, flattening the bevel. And further the
/// lighter it is: what is an edge on a grey bar is a white wire on a black one.
/// ponytail: hardcoded; wants a settable highlight shade.
pub(crate) fn highlight_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [1.0; 3], 0.18 + 0.60 * lightness(base))
}

/// The shadowed edge — [`highlight_shade`] toward black, by the same measure the
/// other way about: a dark bar has little further down to go, and half of black on
/// a white one is a rule drawn round it. ponytail: hardcoded; wants a settable
/// shadow shade.
pub(crate) fn shadow_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [0.0; 3], 0.55 - 0.27 * lightness(base))
}

/// The floor of a well in a raised bar.
pub(crate) fn sunk(ground: [f32; 3]) -> [f32; 3] {
    mix(ground, [0.0; 3], 0.14 - 0.09 * lightness(ground))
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
