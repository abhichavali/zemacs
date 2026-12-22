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
    assert_eq!(MAX_FACES, SCALE_STEPS.len() * 2 * 2 * 2);
    assert!(SCALE_STEPS.contains(&100), "body size must be a step");
}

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
    let r = PANEL_RADIUS;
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
    assert_eq!(clamp(PANEL_RADIUS, 200, 80), PANEL_RADIUS);
    // A strip shorter than two radii: the corners meet and stop there.
    assert_eq!(clamp(PANEL_RADIUS, 200, 6), 3);
    assert_eq!(clamp(PANEL_RADIUS, 5, 200), 2);
    // ...and the bands are never negative at the clamped value, which is the
    // property the clamp exists for.
    for (w, h) in [(200, 80), (200, 6), (5, 200), (1, 1), (13, 13)] {
        let r = clamp(PANEL_RADIUS, w, h);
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
    // It is not: SDL_ttf's synthetic bold smears the outline and gains a
    // pixel on this font, and the italic shears it. That it does not matter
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

/// A family that ships its bold and italic beside its regular is drawn in
/// them, not in FreeType's smeared regular; one that does not falls back.
#[test]
fn a_bold_face_opens_the_familys_own_bold_file_when_it_has_one() {
    let dir = std::env::temp_dir().join(format!("zemacs-cuts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let regular = dir.join("Mono-Regular.ttf");
    for f in ["Mono-Regular.ttf", "Mono-Bold.ttf", "Mono-BoldItalic.ttf"] {
        std::fs::write(dir.join(f), b"").unwrap();
    }
    assert_eq!(designed_cut(&regular, true, false), Some(dir.join("Mono-Bold.ttf")));
    assert_eq!(designed_cut(&regular, true, true), Some(dir.join("Mono-BoldItalic.ttf")));
    assert_eq!(designed_cut(&regular, false, true), None, "no italic file: synthetic");
    assert_eq!(designed_cut(&regular, false, false), None, "the regular is the regular");
    assert_eq!(designed_cut(&dir.join("Menlo.ttc"), true, false), None, "no -Regular in the name");
    std::fs::remove_dir_all(&dir).unwrap();
}
