//! The modal ("Evil") key grammar: `[count] operator motion`.
//!
//! `handle_key` is a pure translator — it reads the document to compute motion
//! targets but never mutates it. Everything it decides comes back as
//! [`EditorCommand`]s for [`Editor::apply`].
//!
//! With exactly one exception, and it earns its keep: a *replay* — `@` or `.` —
//! applies each key's commands before feeding the next, because both are
//! recordings of *decisions* and every decision after the first has to see what
//! the one before it did. `apply` is still the only writer — see
//! [`Editor::run_keys`], which is that exception in one place for both.
//!
//! Lookup order for every key, which is what makes the Lisp config authoritative:
//! prompt line → pending literal (`r`, `f`, `"`, `m`, `` ` ``, `q`, `@`) →
//! **user keymap** → built-in grammar.
//!
//! The files, each one more `impl Editor` block over the state declared here:
//!
//! - `mod.rs` — that state: `Op`, `Pending` (the half-typed command), `Vim`
//!   (registers, macros, marks, the jump list, what `.` repeats), `Motion`,
//!   and the limits they are held to.
//! - `dispatch.rs` — `handle_key`, recording a change for `.`, `run_keys`, the
//!   per-mode switch, keymap lookup, and the terminal and dashboard layers.
//! - `code.rs` — what Enter, brackets, quotes, `:` and Backspace do in Python
//!   and C++, and commenting lines out.
//! - `prose.rs` — what Enter, Tab and Backspace do in a list, a table and a
//!   caption.
//! - `insert.rs` — Insert mode (and `R`), block insert, the next line's indent.
//! - `normal.rs` — Normal and Visual: `normal_key` and `builtin`, the table of
//!   every built-in key sequence.
//! - `motion.rs` — motions, vertical steps over folds and wrapped lines,
//!   scrolling, and the word, sentence, paragraph and section scanners.
//! - `operator.rs` — an operator over a span, `gq`, `>`, case, text objects,
//!   `J`, `C-a`/`C-x`.
//! - `registers.rs` — the pending literals (`"`, `m`, `` ` ``, `q`, `@`),
//!   macros, marks, the jump list, and paste.
//! - `cursors.rs` — several cursors: running a key at each of them, and the
//!   commands that say where they are.
//! - `search.rs` — `/` and `?`, the hits drawn on screen, and vim's regex
//!   dialect.
//! - `prompt.rs` — the minibuffer: its keys, history, accepting, previews,
//!   `confirm` and `open_prompt`.
//! - `ex.rs` — `:` lines: ranges, `:s`, `:g`/`:v`, `:m`/`:t`, `:normal`.
//! - `actions.rs` — `BUILTIN_COMMANDS` and `Editor::run_action`, the named
//!   verbs a key, `M-x` or the dashboard can call.
//! - `tests/` — the unit tests, by topic.

use crate::{
    frame, overlay::OverlayEdit, BufferId, Direction, Editor, EditorCommand, Insertion, Key,
    MarkerId, Mode, OverlayId, Prompt, PromptKind,
};
use regex::Regex;
use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

mod actions;
mod code;
mod cursors;
mod dispatch;
mod ex;
mod insert;
mod motion;
mod normal;
mod operator;
mod prose;
mod prompt;
mod registers;
mod search;
#[cfg(test)]
mod tests;

pub use actions::BUILTIN_COMMANDS;
pub use cursors::Cursors;
pub(crate) use cursors::{Caret, Fan};
use search::compile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Delete,
    Change,
    Yank,
    /// `>` and `<`. True shifts right. Always linewise, whatever the motion —
    /// `>w` indents the line the word is on, because indentation is a property
    /// of a line and there is nothing else it could mean.
    Shift(bool),
    /// `gu`, `gU`, `g~`.
    Case(Case),
    /// `gq` and `gw` — re-wrap to the fill column. True leaves point where it
    /// was, which is the whole of the difference between the two.
    Format(bool),
    /// `gc` — comment lines out, or back in. Linewise, for `>`'s reason.
    Comment,
}

/// What `gu`, `gU` and `g~` do to a run of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Case {
    Lower,
    Upper,
    Toggle,
}

impl Op {
    /// The key that, typed next, doubles this operator into its linewise form:
    /// `dd`, `yy`, `>>`, `guu`. Always the operator's *last* key, which is why
    /// the two-key ones need no special case.
    fn double(self) -> char {
        match self {
            Op::Delete => 'd',
            Op::Change => 'c',
            Op::Yank => 'y',
            Op::Shift(true) => '>',
            Op::Shift(false) => '<',
            Op::Case(Case::Lower) => 'u',
            Op::Case(Case::Upper) => 'U',
            Op::Case(Case::Toggle) => '~',
            Op::Format(false) => 'q',
            Op::Format(true) => 'w',
            Op::Comment => 'c',
        }
    }

