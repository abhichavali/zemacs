//! Box drawing and block elements, U+2500 to U+259F, drawn to the cell.
//!
//! These characters are only worth having if each meets the next, and a font
//! cannot promise that here: it draws them for its own line height and its own
//! advance, and a cell is a rounded advance by a row somebody chose the height
//! of. JetBrains Mono's reach past its line so as to join in an editor that
//! clips them, and came out with every rule stepping up and down a pixel. So
//! they are geometry, made for exactly the cell they fill, which is what a
//! terminal that takes care over them does too.

use super::*;

/// What each arm of U+2500 to U+257F weighs, up, right, down and left: nothing,
/// a light line, a heavy one or a double one. The dashes are the plain rule they
/// are cut from, the arcs the corner they round, and the diagonals nothing.
#[rustfmt::skip]
const ARMS: [&[u8; 4]; 128] = [
    b"0101", b"0202", b"1010", b"2020", b"0101", b"0202", b"1010", b"2020", // ─━│┃┄┅┆┇
    b"0101", b"0202", b"1010", b"2020", b"0110", b"0210", b"0120", b"0220", // ┈┉┊┋┌┍┎┏
    b"0011", b"0012", b"0021", b"0022", b"1100", b"1200", b"2100", b"2200", // ┐┑┒┓└┕┖┗
    b"1001", b"1002", b"2001", b"2002", b"1110", b"1210", b"2110", b"1120", // ┘┙┚┛├┝┞┟
    b"2120", b"2210", b"1220", b"2220", b"1011", b"1012", b"2011", b"1021", // ┠┡┢┣┤┥┦┧
    b"2021", b"2012", b"1022", b"2022", b"0111", b"0112", b"0211", b"0212", // ┨┩┪┫┬┭┮┯
    b"0121", b"0122", b"0221", b"0222", b"1101", b"1102", b"1201", b"1202", // ┰┱┲┳┴┵┶┷
    b"2101", b"2102", b"2201", b"2202", b"1111", b"1112", b"1211", b"1212", // ┸┹┺┻┼┽┾┿
    b"2111", b"1121", b"2121", b"2112", b"2211", b"1122", b"1221", b"2212", // ╀╁╂╃╄╅╆╇
    b"1222", b"2122", b"2221", b"2222", b"0101", b"0202", b"1010", b"2020", // ╈╉╊╋╌╍╎╏
    b"0303", b"3030", b"0310", b"0130", b"0330", b"0013", b"0031", b"0033", // ═║╒╓╔╕╖╗
    b"1300", b"3100", b"3300", b"1003", b"3001", b"3003", b"1310", b"3130", // ╘╙╚╛╜╝╞╟
    b"3330", b"1013", b"3031", b"3033", b"0313", b"0131", b"0333", b"1303", // ╠╡╢╣╤╥╦╧
    b"3101", b"3303", b"1313", b"3131", b"3333", b"0110", b"0011", b"1001", // ╨╩╪╫╬╭╮╯
    b"1100", b"0000", b"0000", b"0000", b"0001", b"1000", b"0100", b"0010", // ╰╱╲╳╴╵╶╷
    b"0002", b"2000", b"0200", b"0020", b"0201", b"1020", b"0102", b"2010", // ╸╹╺╻╼╽╾╿
];

/// Whether `c` is drawn here and not by a font.
pub(crate) fn is_box(c: char) -> bool {
    ('\u{2500}'..='\u{259F}').contains(&c)
}

/// How much of each pixel of a `w` by `h` cell `c` covers, a row at a time.
pub(crate) fn box_mask(c: char, w: i32, h: i32) -> Vec<u8> {
    let mut m = Mask { w, h, px: vec![0; (w.max(0) * h.max(0)) as usize] };
    let n = c as u32;
    // A light line is an eighth of the cell across, near what a coding face's own
    // regular stem is, and a whole number of pixels so that it is never a blur.
    let light = (f64::from(w) / 8.0).round().max(1.0) as i32;
    match n {
        0x2504..=0x250B | 0x254C..=0x254F => {
            m.lines(ARMS[(n - 0x2500) as usize], light);
            let dashes = if n >= 0x254C { 2 } else if n >= 0x2508 { 4 } else { 3 };
            m.dash(dashes, n % 4 >= 2, light);
        }
        0x256D..=0x2570 => m.arc(ARMS[(n - 0x2500) as usize], light),
        0x2571 => m.diagonal(false, light),
        0x2572 => m.diagonal(true, light),
        0x2573 => {
            m.diagonal(false, light);
            m.diagonal(true, light);
        }
        0x2500..=0x257F => m.lines(ARMS[(n - 0x2500) as usize], light),
        _ => m.block(n),
    }
    m.px
}

