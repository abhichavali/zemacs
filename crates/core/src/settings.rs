//! The editor's settings as one table.
//!
//! A setting used to be spelled in five places that nothing tied together: a
//! field on [`Settings`], an `EditorCommand::SetX` and its clamp in
//! `Editor::apply`, a C primitive or a `%do` verb, a reader arm in `query.rs`
//! with its name in the shim's `*readers*`, and the rows in `docs/`. This table
//! is the one place a setting is declared now; everything else is derived:
//!
//! - writing goes through [`EditorCommand::Set`](crate::EditorCommand::Set),
//!   reached from Lisp by the one `%do` verb `"set"`, and the clamp is here;
//! - reading is the `query.rs` fallback, keyed by [`Setting::reader`], and
//!   `(%query "settings")` is the whole table as plists ([`describe_all`]);
//! - the shim's `QUERIES_FORM` reads that table at image start and defines
//!   `(set-NAME value)` and the reader for each row, so the Lisp API
//!   (`(set-tab-width 4)`, `(tab-width)`, `(scroll-past-end-p)`) is unchanged;
//! - `runtime/modes/modes.lisp` takes its claimable settings from `(settings)`;
//! - a test below fails when `docs/config.org` or `docs/reference.org` disagree
//!   with a row's range or default.
//!
//! The default is not written here: it is [`Settings::default`], read through
//! the row's own getter, so there is one source for it.
//!
//! Settings that are *not* rows, and why — each has behaviour a plain "store a
//! value on `Settings`" row would lose:
//!
//! - `text-width` and `line-overflow` are stamped on the live *buffer* as well
//!   as on the editor (`Buffer::text_width`, `Buffer::line_overflow`), which is
//!   what keeps a split's measure when another pane takes focus.
//! - `line-numbers`: the writer sets the editor-wide default, but the reader
//!   `line-numbers-p` answers the *buffer's* effective value, with
//!   `set-no-gutter-modes` overriding it.
//! - `no-gutter-modes` and `indent-openers` take a list.
//! - `background` / `foreground` are three floats, and the foreground also
//!   sets the `default` face.
//! - the font (`set-font`) is resolved from a family name in Lisp and stored as
//!   a path.

use crate::query::lisp_string;
use crate::{CompletionStyle, Settings};

/// What a setting holds, its bounds, and how it sits on [`Settings`].
///
/// The accessors are per kind so the generic write can parse and clamp once,
/// here, and hand the field a value that is already in range.
pub enum Kind {
    Integer {
        min: i64,
        max: i64,
        get: fn(&Settings) -> i64,
        set: fn(&mut Settings, i64),
    },
    Float {
        min: f32,
        max: f32,
        get: fn(&Settings) -> f32,
        set: fn(&mut Settings, f32),
    },
    Boolean {
        get: fn(&Settings) -> bool,
        set: fn(&mut Settings, bool),
    },
    /// `values` are the canonical spellings, which the reader answers; `set`
    /// takes those and any alias the field's own parser knows, and answers
    /// whether it knew the word.
    OneOf {
        values: &'static [&'static str],
        get: fn(&Settings) -> &'static str,
        set: fn(&mut Settings, &str) -> bool,
    },
}

pub struct Setting {
    /// The Lisp-facing name: the writer is `set-NAME`, the reader [`Setting::reader`].
    pub name: &'static str,
    /// One sentence, for `(settings)` and so for `describe-setting` and Claude.
    pub doc: &'static str,
    pub kind: Kind,
}

