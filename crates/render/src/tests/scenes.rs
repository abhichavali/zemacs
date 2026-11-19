//! Scenes, as far as they can be tested with no window: styles to faces,
//! measuring, the font scan, and the prose face's substitutions.

use super::*;
use zemacs_gui::{Align, Block, Length, Rect as GuiRect};

/// A style at `size`, in whatever family [`Style::default`] picks — which is
/// prose, and every test below that says nothing about a family is
/// deliberately exercising that default rather than working around it.
fn style(size: u16, bold: bool, italic: bool) -> Style {
    Style {
        size,
        bold,
        italic,
        ..Style::default()
    }
}

fn in_family(size: u16, family: Family) -> Style {
    Style {
        size,
        family,
        ..Style::default()
    }
}

/// A percentage of the body becomes a point size, and only ever one of the
/// handful the face cache is bounded by.
#[test]
fn a_style_percentage_becomes_a_point_size_off_the_body() {
    let key = |size| face_key(18, scene_cut(style(size, false, false))).point_size;
    assert_eq!(key(100), 18);
    assert_eq!(key(200), 36);
    assert_eq!(key(150), 27);
    // 18 × 125% is 22.5, and a point size is a whole number.
    assert_eq!(key(125), 22);
    // Snapped, not honoured: 140 is nearer 150 than 125, and a face of its
    // own is exactly what `SCALE_STEPS` exists to refuse. 137 lands the
    // other way, which is the point of asserting both — the steps are not
    // evenly spaced and "round it" is not the rule.
    assert_eq!(key(140), key(150));
    assert_eq!(key(137), key(125));
    // A size nobody set. `Style::default` says 100, but the field is a plain
    // `u16` and a builder in Lisp can leave it at nothing.
    assert_eq!(key(0), key(100));
    // Absurd sizes clamp to what SDL_ttf will open rather than wrapping the
    // `u16` on the way through.
    assert_eq!(key(u16::MAX), key(200));
}

#[test]
fn weight_slant_and_family_are_the_three_bits_of_the_face_key() {
    let bits = |b, i, f| {
        face_key(
            18,
            scene_cut(Style {
                bold: b,
                italic: i,
                family: f,
                ..style(100, false, false)
            }),
        )
        .style
    };
    assert_eq!(bits(false, false, Family::Mono), 0);
    assert_eq!(bits(true, false, Family::Mono), 1);
    assert_eq!(bits(false, true, Family::Mono), 2);
    assert_eq!(bits(true, true, Family::Mono), 3);
    // Bit 2, above both style bits — which is what keeps the two mono faces
    // the renderer holds as *fields* at keys 0 and 1, where `face_font`
    // looks for them.
    assert_eq!(bits(false, false, Family::Prose), 4);
    assert_eq!(bits(true, true, Family::Prose), 7);
    assert!(face_key(18, scene_cut(in_family(100, Family::Prose))).prose());
    assert!(!face_key(18, scene_cut(in_family(100, Family::Mono))).prose());
}

/// A family names a *different face*, not a different setting on one.
///
/// The failure this catches is the cheap one: threading `Family` through the
/// model and the parser and then dropping it before the key, which would
/// leave every test above passing and every page still set in Menlo.
#[test]
fn the_two_families_are_two_faces_at_the_same_size_and_weight() {
    let key = |f| face_key(18, scene_cut(in_family(100, f)));
    let (mono, prose) = (key(Family::Mono), key(Family::Prose));
    assert_ne!(mono, prose, "both families landed on one face key");
    assert_eq!(mono.point_size, prose.point_size, "a family is not a size");
}