struct Mask {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

impl Mask {
    fn fill(&mut self, (x0, x1): (i32, i32), (y0, y1): (i32, i32), a: u8) {
        for y in y0.max(0)..y1.min(self.h) {
            for x in x0.max(0)..x1.min(self.w) {
                self.px[(y * self.w + x) as usize] = a;
            }
        }
    }

    /// The four arms, each from its edge to the far side of what it runs into.
    ///
    /// A double line is one as thick as three, with the middle third taken out
    /// afterwards. That leaves both rails joined to whatever they should be: the
    /// gap goes round a corner as an outer line and an inner one, and stops at a
    /// single line that ends in the pair or crosses it.
    fn lines(&mut self, arms: &[u8; 4], light: i32) {
        let thick = |a: u8| [0, light, light * 2, light * 3][usize::from(a - b'0')];
        let [up, right, down, left] = arms.map(thick);
        let (w, h) = (self.w, self.h);
        // Where a line this thick runs, centred on a cell this wide.
        let band = |len: i32, t: i32| ((len - t) / 2, (len - t) / 2 + t);
        let (upright, across) = (band(w, up.max(down)), band(h, left.max(right)));
        self.fill(band(w, up), (0, across.1), 255);
        self.fill(band(w, down), (across.0, h), 255);
        self.fill((0, upright.1), band(h, left), 255);
        self.fill((upright.0, w), band(h, right), 255);

        let double = |t: i32| t == light * 3;
        let (gap_x, gap_y) = (band(w, light), band(h, light));
        // How near the middle a gap comes, given the two arms across it.
        let reach = |both_ways: bool, a: i32, b: i32, gap: (i32, i32), stroke: (i32, i32)| {
            let crossed = a > 0 && b > 0 || !both_ways && a.max(b) > 0;
            if crossed && !double(a) && !double(b) { (stroke.0, stroke.1) } else { (gap.1, gap.0) }
        };
        let (to, from) = reach(double(up) && double(down), left, right, gap_y, across);
        if double(up) {
            self.fill(gap_x, (0, to), 0);
        }
        if double(down) {
            self.fill(gap_x, (from, h), 0);
        }
        let (to, from) = reach(double(left) && double(right), up, down, gap_x, upright);
        if double(left) {
            self.fill((0, to), gap_y, 0);
        }
        if double(right) {
            self.fill((from, w), gap_y, 0);
        }
    }

    /// Cut a rule into `n` dashes, half a gap at each end so that the next cell's
    /// carry on at the same step.
    fn dash(&mut self, n: i32, upright: bool, light: i32) {
        let len = if upright { self.h } else { self.w };
        let gap = (len / (n * 3)).max(light.min(len / (n * 2))).max(1);
        for i in 0..=n {
            let at = i * len / n - gap / 2;
            let cut = (at, at + gap);
            if upright {
                self.fill((0, self.w), cut, 0);
            } else {
                self.fill(cut, (0, self.h), 0);
            }
        }
    }

    /// Paint every pixel by its distance from a line `t` thick.
    fn stroke(&mut self, t: i32, from: impl Fn(f32, f32) -> f32) {
        for y in 0..self.h {
            for x in 0..self.w {
                let near = t as f32 / 2.0 + 0.5 - from(x as f32 + 0.5, y as f32 + 0.5);
                let a = (near.clamp(0.0, 1.0) * 255.0).round() as u8;
                let px = &mut self.px[(y * self.w + x) as usize];
                *px = a.max(*px);
            }
        }
    }

