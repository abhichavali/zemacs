//! Every shipped theme names every face, writes its palette floats to match
//! their hex, and keeps its text legible: each text face's WCAG contrast
//! against the background (and the modeline text's against both bars) clears a
//! floor per kind of face, unless the theme is named in `BELOW_FLOOR` with the
//! ratio its upstream chose.
//!
//! Loading a theme does not reset the one before it: the face table is a table,
//! and a theme is a pile of assignments into it. So a face a theme forgets keeps
//! the *previous* theme's colour — and, since faces grew a weight, its bold and
//! its italic too. The symptom is a single stubbornly wrong-coloured token that
//! appears only when you switch themes in one particular order, which is about
//! as hard to catch by looking as a bug gets.
//!
//! Hence a text scan rather than an evaluation, and the contrast check reads
//! the same source the same way: palette bindings, `set-background`, and the
//! name each `set-face` is given. Loading eleven themes into a
//! real ECL image would prove more, but it would also need an editor to load
//! them into; what actually goes wrong here is a face name left out or misspelt,
//! and that is visible in the source. ponytail: a theme that computed its face
//! names — a `dolist` over a list of pairs — would read as zero mentions and
//! fail this. None does, and the day one does is the day this test earns its
//! upgrade to an evaluation.

use std::path::{Path, PathBuf};

use zemacs_core::HlKind;

fn themes() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/themes");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "lisp"))
        .collect();
    // Sorted so a failure names the same theme on every machine.
    out.sort();
    out
}

/// A face being set, as a theme writes it: `(set-face "keyword"`. The bare word
/// would count the prose in the header comments, which talk about `keyword' and
/// `type' constantly, and the quoted one would count the theme's picture, whose
/// colours are named by face too.
fn set_face(kind: HlKind) -> String {
    format!("(set-face \"{}\"", kind.name())
}

#[test]
fn there_are_themes_to_check() {
    // The scan below passes vacuously if the directory is empty or moves, and a
    // test that cannot fail is worse than no test.
    assert!(themes().len() >= 3, "{:?}", themes());
}

/// `load-theme` reports a missing theme with `message` and carries on, which is
/// right at the prompt — a typo at `M-x theme' should not be an error dialog —
/// and useless for the one in the shipped config, where the same forgiveness
/// means booting into the fallback palette with a line in the message log
/// nobody reads.
#[test]
fn every_theme_the_config_loads_exists() {
    let init = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/init.lisp");
    let src = std::fs::read_to_string(&init).unwrap();
    let names: Vec<&str> = src
        .match_indices("(load-theme \"")
        .filter_map(|(i, m)| src[i + m.len()..].split('"').next())
        .collect();
    assert!(!names.is_empty(), "no theme is loaded at all");
    for name in names {
        let want = format!("{name}.lisp");
        assert!(
            themes().iter().any(|p| p.file_name().unwrap() == want.as_str()),
            "init.lisp loads {name:?}, which is not in runtime/themes"
        );
    }
}

#[test]
fn every_theme_sets_every_core_face() {
    for path in themes() {
        let src = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        for &kind in HlKind::CORE {
            let n = src.matches(&set_face(kind)).count();
            // Exactly once, not merely at least once: a face assigned twice is a
            // theme where one of the two lines is dead and nobody can tell which
            // by reading it.
            assert_eq!(
                n,
                1,
                "{name}: face {:?} appears {n} times, want 1",
                kind.name()
            );
        }
    }
}

/// The UI faces — `cursor`, `region`, `popup` and the rest of `ALL` past the
/// core 22 — are *optional*, and that is the whole difference between this test
/// and the one above.
///
/// Optional because they fall back to the ratio the renderer mixed before they
/// existed: `mix(bg, fg, 0.28)` for a region, `mix(bg, fg, 0.85)` for a cursor.
/// A theme that names none of them looks exactly as it did, which is what let
/// the cursor become themeable without eleven files being rewritten. The bleed
/// that omission would normally cause — theme A's cursor surviving into theme B
/// — is stopped by `load-theme` emptying the table first (`%forget-faces`), not
/// by insisting here.
///
/// So the only thing left to check is the *other* half of the rule above: named
/// twice is a theme with a dead line in it, and that is a mistake whether the
/// face is required or not.
#[test]
fn no_theme_names_a_ui_face_twice() {
    for path in themes() {
        let src = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        for kind in HlKind::ALL.into_iter().skip(HlKind::CORE.len()) {
            let n = src.matches(&set_face(kind)).count();
            assert!(
                n <= 1,
                "{name}: face {:?} appears {n} times, want 0 or 1",
                kind.name()
            );
        }
    }
}

