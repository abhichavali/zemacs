//! Overlays: display strings, faces, images and the rows they claim, folds,
//! type scale and line attributes.

use super::*;

// --- overlays ---------------------------------------------------------

/// What a row would read as, so a substitution can be asserted on the text.
fn text_of(cells: &[(char, usize)]) -> String {
    cells.iter().map(|&(c, _)| c).collect()
}

#[test]
fn a_display_string_replaces_the_cells_it_covers() {
    let cells = expand_line("** heading", 4);
    // org-modern: the two stars become one glyph, and the space after them
    // is deliberately outside the range so the text does not move.
    let subs = vec![(0, 2, "◉".to_string())];
    let out = substitute(&cells, &subs);
    assert_eq!(text_of(&out), "◉ heading");
    // Every cell of the substitution is attributed to its start, so a
    // cursor anywhere inside the hidden range lands on the first of them...
    assert_eq!(visual_col(&out, 0), 0);
    assert_eq!(visual_col(&out, 1), 0);
    // ...and everything after it keeps a column of its own.
    assert_eq!(visual_col(&out, 2), 1);
    assert_eq!(visual_col(&out, 3), 2);
}

/// An image reserves blanks rather than drawing anything here: the blit
/// happens over them, and reserving is what stops the text after an equation
/// being painted on.
#[test]
fn a_substitution_can_be_wider_or_narrower_than_what_it_hides() {
    let cells = expand_line("see $x^2$ here", 4);
    let wide = substitute(&cells, &[(4, 9, " ".repeat(10))]);
    assert_eq!(text_of(&wide), format!("see{}here", " ".repeat(12)));
    let narrow = substitute(&cells, &[(4, 9, "x".to_string())]);
    assert_eq!(text_of(&narrow), "see x here");
    // The column the blit goes in, and the one the text after it resumes at.
    assert_eq!(visual_col(&narrow, 4), 4);
    assert_eq!(visual_col(&narrow, 9), 5);
}

#[test]
fn an_empty_substitution_hides_the_text_entirely() {
    let cells = expand_line("secret", 4);
    assert_eq!(text_of(&substitute(&cells, &[(0, 6, String::new())])), "");
}

#[test]
fn substitutions_are_applied_in_order_and_overlaps_are_dropped() {
    let cells = expand_line("abcdefgh", 4);
    let out = substitute(&cells, &[(1, 3, "X".into()), (5, 7, "Y".into())]);
    assert_eq!(text_of(&out), "aXdeYh");
    // The second starts inside the first: first start wins, and the loser is
    // ignored rather than half-applied.
    let out = substitute(&cells, &[(1, 5, "X".into()), (3, 7, "Y".into())]);
    assert_eq!(text_of(&out), "aXfgh");
}

#[test]
fn tabs_inside_a_substitution_disappear_with_it() {
    let cells = expand_line("a\tb", 4);
    assert_eq!(text_of(&cells), "a   b");
    assert_eq!(text_of(&substitute(&cells, &[(1, 2, "-".into())])), "a-b");
}

#[test]
fn overlay_runs_are_clipped_and_rebased_onto_the_line() {
    // A buffer where line 2 is chars [6, 10).
    let overlays = vec![overlay(1, 0, 20), overlay(2, 7, 8), overlay(3, 10, 12)];
    let runs = overlays_for_line(&overlays, 6, 10);
    assert_eq!(
        runs.iter().map(|&(s, e, o)| (o.id, s, e)).collect::<Vec<_>>(),
        // The third only touches the newline and the line after it.
        vec![(1, 0, 4), (2, 1, 2)]
    );
}