/// The bound on [`Renderer::faces`] is the one thing a scene could quietly
/// break, since a scene's sizes are written by hand in Lisp rather than
/// picked from a list. It cannot: every one of them goes through
/// [`scene_cut`] first, and the family that multiplies the key space is an
/// enum of two rather than a name.
#[test]
fn no_scene_style_can_name_a_face_outside_the_cache_bound() {
    let mut keys = std::collections::HashSet::new();
    for size in [0u16, 1, 99, 100, 101, 112, 137, 175, 200, 1000, u16::MAX] {
        for bold in [false, true] {
            for italic in [false, true] {
                for family in [Family::Mono, Family::Prose] {
                    let cut = scene_cut(Style {
                        bold,
                        italic,
                        family,
                        ..style(size, false, false)
                    });
                    assert!(SCALE_STEPS.contains(&cut.pct), "{size}% escaped as {}", cut.pct);
                    keys.insert(face_key(18, cut));
                }
            }
        }
    }
    assert!(keys.len() <= MAX_FACES, "{} faces, bound is {MAX_FACES}", keys.len());
    // And the bound is what it says it is: four steps, two weights, two
    // slants, two families. Asserting the *number* and not only the
    // inequality is what turns "a family was added and `MAX_FACES` was not"
    // into a failing test rather than a cache that silently clears itself
    // every few frames.
    assert_eq!(MAX_FACES, 32);
    assert_eq!(keys.len(), MAX_FACES, "the whole key space should be reachable");
}

/// A face the cache would not open degrades to the body metric.
///
/// `None` is exactly what [`Renderer::face_font`] answers for a face
/// [`open_face`] refused — a font file that will not load at that point
/// size — and the failure this guards is the quiet one: a zero advance wraps
/// every word of a paragraph onto one line and stacks a whole document at
/// one point, which reads as a layout bug and not as a missing font.
#[test]
fn a_size_the_face_cache_refuses_measures_on_the_body_metric_instead_of_zero() {
    // Four characters at a 10-pixel cell, doubled.
    assert_eq!(advance_in(None, 10, "abcd", 200), 80);
    assert_eq!(advance_in(None, 10, "abcd", 100), 40);
    // A wide character is two cells here exactly as it is on the grid.
    assert_eq!(advance_in(None, 10, "漢", 100), 20);
    // Nothing to set is nothing wide, which is not the same failure.
    assert_eq!(advance_in(None, 10, "", 100), 0);
    // Never zero for text that exists, even where the arithmetic would
    // round to it — `scaled` has a one-pixel floor for this reason.
    assert!(advance_in(None, 0, "a", 100) > 0);
    assert_eq!(line_in(None, 20, 16, 150), (30, 24));
    assert_eq!(line_in(None, 20, 16, 100), (20, 16));
}

/// The real path, with a real font and no window — `Sdl3TtfContext` needs no
/// video subsystem, which is what lets this run on a headless box, and
/// [`ttf`] is one for the whole test binary the way it is one per editor.
#[test]
fn a_real_face_measures_a_string_wider_than_nothing_and_larger_sizes_wider_still() {
    let Ok(path) = find_font() else {
        return; // no font on this box; `a_monospace_font_is_findable` says so
    };
    let open = |pct: u16| {
        open_face(&path, face_key(18, scene_cut(style(pct, false, false))))
            .expect("the body font opens at every step")
    };
    let (body, big) = (open(100), open(200));
    let (bw, bh) = (
        advance_in(Some(&body.font), 0, "measure", 100),
        line_in(Some(&body.font), 0, 0, 100),
    );
    assert!(bw > 0, "a real face measured 'measure' as nothing");
    assert!(bh.0 > 0 && bh.1 > 0, "a real face has no line box: {bh:?}");
    // The fallback's `cell_w` and `line_h` are passed as zero above on
    // purpose: if the real face were being ignored those calls would answer
    // the one-pixel floor, and the assertions above would have caught it.
    let (gw, gh) = (
        advance_in(Some(&big.font), 0, "measure", 200),
        line_in(Some(&big.font), 0, 0, 200),
    );
    assert!(gw > bw, "200% measured {gw}, no wider than the body's {bw}");
    assert!(gh.0 > bh.0, "200% is no taller than the body: {gh:?} vs {bh:?}");
    // An empty string is nothing wide in a real face too, which is what
    // lets a paragraph hold an empty run without reserving a pixel for it.
    assert_eq!(advance_in(Some(&body.font), 8, "", 100), 0);
}