/// A theme's `(theme-look ...)`: each keyword and its value, without the quotes.
fn look_of(src: &str) -> Vec<(String, String)> {
    let form = src.split("\n(theme-look ").nth(1).expect("a (theme-look ...)");
    // Values are numbers, `nil` and strings, and no string here has a colon or a
    // parenthesis in it, so a keyword starts where a colon does.
    let form = form.split(')').next().unwrap();
    form.split(':')
        .skip(1)
        .map(|pair| {
            let (key, value) = pair.trim().split_once(char::is_whitespace).expect("a keyword and its value");
            (key.to_string(), value.trim().trim_matches('"').to_string())
        })
        .collect()
}

/// A theme is more than colours: it says how the editor is shaped and how it moves.
/// A misspelt keyword there is silent, as is a font that is not shipped, and two themes
/// with the same words feel like one.
#[test]
fn every_theme_has_a_look_of_its_own_that_the_editor_understands() {
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/library.lisp");
    let fonts = std::fs::read_to_string(fonts).unwrap();
    let mut worn: Vec<(Vec<(String, String)>, String)> = Vec::new();
    for path in themes() {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let mut look = look_of(&std::fs::read_to_string(&path).unwrap());
        assert!(!look.is_empty(), "{name}: an empty look");
        for (key, value) in &look {
            match key.as_str() {
                "bold-code" => assert_eq!(value, "nil", "{name}"),
                "font" | "prose-font" | "ui-font" => assert!(
                    value.starts_with("/System/Library/Fonts/") || fonts.contains(&format!("(\"{value}\" \"")),
                    "{name}: {key} {value:?} is not in `*theme-fonts*'"
                ),
                _ => {
                    let mut settings = zemacs_core::Settings::default();
                    let before = zemacs_core::settings::describe_all(&settings);
                    zemacs_core::settings::set(&mut settings, key, value).unwrap_or_else(|e| panic!("{name}: {key}: {e}"));
                    let after = zemacs_core::settings::describe_all(&settings);
                    assert_ne!(before, after, "{name}: {key} {value} is the default, and need not be said");
                    assert!(key != "backdrop-strength" || value.parse::<u32>().unwrap() <= 45, "{name}: {key} {value} is over the text");
                }
            }
        }
        look.sort();
        if let Some((_, twin)) = worn.iter().find(|(other, _)| *other == look) {
            panic!("{name} looks like {twin}");
        }
        worn.push((look, name));
    }
}