    /// How the operator reads in the which-key trail.
    fn label(self) -> &'static str {
        match self {
            Op::Delete => "d",
            Op::Change => "c",
            Op::Yank => "y",
            Op::Shift(true) => ">",
            Op::Shift(false) => "<",
            Op::Case(Case::Lower) => "gu",
            Op::Case(Case::Upper) => "gU",
            Op::Case(Case::Toggle) => "g~",
            Op::Format(false) => "gq",
            Op::Format(true) => "gw",
            Op::Comment => "gc",
        }
    }
}

/// Everything the grammar needs to remember between keystrokes.
#[derive(Clone, Default)]
pub(crate) struct Pending {
    pub count: Option<usize>,
    pub op: Option<Op>,
    /// Accumulated key-sequence tokens, for multi-key bindings (`g g`, `SPC f f`).
    pub keys: Vec<String>,
    /// Awaiting the target of `f`/`F`/`t`/`T`.
    pub find: Option<char>,
    /// Awaiting the replacement char of `r`.
    pub replace: bool,
    /// Awaiting the literal argument of `"`, `m`, `` ` ``, `'`, `q` or `@` —
    /// and *which* of them is waiting is the character itself, since none of
    /// them needs any other state to finish.
    pub literal: Option<char>,
    /// `i` or `a` has been typed where a text object can start, and the next
    /// key names the object: `ciw`, `di(`, `ya"`.
    pub object: Option<char>,
}

impl Pending {
    pub fn clear(&mut self) {
        self.count = None;
        self.op = None;
        self.keys.clear();
        self.find = None;
        self.replace = false;
        self.literal = None;
        self.object = None;
    }

    fn count(&self) -> usize {
        self.count.unwrap_or(1)
    }

    /// A which-key-ish trail shown at the right of the status line.
    pub fn hint(&self) -> String {
        let mut s = String::new();
        if let Some(n) = self.count {
            s.push_str(&n.to_string());
        }
        if let Some(op) = self.op {
            s.push_str(op.label());
        }
        // Apart, as they are pressed: `SPC f` is two keys.
        s.push_str(&self.keys.join(" "));
        if let Some(f) = self.find {
            s.push(f);
        }
        if self.replace {
            s.push('r');
        }
        if let Some(l) = self.literal {
            s.push(l);
        }
        if let Some(o) = self.object {
            s.push(o);
        }
        if s.is_empty() {
            String::new()
        } else {
            format!("   [{s}]")
        }
    }
}

/// How deep `@` may nest before it is called a runaway.
///
/// A macro that replays itself is the obvious way to write one, and it is a
/// *stack* overflow rather than an error the grammar could see coming — replay
/// re-enters `handle_key`. So the depth is capped instead of the recursion
/// detected: `@a` containing `@a` is legitimate right up until it does not
/// terminate, and nothing short of running it can tell the two apart.
const MACRO_DEPTH: usize = 20;

/// How many places `C-o` can walk back through. vim's is 100 too.
const JUMP_LIMIT: usize = 100;

/// The motions that count as a *jump* — the ones that leave the neighbourhood,
/// and therefore the ones `C-o` should be able to undo. vim's own list, minus
/// the searches and the marks, which are not in the motion table and file
/// themselves where they are handled.
const JUMPS: &[&str] = &[
    "G", "g g", "{", "}", "(", ")", "H", "M", "L", "%", "[ [", "] ]", "n", "N",
];