/// Every setting that is a plain value on [`Settings`]. Adding one is a row
/// here plus the field (and its default) on `Settings` and whatever code reads
/// it; the Lisp writer, reader, `(settings)` row and mode-local claim follow.
pub const SETTINGS: &[Setting] = &[
    Setting {
        name: "font-size",
        doc: "Body text size in points. Set *font-size* beside it (or call set-scale) so zooming steps from it.",
        kind: Kind::Float {
            min: 4.0,
            max: 400.0,
            get: |s| s.font_size,
            set: |s, v| s.font_size = v,
        },
    },
    Setting {
        name: "line-spacing",
        doc: "Row height as a percentage of the font's own line spacing, split above and below the glyphs.",
        kind: Kind::Integer {
            min: 100,
            max: 200,
            get: |s| s.line_spacing as i64,
            set: |s, v| s.line_spacing = v as i32,
        },
    },
    Setting {
        name: "ligatures",
        doc: "Draw operators like != and -> joined, where the font has ligatures; apart under the cursor.",
        kind: Kind::Boolean {
            get: |s| s.ligatures,
            set: |s, v| s.ligatures = v,
        },
    },
    Setting {
        name: "relative-line-numbers",
        // Editor-wide, unlike `line-numbers-p`, and deliberately: counting from
        // the cursor is about how you navigate, not about what a buffer holds.
        doc: "Number lines from the cursor, in visual rows, rather than from the top of the file.",
        kind: Kind::Boolean {
            get: |s| s.relative_line_numbers,
            set: |s, v| s.relative_line_numbers = v,
        },
    },
    Setting {
        name: "tab-width",
        doc: "Columns in a tab stop, and in one step of auto-indent.",
        kind: Kind::Integer {
            min: 1,
            max: 16,
            get: |s| s.tab_width as i64,
            set: |s, v| s.tab_width = v as usize,
        },
    },
    Setting {
        name: "fill-column",
        doc: "The longest a line of code may be: where Enter splits a line, comments wrap as you type, and gq wraps.",
        kind: Kind::Integer {
            min: 20,
            max: 400,
            get: |s| s.fill_column as i64,
            set: |s, v| s.fill_column = v as usize,
        },
    },
    Setting {
        name: "smart-keys",
        doc: "In Python and C++: Enter splits a long line, a comment or a string properly, comments wrap as you type, and brackets and quotes close themselves.",
        kind: Kind::Boolean {
            get: |s| s.smart_keys,
            set: |s, v| s.smart_keys = v,
        },
    },
    Setting {
        name: "scroll-past-end",
        doc: "Let the view scroll past the last line into empty rows; generated buffers keep the full-pane clamp.",
        kind: Kind::Boolean {
            get: |s| s.scroll_past_end,
            set: |s, v| s.scroll_past_end = v,
        },
    },
    Setting {
        name: "theme-animation",
        doc: "Play the theme's ASCII animation on the dashboard; off shows the logo there instead.",
        kind: Kind::Boolean {
            get: |s| s.theme_animation,
            set: |s, v| s.theme_animation = v,
        },
    },
    Setting {
        name: "scroll-animation",
        doc: "Milliseconds the view slides for when a key moves it (C-d, z z, n, j at the edge); 0 jumps.",
        kind: Kind::Integer {
            min: 0,
            max: 2000,
            get: |s| s.scroll_animation as i64,
            set: |s, v| s.scroll_animation = v as u32,
        },
    },
    Setting {
        name: "completion-style",
        doc: "Where completing prompts are drawn: a floating box, a panel at the bottom, or one line.",
        kind: Kind::OneOf {
            values: &["center", "bottom", "minibuffer"],
            get: |s| match s.completion_style {
                CompletionStyle::Minibuffer => "minibuffer",
                CompletionStyle::Bottom => "bottom",
                CompletionStyle::Center => "center",
            },
            set: |s, w| CompletionStyle::from_name(w).map(|c| s.completion_style = c).is_some(),
        },
    },
    Setting {
        name: "modeline-relief",
        // Signed on purpose, and clamped symmetrically: the sign is the
        // feature (Emacs' `:box :line-width`), so squashing negatives would
        // silently drop "sunken".
        doc: "Modeline bevel in pixels: positive raises it, negative sinks it, 0 is flat.",
        kind: Kind::Integer {
            min: -16,
            max: 16,
            get: |s| s.modeline_relief as i64,
            set: |s, v| s.modeline_relief = v as i32,
        },
    },
    Setting {
        name: "modeline-pad",
        doc: "Padding inside the modeline in pixels; more makes the bar taller.",
        kind: Kind::Integer {
            min: 0,
            max: 64,
            get: |s| s.modeline_pad as i64,
            set: |s, v| s.modeline_pad = v as i32,
        },
    },
    Setting {
        name: "git-gutter",
        doc: "Mark added, changed and deleted lines beside the text, against git's index and unsaved edits included.",
        kind: Kind::Boolean {
            get: |s| s.git_gutter,
            set: |s, v| s.git_gutter = v,
        },
    },
    Setting {
        name: "inline-blame",
        doc: "Say after the cursor's line who last changed it, when, and in which commit.",
        kind: Kind::Boolean {
            get: |s| s.inline_blame,
            set: |s, v| s.inline_blame = v,
        },
    },
];