/// An empty line is `[start, start)`, so the half-open test rejects every
/// overlay ever made and a blank line could carry none: the diagnostic on
/// the empty line where the bracket went unclosed, the band org draws behind
/// a separator, the mark in the gutter. Emacs draws all three.
#[test]
fn an_overlay_on_an_empty_line_is_still_on_it() {
    // Line 2 of "a\n\nb" is the blank one: chars [2, 2), with the newline it
    // owns at 2. An overlay put there spans that newline, because there is
    // nothing else on the line to span.
    let overlays = vec![overlay(1, 2, 3)];
    let runs = overlays_for_line(&overlays, 2, 2);
    // Zero-width, and that is the honest answer: there is no cell under it,
    // so a *face* still paints nothing. What this feeds is the payloads that
    // never needed a character — the band, the prefix, the gutter mark.
    assert_eq!(
        runs.iter().map(|&(s, e, o)| (o.id, s, e)).collect::<Vec<_>>(),
        vec![(1, 0, 0)]
    );
    // The sibling loop has to agree, or the line is styled by one of them
    // and measured by the other.
    let mut band = overlay(2, 2, 3);
    band.line_background = Some(HlKind::Code);
    band.gutter = Some("!".into());
    let banded = [band];
    let style = line_style(&banded, 2, 2);
    assert_eq!(style.background, Some(HlKind::Code));
    assert_eq!(style.gutter, Some(("!", None)));
}

/// A rule is over the line its overlay starts on and none of the others it is on, and a
/// bar is beside all of them.
#[test]
fn a_rule_is_over_the_first_line_and_a_bar_beside_all() {
    let mut cell = overlay(1, 4, 12);
    (cell.line_rule, cell.line_bar) = (true, Some(HlKind::Keyword));
    let got = [(0, 3), (4, 7), (8, 12)].map(|(a, b)| {
        let overlays = [cell.clone()];
        let style = line_style(&overlays, a, b);
        (style.rule, style.bar.is_some())
    });
    assert_eq!(got, [(false, false), (true, true), (false, true)]);
}

/// A mark in the gutter takes the overlay's face, and one of its own over that,
/// so that a breakpoint's dot can be red beside code that is not.
#[test]
fn a_gutter_mark_can_have_a_colour_the_text_does_not() {
    let mut dot = overlay(1, 0, 3);
    dot.gutter = Some("●".into());
    dot.face = Some(HlKind::Warning);
    assert_eq!(line_style(&[dot.clone()], 0, 3).gutter, Some(("●", Some(HlKind::Warning))));
    dot.gutter_face = Some(HlKind::Error);
    assert_eq!(line_style(&[dot], 0, 3).gutter, Some(("●", Some(HlKind::Error))));
}

/// The other three quarters of the same test: an empty line is the *only*
/// place the half-open rule bends, and every boundary it protects is still
/// where it was.
#[test]
fn the_empty_line_rule_does_not_leak_onto_lines_with_width() {
    // Ends exactly where the line starts: it belongs to the line before,
    // empty line or not.
    assert!(overlays_for_line(&[overlay(1, 0, 2)], 2, 2).is_empty());
    assert!(overlays_for_line(&[overlay(1, 0, 2)], 2, 6).is_empty());
    // Starts exactly at the end of a line that has width: it is on the
    // newline, which is the next line's business.
    assert!(overlays_for_line(&[overlay(1, 6, 8)], 2, 6).is_empty());
    assert_eq!(line_style(&[overlay(1, 6, 8)], 2, 6), LineStyle::default());
    // Zero-length, on the empty line, at its start: still nothing. It ends
    // where it begins, and "ended before this line" is the same rule.
    assert!(overlays_for_line(&[overlay(1, 2, 2)], 2, 2).is_empty());
    // An overlay reaching *through* the blank line from an earlier one was
    // never the broken case, and is still found.
    assert_eq!(overlays_for_line(&[overlay(1, 0, 9)], 2, 2).len(), 1);
}

#[test]
fn the_most_recent_overlay_wins_per_attribute() {
    let mut first = overlay(1, 0, 4);
    first.face = Some(HlKind::Keyword);
    first.background = Some(HlKind::Modeline);
    let mut second = overlay(2, 2, 4);
    second.background = Some(HlKind::Comment); // no face of its own
    let overlays = vec![first, second];
    let runs = overlays_for_line(&overlays, 0, 4);
    let theme = Theme::default();
    let ink = |k| Some(theme.color(k, [0.0; 3]));
    let at = |src| overlay_face(&runs, src, &theme, [0.0; 3]);
    // Only the first covers cell 0.
    assert_eq!(
        at(0),
        (Some(HlKind::Keyword), ink(HlKind::Keyword), ink(HlKind::Modeline))
    );
    // Both cover cell 2: the later background wins, and the earlier
    // foreground survives because the later one never claimed it.
    assert_eq!(
        at(2),
        (Some(HlKind::Keyword), ink(HlKind::Keyword), ink(HlKind::Comment))
    );
    assert_eq!(overlay_face(&[], 0, &theme, [0.0; 3]), (None, None, None));
}