/// The vim state that outlives a keystroke: registers, macros, marks.
///
/// One struct rather than six fields on [`Editor`], because it is *this* file
/// that reads every one of them and none of it is the document — `apply` has
/// no business in any of it.
///
/// `Clone` for a second cursor, which starts as a copy of the first: see
/// `cursors.rs`, whose `trade` lists the fields there is only one of.
#[derive(Clone, Default)]
pub(crate) struct Vim {
    /// `"a`–`"z`, and whatever else was typed after `"`. The **unnamed**
    /// register is still `Editor::register` and is deliberately not in here:
    /// vim fills it on every yank and delete whatever register you named, so
    /// there are genuinely two things and not one map with a default key.
    registers: HashMap<char, (String, bool)>,
    /// The register named for the *next* verb, consumed by it.
    pending: Option<char>,
    macros: HashMap<char, Vec<Key>>,
    /// Which register `q` is currently filling, and what it has so far.
    recording: Option<(char, Vec<Key>)>,
    /// What `@@` repeats — the last macro *replayed*, not the last recorded.
    last_macro: Option<char>,
    /// Current `@` nesting, against [`MACRO_DEPTH`].
    depth: usize,
    /// The last `f`/`t` and its target, for `;` and `,`.
    last_find: Option<(char, char)>,
    /// The last visual selection, for `gv`. Written by `set_mode` in the parent
    /// module, which is the one place that knows a selection has *ended*.
    pub(crate) last_selection: Option<(usize, usize)>,
    /// The range `⌘D` selected as a whole word, so the next one knows to look
    /// for whole words — for as long as that is still the selection.
    whole: Option<(usize, usize)>,
    /// The keys of the last change, for `.`.
    ///
    /// Keys and not commands, exactly as a macro is, and for the same reason:
    /// `.` after `ciwfoo` has to change *this* word to `foo`, which means
    /// re-deciding what the word is. Storing the commands would re-run the
    /// offsets the original change was computed against and edit whatever
    /// happens to be there now.
    change: Vec<Key>,
    /// The keys since the grammar was last at rest. Promoted to `change` when
    /// it comes to rest again *having mutated something*; discarded when it
    /// turns out to have been a motion.
    candidate: Vec<Key>,
    /// Whether `candidate` has mutated the document yet.
    dirty: bool,
    /// Set by `.` itself, so the repeat does not record `.` as the new change.
    just_repeated: bool,
    /// True while `.` is running, so the replay does not record itself as the
    /// new last change and `..` stays a repeat rather than a fixpoint.
    repeating: bool,
    /// `ma` — one marker per (buffer, letter), and the gutter mark that shows
    /// where it is.
    ///
    /// Keyed by buffer because vim's lowercase marks are per file and a marker
    /// only resolves in the buffer it was made in: a mark set elsewhere would
    /// otherwise read as this buffer's. ponytail: nothing removes the entry
    /// when a buffer goes away, so a long session leaks a handful of dead
    /// (id, char) pairs. They read as "mark not set", which is the right
    /// answer anyway; move the map onto `Buffer` if that ever stops being true.
    ///
    /// The overlay is carried *with* the marker rather than derived when the
    /// gutter is drawn, and that is the whole of why this is a pair: an overlay
    /// already moves with the text through `Overlays::adjust`, so the mark and
    /// the letter beside it cannot drift apart under an edit. Deriving it in the
    /// renderer would mean a second thing that knows what a mark is.
    marks: HashMap<(BufferId, char), (MarkerId, OverlayId)>,
    /// Where you were before each jump, oldest first — `C-o`, `C-i` and
    /// `` `` ``. Markers for the marks' reason: an edit above a remembered line
    /// must not send `C-o` a few characters adrift. Buffer-stamped because a
    /// marker only resolves in the buffer it was made in, and an entry that no
    /// longer does is stepped over rather than landed on.
    jumps: Vec<(BufferId, MarkerId)>,
    /// How far back `C-o` has walked. `jumps.len()` is "at the newest", which
    /// is where every jump leaves it.
    jump_at: usize,
    /// `R`. Insert mode overwrites while this is on.
    ///
    /// ponytail: a flag rather than a `Mode::Replace`, so the modeline says
    /// INSERT and `<bs>` deletes rather than putting back what was overwritten.
    /// The mode is the honest version and costs an arm in `label`, `from_name`,
    /// `set_mode`, the modeline's colour table, `query`'s name table and the
    /// renderer's cursor shape — six files for a word and a backspace.
    replacing: bool,
    /// A block insert (`I`/`A` in `C-v`) under way: where the typing began, and
    /// the other lines it has still to be copied onto.
    block: Option<(MarkerId, Vec<MarkerId>)>,
    /// What `".` holds — the text of the last insert session — and whether one
    /// is open, so the next keystroke in Insert knows to start a new one.
    inserted: String,
    typing: bool,
    /// What `":` holds: the last `:` line, without its colon.
    last_ex: String,
    /// The operator waiting on a `/` — `d/foo`. Parked because the pattern
    /// arrives through a *prompt*, so the verb has to outlive the keystroke
    /// that named it by however long it takes to type the pattern.
    search_op: Option<Op>,
    /// The last regex compiled for a search, beside the exact arguments it was
    /// compiled from. See [`Vim::regex`].
    re_cache: RefCell<Option<(String, bool, Option<Regex>)>>,
    /// How many times [`Vim::regex`] actually reached the engine, so a test can
    /// assert that the cache was *used* rather than assert on a clock.
    #[cfg(test)]
    compiles: std::cell::Cell<usize>,
}

impl Vim {
    /// Write a register. **Uppercase appends**, as vim does — `"Ayy` adds to
    /// whatever `"ayy` put there.
    fn write(&mut self, name: char, text: String, linewise: bool) {
        if !name.is_ascii_uppercase() {
            self.registers.insert(name, (text, linewise));
            return;
        }
        let slot = self.registers.entry(name.to_ascii_lowercase()).or_default();
        // A linewise append has to land on its own line: without this, `"Ayy`
        // twice gives one long line rather than the two that were yanked.
        if (slot.1 || linewise) && !slot.0.is_empty() && !slot.0.ends_with('\n') {
            slot.0.push('\n');
        }
        slot.0.push_str(&text);
        slot.1 |= linewise;
    }