/// A box with no proportional font sets its prose in the coding face, and
/// the fold happens to the *key* so that nothing is opened twice.
///
/// The failure this guards is the one the whole scheme is exposed to:
/// `Family::Prose` on a machine that has none of [`PROSE_CANDIDATES`]. The
/// wrong answers are a face that opens as `None` and measures at the grid's
/// arithmetic while everything around it measures in a real font, and a
/// second key holding a second copy of the monospace file. Both are avoided
/// by the prose bit simply not surviving [`on_this_box`].
/// The picker's list, which is only useful if it is both *complete* enough
/// to contain the font you want and *narrow* enough not to bury it.
///
/// Asserted against the box rather than against a fixture, because the thing
/// that can break is the scan: a directory list that misses the user's own
/// `~/Library/Fonts`, or an extension filter that drops `.ttc` and so drops
/// Menlo. Every machine this runs on has a monospace font — `find_font`
/// treats not having one as fatal — so "at least one" is a real floor and
/// not a tautology.
#[test]
fn the_font_scan_finds_monospace_faces_and_only_those() {
    let fonts = monospace_fonts();
    assert!(!fonts.is_empty(), "no monospace font found anywhere on this box");
    for (family, path) in &fonts {
        assert!(!family.is_empty(), "{path:?} came back with no family name");
        assert!(path.is_file(), "{path:?} is not a file");
    }
    // Sorted and deduplicated, since it is drawn as a list and scrolled.
    let names: Vec<String> = fonts.iter().map(|(n, _)| n.to_lowercase()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(names, sorted, "the list is shown as-is: {names:?}");
    // ...and it really is filtered. A full macOS carries several hundred
    // faces and only a few dozen of them are monospace; a scan that had
    // stopped testing `face_is_fixed_width` would return everything.
    assert!(
        fonts.len() < 200,
        "{} fonts is the whole font book, not the monospace ones",
        fonts.len()
    );
}

#[test]
fn a_prose_face_with_no_font_behind_it_becomes_the_mono_face_and_not_nothing() {
    let mono = face_key(18, scene_cut(in_family(100, Family::Mono)));
    let prose = face_key(18, scene_cut(in_family(100, Family::Prose)));
    let elsewhere = PathBuf::from("/System/Library/Fonts/NoSuchProseFont.ttf");

    // With a proportional font, the two stay two.
    assert_eq!(on_this_box(prose, Some(&elsewhere)), prose);
    assert_eq!(on_this_box(mono, Some(&elsewhere)), mono);
    // Without one, prose *is* mono — the same key, so the same single entry
    // in the cache and the same `self.font` behind it.
    assert_eq!(on_this_box(prose, None), mono);
    assert_eq!(on_this_box(mono, None), mono);
    // And the size and weight survive the fold: it degrades the family and
    // nothing else, so a 200% bold heading is still a 200% bold heading.
    let big = face_key(18, scene_cut(Style { bold: true, ..in_family(200, Family::Prose) }));
    let folded = on_this_box(big, None);
    assert_eq!(folded.point_size, big.point_size);
    assert_eq!(folded.style, 1, "bold, mono, and nothing else");

    // The path follows the same rule one level down, for a key built by
    // hand rather than through `Renderer::cut_key`.
    let m = PathBuf::from("/mono.ttf");
    assert_eq!(face_file(prose, &m, None), m.as_path());
    assert_eq!(face_file(prose, &m, Some(&elsewhere)), elsewhere.as_path());
    assert_eq!(face_file(mono, &m, Some(&elsewhere)), m.as_path());
}

/// The two families really are two different files, and the prose one really
/// is proportional.
///
/// Everything else about a family here is arithmetic on a bit. This is the
/// step that talks to FreeType, and its failure is the silent one: a prose
/// candidate that will not open answers `None`, and a page then draws in the
/// coding font with the whole plumbing above it working perfectly.
#[test]
fn the_prose_face_opens_and_sets_the_same_words_unlike_the_mono_one() {
    let (Ok(mono_path), Ok(Some(prose_path))) = (find_font(), find_prose_font()) else {
        return; // the two tests above have already said which is missing
    };
    let open = |path: &PathBuf, family| {
        open_face(path, face_key(18, scene_cut(in_family(100, family))))
            .unwrap_or_else(|e| panic!("{} at the body size: {e}", path.display()))
    };
    let mono = open(&mono_path, Family::Mono);
    let prose = open(&prose_path, Family::Prose);

    // Proportional means an `i` is narrower than an `m`. On the grid they
    // are the same width by definition, which is what makes this the one
    // assertion that cannot pass by accident on the mono face.
    let w = |f: &Face, s: &str| advance_in(Some(&f.font), 0, s, 100);
    assert_eq!(w(&mono, "i"), w(&mono, "m"), "the coding font is not monospace");
    assert!(
        w(&prose, "i") < w(&prose, "m"),
        "{} sets i and m the same width — it is not a proportional face",
        prose_path.display()
    );
    // And a paragraph of it is narrower than the same words on the grid,
    // which is the visible half of why a page is set in it at all.
    let s = "The dimensions of a linear map satisfy a rank-nullity relation.";
    assert!(
        w(&prose, s) < w(&mono, s),
        "prose set {} wide against the grid's {}",
        w(&prose, s),
        w(&mono, s)
    );
}

/// **What a run measures is exactly where the pen lands, and exactly how
/// wide the ink is** — checked in the face where it is hardest to be true.
///
/// Three facts, and together they are the whole agreement:
///
/// 1. [`advance_in`] is the sum of its characters' widths, taken from the
///    font one character at a time. Asserted against the raw `size_of` calls
///    rather than against itself, so rewriting it in terms of a whole string
///    fails here rather than on somebody's screen.
/// 2. `draw_text_frame` steps the pen by that same per-character number.
///    That one is not testable without a canvas; it is one line, and it is
///    the line this test exists to protect.
/// 3. The *texture* blitted for a character is precisely that many pixels
///    wide, since `glyph_texture` renders it as a one-character string and
///    that is what `size_of` measures. So a character's ink cannot leave the
///    cell the pen reserved for it, and a piece's ink cannot leave the piece.
///
/// Which is why the interesting comparison is *not* against the face's own
/// measurement of the whole string. That number differs in both directions —
/// narrower where a kern pair pulls `AV` together, wider where the final
/// glyph's ink overhangs its advance — and the renderer never asks for it.
/// The last time measuring and drawing disagreed, the cause was exactly
/// that: a whole-string `size_of` against a per-character draw, which
/// rendered an italic run's neighbour as `sidesrather`.
#[test]
fn a_prose_run_measures_the_pixels_its_glyphs_will_actually_cover() {
    let Ok(Some(path)) = find_prose_font() else {
        return; // no proportional font on this box
    };
    // Every cut a document actually uses, since a sheared italic is where
    // the bearings are worst.
    for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
        let cut = scene_cut(Style { bold, italic, ..in_family(100, Family::Prose) });
        let face = open_face(&path, face_key(18, cut)).expect("the prose face opens");
        let font = &face.font;
        // Pairs a designer would have kerned, an ascender-descender clash,
        // and text with punctuation and accents in it.
        let mut ever_differed = false;
        for s in ["AV", "To", "Way", "Yo.", "rank-nullity", "naïve — café", "f) (g"] {
            let mut per_char = 0;
            for c in s.chars() {
                let mut buf = [0u8; 4];
                let t = c.encode_utf8(&mut buf);
                let step = font.size_of(t).map_or(0, |(w, _)| w as i32);
                // The ink of this character is this wide, so stepping the pen
                // by it leaves the next character clear of it. A space has no
                // ink and is skipped by the painter, which is why it is the
                // one character not asserted about.
                if c != ' ' {
                    let ink = font
                        .render(t)
                        .blended(Color::RGB(255, 255, 255))
                        .expect("the prose face rasterises its own characters");
                    assert_eq!(
                        ink.width() as i32,
                        step,
                        "{c:?} is {} pixels of ink in a {step}-pixel step",
                        ink.width()
                    );
                }
                per_char += step;
            }
            assert_eq!(
                advance_in(Some(font), 0, s, 100),
                per_char,
                "{s:?} is not measured as the sum of its characters"
            );
            // And the distinction is a real one in this face rather than a
            // rule about nothing: somewhere in this list the whole string
            // measures differently from its own characters summed.
            ever_differed |= font.size_of(s).map_or(0, |(w, _)| w as i32) != per_char;
        }
        assert!(
            ever_differed,
            "no string measured differently whole — is this face really proportional?"
        );
    }
}