/// A literal colour is the terminal's, and it outranks a face for the same
/// reason it exists: the child chose `#112233` and no entry of `face-list`
/// says that. The face is still reported, because it picks the *font* — an
/// overlay that is bold by face and red by grid is both.
#[test]
fn a_literal_colour_beats_a_face_name_on_the_same_overlay() {
    let mut o = overlay(1, 0, 4);
    o.face = Some(HlKind::Keyword);
    o.fg_rgb = Some([0.1, 0.2, 0.3]);
    o.bg_rgb = Some([0.4, 0.5, 0.6]);
    let overlays = vec![o];
    let runs = overlays_for_line(&overlays, 0, 4);
    assert_eq!(
        overlay_face(&runs, 0, &Theme::default(), [0.0; 3]),
        (
            Some(HlKind::Keyword),
            Some([0.1, 0.2, 0.3]),
            Some([0.4, 0.5, 0.6])
        )
    );
}

#[test]
fn an_image_reserves_at_least_one_cell() {
    assert_eq!(picture_cells(0, 10), 1);
    assert_eq!(picture_cells(1, 10), 1);
    assert_eq!(picture_cells(10, 10), 1);
    assert_eq!(picture_cells(11, 10), 2);
    // A degenerate cell width must not divide by zero.
    assert_eq!(picture_cells(11, 0), 11);
}

/// Rows of variable height, as the one integer they turned out to be.
///
/// `line_h = 20`, `ascent = 15`: a row offers 15 pixels above the baseline
/// and 5 below, which is roughly what a 14pt monospace face reports.
#[test]
fn an_image_claims_rows_above_its_baseline_and_none_below() {
    let rows = |h, depth| image_rows(h, depth, 20, 15);
    // Everything that fits under the ascent is one row — every inline
    // fragment, since `$x_1$` is typeset at the text's own size.
    assert_eq!(rows(0, 0), 1);
    assert_eq!(rows(15, 0), 1);
    // ...including one that is *taller than the line* but hangs the excess
    // below the baseline, which is exactly what `depth` is for. This is the
    // case the old `h <= line_h` test got wrong.
    assert_eq!(rows(19, 4), 1);
    // Past the ascent, whole rows, and they are claimed upward.
    assert_eq!(rows(16, 0), 2);
    assert_eq!(rows(35, 0), 2);
    assert_eq!(rows(36, 0), 3);
    // Depth is free: it lands in the last row's descender space.
    assert_eq!(rows(40, 5), 2);
    // Degenerate inputs must neither divide by zero nor go below one row.
    assert_eq!(rows(0, 99), 1);
    assert_eq!(image_rows(100, 0, 0, 15), 86);
}

/// The placement rule, spelled the way [`Renderer::draw_image`] computes it,
/// so the two cannot drift: the image's baseline is the last row's baseline.
#[test]
fn a_tall_image_grows_into_its_own_rows_and_never_over_the_line_above() {
    let (line_h, ascent) = (20, 15);
    let iy = |h: i32, depth: i32| {
        let rows = image_rows(h as u32, depth as u32, line_h, ascent) as i32;
        (rows - 1) * line_h + ascent + depth - h
    };
    // An inline fragment sits on the baseline and hangs `depth` below it —
    // 15 - 12 = 3 pixels down from the top of its one row.
    assert_eq!(iy(12, 0), 3);
    assert_eq!(iy(19, 4), 0);
    // A display equation never starts above the top of the block it was
    // given, which is the whole point: `>= 0` is "does not paint over the
    // line above", and `< line_h` is "does not leave a blank row under it".
    for h in 1..400 {
        let top = iy(h, 0);
        assert!((0..line_h).contains(&top), "{h}px starts at {top}");
    }
}

