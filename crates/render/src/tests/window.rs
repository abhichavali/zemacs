//! Tests that need a real font or a window: the headless screenshot, finding
//! and opening faces, the DPI scale, corner masks, colour conversion.

use super::*;

/// A headless screenshot is either a real PNG or a legible refusal, never a
/// black rectangle the parent process cannot tell from a hung editor.
///
/// Ignored because it opens a window: it needs `SDL_VIDEODRIVER` set before
/// SDL initialises, which is process-wide, and the other tests in here share
/// the process. Run it alone:
///
/// ```text
/// cargo test -p zemacs-render -- --ignored --test-threads=1 headless
/// ```
#[test]
#[ignore]
fn a_headless_screenshot_is_a_png_or_says_why_not() {
    std::env::set_var("SDL_VIDEODRIVER", "dummy");
    let sdl = sdl3::init().expect("SDL init under the dummy video driver");
    let mut r = Renderer::new(&sdl, "zemacs-screenshot-test", 320, 200)
        .expect("a dummy-driver window");
    let path = std::env::temp_dir().join("zemacs-save-png-test.png");
    let _ = std::fs::remove_file(&path);
    // A colour nothing else would produce, so a pass means the file holds
    // the pixels we drew. Without this the Ok branch is satisfied by any
    // decodable PNG — including an all-zero buffer, which is exactly the
    // "black rectangle" failure this test is named after.
    let want = [200u8, 40, 90];
    r.fill(
        0,
        0,
        320,
        200,
        Color::RGB(want[0], want[1], want[2]),
    );
    match r.save_png(&path) {
        Ok(()) => {
            let bytes = std::fs::read(&path).expect("the file save_png claimed to write");
            assert_eq!(
                &bytes[..8],
                b"\x89PNG\r\n\x1a\n",
                "wrote something that is not a PNG on backend {}",
                r.backend()
            );
            // Decode it: a header alone would pass even if the row loop
            // miscounted `pitch` and truncated the image data.
            let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
                .read_info()
                .expect("a decodable PNG");
            let mut px = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut px).expect("a full frame of pixels");
            assert!(info.width > 0 && info.height > 0);
            assert_eq!(
                &px[..3],
                &want,
                "backend {} read back the wrong pixels — a screenshot that \
                     decodes but does not show the frame is the worst outcome, \
                     because nothing downstream can tell",
                r.backend()
            );
            let _ = std::fs::remove_file(&path);
        }
        Err(e) => {
            // The contract the caller falls back on: the message names the
            // backend that would not cooperate.
            let msg = e.to_string();
            assert!(
                msg.contains(&r.backend()),
                "refusal must name the backend, got: {msg}"
            );
            assert!(!path.exists(), "left a half-written file behind: {msg}");
        }
    }
}

/// The bound on the face cache, asserted where it is actually enforced.
/// Every other number in this file is layout; this one is memory.
#[test]
fn a_scale_is_snapped_to_one_of_the_few_sizes_a_face_opens_at() {
    assert_eq!(scale_step(100), 100);
    assert_eq!(scale_step(150), 150);
    // Nearest, not next up: 1.4 is a 1.5 and 1.1 is body size. A config
    // asking for a size between two steps gets the closer one rather than a
    // font of its own.
    assert_eq!(scale_step(140), 150);
    assert_eq!(scale_step(110), 100);
    assert_eq!(scale_step(113), 125);
    // Out of range clamps rather than opening a face nobody budgeted for.
    assert_eq!(scale_step(1), 100);
    assert_eq!(scale_step(4000), 200);
    // ...and the declared bound covers the whole key space, which is the
    // claim `Renderer::faces` makes in prose: a step, a weight, a slant and
    // a family, so eight faces per step and not four.
    assert_eq!(MAX_FACES, (SCALE_STEPS.len() + PAGE_STEPS.len()) * 2 * 2 * 3 + UI_STEPS.len() * 2 * 2 * 2);
    assert!(SCALE_STEPS.contains(&100), "body size must be a step");
}

