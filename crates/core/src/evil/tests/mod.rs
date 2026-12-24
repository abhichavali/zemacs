//! Unit tests for the vim grammar, by topic. The helpers every topic uses
//! live here; so do two imports a topic reaches for as `super::`, which named
//! the evil module itself before it was split into files.
//!
//! - `dispatch.rs` — the terminal layer, keymaps and mode keymaps, prefixes,
//!   the listings that layer over Normal, the redraw generation.
//! - `editing.rs` — operators, motions, Insert and Visual, undo, scrolling,
//!   folds and wrapped lines, read-only buffers, registers, macros and marks.
//! - `code.rs` — typing Python and C++, and commenting lines out.
//! - `cursors.rs` — several cursors: choosing them, every editing key at each,
//!   cursors that meet, undo, `.` and macros, and what goes back to one.
//! - `search_ex.rs` — search and its highlighting, the regex dialect, `:s`
//!   and other ex lines.
//! - `prompts.rs` — `M-x`, completion, prompt history, the buffer switcher,
//!   `consult-line`.
//! - `commands.rs` — verbs that reach past the grammar: windows and frames,
//!   magit, dired, the dashboard buffer, the eval family, buffer lifetime.
//! - `vim_grammar.rs` and `window_zoom.rs` — modules of their own before the
//!   split, kept whole.

mod code;
mod commands;
mod cursors;
mod dispatch;
mod editing;
mod prompts;
mod search_ex;
mod vim_grammar;
mod window_zoom;

use crate::tests::{feed, fresh};
use crate::*;

use super::search::{vim_regex, vim_replacement};
use super::MACRO_DEPTH;

fn keys(s: &str) -> Vec<Key> {
    s.chars().map(Key::Char).collect()
}

fn bind_and_press(ed: &mut Editor, keys: &str, command: &str) -> Vec<EditorCommand> {
    ed.apply(EditorCommand::BindKey {
        mode: "normal".into(),
        keys: keys.into(),
        command: command.into(),
    });
    keys.split_whitespace()
        .map(|t| match t {
            "SPC" => Key::Char(' '),
            t if t.len() > 2 && t.starts_with("M-") => {
                Key::Meta(t[2..].chars().next().unwrap())
            }
            t if t.len() > 2 && t.starts_with("C-") => {
                Key::Ctrl(t[2..].chars().next().unwrap())
            }
            other => Key::Char(other.chars().next().unwrap()),
        })
        .collect::<Vec<_>>()
        .iter()
        .flat_map(|&k| ed.handle_key(k))
        // Every key of a sequence but the last is a prefix, and a prefix
        // now hands what is pending to which-key. That is not what any of
        // these tests is asking about.
        .filter(|c| !matches!(c, EditorCommand::CallLisp(s) if s.contains("which-key")))
        .collect()
}