/// Both halves of [`evict_images`], and the second is the one worth a test.
///
/// A texture for a bitmap core has finished with must go, or a session that
/// previews its way down a long org file holds every equation it has ever
/// shown in VRAM until it exits. That is the half a `retain` obviously does.
///
/// The half a *wrong* retain gets wrong is the logo: it is live, and it is
/// live through none of the roots a renderer would think to walk — no overlay
/// and no scene names it, it simply belongs to the editor. Anything here that
/// re-derived "still in use" from the buffer would evict it, and the symptom
/// would be the dashboard's picture going missing some frames after startup,
/// nowhere near this function. So the predicate is core's own answer and this
/// is what pins it there.
///
/// `None` textures throughout: the entries are what is being evicted, and a
/// real one would need a window.
#[test]
fn a_texture_survives_exactly_as_long_as_the_bitmap_it_was_uploaded_from() {
    // Image 1 is live through an overlay; image 2 through the dashboard's
    // logo and nothing else; image 3 is an id core no longer has at all.
    let mut ed = typeset("$x^2$\n", 55, (0, 6));
    ed.add_image(2, zemacs_core::Image { width: 8, height: 8, depth: 0, rgba: Vec::new() });
    ed.dashboard.logo = Some(2);
    assert!(ed.has_image(1) && ed.has_image(2) && !ed.has_image(3));

    let mut cache: HashMap<ImageId, Option<Texture<'static>>> =
        [1, 2, 3].into_iter().map(|id| (id, None)).collect();
    evict_images(&mut cache, &ed);
    assert!(cache.contains_key(&1), "evicted a texture an overlay still names");
    assert!(cache.contains_key(&2), "evicted the dashboard's logo");
    assert!(!cache.contains_key(&3), "kept a texture whose bitmap core has dropped");
}

/// The counting side of an inline image, which is the half that was missing:
/// the draw loop grew a line to hold its equation and [`line_rows`] charged
/// it the rows its *text* needed, so the pane advertised a `viewport_lines`
/// bigger than what it drew — and that is the number core clamps `scroll`
/// against, so the view could run off the end of the file.
///
/// The sibling of `a_scaled_line_claims_whole_extra_rows` and of
/// `a_folded_line_occupies_no_row_but_is_still_a_line`: a fold is a height of
/// zero, a scale is a height of two, and a display equation is a height its
/// text has no opinion about at all.
#[test]
fn a_display_equation_is_counted_by_the_rows_it_grew_its_line_by() {
    let set = Settings { line_numbers: false, ..Settings::default() };
    let text = "intro\n$$x^2$$\nafter\ntail\n";
    // The fragment is line 1, chars 6..13.
    let ed = typeset(text, 55, (6, 13));
    let m = pane_metrics(&ed, 1);
    let plain = Buffer::from_str(text);

    // 55 pixels over a 15-pixel ascent and a 20-pixel row: one row for the
    // baseline and two claimed upward.
    assert_eq!(image_tall(m, &ed.buffer, 1), 3);
    assert_eq!(line_rows(m, &ed.buffer, 1, 40, false, 4), 3);
    // ...and only that line. Its neighbours are one row each, as before.
    assert_eq!(line_rows(m, &ed.buffer, 0, 40, false, 4), 1);
    assert_eq!(line_rows(m, &ed.buffer, 2, 40, false, 4), 1);

    // The number core clamps `scroll` against. Five rows of pane hold five
    // plain lines and three of these, because the equation eats three of the
    // five — so `len_lines - viewport_lines` stops the view two lines
    // earlier, which is where the last line is actually on screen.
    assert_eq!(visible_lines(m, &plain, (0, 0), 5, 40, &set), 5);
    assert_eq!(visible_lines(m, &ed.buffer, (0, 0), 5, 40, &set), 3);
    // A pane that cannot hold the equation at all still counts it as a line,
    // exactly as a line taller than the pane always has, or scrolling would
    // stop dead on it.
    assert_eq!(visible_lines(m, &ed.buffer, (1, 0), 2, 40, &set), 1);

    // The fast path in `visible_lines` must not swallow this: truncation with
    // an image on a line is *not* one row per line, and skipping the walk is
    // what made the count the pane's full height regardless.
    assert!(ed.buffer.overlays().iter().any(reshapes_lines));

    // A fragment spanning several source lines is charged only the shortfall,
    // because the substitution already blanked one row per line it covers.
    // `\begin{equation}` is the case: three source lines, three rows wanted,
    // nothing extra to buy.
    let eq = typeset("intro\n\\begin{equation}\nx^2\n\\end{equation}\nafter\n", 55, (6, 40));
    let m = pane_metrics(&eq, 1);
    assert_eq!(image_tall(m, &eq.buffer, 1), 1, "two blank rows already bought");
    // ...and the continuation lines claim nothing of their own: the bitmap
    // belongs to the line it starts on.
    assert_eq!(image_tall(m, &eq.buffer, 2), 1);
    assert_eq!(image_tall(m, &eq.buffer, 3), 1);
    // ...unless those rows are folded away, as `org-latex` does to a display
    // fragment's source. A hidden row buys nothing, so the first line pays
    // for the whole picture — or the equation's lower rows land on the
    // line after the fold, which was a heading in the report.
    let mut folded = eq;
    let ov = folded.buffer.overlays()[0].id;
    folded.apply(zemacs_core::EditorCommand::Overlay(zemacs_core::OverlayEdit::Fold(ov, true)));
    let m = pane_metrics(&folded, 1);
    assert_eq!(image_tall(m, &folded.buffer, 1), 3, "folded rows are not bought rows");
    assert_eq!(line_rows(m, &folded.buffer, 2, 40, false, 4), 0, "the source rows are hidden");

    // No bitmap yet — the fragment has been marked and not rasterised — is a
    // line of ordinary text, which is what `display_subs` in core already
    // counts. Nothing claims a row it is not going to draw in.
    let mut cold = Editor::new();
    cold.buffer = Buffer::from_str(text);
    let ov = cold.make_overlay(6, 13);
    cold.apply(zemacs_core::EditorCommand::Overlay(
        zemacs_core::OverlayEdit::Image(ov, Some(1)),
    ));
    assert_eq!(image_tall(pane_metrics(&cold, 1), &cold.buffer, 1), 1);
}