/// The glyphs the modes actually draw a page's furniture out of. Every one
/// of them was chosen by `org-modern.lisp` and `math.lisp` for being in both
/// `SFNSMono` and `Menlo`, because the *grid* had this same bug first and
/// those tables are the workaround — which is precisely what makes them the
/// right characters to test the substitution with: the coding face is
/// guaranteed to carry them, so a substitution into it buys a real glyph
/// rather than one `.notdef` for another.
///
/// Not `☐`, `☑` or `◉`, which is the trap. They are what Emacs draws and what
/// the bug report says, and no font this renderer opens on a current macOS
/// has any of them — a test written against those asserts a thing the fix
/// cannot deliver, and the fix is not the one at fault.
const PAGE_FURNITURE: &[char] = &['□', '✓', '✗', '●', '○', '■', '▸', '‣', '→'];

/// A character the prose face has no glyph for is set in the coding face of
/// the same cut, and one it *has* is left alone.
///
/// The defect: a curriculum's checkboxes came out as `▯▯ 0/2` and a heading's
/// bullet as another hollow box, because Charter maps none of them and a face
/// with no glyph draws `.notdef`. The two wrong fixes this pins down are a
/// substitution that never fires — the page still full of tofu — and one that
/// fires for everything, which sets the whole of a serif page in the coding
/// font and would satisfy every assertion about the symbols on its own.
#[test]
fn a_symbol_the_prose_face_has_no_glyph_for_is_set_in_the_mono_face_of_the_same_cut() {
    let (Ok(mono_path), Ok(Some(prose_path))) = (find_font(), find_prose_font()) else {
        return; // the two font tests have already said which is missing
    };
    // Every cut, because a substitution changes the family and must change
    // nothing else: a 200% bold heading's star is still 200% and still bold.
    for (pct, bold, italic) in [(100, false, false), (200, true, false), (100, false, true)] {
        let cut = scene_cut(Style { bold, italic, ..in_family(pct, Family::Prose) });
        let key = face_key(18, cut);
        let prose = open_face(&prose_path, key).expect("the prose face opens");
        let at = |c| substituted(key, |_| Some(&prose.font), c);

        // Nothing anywhere maps the private use area, so this is the leg that
        // holds whichever proportional face the box happened to have.
        let sub = at('\u{e123}');
        assert_eq!(sub, key.mono(), "an unmapped character stayed in the prose face");
        assert_eq!(sub.point_size, key.point_size, "a substitution resized the glyph");
        assert_eq!(sub.style, key.style & 3, "a substitution changed more than the family");
        assert!(!sub.prose());

        // And the characters that actually produced the screenshot. A prose
        // face carrying one of these is not the face that produced the bug,
        // and there is nothing for this to say about it.
        let mono = open_face(&mono_path, key.mono()).expect("the coding face opens");
        let mut ever_substituted = false;
        for &c in PAGE_FURNITURE {
            if prose.font.find_glyph(c).is_none() {
                ever_substituted = true;
                assert_eq!(at(c), key.mono(), "{c:?} was left in a face that cannot set it");
                assert!(
                    mono.font.find_glyph(c).is_some(),
                    "{} cannot set {c:?} either — substituting into it buys nothing",
                    mono_path.display()
                );
            }
        }
        assert!(
            ever_substituted,
            "{} carries every one of a page's symbols — this box cannot see the bug",
            prose_path.display()
        );

        // A letter every text face has stays in the face the run named.
        assert!(prose.font.find_glyph('é').is_some(), "a text face with no é");
        assert_eq!(at('é'), key, "a character the prose face has was substituted away");
    }
}