/// Every palette line carries its own answer key.
///
/// A theme binds `(bg '(0.102 0.106 0.149))  ; #1a1b26`, and the hex is not
/// decoration: it is the value as its upstream publishes it, and the floats are
/// a conversion somebody did by hand. Which means the floats are where the typo
/// goes — a transposed digit, a component copied from the line above, a `0.53`
/// that should have been `0.35`. Nothing downstream can catch it. The editor
/// takes any three numbers in range perfectly happily, the theme loads, and the
/// result is a port that is *nearly* right, which is the only kind of wrong a
/// palette can be that survives being looked at.
///
/// So: reconvert the hex and compare. A half-step of tolerance, because 3
/// decimals is the house convention and 0x1a/255 = 0.10196… rounds to 0.102,
/// but nothing looser — two colours a full step apart are two different
/// colours, and the whole point of writing the hex down was to be able to say
/// which one was meant.
#[test]
fn every_palette_float_matches_the_hex_beside_it() {
    // `(name '(r g b))  ; #rrggbb` — the one shape every theme's palette uses.
    for path in themes() {
        let src = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let mut checked = 0usize;
        for (lineno, line) in src.lines().enumerate() {
            let Some((code, comment)) = line.split_once(';') else {
                continue;
            };
            // The *first* six-digit hex in the comment is the binding's own
            // value; anything after it is provenance. Several themes show their
            // work — `#282c3c  #717cb4 at 15%` for a blend, `#9d9d9d (from
            // #9d9d9daa)` for a composite — and the answer always leads, which
            // is the one rule that reads the same in all of them.
            //
            // Six digits exactly, so the eight-digit form with an alpha byte on
            // the end is skipped rather than misread. Reading eight and
            // comparing three of them is how the alpha ends up in a colour
            // channel, which is the bug this test found on its first run:
            // `modus-vivendi-tinted`'s `fg-dim` had a blue of 0.667 — the `aa` —
            // on a grey whose other two components were 0.616.
            let Some(hex) = comment
                .split('#')
                .skip(1)
                .map(|s| s.chars().take_while(char::is_ascii_hexdigit).collect::<String>())
                .find(|s| s.len() == 6)
            else {
                continue;
            };
            let Some(floats) = code.split_once("'(").and_then(|(_, r)| r.split_once(')')) else {
                continue;
            };
            let got: Vec<f32> = floats.0.split_whitespace().filter_map(|w| w.parse().ok()).collect();
            if got.len() != 3 {
                continue;
            }
            checked += 1;
            for i in 0..3 {
                let byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap();
                let want = byte as f32 / 255.0;
                assert!(
                    (got[i] - want).abs() <= 0.0005 + f32::EPSILON,
                    "{name}:{}: #{hex} component {i} is {want:.4}, palette says {}\n  {}",
                    lineno + 1,
                    got[i],
                    line.trim()
                );
            }
        }
        // A theme whose palette this shape does not fit passes vacuously, and a
        // vacuous pass on all eleven of them is how the test quietly stops
        // existing. Every shipped theme writes its palette this way; the day one
        // does not is a day to decide on purpose, not to find out from a screen.
        assert!(checked >= 8, "{name}: only {checked} palette lines had a hex to check against");
    }
}

/// A theme's palette and faces, read back out of its source: every
/// `(name '(r g b))` binding, the one `set-background` names, and what each
/// `set-face` resolves to. Line-based on the code half of each line, which is
/// the shape the hex test above already holds every palette to. A `set-face`
/// whose colour is anything but a palette name panics rather than being
/// skipped, for the same reason that test counts its lines: a scan that
/// silently stops seeing a theme is a test that has quietly stopped existing.
struct Resolved {
    background: [f64; 3],
    faces: std::collections::HashMap<String, [f64; 3]>,
}

fn resolve(name: &str, src: &str) -> Resolved {
    let mut palette = std::collections::HashMap::new();
    let mut background = None;
    let mut faces = std::collections::HashMap::new();
    for line in src.lines() {
        let code = line.split(';').next().unwrap();
        if let Some((head, rest)) = code.split_once("'(") {
            let var = head.rsplit('(').next().unwrap().trim();
            let nums: Vec<f64> = rest
                .split(')')
                .next()
                .unwrap()
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if !var.is_empty() && nums.len() == 3 {
                palette.insert(var.to_string(), [nums[0], nums[1], nums[2]]);
            }
        }
        if let Some((_, rest)) = code.split_once("set-background ") {
            let var = rest.trim_end().trim_end_matches(')');
            background = Some(*palette.get(var).unwrap_or_else(|| panic!("{name}: background {var:?} is not in the palette")));
        }
        if let Some((_, rest)) = code.split_once("(set-face \"") {
            let (face, rest) = rest.split_once('"').unwrap();
            let var = rest.split_whitespace().next().unwrap_or("").trim_end_matches(')');
            let rgb = *palette
                .get(var)
                .unwrap_or_else(|| panic!("{name}: face {face:?} is {var:?}, which is not a palette name"));
            faces.insert(face.to_string(), rgb);
        }
    }
    Resolved { background: background.unwrap_or_else(|| panic!("{name}: no set-background")), faces }
}