/// A folded line occupies no row, which is the one thing an overlay could
/// not say before: every other payload swaps cells for cells, and this makes
/// rows stop existing.
///
/// Asserted through `visible_lines` rather than through `line_rows`, because
/// the number that matters is the one core clamps `scroll` against — a fold
/// that hid rows without also being counted as the buffer lines it spans
/// would make the bottom of the file unreachable.
#[test]
fn a_folded_line_occupies_no_row_but_is_still_a_line() {
    let text = "a\nb\nc\nd\ne\nf\n";
    let set = Settings::default(); // truncating, one row per drawn line
    let plain = Buffer::from_str(text);
    let mut ed = Editor::new();
    let m = pane_metrics(&ed, 1);
    // Four rows of pane, nothing folded: four lines.
    assert_eq!(visible_lines(m, &plain, (0, 0), 4, 20, &set), 4);

    // Fold "b" and "c" under "a" — chars 0..5 of "a\nb\nc\n…".
    ed.buffer = Buffer::from_str(text);
    let id = ed.make_overlay(0, 5);
    ed.apply(zemacs_core::EditorCommand::Overlay(
        zemacs_core::OverlayEdit::Fold(id, true),
    ));
    let m = pane_metrics(&ed, 1);
    // Six buffer lines now fit in four rows: a, (b), (c), d, e, f — the two
    // hidden ones cost nothing and are still counted, so `scroll` can step
    // past them.
    assert_eq!(visible_lines(m, &ed.buffer, (0, 0), 4, 20, &set), 6);
    // The contrast, in a two-row pane: two lines without the fold, four
    // with it, because two of the four are free.
    assert_eq!(visible_lines(m, &plain, (0, 0), 2, 20, &set), 2);
    assert_eq!(visible_lines(m, &ed.buffer, (0, 0), 2, 20, &set), 4);
    // The head line is drawn, the two under it are not, the rest are.
    let folded = |l: usize| fold_hiding(ed.buffer.overlays(), ed.buffer.line_start(l));
    assert_eq!((folded(0), folded(1), folded(2), folded(3)),
               (None, Some(0), Some(0), None));
    // ...and it says so, on the line that is still drawn.
    assert!(fold_starts_in(ed.buffer.overlays(), 0, 1));
    assert!(!fold_starts_in(ed.buffer.overlays(), 2, 3));
}

// --- typesetting ------------------------------------------------------