/// The default `corner-radius`, at one pixel to a point.
const RADIUS: i32 = 8;

/// The corner mask has its round side facing out, in all four quadrants.
///
/// `fill_rounded` blits the four quadrants of one disc into the four corners
/// of a box, and the whole scheme rests on each quadrant already being the
/// right way round — there is no rotation and no flip on this canvas, so a
/// mask built wrong cannot be corrected at blit time. It would also upload
/// and draw without complaint: the result is a panel with four bites out of
/// it, visible only if somebody happens to be looking at a popup.
///
/// So: for each quadrant, the pixel at the box's *outer* corner must be
/// clear and the one at its *inner* corner opaque. Four assertions that
/// between them pin the orientation on both axes.
#[test]
fn a_corner_mask_is_round_on_the_outside_of_every_quadrant() {
    let r = RADIUS;
    let side = (r * 2) as usize;
    let mask = corner_mask(r);
    let alpha = |x: usize, y: usize| mask[(y * side + x) * 4 + 3];
    let last = side - 1;

    // The four outer corners of the square are the four points furthest from
    // the disc's centre — `r * sqrt(2)` away — so all four are cut.
    for (name, x, y) in [
        ("top-left", 0, 0),
        ("top-right", last, 0),
        ("bottom-left", 0, last),
        ("bottom-right", last, last),
    ] {
        assert_eq!(alpha(x, y), 0, "{name} corner is not cut away");
    }
    // The four pixels around the centre are the innermost of each quadrant
    // and are all fully covered.
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (x, y) = (r as usize - 1 + dx, r as usize - 1 + dy);
        assert_eq!(alpha(x, y), 255, "the mask is hollow at ({x}, {y})");
    }
    // Symmetric on both axes, which is what makes one disc serve as four
    // corners in the first place.
    for y in 0..side {
        for x in 0..side {
            assert_eq!(alpha(x, y), alpha(last - x, y), "asymmetric across x");
            assert_eq!(alpha(x, y), alpha(x, last - y), "asymmetric across y");
        }
    }
    // Antialiased rather than a staircase: the diagonal from the centre out
    // has to pass through at least one partly covered pixel, or the curve is
    // being drawn with a hard edge and there was no point building a mask.
    assert!(
        (0..side).any(|i| (1..255).contains(&alpha(i, i))),
        "no partial coverage anywhere on the diagonal"
    );
}

/// A radius never eats more than half the box.
///
/// The three bands `fill_rounded` paints are the box minus its corner
/// squares, so a radius past half the shorter side gives the middle band a
/// negative height and the top and bottom bands a negative width — and makes
/// the four corner blits overlap in the middle, each one painting its own
/// antialiased edge over the others. `fill` drops a non-positive rectangle,
/// so the failure is not a crash but a panel with a translucent seam through
/// the centre of it.
#[test]
fn a_corner_radius_is_clamped_to_half_the_shorter_side() {
    // The clamp as `fill_rounded` spells it.
    let clamp = |radius: i32, w: i32, h: i32| radius.min(w / 2).min(h / 2);

    // Wide enough for the full radius.
    assert_eq!(clamp(RADIUS, 200, 80), RADIUS);
    // A strip shorter than two radii: the corners meet and stop there.
    assert_eq!(clamp(RADIUS, 200, 6), 3);
    assert_eq!(clamp(RADIUS, 5, 200), 2);
    // ...and the bands are never negative at the clamped value, which is the
    // property the clamp exists for.
    for (w, h) in [(200, 80), (200, 6), (5, 200), (1, 1), (13, 13)] {
        let r = clamp(RADIUS, w, h);
        assert!(h - 2 * r >= 0 && w - 2 * r >= 0, "{w}x{h} r={r}");
    }
}

#[test]
fn color_conversion_rounds_and_clamps() {
    assert_eq!(rgb([0.0, 0.0, 0.0]), Color::RGB(0, 0, 0));
    assert_eq!(rgb([1.0, 1.0, 1.0]), Color::RGB(255, 255, 255));
    assert_eq!(rgb([-1.0, 2.0, 0.5]), Color::RGB(0, 255, 128));
}