    /// Read a register. `"A` reads `"a`: only *writing* distinguishes the case.
    fn read(&self, name: char) -> Option<&(String, bool)> {
        self.registers.get(&name.to_ascii_lowercase())
    }

    /// The registers vim fills for you, on every yank and delete, whatever
    /// register you named: `"0` is the last yank, `"1`–`"9` the last nine
    /// line-sized deletes with the newest at `"1`, and `"-` anything deleted
    /// that was smaller than a line.
    ///
    /// The whole reason `"0p` still pastes what you yanked after a `dd` has
    /// been and gone, which is the single most-missed thing about registers.
    fn record(&mut self, deleted: bool, text: &str, linewise: bool) {
        let slot = |n: u8| char::from(b'0' + n);
        if !deleted {
            self.registers.insert('0', (text.to_string(), linewise));
        } else if !linewise && !text.contains('\n') {
            self.registers.insert('-', (text.to_string(), false));
        } else {
            for n in (1..9u8).rev() {
                if let Some(v) = self.registers.get(&slot(n)).cloned() {
                    self.registers.insert(slot(n + 1), v);
                }
            }
            self.registers.insert('1', (text.to_string(), linewise));
        }
    }

    /// [`compile`], remembering the last answer.
    ///
    /// The pattern the screen is lit with does not change between frames, but
    /// `search_hits` runs once per *pane* per drawn frame, so a four-pane window
    /// with `hlsearch` on compiled the same pattern four times every time
    /// anything moved. **It was never as expensive as it looked**: release, this
    /// machine, a compile plus the first scan that builds the lazy DFA is 0.003
    /// ms for `fn` and 0.015 ms for the `\bfn\b` that `*` produces, so four
    /// panes were spending 0.01–0.06 ms of a 1.6 ms draw — under one per cent
    /// to about four, not the tenth of a frame it was feared to be, and below
    /// what the frame timer can resolve on a machine with anything else
    /// running. It is here because a cache is smaller than the compile it
    /// replaces and there is one pattern to hold, not because a profile
    /// screamed.
    ///
    /// **The key is `compile`'s whole argument list and nothing else**, which is
    /// the only key that can be right: `\c` and `\C` live inside `pat` and so
    /// come along for free, `ignore_case` is the caller's own smart-case
    /// decision and can flip while the text stays the same — `:s/x/y/i` after
    /// `/x` — and direction never reaches the engine at all, because `?` is a
    /// different way of *walking* the same matches. A cache keyed on the
    /// pattern alone would quietly hand back a case-folded regex to a search
    /// that asked for a case-sensitive one.
    ///
    /// A pattern that does not compile is cached as the `None` it produced.
    /// Half a regex is normal input — it is what every `/` prompt holds between
    /// the first character and the last — so the failing case is the *common*
    /// one during incremental search, and it is the one worth not repeating.
    ///
    /// One slot, because there is one search pattern at a time and every caller
    /// asks about that one. ponytail: two callers alternating patterns would
    /// thrash it and be no worse than before; a two-entry array is the fix if
    /// something ever does.
    fn regex(&self, pat: &str, ignore_case: bool) -> Option<Ref<'_, Regex>> {
        let stale = !matches!(&*self.re_cache.borrow(),
            Some((p, c, _)) if p == pat && *c == ignore_case);
        if stale {
            #[cfg(test)]
            self.compiles.set(self.compiles.get() + 1);
            *self.re_cache.borrow_mut() =
                Some((pat.to_string(), ignore_case, compile(pat, ignore_case)));
        }
        // Handed out borrowed rather than cloned: `Regex::clone` is an `Arc`
        // bump plus a fresh scratch pool, which is cheap next to a compile but
        // is not free, and every caller here is done with it before it returns.
        Ref::filter_map(self.re_cache.borrow(), |s| s.as_ref()?.2.as_ref()).ok()
    }
}

/// Registers that swallow or that come from somewhere else, and therefore
/// never reach the map: the black hole, and the two spellings of the system
/// clipboard — which *is* the unnamed register here (see `Editor::register`).
fn special_register(name: char) -> bool {
    matches!(name, '_' | '+' | '*')
}

/// How an operator covers the span between the cursor and a motion target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Span {
    /// `[cursor, target)` — `w`, `0`, `b`.
    Exclusive,
    /// `[cursor, target]` — `e`, `$`, `f`.
    Inclusive,
    /// Whole lines between the two. `j`, `G`, `dd`.
    Linewise,
}

struct Motion {
    target: usize,
    span: Span,
}