    /// A corner with its angle rounded off: a quarter of a circle, and straight
    /// from there to the edges.
    fn arc(&mut self, arms: &[u8; 4], t: i32) {
        let middle = |len: i32| ((len - t) / 2) as f32 + t as f32 / 2.0;
        let (cx, cy) = (middle(self.w), middle(self.h));
        // Measured as though both arms went right and down.
        let (right, down) = (arms[1] != b'0', arms[2] != b'0');
        let (w, h) = (self.w as f32, self.h as f32);
        // A pixel short of the nearer edge, so that it is straight by the time it
        // gets there and meets a plain rule exactly.
        let r = (if right { w - cx } else { cx }).min(if down { h - cy } else { cy }) - 1.0;
        self.stroke(t, |x, y| {
            let x = if right { x - cx } else { cx - x };
            let y = if down { y - cy } else { cy - y };
            match (x < r, y < r) {
                (true, true) => ((r - x).hypot(r - y) - r).abs(),
                (true, false) => x.abs(),
                (false, true) => y.abs(),
                (false, false) => f32::MAX,
            }
        });
    }

    fn diagonal(&mut self, falling: bool, t: i32) {
        let (w, h) = (self.w as f32, self.h as f32);
        self.stroke(t, |x, y| {
            let y = if falling { h - y } else { y };
            (h * x + w * y - w * h).abs() / w.hypot(h)
        });
    }

    fn block(&mut self, n: u32) {
        let (w, h) = (self.w, self.h);
        let part = |len: i32, eighths: u32| (len * eighths as i32 + 4) / 8;
        let (mx, my) = (part(w, 4), part(h, 4));
        match n {
            0x2580 => self.fill((0, w), (0, my), 255),
            0x2581..=0x2588 => self.fill((0, w), (h - part(h, n - 0x2580), h), 255),
            0x2589..=0x258F => self.fill((0, part(w, 0x2590 - n)), (0, h), 255),
            0x2590 => self.fill((mx, w), (0, h), 255),
            // A flat tint and not a stipple: a pattern of dots has a period, and
            // cells whose size is not a multiple of it show their edges.
            0x2591..=0x2593 => self.fill((0, w), (0, h), [64, 128, 191][(n - 0x2591) as usize]),
            0x2594 => self.fill((0, w), (0, part(h, 1)), 255),
            0x2595 => self.fill((w - part(w, 1), w), (0, h), 255),
            _ => {
                // Upper left, upper right, lower left, lower right.
                let quarters = [
                    0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111,
                ][(n - 0x2596) as usize];
                for (bit, x, y) in [
                    (0b1000, (0, mx), (0, my)),
                    (0b0100, (mx, w), (0, my)),
                    (0b0010, (0, mx), (my, h)),
                    (0b0001, (mx, w), (my, h)),
                ] {
                    if quarters & bit != 0 {
                        self.fill(x, y, 255);
                    }
                }
            }
        }
    }
}

/// Shapes [`Renderer::boxes`] will hold: a screen uses a dozen or two, at one
/// size for each pane that is zoomed apart.
const MAX_BOXES: usize = 512;

impl Renderer {
    /// `c`, which [`is_box`], filling the cell at `x`, `y`.
    pub(crate) fn draw_box(&mut self, c: char, (x, y): (i32, i32), (w, h): (i32, i32), color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        if self.carets.noting {
            self.carets.note(crate::cursor::Ink::Box(c, (w, h)), x, y);
        }
        if self.boxes.len() >= MAX_BOXES && !self.boxes.contains_key(&(c, w, h)) {
            self.boxes.clear();
        }
        let textures = self.textures;
        let tex = self.boxes.entry((c, w, h)).or_insert_with(|| {
            let mut pixels: Vec<u8> = box_mask(c, w, h).into_iter().flat_map(|a| [255, 255, 255, a]).collect();
            let surface = sdl3::surface::Surface::from_data(&mut pixels, w as u32, h as u32, w as u32 * 4, PixelFormat::ABGR8888).ok()?;
            let mut tex = textures.create_texture_from_surface(&surface).ok()?;
            tex.set_blend_mode(BlendMode::Blend);
            Some(tex)
        });
        let Some(tex) = tex else { return };
        let ink = Color { a: (f32::from(color.a) * self.alpha) as u8, ..color };
        tex.set_color_mod(ink.r, ink.g, ink.b);
        tex.set_alpha_mod(ink.a);
        let _ = self.canvas.copy(&*tex, None, Rect::new(x, y, w as u32, h as u32));
        self.mark([TAG_GLYPH ^ u64::from(c), pack(x, y), pack(w, h), bits(ink)]);
        self.draws += 1;
    }
}