#[test]
fn mix_interpolates() {
    assert_eq!(mix([0.0; 3], [1.0; 3], 0.0), [0.0; 3]);
    assert_eq!(mix([0.0; 3], [1.0; 3], 1.0), [1.0; 3]);
    assert_eq!(mix([0.0; 3], [1.0; 3], 0.5), [0.5; 3]);
}

#[test]
fn point_size_tracks_dpi() {
    assert_eq!(scale_point_size(18.0, 2.0), 36);
    assert_eq!(scale_point_size(18.0, 1.0), 18);
    assert_eq!(scale_point_size(0.0, 1.0), 4); // clamped, never zero
}

#[test]
fn a_monospace_font_is_findable() {
    match find_font() {
        Ok(p) => assert!(p.is_file(), "{} does not exist", p.display()),
        // No font on this box is survivable, an unhelpful message is not.
        Err(e) => {
            let msg = e.to_string();
            assert!(msg.contains("ZEMACS_FONT") && msg.contains(FONT_CANDIDATES[0]));
        }
    }
}

/// A proportional face is findable, or its absence is the survivable kind.
///
/// Not an assertion that one *is* there: a build box may have none of them,
/// which is the case [`find_prose_font`] answers `None` for on purpose. What
/// is asserted is that whatever it answered is real — a path that came back
/// and is not a file would open as `None` on every face and set a whole
/// document in the coding font with nothing anywhere saying why.
#[test]
fn a_prose_font_is_findable_or_honestly_absent() {
    match find_prose_font() {
        Ok(Some(p)) => assert!(p.is_file(), "{} does not exist", p.display()),
        Ok(None) => {
            // Every candidate really is missing, which is what `None` means.
            for c in PROSE_CANDIDATES {
                assert!(!PathBuf::from(c).is_file(), "{c} exists but was not found");
            }
        }
        // Only reachable from a bad `$ZEMACS_PROSE_FONT`, and then the
        // message has to name the variable somebody has to go and fix.
        Err(e) => assert!(e.to_string().contains("ZEMACS_PROSE_FONT"), "{e}"),
    }
}

/// A scaled face really opens, and really is bigger.
///
/// Everything else about typesetting in this file is arithmetic and is
/// tested as arithmetic. This is the one step that talks to FreeType, and it
/// is the step whose failure mode is silent: `open_face` refusing, or the
/// point size not moving, would draw a heading at body size and no amount of
/// layout testing would notice.
///
/// No window — `Sdl3TtfContext` needs no video subsystem — so this runs on a
/// headless box like every other test here. It is the process's own [`ttf`],
/// initialised by whichever of these tests runs first, which is exactly the
/// sharing the editor does between two frames.
#[test]
fn a_scaled_face_opens_and_is_bigger_than_the_body() {
    let Ok(path) = find_font() else {
        return; // no font on this box; the test above already said so
    };
    let advance = |pct: u16, style: u8| {
        let key = FaceKey {
            point_size: scaled(18, pct).clamp(4, 400) as u16,
            style,
        };
        let face = open_face(&path, key).expect("the body font opens at every step");
        metrics(&face.font)
    };
    let (body_w, body_h) = advance(100, 0);
    for &pct in &SCALE_STEPS[1..] {
        let (w, h) = advance(pct, 0);
        // Bigger in both directions, and roughly by the factor asked for.
        // Roughly, because a point size is rounded to a whole number and a
        // rasteriser rounds again — which is exactly why the *grid* is
        // arithmetic and the face is only a rasteriser. See `draw_run`.
        assert!(w > body_w, "{pct}% is no wider than the body: {w} vs {body_w}");
        assert!(h > body_h, "{pct}% is no taller than the body: {h} vs {body_h}");
        let want = scaled(body_w, pct);
        assert!(
            (w - want).abs() <= 2,
            "{pct}% advance {w} is not within a pixel or two of {want}"
        );
    }
    // Bold and italic open at every size too — the `expect` inside is the
    // assertion, since a style FreeType refused would draw nothing at all.
    //
    // Their advance is deliberately *not* asserted equal to the plain one.
    // It need not be: where a family has no bold SDL_ttf smears the regular
    // and gains a pixel, and an italic is sheared. That it does not matter
    // is the design — `draw_run` and `draw_weighted` step by the grid's cell
    // and never by the face's advance, so a bold run occupies the columns a
    // plain one would and overhangs its last one by a pixel, exactly as the
    // modeline's bold segments already do.
    for &pct in &SCALE_STEPS {
        for style in 1..4u8 {
            assert!(advance(pct, style).0 > 0, "{pct}%/{style} has no advance");
        }
    }
}