impl Setting {
    /// The zero-argument reader's name: `NAME-p` for a flag, as Lisp spells a
    /// predicate (`scroll-past-end-p`), else the name itself.
    pub fn reader(&self) -> String {
        match self.kind {
            Kind::Boolean { .. } => format!("{}-p", self.name),
            _ => self.name.to_string(),
        }
    }

    /// The current value, as Lisp source.
    pub fn read(&self, s: &Settings) -> String {
        match &self.kind {
            Kind::Integer { get, .. } => get(s).to_string(),
            // `{:?}` always prints the point, so 18.0 reads back as a float and
            // `(set-font-size (font-size))` round-trips.
            Kind::Float { get, .. } => format!("{:?}", get(s)),
            Kind::Boolean { get, .. } => if get(s) { "t" } else { "nil" }.into(),
            Kind::OneOf { get, .. } => lisp_string(get(s)),
        }
    }

    /// Parse `text`, clamp it to the row's range and store it. Out of range is
    /// clamped, not refused, as every setter always has; only a value of the
    /// wrong shape is an error.
    pub fn write(&self, s: &mut Settings, text: &str) -> Result<(), String> {
        let text = text.trim();
        let bad = |want: &str| Err(format!("set-{}: expected {want}, got {text:?}", self.name));
        match &self.kind {
            Kind::Integer { min, max, set, .. } => match text.parse::<i64>() {
                Ok(v) => set(s, v.clamp(*min, *max)),
                Err(_) => return bad("an integer"),
            },
            Kind::Float { min, max, set, .. } => match text.parse::<f32>() {
                Ok(v) if !v.is_nan() => set(s, v.clamp(*min, *max)),
                _ => return bad("a number"),
            },
            // Lisp sends exactly these two; anything else is a caller that did
            // not go through the generated writer, and guessing would be worse.
            Kind::Boolean { set, .. } => match text.to_ascii_lowercase().as_str() {
                "t" => set(s, true),
                "nil" => set(s, false),
                _ => return bad("t or nil"),
            },
            Kind::OneOf { values, set, .. } => {
                if !set(s, text) {
                    return bad(&format!("one of {}", values.join(" ")));
                }
            }
        }
        Ok(())
    }

    /// One `(settings)` row: `(:name :kind :range :default :value :reader
    /// :writer :doc)`. `:range` is `(MIN MAX)`, the allowed words, or NIL.
    pub fn describe(&self, s: &Settings) -> String {
        let (kind, range) = match &self.kind {
            Kind::Integer { min, max, .. } => (":integer", format!("({min} {max})")),
            Kind::Float { min, max, .. } => (":float", format!("({min:?} {max:?})")),
            Kind::Boolean { .. } => (":boolean", "nil".into()),
            Kind::OneOf { values, .. } => (
                ":one-of",
                format!("({})", values.iter().map(|v| lisp_string(v)).collect::<Vec<_>>().join(" ")),
            ),
        };
        format!(
            "(:name {} :kind {kind} :range {range} :default {} :value {} :reader {} :writer {} :doc {})",
            lisp_string(self.name),
            self.read(&Settings::default()),
            self.read(s),
            lisp_string(&self.reader()),
            lisp_string(&format!("set-{}", self.name)),
            lisp_string(self.doc),
        )
    }
}

