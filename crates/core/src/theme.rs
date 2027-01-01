//! Faces: [`HlKind`], every one there is; [`Span`], a run of text wearing one;
//! and [`Theme`], the colour and the weight each is drawn in.

use std::sync::OnceLock;

use super::*;

// --- Syntax highlighting types -------------------------------------------
// Defined here (not in zemacs-syntax) so the renderer can consume highlights
// without depending on tree-sitter.

/// A highlight class. Deliberately small: a theme has to name every one of
/// these, and tree-sitter capture names get folded down onto them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HlKind {
    Keyword,
    Function,
    Type,
    String,
    Number,
    Comment,
    Constant,
    Variable,
    Operator,
    Punctuation,
    Default,
    /// Modeline faces. In the same table as the syntax faces so `init.lisp`
    /// styles them with the `set-syntax-color` it already has.
    Modeline,
    ModelineInactive,
    ModelineText,
    /// Markup faces, used by org mode. What a span carries is a *name*, and
    /// nothing more: a span is a fact about the text the parser found, and it is
    /// recomputed from scratch on every keystroke. Everything the name resolves
    /// to — a colour, and since [`FaceStyle`] a weight and a slant — is the
    /// theme's answer rather than the parser's, so a theme change repaints
    /// without re-parsing.
    ///
    /// Type *size* is the one attribute that stays off this list, and it stays
    /// off for a metric reason rather than a stylistic one: weight and slant
    /// pick a font handle and change no advance, while a size changes how many
    /// rows a line claims. So size lives on [`Overlay`](crate::Overlay), where
    /// it can be *put* by a mode and cleared without re-parsing the buffer.
    /// `org-modern.lisp` sets both: the face for the hue, `weight`/`slant` and
    /// `scale` for the shape.
    Heading1,
    Heading2,
    Heading3,
    Bold,
    Italic,
    Link,
    Code,
    /// The `*`, `/` and `=` that delimit markup — dimmed, so the text stands
    /// out from its own syntax.
    Markup,

    // ---------------------------------------------------------------------
    // The UI faces.
    //
    // Everything above is a fact about *text* — a parser found a keyword, a
    // theme says keywords are magenta. Everything below is a fact about the
    // *editor*: where point is, what is selected, what a panel is drawn on.
    // They live in the same table anyway, because the table is what Lisp
    // already knows how to talk to and a second one would be a second thing
    // to explain.
    //
    // They differ from the 22 in one way that matters: **they are optional.**
    // A face above this line that a theme forgets falls back to the body
    // colour, which is visibly wrong, which is why `themes.rs` insists every
    // theme names all 22. A face below it falls back to the ratio the
    // renderer used before these existed — `mix(bg, fg, 0.28)` for a region,
    // and so on — so a theme that names none of them looks exactly as it did.
    // That is the whole point: eleven shipped themes did not have to be
    // rewritten for the cursor to become themeable, and a theme that *does*
    // want its own cursor says so in one line.
    //
    // The cost of optional is that a face set by one theme survives into the
    // next one, which is the bug `themes.rs` exists to prevent for the 22.
    // `load-theme` answers it by clearing the table first — see `ResetFaces`.
    /// The selection band. A *background*: the text keeps its own faces.
    Region,
    /// The caret. The glyph underneath is knocked out to the background.
    Cursor,
    /// The stripe behind the line point is on. A background, and a subtle one —
    /// a few percent off the ground. Read as "you are here", not as a highlight.
    CurrentLine,
    /// Gutter digits.
    LineNumber,
    /// The digit on point's own line, which is the only one anybody reads.
    LineNumberCurrent,
    /// The rule between panes.
    Divider,
    /// Errors: an LSP diagnostic, dired's `D` flag, anything that has gone
    /// wrong. The face `lsp.lisp` says outright it was missing.
    Error,
    /// Warnings — the severity below [`HlKind::Error`], and the reason both had
    /// to arrive together: one of the two alone cannot say "this is worse".
    Warning,
    /// A search hit. A background, like [`HlKind::Region`], and drawn under it:
    /// the two mean different things and only one of them is where you are.
    ///
    /// Every hit on screen, in the document, plus the matched characters of a
    /// candidate in a completing prompt. While `/` is open it follows what is
    /// being *typed*, so a pattern lights the file up before you commit to it;
    /// after Enter it follows `last_search`, which is vim's `hlsearch`, and
    /// Esc or `:noh` is the way out.
    ///
    /// Not an overlay per hit: those are written once and kept, and a pattern
    /// changes with every letter typed. [`Editor::search_hits`] scans the
    /// lines a pane is about to draw and answers char ranges — the same shape
    /// as the highlight spans beside it, recomputed rather than invalidated, and
    /// bounded by the window instead of by the file.
    Match,
    /// The fill of a floating panel: completion, which-key, corfu, the context
    /// menu, a tooltip. One face for all of them, because they are one surface
    /// appearing in several places, and a reader who has learnt what a panel
    /// looks like should not have to learn it twice.
    Popup,
    /// The 1px stroke around that panel.
    PopupBorder,
    /// The UI accent — selection bars, kind chips, the dashboard's rule. Every
    /// one of those hardcoded [`HlKind::Function`] before this existed, which
    /// worked because a function name is an accent colour in most themes and
    /// was luck in the rest. This is the theme saying which colour it meant.
    Accent,
    /// The bar beside a line git's index does not have, the one beside a line it
    /// has differently, and the notch where lines are gone.
    GitAdded,
    GitChanged,
    GitRemoved,
    /// The bands of a diff: an added line and a removed one, the words of each
    /// that are what changed, and a hunk's heading. Backgrounds, all five, under
    /// text that keeps its own colours. A theme need not name them: they are the
    /// `git-` faces, thinned into its own ground. See [`Theme::color`].
    DiffAdded,
    DiffRemoved,
    DiffAddedWord,
    DiffRemovedWord,
    DiffHunk,
}