/// A terminal's bold and slanted cells are drawn in those cuts, and a frame that
/// differs only in that is a different frame.
///
/// The cell always said which it was and the draw loop did not ask, so whatever a
/// program printed in bold was only a brighter colour, and not that where it had
/// chosen the colour itself. Ignored for the reason the test above is, and run by
/// itself too, since SDL stays on the thread that first started it:
///
/// ```text
/// cargo test -p zemacs-render --lib -- --ignored terminal_draws
/// ```
#[test]
#[ignore]
fn a_terminal_draws_bold_and_italic_cells_in_those_cuts() {
    std::env::set_var("SDL_VIDEODRIVER", "dummy");
    let sdl = sdl3::init().expect("SDL init under the dummy video driver");
    let mut r = Renderer::new(&sdl, "zemacs-terminal-test", 320, 200).expect("a dummy-driver window");
    let mut picture = |bold, italic| {
        let cell = zemacs_term::Cell { c: 'g', fg: [255; 3], bg: [0; 3], bold, italic, underline: false };
        let screen = Screen { rows: 1, cols: 4, cells: vec![cell; 4], cursor: None };
        let path = std::env::temp_dir().join(format!("zemacs-terminal-{bold}-{italic}-{}.png", std::process::id()));
        r.fill(0, 0, 320, 200, Color::RGB(0, 0, 0));
        r.draw_terminal(&screen, Area { x: 0, y: 0, w: 320, h: 200 }, Color::RGB(0, 0, 0), Color::RGB(255, 255, 255), true);
        r.save_png(&path).expect("a picture");
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        bytes
    };
    let all = [picture(false, false), picture(true, false), picture(false, true), picture(true, true)];
    for i in 0..all.len() {
        for j in 0..i {
            assert!(all[i] != all[j], "cuts {i} and {j} came out the same");
        }
    }
}

/// The editor is set in the font it ships, wherever it runs, and every cut of
/// that font is one somebody drew.
#[test]
fn the_shipped_font_is_the_one_used_and_brings_its_own_bold_and_italic() {
    if std::env::var_os("ZEMACS_FONT").is_some() {
        return; // somebody asked for another
    }
    let path = find_font().expect("a font");
    assert!(path.starts_with(shipped_fonts()), "{} is not the shipped font", path.display());
    for (bold, italic, file) in [(false, false, "Regular"), (true, false, "Bold"), (false, true, "Italic"), (true, true, "BoldItalic")] {
        let from = source(&path, bold, italic);
        assert_eq!(from.path, shipped_fonts().join(format!("JetBrainsMono-{file}.ttf")));
        assert!(!from.fake_bold && !from.fake_italic, "{file} is imitated");
    }
    assert!(monospace_fonts().iter().any(|(family, _)| family == "JetBrains Mono"), "the picker does not offer it");
}

/// A font file is a family, and its first face is not always the regular.
///
/// SF Mono's is Light, and was what every Mac without a coding font of its own
/// showed the whole editor in. Menlo and Charter keep four and six faces in one
/// file, and had their bolds and italics imitated from the first.
#[test]
fn a_family_kept_in_one_file_is_opened_at_the_cut_that_was_asked_for() {
    for file in ["SFNSMono.ttf", "Menlo.ttc", "Supplemental/Charter.ttc", "NewYork.ttf"] {
        let path = PathBuf::from("/System/Library/Fonts").join(file);
        if !path.is_file() {
            continue; // not a Mac, or not this one
        }
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let from = source(&path, bold, italic);
            assert!(!from.fake_bold && !from.fake_italic, "{file} has a real one: {from:?}");
            let style = Font::open(&from.path, from.face, 12.0).expect("the face it names opens").style();
            assert_eq!(cut_named(&style), Some((bold, italic)), "{file}: {style}");
        }
    }
}

