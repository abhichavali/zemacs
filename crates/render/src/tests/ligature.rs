//! Ligatures: which operators of a row are drawn as one string, where a run is
//! broken, the bound on the textures, and which fonts join anything at all.

use super::*;

fn row(text: &str) -> Vec<(char, usize)> {
    expand_line(text, 4)
}

/// No caret on the row.
fn nowhere(_: usize) -> bool {
    false
}

/// The runs the draw loop is handed for `text`, as `(run, x)` with cells ten
/// pixels wide. `ink` answers the colour of a column.
fn runs(
    text: &str,
    block: bool,
    caret_at: impl Fn(usize) -> bool,
    ink: impl Fn(usize) -> Color,
) -> Vec<(String, i32)> {
    let row = row(text);
    let mut ops = Operators::default();
    let mut out = Vec::new();
    for (col, &(c, _)) in row.iter().enumerate() {
        if ops.hold(&row, col, block, &caret_at) {
            let ink = (ink(col), Cut::plain(100));
            ops.gather(c, col as i32 * 10, ink, |run, x, _| out.push((run.to_string(), x)));
        }
    }
    out
}

#[test]
fn neighbouring_operators_are_one_run_and_anything_else_ends_it() {
    let found = runs("a->b != c, x::<Y>()", true, nowhere, |_| Color::WHITE);
    let want = [("->", 10), ("!=", 50), ("::<", 120), (">()", 160)];
    assert_eq!(found, want.map(|(s, x)| (s.to_string(), x)));
    // A lone operator, and the punctuation no font joins, stay with the
    // characters around them.
    assert_eq!(operators(&row("a+b"), 1, true, nowhere), (2, false));
    assert_eq!(operators(&row("(\",'"), 0, true, nowhere), (1, false));
    // A group is drawn whole or not at all: see `MAX_RUN`.
    let rule = "=".repeat(MAX_RUN);
    assert_eq!(operators(&row(&rule), 0, true, nowhere), (MAX_RUN, true));
    let rule = "=".repeat(MAX_RUN + 1);
    assert_eq!(operators(&row(&rule), 0, true, nowhere), (MAX_RUN + 1, false));
    assert_eq!(runs(&rule, true, nowhere, |_| Color::WHITE), []);
}

#[test]
fn a_run_breaks_where_the_colour_does() {
    let ink = |col| if col < 3 { Color::RED } else { Color::BLUE };
    let found = runs("a=>>=b", true, nowhere, ink);
    assert_eq!(found, [("=>".to_string(), 10), (">=".to_string(), 30)]);
    // On the last cell of a group both the run before it and it are complete.
    let found = runs("a=>>b", true, nowhere, ink);
    assert_eq!(found, [("=>".to_string(), 10), (">".to_string(), 30)]);
}

#[test]
fn operators_come_apart_under_a_caret_and_rejoin_beside_it() {
    let row = row("a!==b");
    let joined = |block, carets: &[usize]| operators(&row, 1, block, |c| carets.contains(&c)).1;
    // A block covers a character: anywhere on the group is in it.
    for (caret, want) in [(0, true), (1, false), (2, false), (3, false), (4, true)] {
        assert_eq!(joined(true, &[caret]), want, "block at {caret}");
    }
    // A bar sits before its column, so in front of the `!` it is beside them.
    for (caret, want) in [(0, true), (1, true), (2, false), (3, false), (4, true)] {
        assert_eq!(joined(false, &[caret]), want, "bar at {caret}");
    }
    // Several cursors: one of them being in here is enough.
    assert!(!joined(true, &[0, 3]));
    // ...and what is left of a group that came apart is not a group: the `==`
    // after the caret must not join behind it.
    assert_eq!(runs("a!==b", true, |c| c == 1, |_| Color::WHITE), []);
}

#[test]
fn a_faces_run_cache_empties_itself_instead_of_growing_past_its_bound() {
    let mut cache: HashMap<Box<str>, usize> = HashMap::new();
    for i in 0..MAX_FACE_RUNS * 2 + 3 {
        assert_eq!(*bounded(&mut cache, &i.to_string(), || i), i);
        assert!(cache.len() <= MAX_FACE_RUNS);
    }
    // A run it has is found rather than made again.
    let last = (MAX_FACE_RUNS * 2 + 2).to_string();
    bounded(&mut cache, &last, || panic!("made a run that was cached"));
}

/// A font with no ligatures must draw exactly what it drew before there was any
/// of this, and the fallback faces are such fonts: Menlo and SF Mono join
/// nothing, though the ink of their `#` and `&` overlaps its neighbour's.
#[test]
fn only_a_font_with_ligatures_joins_anything() {
    let ops = ["->", "=>", "!=", "==", "===", "::", "//", "<!--", "##", "&&", "%%", "/==", "();"];
    let open = |path: &std::path::Path, style| open_face(path, FaceKey { point_size: 32, style });
    for path in FONT_CANDIDATES.iter().map(PathBuf::from).filter(|p| p.is_file()) {
        for style in 0..4 {
            let face = open(&path, style).expect("a face on this box");
            for op in ops {
                assert!(!joins(&face.font, op), "{} joins {op}", path.display());
            }
            assert!(!face.ligates());
        }
    }
    // And one that has them does, where it is installed.
    let fonts = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Fonts");
    let jetbrains = fonts.join("JetBrainsMonoNerdFontMono-Regular.ttf");
    if jetbrains.is_file() {
        for style in 0..4 {
            let face = open(&jetbrains, style).expect("JetBrains Mono");
            for op in ["->", "=>", "!=", "===", "::", "//", "<!--"] {
                assert!(joins(&face.font, op), "style {style} draws {op} apart");
            }
            assert!(face.ligates());
            assert!(!joins(&face.font, "();"));
            assert!(!joins(&face.font, "========"), "a rule is not an equality");
        }
    }
}