impl HlKind {
    /// Every face, in `face-list` order — which is [`HlKind::face_id`] order,
    /// which is the order a scene numbers them in.
    pub const ALL: [HlKind; 42] = [
        HlKind::Keyword,
        HlKind::Function,
        HlKind::Type,
        HlKind::String,
        HlKind::Number,
        HlKind::Comment,
        HlKind::Constant,
        HlKind::Variable,
        HlKind::Operator,
        HlKind::Punctuation,
        HlKind::Default,
        HlKind::Modeline,
        HlKind::ModelineInactive,
        HlKind::ModelineText,
        HlKind::Heading1,
        HlKind::Heading2,
        HlKind::Heading3,
        HlKind::Bold,
        HlKind::Italic,
        HlKind::Link,
        HlKind::Code,
        HlKind::Markup,
        HlKind::Region,
        HlKind::Cursor,
        HlKind::CurrentLine,
        HlKind::LineNumber,
        HlKind::LineNumberCurrent,
        HlKind::Divider,
        HlKind::Error,
        HlKind::Warning,
        HlKind::Match,
        HlKind::Popup,
        HlKind::PopupBorder,
        HlKind::Accent,
        HlKind::GitAdded,
        HlKind::GitChanged,
        HlKind::GitRemoved,
        HlKind::DiffAdded,
        HlKind::DiffRemoved,
        HlKind::DiffAddedWord,
        HlKind::DiffRemovedWord,
        HlKind::DiffHunk,
    ];

    /// The faces a theme is *required* to name — the first 22, the ones about
    /// text. `ALL` minus the UI faces, and the list `crates/lisp/tests/themes.rs`
    /// holds every shipped theme to.
    ///
    /// A prefix of [`HlKind::ALL`] rather than its own array, so a face added to
    /// one cannot go missing from the other. The split is the point: a theme
    /// that forgets `keyword' is broken and a theme that leaves `cursor' to the
    /// renderer's own ratio is not, and one test cannot say both at once.
    pub const CORE: &'static [HlKind] = {
        let (core, _ui) = HlKind::ALL.split_at(22);
        core
    };

    pub fn name(self) -> &'static str {
        match self {
            HlKind::Keyword => "keyword",
            HlKind::Function => "function",
            HlKind::Type => "type",
            HlKind::String => "string",
            HlKind::Number => "number",
            HlKind::Comment => "comment",
            HlKind::Constant => "constant",
            HlKind::Variable => "variable",
            HlKind::Operator => "operator",
            HlKind::Punctuation => "punctuation",
            HlKind::Default => "default",
            HlKind::Modeline => "modeline",
            HlKind::ModelineInactive => "modeline-inactive",
            HlKind::ModelineText => "modeline-text",
            HlKind::Heading1 => "heading-1",
            HlKind::Heading2 => "heading-2",
            HlKind::Heading3 => "heading-3",
            HlKind::Bold => "bold",
            HlKind::Italic => "italic",
            HlKind::Link => "link",
            HlKind::Code => "code",
            HlKind::Markup => "markup",
            HlKind::Region => "region",
            HlKind::Cursor => "cursor",
            HlKind::CurrentLine => "current-line",
            HlKind::LineNumber => "line-number",
            HlKind::LineNumberCurrent => "line-number-current",
            HlKind::Divider => "divider",
            HlKind::Error => "error",
            HlKind::Warning => "warning",
            HlKind::Match => "match",
            HlKind::Popup => "popup",
            HlKind::PopupBorder => "popup-border",
            HlKind::Accent => "accent",
            HlKind::GitAdded => "git-added",
            HlKind::GitChanged => "git-changed",
            HlKind::GitRemoved => "git-removed",
            HlKind::DiffAdded => "diff-added",
            HlKind::DiffRemoved => "diff-removed",
            HlKind::DiffAddedWord => "diff-added-word",
            HlKind::DiffRemovedWord => "diff-removed-word",
            HlKind::DiffHunk => "diff-hunk",
        }
    }

    pub fn from_name(s: &str) -> Option<HlKind> {
        HlKind::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// A highlighted run of the document, in **char** offsets (the unit the rope
/// and the renderer both use).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: HlKind,
}