/// **The face that measures a character is the face that draws it**, because
/// there is one answer and both take theirs from it.
///
/// Asserted against [`substituted`] rather than against a second copy of the
/// rule, which is the only version of this that could ever fail: a test that
/// re-derived "which face is this" would agree with itself while the renderer
/// disagreed with the screen. That is the failure [`Renderer::body_face`]
/// documents — a family added to the painter and not the measure, which set a
/// page in the wrong font and spaced it in the right one — and a per-character
/// substitution is the same hazard at a finer grain.
///
/// So everything below is derived from one call: the file the painter opens,
/// the font the measure asks, and the ink SDL_ttf actually blits.
#[test]
fn the_face_that_measures_a_character_is_the_face_that_draws_it() {
    let (Ok(mono_path), Ok(Some(prose_path))) = (find_font(), find_prose_font()) else {
        return;
    };
    let key = face_key(18, scene_cut(in_family(100, Family::Prose)));
    let prose = open_face(&prose_path, key).expect("the prose face opens");
    let mono = open_face(&mono_path, key.mono()).expect("the coding face opens");

    let every: Vec<char> = ['a', 'é', '—', '\u{e123}']
        .into_iter()
        .chain(PAGE_FURNITURE.iter().copied())
        .collect();
    for c in every {
        let face = substituted(key, |_| Some(&prose.font), c);
        let (font, file) = if face == key {
            (&prose.font, &prose_path)
        } else {
            (&mono.font, &mono_path)
        };

        // The painter opens `face` from this file...
        assert_eq!(
            face_file(face, &mono_path, Some(&prose_path)),
            file.as_path(),
            "{c:?} is drawn out of a different file than it is measured in"
        );
        // ...the pen steps by that same font's advance for the character...
        let mut buf = [0u8; 4];
        let t = c.encode_utf8(&mut buf);
        let step = advance_in(Some(font), 0, t, 100);
        // ...and that is exactly the ink the blit puts down, so a substituted
        // glyph cannot overhang the space the measure reserved for it.
        let ink = font
            .render(t)
            .blended(Color::RGB(255, 255, 255))
            .expect("the resolved face rasterises the character it was chosen for");
        assert_eq!(ink.width() as i32, step, "{c:?} is {} of ink in a {step} step", ink.width());
    }
}