/// A scaled line's grid: wider cells, fewer columns, more rows — and every
/// one of them a whole number, which is the entire design. Nothing in the
/// renderer ever holds a fractional row height.
#[test]
fn a_scaled_line_is_wider_and_taller_by_whole_cells() {
    // A hundred pixels of text width and a ten-pixel cell.
    let at = |pct| {
        line_box(
            &LineStyle {
                scale: pct,
                ..Default::default()
            },
            100,
            10,
        )
    };
    // Body size, and the case that matters most: identical to what this was
    // before any of it existed. `0` is "nothing claimed a size".
    let body = LineBox { cw: 10, tall: 1, indent: 0, cols: 10 };
    assert_eq!(at(0), body);
    assert_eq!(at(100), body);
    // 1.5×: fifteen-pixel cells, so six fit where ten did, and the line
    // claims two rows because its em box is one and a half of them.
    assert_eq!(at(150), LineBox { cw: 15, tall: 2, indent: 0, cols: 6 });
    // 2× is *still* two rows — `ceil`, so nothing between 1 and 2 costs a
    // third — and 2.5× is three.
    assert_eq!(at(200), LineBox { cw: 20, tall: 2, indent: 0, cols: 5 });
    assert_eq!(at(250), LineBox { cw: 25, tall: 3, indent: 0, cols: 4 });
    // A degenerate cell must not make a zero-wide one two divisions later.
    assert_eq!(line_box(&LineStyle::default(), 100, 0).cw, 1);
}

/// A prefix takes its own width off the front, and the columns left over are
/// the ones every loop downstream counts in — which is what makes a wrapped
/// quotation line up under itself instead of under the pane's edge.
#[test]
fn a_line_prefix_takes_columns_off_the_front() {
    let quote = |scale| LineStyle {
        scale,
        prefix: Some(("| ", None)),
        ..Default::default()
    };
    assert_eq!(
        line_box(&quote(0), 100, 10),
        LineBox { cw: 10, tall: 1, indent: 20, cols: 8 }
    );
    // Measured in the line's *own* cells, so an indented heading is indented
    // by heading-sized ones and its bar lines up with its type.
    assert_eq!(
        line_box(&quote(150), 100, 10),
        LineBox { cw: 15, tall: 2, indent: 30, cols: 4 }
    );
}

/// The property this one exists *because of*: a gutter mark must be invisible
/// to layout. A diagnostic dot arrived as a `line-prefix` first, and that put
/// every marked line a column out from the code around it — so the whole
/// claim of `gutter` is that this box is the unmarked one, byte for byte.
#[test]
fn a_gutter_mark_takes_no_columns_off_the_line() {
    let marked = LineStyle {
        gutter: Some(("●", Some(HlKind::Constant))),
        ..Default::default()
    };
    assert_eq!(
        line_box(&marked, 100, 10),
        line_box(&LineStyle::default(), 100, 10)
    );
    // And a line wearing both is indented by the prefix alone.
    let both = LineStyle { prefix: Some(("| ", None)), ..marked };
    assert_eq!(line_box(&both, 100, 10).indent, 20);
}

/// The line attributes, resolved the way the draw loop resolves them.
#[test]
fn line_attributes_take_the_widest_scale_and_the_latest_of_the_rest() {
    let mut small = overlay(1, 0, 4);
    small.scale = Some(125);
    small.line_background = Some(HlKind::Code);
    let mut big = overlay(2, 2, 4);
    big.scale = Some(150);
    let mut last = overlay(3, 0, 4);
    last.scale = Some(100);
    last.line_background = Some(HlKind::Comment);
    let all = [small, big, last];
    let style = line_style(&all, 0, 4);
    // The widest wins rather than the latest, and it is the one place this
    // file departs from "most recent wins": the row block has to hold every
    // run on the line, so a later body-size overlay must not be able to clip
    // an earlier heading's glyphs into the line underneath.
    assert_eq!(style.scale, 150);
    // Everything else is last-wins, exactly as a face is.
    assert_eq!(style.background, Some(HlKind::Comment));
    // An overlay that only *touches* the line still styles it: that is what
    // lets org scale a heading with an overlay over its stars.
    let mut stars = overlay(4, 0, 1);
    stars.scale = Some(200);
    let one = [stars];
    assert_eq!(line_style(&one, 0, 40).scale, 200);
    assert_eq!(line_style(&[], 0, 4), LineStyle::default());
}