/// The half of a face that picks a *font handle* rather than a colour.
///
/// `FaceStyle` and not `Style`, which is the name it wants: `zemacs_gui::Style`
/// already exists and the renderer already imports it, and a third same-named
/// type in one namespace is how a blit ends up in the wrong coordinate space —
/// the comment on `Rect` over in `crates/render/src/lib.rs` tells that story at
/// length.
///
/// Both bits false is the default and is the whole of backward compatibility: a
/// theme that never mentions weight gets exactly the faces it got before this
/// type existed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaceStyle {
    pub bold: bool,
    pub italic: bool,
}

/// The faces: a colour and a [`FaceStyle`] per [`HlKind`], both settable from
/// Lisp — `set-syntax-color` for the one, `set-face-style` for the other, and
/// `set-face` in `init.lisp` for both at once.
#[derive(Clone, Debug)]
pub struct Theme {
    map: HashMap<HlKind, [f32; 3]>,
    /// Weight and slant, for the faces that have asked for one. A second map
    /// rather than a wider value in the first, because the two halves are set by
    /// two primitives and consumed at two different moments — a colour picks the
    /// `set_color_mod`, a style picks the font handle — and because absence has
    /// to keep meaning "the default": a face with a colour and no style is the
    /// overwhelmingly common case and must not have to name one.
    styles: HashMap<HlKind, FaceStyle>,
    /// What everything is drawn on: the `background` setting, copied here by
    /// `apply` so that a face can be derived from it.
    ground: [f32; 3],
    /// [`Theme::derived`] of each of [`MADE`], from the first time one is asked for to
    /// the next change of a colour. A page asks once a letter, and the answer is a search
    /// of the theme by hue: that was half of the time it took to draw magit's status.
    made: OnceLock<[Option<[f32; 3]>; MADE.len()]>,
}

/// The faces that are worked out of a theme's others where it does not say.
const MADE: [HlKind; 8] = [
    HlKind::GitAdded,
    HlKind::GitRemoved,
    HlKind::GitChanged,
    HlKind::DiffAdded,
    HlKind::DiffRemoved,
    HlKind::DiffAddedWord,
    HlKind::DiffRemovedWord,
    HlKind::DiffHunk,
];

impl Default for Theme {
    fn default() -> Self {
        // A calm, slightly cool palette to match the default background. No
        // entry in `styles`: the default theme is upright body weight
        // throughout, and a theme has to ask before anything else happens.
        let mut map = HashMap::new();
        map.insert(HlKind::Keyword, [0.78, 0.57, 0.94]);
        map.insert(HlKind::Function, [0.51, 0.75, 1.00]);
        map.insert(HlKind::Type, [0.45, 0.86, 0.83]);
        map.insert(HlKind::String, [0.62, 0.85, 0.55]);
        map.insert(HlKind::Number, [0.98, 0.72, 0.47]);
        map.insert(HlKind::Comment, [0.42, 0.46, 0.58]);
        map.insert(HlKind::Constant, [0.98, 0.60, 0.60]);
        map.insert(HlKind::Variable, [0.86, 0.90, 1.00]);
        map.insert(HlKind::Operator, [0.70, 0.78, 0.92]);
        map.insert(HlKind::Punctuation, [0.55, 0.60, 0.72]);
        map.insert(HlKind::Default, [0.86, 0.90, 1.00]);
        Self {
            map,
            styles: HashMap::new(),
            ground: [0.0; 3],
            made: OnceLock::new(),
        }
    }
}

impl Theme {
    pub fn color(&self, kind: HlKind, fallback: [f32; 3]) -> [f32; 3] {
        let made = || {
            let at = MADE.iter().position(|&k| k == kind)?;
            self.made.get_or_init(|| MADE.map(|k| self.derived(k)))[at]
        };
        self.map.get(&kind).copied().or_else(made).unwrap_or(fallback)
    }