/// The gate on the hot path: ASCII never reaches the glyph lookup.
///
/// Two claims, and the second is the one worth a test. The answer is the face
/// the run named — but it is reached *without the font being found at all*,
/// which is the hash lookup and the C call this is here to save on every
/// visible character of every frame. The closure below records being asked,
/// so a rewrite that resolves first and gates afterwards fails here rather
/// than in a profile nobody takes.
#[test]
fn no_ascii_character_ever_leaves_the_face_its_run_named() {
    let key = face_key(18, scene_cut(in_family(100, Family::Prose)));
    let asked = std::cell::Cell::new(false);
    let never = |_| {
        asked.set(true);
        None::<&Font<'static>>
    };
    for c in (0u8..=127).map(char::from) {
        assert_eq!(substituted(key, never, c), key, "{c:?} was substituted");
    }
    assert!(!asked.get(), "an ASCII character reached the glyph lookup");

    // A mono run is the other free case, and for every character rather than
    // only the ASCII ones: there is no other family to substitute *to*.
    let mono = key.mono();
    for &c in PAGE_FURNITURE.iter().chain(&['\u{e123}', 'é']) {
        assert_eq!(substituted(mono, never, c), mono, "{c:?} left the coding face");
    }
    assert!(!asked.get(), "a run already in the coding face reached the glyph lookup");
}