/// A family without the cut gets the nearest one it has, thickened or slanted.
#[test]
fn a_cut_a_family_lacks_is_imitated_from_the_nearest() {
    let dir = std::env::temp_dir().join(format!("zemacs-cuts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let put = |from: &str, to: &str| std::fs::copy(shipped_fonts().join(from), dir.join(to)).unwrap();
    put("JetBrainsMono-Regular.ttf", "Mono Regular.ttf");
    put("JetBrainsMono-Bold.ttf", "Mono Bold.ttf");
    let regular = dir.join("Mono Regular.ttf");
    let fakes = |bold, italic| {
        let s = source(&regular, bold, italic);
        (s.path.file_name().unwrap().to_str().unwrap().to_string(), s.fake_bold, s.fake_italic)
    };
    assert_eq!(fakes(true, false), ("Mono Bold.ttf".into(), false, false));
    assert_eq!(fakes(false, true), ("Mono Regular.ttf".into(), false, true));
    assert_eq!(fakes(true, true), ("Mono Bold.ttf".into(), false, true), "its real bold, leaned over");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The bold of a family that has none is its regular struck twice.
///
/// FreeType's was an outline grown on every side. In a face made of dots that
/// filled the `m` in, and the letters were wider than the cells they were set in.
#[test]
fn an_imitated_bold_is_heavier_and_keeps_its_gaps_and_its_width() {
    let path = shipped_fonts().join("DepartureMono-Regular.otf");
    assert!(source(&path, true, false).fake_bold, "it has grown a bold: try another family here");
    let [plain, bold] = [false, true].map(|bold| open_cut(&path, bold, false, 33.0).expect("the face opens"));
    assert_eq!(plain.pitch('m'), bold.pitch('m'));

    // The ink of the row through the middle of an `m`, which is three stems.
    let row = |font: &Font| {
        let s = font.white("m").expect("an m").convert_format(sdl3::pixels::PixelFormat::ARGB8888).unwrap();
        let (pitch, width) = (s.pitch() as usize, s.width() as usize);
        let y = font.ascent() as usize - 4;
        s.with_lock(|p| p[y * pitch..][..width * 4].chunks_exact(4).map(|px| px[3]).collect::<Vec<u8>>())
    };
    let (plain, bold) = (row(&plain), row(&bold));
    let ink = |row: &[u8]| row.iter().map(|&a| u32::from(a)).sum::<u32>();
    assert!(ink(&bold) > ink(&plain) * 5 / 4, "no heavier: {plain:?} {bold:?}");
    let stems = |row: &[u8]| row.split(|&a| a < 64).filter(|stem| !stem.is_empty()).count();
    assert_eq!((stems(&plain), stems(&bold)), (3, 3), "the gaps closed: {plain:?} {bold:?}");
}

/// Every font a theme may name is one the picker offers too, by the same name, and
/// has the cuts its files say it has.
#[test]
fn every_shipped_coding_font_is_offered_by_the_name_a_theme_calls_it() {
    let library = std::fs::read_to_string(shipped_fonts().join("../library.lisp")).expect("runtime/library.lisp");
    let table = library.split_once("(defparameter *theme-fonts*").expect("the table").1;
    let table = table.split_once("\n  \"").expect("its docstring").0;
    let words: Vec<&str> = table.split('"').skip(1).step_by(2).collect();
    let offered = monospace_fonts();
    let mut named = 0;
    for pair in words.chunks_exact(2) {
        let (name, path) = (pair[0], shipped_fonts().join(pair[1]));
        assert!(path.is_file(), "{name} is not in {}", path.display());
        let licence = path.file_name().unwrap().to_str().unwrap().split('-').next().unwrap();
        assert!(shipped_fonts().join(format!("{licence}-OFL.txt")).is_file(), "{name} came without its licence");
        if name == "Inter" {
            continue; // the editor's own words, and not a coding font
        }
        named += 1;
        assert!(offered.iter().any(|(family, _)| family == name), "the picker has no {name}: {offered:?}");
        let regular = source(&path, false, false);
        assert_eq!((regular.path.as_path(), regular.face), (path.as_path(), 0), "{name}'s regular is something else");
        for (bold, italic, file) in [(true, false, "Bold"), (false, true, "Italic"), (true, true, "BoldItalic")] {
            let beside = path.with_file_name(pair[1].replace("Regular", file));
            let from = source(&path, bold, italic);
            assert_eq!(from.path == beside, beside.is_file(), "{name} {file}: {from:?}");
            assert_eq!(from.fake_bold || from.fake_italic, !beside.is_file(), "{name} {file}: {from:?}");
        }
    }
    assert!(named > 1, "read nothing out of the table");
}

/// A symbol is borrowed from the editor's own coding face before the system's, and
/// at a size that fits the cell it goes in.
#[test]
fn a_borrowed_symbol_is_the_shipped_fonts_and_fits_a_narrow_cell() {
    let paths = find_symbol_fonts();
    assert!(paths[0].starts_with(shipped_fonts()), "{paths:?}");
    // JetBrains Mono at sixteen points on a Retina display, and one half as wide.
    assert_eq!(symbol_size(32, 19.2), 32);
    assert_eq!(symbol_size(32, 21.0), 32, "a wide cell does not make it larger");
    assert_eq!(symbol_size(50, 20.0), 33);
}

/// A coding font's own scale is not one for the pages and the panels.
#[test]
fn the_size_a_font_was_scaled_from_comes_back_out_of_it() {
    for density in [1.0, 2.0] {
        for size in 9..=32 {
            for pct in [100, 103, 105, 110, 114, 156] {
                let scaled = scale_point_size(size as f32 * pct as f32 / 100.0, density);
                assert_eq!(unscaled(scaled, pct), scale_point_size(size as f32, density), "{size} points at {pct}%");
            }
        }
    }
}

#[test]
fn a_styles_name_says_which_cut_it_is_or_that_it_is_neither() {
    for (name, cut) in [
        ("Regular", Some((false, false))),
        ("Roman", Some((false, false))),
        ("Bold", Some((true, false))),
        ("Regular Italic", Some((false, true))),
        ("Oblique", Some((false, true))),
        ("BoldItalic", Some((true, true))),
        ("Bold Oblique", Some((true, true))),
        ("Light", None),
        ("Semibold", None),
        ("Condensed Bold", None),
    ] {
        assert_eq!(cut_named(name), cut, "{name}");
    }
}

/// A cell is the font's own advance to the nearest pixel, not the next one up.
#[test]
fn a_cell_is_the_fonts_advance_rounded_once() {
    let font = Font::open(&shipped_fonts().join("JetBrainsMono-Regular.ttf"), 0, 32.0).expect("the shipped font");
    assert!((font.pitch('M') - 19.2).abs() < 0.05, "{}", font.pitch('M'));
    assert_eq!(metrics(&font).0, 19);
}

/// A stroke gets a little wider on both sides, and what was solid or empty and
/// not beside one stays as it was.
#[test]
fn a_stroke_is_widened_on_both_sides_alike() {
    let plain: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut row: Vec<u8> = [0, 0, 255, 255, 0, 0].iter().flat_map(|a| [255, 255, 255, *a]).collect();
    widen(&mut row, &plain);
    let alpha: Vec<u8> = row.iter().skip(3).step_by(4).copied().collect();
    assert_eq!(alpha, [0, 41, 255, 255, 41, 0]);
    assert!(row.chunks(4).all(|p| p[..3] == [255; 3]), "the colour is not coverage");
}