    /// What everything is drawn on from now on.
    pub(crate) fn set_ground(&mut self, rgb: [f32; 3]) {
        // Said after every command, and seldom anything new.
        if self.ground != rgb {
            self.ground = rgb;
            self.made.take();
        }
    }

    /// The theme's own colour nearest to a hue in degrees, or `or` where it has none
    /// that anybody would call by that name. Which face is green differs from theme to
    /// theme, and a fixed green beside a theme's own is the one colour that is not its.
    fn nearest(&self, hue: f32, or: [f32; 3]) -> [f32; 3] {
        use HlKind::*;
        let off = |[r, g, b]: [f32; 3]| {
            let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
            let d = hi - lo;
            if hi < 0.25 || d / hi < 0.22 {
                return 360.0;
            }
            let sixth = if hi == r { ((g - b) / d).rem_euclid(6.0) } else if hi == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
            let d = (60.0 * sixth - hue).abs();
            d.min(360.0 - d)
        };
        [String, Function, Type, Constant, Number, Keyword, Operator, Link, Code, Heading1, Heading2, Heading3, Accent, Warning]
            .iter()
            .filter_map(|k| self.map.get(k).copied())
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            .filter(|&c| off(c) < 42.0)
            .unwrap_or(or)
    }

    /// What a diff's bands are when the theme does not say. Worked out from the
    /// theme's own colours rather than left to whoever draws them, because the
    /// fallback everybody passes is the *text's* colour, and a band of that is a
    /// line nobody can read.
    fn derived(&self, kind: HlKind) -> Option<[f32; 3]> {
        let named = |k: HlKind, or| self.map.get(&k).copied().unwrap_or(or);
        let added = named(HlKind::GitAdded, self.nearest(125.0, [0.18, 0.63, 0.26]));
        let removed = named(HlKind::GitRemoved, named(HlKind::Error, [0.97, 0.32, 0.29]));
        let (of, much) = match kind {
            // The marks beside a changed line have these defaults too, in the
            // renderer. Here they are also what a diff's own text is written in.
            HlKind::GitAdded => return Some(added),
            HlKind::GitRemoved => return Some(removed),
            // Red and green say something that no other colour does. This one says only
            // that it is neither, so a theme without a blue has it in its accent. Or in
            // plain ink where the accent is the red or the green: a file that was modified
            // would look like one that was deleted.
            HlKind::GitChanged => {
                let blue = [0.0, 0.47, 0.83];
                let accent = named(HlKind::Accent, blue);
                let taken = |by: [f32; 3]| accent.iter().zip(by).map(|(a, b)| (a - b).abs()).sum::<f32>() < 0.3;
                let own = if taken(added) || taken(removed) { named(HlKind::Default, blue) } else { accent };
                return Some(self.nearest(205.0, own));
            }
            HlKind::DiffAdded => (added, 0.15),
            HlKind::DiffRemoved => (removed, 0.15),
            HlKind::DiffAddedWord => (added, 0.38),
            HlKind::DiffRemovedWord => (removed, 0.38),
            HlKind::DiffHunk => (named(HlKind::Accent, named(HlKind::Function, added)), 0.13),
            _ => return None,
        };
        Some(std::array::from_fn(|i| self.ground[i] + (of[i] - self.ground[i]) * much))
    }

    pub fn set(&mut self, kind: HlKind, rgb: [f32; 3]) {
        self.map.insert(kind, clamp3(rgb));
        self.made.take();
    }

    /// No fallback argument, unlike [`Theme::color`]: there is a right answer
    /// for a face nobody styled — upright body weight — where there is no right
    /// answer for a colour, which is why that one has to be told the pane's
    /// foreground and this one does not.
    pub fn style(&self, kind: HlKind) -> FaceStyle {
        self.styles.get(&kind).copied().unwrap_or_default()
    }

    pub fn set_style(&mut self, kind: HlKind, style: FaceStyle) {
        self.styles.insert(kind, style);
    }

    /// Forget every face, colour and style alike.
    ///
    /// Empty rather than back to [`Theme::default`], and the difference is the
    /// whole reason this exists: a theme is a pile of assignments into a table,
    /// so a face the incoming theme does not mention keeps the *outgoing*
    /// theme's answer. `crates/lisp/tests/themes.rs` holds the 22 core faces to
    /// naming all of themselves, which closes that hole by making the pile
    /// total — but the UI faces are deliberately optional, and an optional face
    /// cannot be made total by a test. So `load-theme` empties the table first
    /// and every unset face falls through to the renderer's own ratio, which is
    /// the one answer that is right regardless of what was loaded before.
    ///
    /// `Default` would put eleven arbitrary colours back instead, which is a
    /// twelfth theme nobody asked for showing through the gaps in the eleventh.
    pub fn reset(&mut self) {
        self.map.clear();
        self.made.take();
        self.styles.clear();
    }
}