/// What makes the gate above sound: the face this box actually found covers
/// every printable ASCII character, so skipping the lookup for them cannot
/// hide a missing glyph.
///
/// It is a property of [`PROSE_CANDIDATES`] and not of ASCII. A display face,
/// an icon face or a subsetted webfont added to that list fails here, which is
/// the signal to delete the gate rather than widen it.
#[test]
fn the_prose_face_covers_every_printable_ascii_character() {
    let Ok(Some(path)) = find_prose_font() else {
        return;
    };
    let key = face_key(18, scene_cut(in_family(100, Family::Prose)));
    let face = open_face(&path, key).expect("the prose face opens");
    for c in (0x20u8..=0x7e).map(char::from) {
        assert!(
            face.font.find_glyph(c).is_some(),
            "{} has no glyph for {c:?}, so the ASCII gate in `substituted` hides a tofu",
            path.display()
        );
    }
}

/// The icons Claude Code draws its interface out of, in the built-in
/// terminal, in whatever font the editor is set in.
///
/// This is the bug named on [`SYMBOL_CANDIDATES`], asserted from both ends.
/// The coding face has none of these — that is the first assertion, and it
/// is what makes the rest of the test mean anything — so before there was a
/// chain to fall through to, [`Renderer::draw_glyph_in`] blitted whatever
/// SDL_ttf handed back for a glyph the font does not have, which is a tofu
/// box. An empty chain is exactly that state, and it is the second
/// assertion: delete [`SYMBOL_CANDIDATES`] and the third one fails.
///
/// Every character here is one this editor is asked to draw sixty times a
/// second while an agent is running in a pane, and not one of them is in the
/// Private Use Area — which is why choosing a Nerd Font never helped. A Nerd
/// Font patch adds the PUA and leaves Miscellaneous Technical and Dingbats
/// exactly as it found them.
#[test]
fn the_icons_a_terminal_agent_draws_are_found_outside_the_coding_font() {
    const ICONS: &[char] = &[
        '\u{23fa}', // ⏺ the bullet on a tool call
        '\u{23bf}', // ⎿ the elbow under its result
        '\u{2610}', // ☐ a todo
        '\u{2612}', // ☒ a finished one
        '\u{29c9}', // ⧉
        '\u{23f5}', // ⏵
        '\u{273b}', // ✻ the spinner, and the three frames after it
        '\u{273d}', // ✽
        '\u{2722}', // ✢
        '\u{2733}', // ✳
    ];
    let paths = find_symbol_fonts();
    // Not `if paths.is_empty() { return }`, which is how this test would
    // pass by not running — including on the machine the bug was reported
    // from, and including with the fix taken back out. Every macOS entry in
    // [`SYMBOL_CANDIDATES`] ships with the OS, so an empty chain there is a
    // stale list, which is this same bug arriving by a different door.
    // Elsewhere the list is a best guess at a desktop install and a box
    // without those two files has genuinely nothing to be checked against.
    if cfg!(target_os = "macos") {
        assert!(!paths.is_empty(), "macOS has all of {SYMBOL_CANDIDATES:?}");
    } else if paths.is_empty() {
        return;
    }
    let font = find_font().expect("a monospace font, or nothing draws at all");
    let coding = open_face(&font, FaceKey::body(18, false)).expect("the body face opens");
    let mut cache = HashMap::new();

    for &c in ICONS {
        // The premise. If a coding font ever does grow these, this line is
        // the one that says so — and the fallback below becomes dead weight
        // rather than the only reason the character is on screen.
        assert!(
            coding.font.find_glyph(c).is_none(),
            "{} has U+{:04X} after all; the fallback below is no longer what draws it",
            font.display(),
            c as u32
        );
        // With no chain — which is what this renderer had — there is nowhere
        // else to look, and the cell is a tofu.
        assert!(
            symbol_face(&mut cache, &[], 18, c).is_none(),
            "an empty chain answered for U+{:04X}",
            c as u32
        );
        assert!(
            symbol_face(&mut cache, &paths, 18, c).is_some(),
            "nothing in {paths:?} has U+{:04X}, so it still draws as a tofu",
            c as u32
        );
    }
}