/// Weight and slant stack per attribute the way a face does — and `normal`
/// is a claim, which is the whole reason they are tri-state.
#[test]
fn weight_and_slant_stack_per_attribute_like_a_face() {
    let mut first = overlay(1, 0, 4);
    first.bold = Some(true);
    first.italic = Some(true);
    let mut second = overlay(2, 2, 4);
    second.bold = Some(false); // upright, deliberately
    let both = [first, second];
    let runs = overlays_for_line(&both, 0, 4);
    let plain = FaceStyle::default();
    assert_eq!(overlay_emphasis(&runs, 0, plain), (true, true));
    // The later overlay takes the bold off and leaves the italic alone,
    // which is the difference between `Some(false)` and `None`.
    assert_eq!(overlay_emphasis(&runs, 2, plain), (false, true));
    assert_eq!(overlay_emphasis(&[], 0, plain), (false, false));
}

/// The face the theme styled is the bottom of that same stack, which is the
/// whole of how `(set-face "keyword" ... :bold t)` reaches a glyph.
#[test]
fn a_styled_face_is_the_bottom_of_the_emphasis_stack() {
    let bold_face = FaceStyle { bold: true, italic: false };
    // Nothing overlaying it: the face is the answer.
    assert_eq!(overlay_emphasis(&[], 0, bold_face), (true, false));

    let mut says_nothing = overlay(1, 0, 4);
    says_nothing.italic = Some(true); // and nothing about weight
    let quiet = [says_nothing];
    let runs = overlays_for_line(&quiet, 0, 4);
    // Bold from the face, italic from the overlay — they stack rather than
    // one winning the whole cell.
    assert_eq!(overlay_emphasis(&runs, 0, bold_face), (true, true));

    // An overlay that says `normal` out loud still straightens it, which is
    // the reason the overlays are tri-state at all.
    let mut says_upright = overlay(2, 0, 4);
    says_upright.bold = Some(false);
    let loud = [says_upright];
    let runs = overlays_for_line(&loud, 0, 4);
    assert_eq!(overlay_emphasis(&runs, 0, bold_face), (false, false));
}

/// The counting side of a scaled line. `visible_lines` and `line_rows` have
/// to spend the same rows on it that the draw loop does, or `scroll` clamps
/// against a screen nobody is looking at.
///
/// The same thing `a_folded_line_occupies_no_row_but_is_still_a_line`
/// asserts, pointing the other way: a fold is a height of zero and a scale
/// is a height of two.
#[test]
fn a_scaled_line_claims_whole_extra_rows() {
    let text = "one\ntwo\nthree\nfour\n";
    let set = Settings::default(); // truncating, one row per body line
    let plain = Buffer::from_str(text);
    let mut ed = Editor::new();
    ed.buffer = Buffer::from_str(text);
    // Over "one" alone — a heading's stars, in the shape org-modern uses.
    let id = ed.make_overlay(0, 3);
    ed.apply(zemacs_core::EditorCommand::Overlay(
        zemacs_core::OverlayEdit::Scale(id, Some(150)),
    ));

    // A hundred pixels of text at a ten-pixel cell. Four rows of pane: the
    // heading eats two of them, so three buffer lines are on screen where
    // four were.
    let m = pane_metrics(&ed, 10);
    assert_eq!(visible_lines(m, &plain, (0, 0), 4, 100, &set), 4);
    assert_eq!(visible_lines(m, &ed.buffer, (0, 0), 4, 100, &set), 3);
    // ...and everything below it has moved down by the row it took: the
    // rows spent before line 1 are 1 without the scale and 2 with it.
    let spent = |b: &Buffer| line_rows(m, b, 0, 100, false, set.tab_width);
    assert_eq!(spent(&plain), 1);
    assert_eq!(spent(&ed.buffer), 2);
    // Per line, not per buffer: only the line the overlay touches grew.
    assert_eq!(line_rows(m, &ed.buffer, 0, 100, false, 4), 2);
    assert_eq!(line_rows(m, &ed.buffer, 1, 100, false, 4), 1);
    // A scale of exactly body size is not a scale, so the fast path in
    // `visible_lines` is still allowed to skip the whole walk.
    ed.apply(zemacs_core::EditorCommand::Overlay(
        zemacs_core::OverlayEdit::Scale(id, Some(100)),
    ));
    assert!(!ed.buffer.overlays().iter().any(reshapes_lines));
    let m = pane_metrics(&ed, 10);
    assert_eq!(visible_lines(m, &ed.buffer, (0, 0), 4, 100, &set), 4);
}