pub(crate) fn clamp3(c: [f32; 3]) -> [f32; 3] {
    [
        c[0].clamp(0.0, 1.0),
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fresh;

    /// A fixed green beside a theme's own is the one colour on the page that is not its.
    #[test]
    fn what_was_added_is_in_the_themes_own_green_if_it_has_one() {
        let mut theme = Theme::default();
        theme.reset();
        let (pink, mint, ice) = ([1.0, 0.435, 0.812], [0.424, 0.941, 0.541], [0.31, 0.63, 0.96]);
        theme.set(HlKind::Keyword, pink);
        assert_eq!(theme.color(HlKind::GitAdded, [0.0; 3]), [0.18, 0.63, 0.26], "it has none");
        theme.set(HlKind::Accent, pink);
        assert_eq!(theme.color(HlKind::GitChanged, [0.0; 3]), pink, "nor a blue, and that one need not be one");
        let (red, ink) = ([0.77, 0.09, 0.11], [0.08, 0.08, 0.08]);
        for (k, c) in [(HlKind::Accent, red), (HlKind::Error, red), (HlKind::Default, ink)] {
            theme.set(k, c);
        }
        assert_eq!(theme.color(HlKind::GitChanged, [0.0; 3]), ink, "and is not the red of what was deleted");
        theme.set(HlKind::String, mint);
        theme.set(HlKind::Type, ice);
        assert_eq!(theme.color(HlKind::GitAdded, [0.0; 3]), mint);
        assert_eq!(theme.color(HlKind::GitChanged, [0.0; 3]), ice);
        theme.set(HlKind::GitAdded, pink);
        assert_eq!(theme.color(HlKind::GitAdded, [0.0; 3]), pink, "and what it says itself wins");
        // A band is on the page, and is another one on another page.
        let band = |t: &Theme| t.color(HlKind::DiffAdded, [0.0; 3]);
        let dark = band(&theme);
        theme.set_ground([1.0; 3]);
        assert!(band(&theme)[1] > dark[1] + 0.5, "{:?}", band(&theme));
        theme.reset();
        assert_eq!(theme.color(HlKind::GitAdded, [0.0; 3]), [0.18, 0.63, 0.26], "nothing is left of the last theme");
    }

    #[test]
    fn theme_faces_are_settable() {
        let mut ed = fresh("");
        ed.apply(EditorCommand::SetSyntaxColor("keyword".into(), [1.0, 0.0, 0.0]));
        assert_eq!(ed.theme.color(HlKind::Keyword, [0.0; 3]), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_face_remembers_the_weight_and_slant_it_was_given() {
        let mut ed = fresh("");
        ed.apply(EditorCommand::SetFaceStyle("keyword".into(), true, false));
        ed.apply(EditorCommand::SetFaceStyle("comment".into(), false, true));
        assert_eq!(
            ed.theme.style(HlKind::Keyword),
            FaceStyle { bold: true, italic: false }
        );
        assert_eq!(
            ed.theme.style(HlKind::Comment),
            FaceStyle { bold: false, italic: true }
        );
        // Setting one face says nothing about any other, and a style set back to
        // plain really goes back to plain — a theme reloaded over another one
        // has to be able to undo what the first said.
        assert_eq!(ed.theme.style(HlKind::String), FaceStyle::default());
        ed.apply(EditorCommand::SetFaceStyle("keyword".into(), false, false));
        assert_eq!(ed.theme.style(HlKind::Keyword), FaceStyle::default());
    }

    #[test]
    fn styling_a_face_that_does_not_exist_complains_and_changes_nothing() {
        let mut ed = fresh("");
        ed.apply(EditorCommand::SetFaceStyle("keywrod".into(), true, true));
        assert_eq!(ed.status, "unknown syntax face: keywrod");
        assert!(HlKind::ALL.iter().all(|&k| ed.theme.style(k) == FaceStyle::default()));
    }

    #[test]
    fn the_default_theme_is_upright_body_weight_throughout() {
        // The guarantee that this feature is invisible until a theme asks for
        // it: nothing renders bold or italic on a face until something sets one.
        let ed = fresh("");
        for k in HlKind::ALL {
            assert_eq!(ed.theme.style(k), FaceStyle::default(), "{}", k.name());
        }
    }
}