/// A substitution **reuses** a face key rather than minting one, so the
/// bound on [`Renderer::faces`] survives it.
///
/// The failure it prevents is the quiet one that [`MAX_FACES`] exists for: a
/// fallback that built a key of its own — a third family bit, a nudged point
/// size — would push the live set past a cap sized for the closed space, and
/// [`cached_face`] would answer by emptying the whole cache and
/// re-rasterising the screen, every few frames, forever.
#[test]
fn a_substitution_reuses_a_face_key_the_cache_bound_already_counted() {
    let mut keys = std::collections::HashSet::new();
    for &pct in &SCALE_STEPS {
        for bold in [false, true] {
            for italic in [false, true] {
                for family in [Family::Mono, Family::Prose] {
                    let cut = scene_cut(Style {
                        bold,
                        italic,
                        family,
                        ..style(pct, false, false)
                    });
                    keys.insert(face_key(18, cut));
                }
            }
        }
    }
    assert_eq!(keys.len(), MAX_FACES, "the closed key space is not what it was");
    for k in &keys {
        assert!(
            keys.contains(&k.mono()),
            "substituting out of {k:?} names a face outside the bound"
        );
        // And it is the same cut but for the family, which is what makes it a
        // key that was already counted rather than one that happens to fit.
        assert_eq!(k.mono().point_size, k.point_size);
        assert_eq!(k.mono().style, k.style & 3);
        assert!(!k.mono().prose());
    }
}

/// Eight pixels a character, sixteen a line — the fake metric every wrapping
/// test in `crates/gui` is written against.
struct Eight;

impl Measure for Eight {
    fn advance(&self, text: &str, _style: Style) -> i32 {
        text.chars().count() as i32 * 8
    }
    fn line(&self, _style: Style) -> (i32, i32) {
        (16, 12)
    }
}

/// `Piece::start` and `Piece::end` are byte offsets into a run's string, and
/// `draw_text_frame` slices with them.
///
/// The doc comment on `Piece` promises they are always on character
/// boundaries, and the painter's `text.get(..)` is written not to trust it —
/// but a promise nothing checks is a promise that quietly stops being true.
/// This is the check, at the widths where it would break: one pixel, where
/// every word overflows and `wrap` falls into its per-character path, and a
/// few just wide enough to break in the middle of a multi-byte word.
#[test]
fn every_piece_of_a_wrapped_paragraph_starts_and_ends_on_a_character_boundary() {
    let runs = vec![
        Run::Text {
            text: "漢字 café — naïve 🙂🙂 x".into(),
            style: style(100, false, false),
            tag: None,
        },
        Run::Text {
            text: "e\u{301}e\u{301}e\u{301}".into(),
            style: style(200, true, false),
            tag: None,
        },
    ];
    let mut scene = Scene::default();
    let text = scene.push(Node::Text {
        runs: runs.clone(),
        align: Align::Start,
    });
    let root = scene.push(Node::Block(Block {
        children: vec![text],
        width: Length::Fill,
        ..Block::default()
    }));
    scene.set_root(root);

    for w in [1, 7, 8, 9, 16, 41, 400] {
        let laid = zemacs_gui::layout(
            &scene,
            GuiRect {
                x: 0,
                y: 0,
                w,
                h: 4000,
            },
            &Eight,
        );
        for f in &laid.frames {
            for line in &f.lines {
                for p in &line.pieces {
                    let Some(Run::Text { text, .. }) = runs.get(p.run) else {
                        continue;
                    };
                    assert!(
                        text.get(p.start..p.end).is_some(),
                        "at width {w}, piece {}..{} does not slice {text:?}",
                        p.start,
                        p.end
                    );
                }
            }
        }
    }
}