/// WCAG 2's contrast ratio: relative luminance of the sRGB-linearised colour,
/// (lighter + 0.05) / (darker + 0.05), from 1 (none) to 21 (black on white).
fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    fn luminance(c: [f64; 3]) -> f64 {
        let lin = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// What each text face is drawn on, and the least contrast it may have there.
///
/// * Body text, 7:1 — WCAG's AAA for normal text. It is the one face that is
///   most of every screen, and nearly every dark theme here clears it.
/// * Syntax and markup text, 3:1 — WCAG's floor for large text and for UI
///   components, not the 4.5 of AA. At 4.5, many of the published palettes
///   fail somewhere, gruvbox's keywords and Rosé Pine's among them: a
///   token's colour says *what kind* of word it is, and the word is the body
///   weight beside it, so these palettes trade some contrast for distinct
///   hues on purpose. Under 3 few do, most of them light, and those failures
///   are listed below by name.
/// * Comments, punctuation and markup delimiters, 2.5:1 — dim on purpose, the
///   point of all three being to recede, but still meant to be read.
/// * Line numbers, 2:1 — wayfinding rather than reading, and many of the
///   published themes put their gutter under 2.5. 2:1 is where text stops being
///   legible at all, so it is the floor nobody gets under without a line below.
/// * The modeline's text, 4.5:1 on both bars — AA, since it is real information
///   at body size, and every bar here clears 3.5 anyway.
const FLOORS: &[(&[&str], f64)] = &[
    (&["default"], 7.0),
    (
        &[
            "keyword", "function", "type", "string", "number", "constant", "operator", "variable",
            "heading-1", "heading-2", "heading-3", "bold", "italic", "link", "code",
        ],
        3.0,
    ),
    (&["comment", "punctuation", "markup"], 2.5),
    (&["line-number"], 2.0),
];
const BAR_FLOOR: f64 = 4.5;

/// The faces that sit under their floor because their upstream put them there:
/// theme, face, and the ratio measured when the entry was written. A port is a
/// port, and "more legible than the original" is a different theme. Each entry
/// pins its ratio to the hundredth, so the face cannot get any *worse* without
/// failing, and a theme fixed upstream fails too, until its line here goes.
/// `modeline-text` is measured against `modeline`.
const BELOW_FLOOR: &[(&str, &str, f64)] = &[
    // Atom's #abb2bf on #282c34; Everforest's light `fg` on `bg0`.
    ("one-dark", "default", 6.56),
    ("everforest-light", "default", 5.17),
    // Catppuccin Latte: Yellow, Peach, Sky, Green and Lavender on Base, as the
    // style guide assigns them.
    ("catppuccin-latte", "type", 2.31),
    ("catppuccin-latte", "string", 2.96),
    ("catppuccin-latte", "number", 2.64),
    ("catppuccin-latte", "constant", 2.64),
    ("catppuccin-latte", "operator", 2.47),
    ("catppuccin-latte", "heading-2", 2.64),
    ("catppuccin-latte", "heading-3", 2.31),
    ("catppuccin-latte", "link", 2.82),
    ("catppuccin-latte", "code", 2.96),
    // Everforest light's accents (`autoload/everforest.vim`) on `bg0`.
    ("everforest-light", "function", 2.70),
    ("everforest-light", "type", 2.13),
    ("everforest-light", "string", 2.79),
    ("everforest-light", "number", 2.83),
    ("everforest-light", "constant", 2.83),
    ("everforest-light", "operator", 2.48),
    ("everforest-light", "heading-2", 2.48),
    ("everforest-light", "heading-3", 2.13),
    ("everforest-light", "code", 2.70),
    ("everforest-light", "markup", 2.09),
    // Rosé Pine Dawn's Gold and Rose on Base (`rose-pine/palette`).
    ("rose-pine-dawn", "function", 2.60),
    ("rose-pine-dawn", "string", 2.05),
    ("rose-pine-dawn", "number", 2.05),
    ("rose-pine-dawn", "constant", 2.05),
    ("rose-pine-dawn", "heading-3", 2.60),
    // Comments and delimiters at the faint end of their published palettes.
    ("one-dark", "comment", 2.31),
    ("one-dark", "markup", 2.31),
    ("nord", "comment", 2.43),
    ("nord", "markup", 2.43),
    ("oxocarbon", "comment", 2.32),
    ("oxocarbon", "markup", 2.32),
    ("tokyo-night-storm", "comment", 2.36),
    ("kanagawa-wave", "markup", 2.22),
    ("flexoki-light", "markup", 2.00),
    // Solarized's body, base0 on base03 and base00 on base3, whose low contrast
    // is the design; on base3 its accents and base1 comments are just under too.
    ("solarized-dark", "default", 4.74),
    ("solarized-light", "default", 4.13),
    ("solarized-light", "keyword", 2.97),
    ("solarized-light", "type", 2.98),
    ("solarized-light", "string", 2.93),
    ("solarized-light", "number", 2.93),
    ("solarized-light", "constant", 2.93),
    ("solarized-light", "operator", 2.97),
    ("solarized-light", "comment", 2.48),
    // ayu light's accents (`ayu-colors' v8.0.1) on its ui.bg.
    ("ayu-light", "default", 5.94),
    ("ayu-light", "keyword", 2.23),
    ("ayu-light", "function", 1.82),
    ("ayu-light", "type", 2.76),
    ("ayu-light", "string", 2.35),
    ("ayu-light", "operator", 2.22),
    ("ayu-light", "heading-1", 2.35),
    ("ayu-light", "link", 2.25),
    ("ayu-light", "comment", 2.13),
    // Two more light bodies as published: folke's inverted `fg', lotusInk1.
    ("tokyo-night-day", "default", 4.53),
    ("kanagawa-lotus", "default", 6.19),
    // Iceberg light's `Title', and two comments their themes draw this faint.
    ("iceberg-light", "heading-1", 2.94),
    ("horizon", "comment", 1.97),
    ("snazzy", "comment", 2.49),
    // Gutters each upstream draws fainter than 2:1.
    ("ayu-mirage", "line-number", 1.91),
    ("dracula", "line-number", 1.98),
    ("nord", "line-number", 1.69),
    ("poimandres", "line-number", 1.52),
    ("tokyo-night", "line-number", 1.74),
    ("tokyo-night-storm", "line-number", 1.48),
    // The same of the second batch of ports; aura's and horizon's are alphas.
    ("aura", "line-number", 1.40),
    ("ayu-light", "line-number", 1.48),
    ("horizon", "line-number", 1.28),
    ("iceberg-light", "line-number", 1.98),
    ("palenight", "line-number", 1.75),
    ("tokyo-night-day", "line-number", 1.69),
    // Flexoki's tx-3, "faint text" in its guide; kepano's own VS Code port
    // draws the gutter fainter still, in ui-3.
    ("flexoki-light", "line-number", 2.00),
    // Mode lines: gruvbox's and Nord's Emacs `mode-line' pairs, and Latte's
    // Surface 1 bar, this port's choice, whose text is bold.
    ("gruvbox-dark", "modeline-text", 3.80),
    ("gruvbox-light", "modeline-text", 4.05),
    ("nord", "modeline-text", 3.69),
    ("catppuccin-latte", "modeline-text", 4.39),
];

#[test]
fn every_text_face_is_legible_against_what_it_is_drawn_on() {
    let hundredths = |r: f64| (r * 100.0).round() as i64;
    let mut used = vec![false; BELOW_FLOOR.len()];
    let mut failures = Vec::new();
    for path in themes() {
        let src = std::fs::read_to_string(&path).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let t = resolve(&name, &src);
        let face = |f: &str| *t.faces.get(f).unwrap_or_else(|| panic!("{name}: no {f:?} face"));
        let mut checks: Vec<(&str, f64, f64)> = Vec::new();
        for &(names, floor) in FLOORS {
            for &f in names {
                checks.push((f, contrast(face(f), t.background), floor));
            }
        }
        let text = face("modeline-text");
        checks.push(("modeline-text", contrast(text, face("modeline")), BAR_FLOOR));
        checks.push(("modeline-text on modeline-inactive", contrast(text, face("modeline-inactive")), BAR_FLOOR));
        for (f, ratio, floor) in checks {
            let entry = BELOW_FLOOR.iter().position(|&(n, e, _)| n == name && e == f);
            match entry {
                Some(i) => {
                    used[i] = true;
                    let want = BELOW_FLOOR[i].2;
                    if ratio >= floor {
                        failures.push(format!("{name} {f}: {ratio:.2} now clears {floor}; delete its BELOW_FLOOR line"));
                    } else if hundredths(ratio) != hundredths(want) {
                        failures.push(format!("{name} {f}: {ratio:.2}, BELOW_FLOOR says {want:.2}"));
                    }
                }
                None if ratio < floor => failures.push(format!("{name} {f}: {ratio:.2}, floor {floor}")),
                None => {}
            }
        }
    }
    for (i, &(n, f, _)) in BELOW_FLOOR.iter().enumerate() {
        if !used[i] {
            failures.push(format!("BELOW_FLOOR names {n} {f}, which no theme has"));
        }
    }
    assert!(failures.is_empty(), "\n  {}", failures.join("\n  "));
}