pub fn find(name: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.name == name)
}

/// The row whose reader is `name` — what the `query.rs` fallback asks.
pub fn by_reader(name: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.reader() == name)
}

/// What [`EditorCommand::Set`](crate::EditorCommand::Set) does.
pub fn set(s: &mut Settings, name: &str, text: &str) -> Result<(), String> {
    match find(name) {
        Some(row) => row.write(s, text),
        None => Err(format!("no such setting: {name}")),
    }
}

/// `(settings)`: every row, in table order.
pub fn describe_all(s: &Settings) -> String {
    let rows: Vec<String> = SETTINGS.iter().map(|r| r.describe(s)).collect();
    format!("({})", rows.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_writes_clamps_and_reads_back() {
        let mut s = Settings::default();
        assert!(set(&mut s, "tab-width", "99").is_ok());
        assert_eq!(s.tab_width, 16);
        assert!(set(&mut s, "modeline-relief", "-99").is_ok());
        assert_eq!(s.modeline_relief, -16, "signed: the floor is -16, not 0");
        assert!(set(&mut s, "font-size", "1").is_ok());
        assert_eq!(find("font-size").unwrap().read(&s), "4.0");
        assert!(set(&mut s, "scroll-past-end", "nil").is_ok());
        assert_eq!(by_reader("scroll-past-end-p").unwrap().read(&s), "nil");
        // An alias is accepted, and read back as the canonical word.
        assert!(set(&mut s, "completion-style", "telescope").is_ok());
        assert_eq!(find("completion-style").unwrap().read(&s), "\"center\"");
        assert!(set(&mut s, "completion-style", "sideways").is_err());
        assert!(set(&mut s, "tab-width", "four").is_err());
        assert!(set(&mut s, "no-such-thing", "1").unwrap_err().contains("no such setting"));
    }

    /// The docs are hand-written, so they are checked: every row must appear in
    /// the Appearance table of both `docs/config.org` and `docs/reference.org`,
    /// on a line naming its writer and reader, saying its range and its default
    /// the way this table does. Fix the doc row, not this test.
    #[test]
    fn the_appearance_tables_in_the_docs_agree_with_this_one() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/");
        let defaults = Settings::default();
        for doc in ["config.org", "reference.org"] {
            let text = std::fs::read_to_string(format!("{root}{doc}")).unwrap();
            let section: Vec<&str> = text
                .lines()
                .skip_while(|l| *l != "* Appearance")
                .skip(1)
                .take_while(|l| !l.starts_with("* "))
                .filter(|l| l.starts_with('|'))
                .collect();
            for row in SETTINGS {
                let writer = format!("(set-{} ", row.name);
                let reader = format!("({})", row.reader());
                let line = section
                    .iter()
                    .find(|l| l.contains(&writer) && l.contains(&reader))
                    .unwrap_or_else(|| panic!("{doc}: no Appearance row with {writer}…) and {reader}"));
                let mut want = vec![format!("default ={}=", row.read(&defaults))];
                match &row.kind {
                    Kind::Integer { min, max, .. } => want.push(format!("{min}–{max}")),
                    Kind::Float { min, max, .. } => want.push(format!("{min}–{max}")),
                    Kind::Boolean { .. } => {}
                    Kind::OneOf { values, .. } => {
                        want.extend(values.iter().map(|v| format!("=\"{v}\"=")))
                    }
                }
                for w in want {
                    assert!(line.contains(&w), "{doc}: the {} row must say {w}: {line}", row.name);
                }
            }
        }
    }
}
