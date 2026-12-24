//! A key as the editor names it: [`Key`] and the token a keymap spells it with,
//! [`Mode`], whose keymap a key is looked up in, and [`normalize_keys`], the one
//! spelling of a sequence. What a key *does* is `evil/`'s.

#[cfg(doc)]
use crate::EditorCommand;

/// Editing mode — the heart of the modal ("Evil") feel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Visual,
    VisualLine,
    /// Rectangular selection — `C-v`.
    VisualBlock,
    /// The startup screen. Its own mode because its keymap is entirely its own.
    Dashboard,
    /// The git status buffer. Its own mode so `s`, `u` and `c` can be bound to
    /// staging rather than to substitute, undo and change — a user binding is
    /// consulted before the built-in grammar, so the motions still work.
    Magit,
    /// The directory editor.
    Dired,
    /// A shell has the keyboard. Almost every key goes to the child process
    /// rather than to the editor, so this is the one mode whose keymap is
    /// consulted *instead of* the Evil grammar rather than before it — `d` and
    /// `j` have to reach the shell.
    Terminal,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "V-LINE",
            Mode::VisualBlock => "V-BLOCK",
            Mode::Dashboard => "DASHBOARD",
            Mode::Magit => "MAGIT",
            Mode::Dired => "DIRED",
            Mode::Terminal => "TERM",
        }
    }

    /// Name used by Lisp `define-key` and by keymap lookup.
    pub fn from_name(s: &str) -> Option<Mode> {
        match s.to_ascii_lowercase().as_str() {
            "normal" => Some(Mode::Normal),
            "insert" => Some(Mode::Insert),
            "visual" => Some(Mode::Visual),
            "visual-line" | "vline" => Some(Mode::VisualLine),
            "visual-block" | "vblock" => Some(Mode::VisualBlock),
            "dashboard" => Some(Mode::Dashboard),
            "magit" | "git" => Some(Mode::Magit),
            "dired" => Some(Mode::Dired),
            "terminal" | "term" => Some(Mode::Terminal),
            _ => None,
        }
    }

    pub fn is_visual(self) -> bool {
        matches!(self, Mode::Visual | Mode::VisualLine | Mode::VisualBlock)
    }

    /// A keymap for a generated buffer rather than an editing mode: dired,
    /// magit, the dashboard.
    ///
    /// These *layer over* Normal rather than replacing it. `s` in magit stages
    /// and `d` in dired flags, but `M-x`, `M-o`, the window splits and every
    /// motion have to keep working — a buffer you cannot run a command from is
    /// a dead end, and nothing about listing a directory means the leader key
    /// should stop existing. Terminal is deliberately not here: a shell owns
    /// the keyboard and has its own, narrower fallthrough ([`Key::is_editor_key`]).
    pub fn layers_over_normal(self) -> bool {
        matches!(self, Mode::Dashboard | Mode::Magit | Mode::Dired)
    }
}

impl Key {
    /// True for the keys a *terminal* has no use for, and which therefore stay
    /// with the editor even while a shell has the keyboard.
    ///
    /// On macOS that is everything involving Command, plus the modified Enters.
    /// Ctrl is deliberately excluded: `C-c`, `C-a`, `C-d`, `C-r` and `C-w` all
    /// belong to the shell, and taking any of them would break it.
    ///
    /// `M-S-<left>`/`M-S-<right>` are here while `M-<left>`/`M-<right>` are not,
    /// and the split is the shell's own doing: a terminal reads `M-<left>` as
    /// word-wise motion (`Input::AltLeft`) and has no encoding at all for the
    /// shifted pair, so keeping them is taking nothing away from it.
    ///
    /// Home, End, the page keys, forward-Delete and the F-keys are all absent
    /// for that same test, and it is not close: they are line-start and
    /// line-end in readline, a screenful in every pager, and the whole menu bar
    /// of a TUI. Taking any of them would be taking the terminal's own keys.
    pub fn is_editor_key(self) -> bool {
        matches!(
            self,
            Key::Meta(_)
                | Key::CtrlMeta(_)
                | Key::CtrlEnter
                | Key::CtrlMetaEnter
                | Key::MetaEnter
                | Key::MetaShiftEnter
                | Key::MetaShiftLeft
                | Key::MetaShiftRight
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A key event, abstracted away from any windowing library so `core` stays pure
/// and unit-testable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    /// Alt/Option on the keyboard, `M-` in a binding — Emacs' Meta.
    Meta(char),
    /// Both together, `C-M-` in a binding.
    CtrlMeta(char),
    // ponytail: fifteen named keys carry a modifier now — the two window splits,
    // `M-<bs>`, `<backtab>`, the Meta'd arrows, and the Shift'd ones org's
    // structure keys are spelled with — where this note once set its threshold
    // at four. A modifier bitset over a `Named` enum is still the real answer
    // and still owed. It was not taken here because the debt is a match arm in
    // every crate that reads a `Key`, and eight more arms is a duller change
    // than rewriting ~400 `Key::` sites across fifteen files in the most
    // safety-critical code in the editor.
    CtrlEnter,
    CtrlMetaEnter,
    /// `⌘⏎`. org's `M-RET`: a new list item, a new heading — "another one of
    /// what this line is". A named key for [`Key::MetaBackspace`]'s reason, and
    /// it used to be dropped on the floor: `combo_char` cannot spell `<ret>`, so
    /// the `Meta(char)` arm answered `None` and the keystroke reached nothing.
    MetaEnter,
    /// `⌘⌫`. Deletes the word before point, and in a terminal is handed to the
    /// shell, which has its own idea of where a word starts.
    MetaBackspace,
    /// `⌘←` and `⌘→` — Meta plus an arrow, which is word-at-a-time motion
    /// everywhere it means anything. Named keys rather than `Meta(char)` for
    /// [`Key::MetaBackspace`]'s reason: an arrow has no character to carry.
    MetaLeft,
    MetaRight,
    /// `⇧⏎` and `⌘⇧⏎`. Shift is a modifier in this enum only on the keys below,
    /// and this is the one that asked for it: org spells "another one of these,
    /// but a *task*" `M-S-<ret>`, and until these existed there was no way to
    /// write that binding down at all.
    ShiftEnter,
    MetaShiftEnter,
    /// `⇧←` and its three relatives. Named keys for [`Key::MetaLeft`]'s reason —
    /// an arrow carries no character for `combo_char` to spell.
    ///
    /// Unbound they still mean what the bare arrow means (see `insert_key` and
    /// `Editor::motion`), so a shift left over from typing a capital moves the
    /// cursor as it always did rather than turning it into a dead key.
    ShiftLeft,
    ShiftRight,
    ShiftUp,
    ShiftDown,
    /// `⌘⇧←`/`⌘⇧→` — org's promote/demote *subtree*, which is precisely what
    /// plain `M-<left>` deliberately does not do.
    MetaShiftLeft,
    MetaShiftRight,
    /// `⌘↑`, `⌘↓` and those with Shift, or with `⌥` for `⌘`: the lines under the
    /// cursor moved, and copied, as every IDE has it.
    MetaUp,
    MetaDown,
    MetaShiftUp,
    MetaShiftDown,
    Enter,
    Tab,
    /// `⇧⇥`. Its own key and not a shifted `Tab`, because that is what every
    /// terminal has meant by it since the VT100 — `ESC [ Z`, which is how an
    /// agent's input box reads "the other way through the modes".
    BackTab,
    Backspace,
    Esc,
    Left,
    Right,
    Up,
    Down,
    /// The block above the arrows, which this enum simply had none of: every
    /// one of them was dropped on the floor in every mode, because `combo_char`
    /// spells a key by its name and all of these names are words.
    ///
    /// `Home` is *beginning of line* and not first-non-blank — `0`, not `^`.
    /// That is what Home does in every other text field on the machine, and
    /// `ESC [ H` is what readline reads the same way.
    Home,
    End,
    PageUp,
    PageDown,
    /// Forward delete — `⌦`, the far side of the cursor. Not
    /// [`Key::Backspace`], which macOS also prints "delete" on.
    Delete,
    /// `F1`–`F12`, numbered rather than twelve variants: they do nothing by
    /// default, so a variant each would be eleven more copies of `vec![]` in
    /// every crate that reads a `Key` — which is exactly the debt the note
    /// above is already carrying. Only 1..=12 is constructible, from
    /// [`Key::from_token`] or from a keystroke.
    F(u8),
}

impl Key {
    /// The token used in keymap sequences: `"a"`, `"SPC"`, `"C-x"`, `"<esc>"`.
    pub fn token(self) -> String {
        match self {
            Key::Char(' ') => "SPC".into(),
            Key::Char(c) => c.to_string(),
            Key::Ctrl(c) => format!("C-{}", c.to_ascii_lowercase()),
            Key::Meta(c) => format!("M-{c}"),
            Key::CtrlMeta(c) => format!("C-M-{}", c.to_ascii_lowercase()),
            Key::CtrlEnter => "C-<ret>".into(),
            Key::CtrlMetaEnter => "C-M-<ret>".into(),
            Key::MetaEnter => "M-<ret>".into(),
            Key::MetaBackspace => "M-<bs>".into(),
            Key::MetaLeft => "M-<left>".into(),
            Key::MetaRight => "M-<right>".into(),
            Key::ShiftEnter => "S-<ret>".into(),
            Key::MetaShiftEnter => "M-S-<ret>".into(),
            Key::ShiftLeft => "S-<left>".into(),
            Key::ShiftRight => "S-<right>".into(),
            Key::ShiftUp => "S-<up>".into(),
            Key::ShiftDown => "S-<down>".into(),
            Key::MetaShiftLeft => "M-S-<left>".into(),
            Key::MetaShiftRight => "M-S-<right>".into(),
            Key::MetaUp => "M-<up>".into(),
            Key::MetaDown => "M-<down>".into(),
            Key::MetaShiftUp => "M-S-<up>".into(),
            Key::MetaShiftDown => "M-S-<down>".into(),
            Key::Enter => "<ret>".into(),
            Key::Tab => "<tab>".into(),
            Key::BackTab => "<backtab>".into(),
            Key::Backspace => "<bs>".into(),
            Key::Esc => "<esc>".into(),
            Key::Left => "<left>".into(),
            Key::Right => "<right>".into(),
            Key::Up => "<up>".into(),
            Key::Down => "<down>".into(),
            Key::Home => "<home>".into(),
            Key::End => "<end>".into(),
            // `<pageup>`/`<pagedown>`, not Emacs' `<prior>`/`<next>`: this
            // codebase names a thing for what it does whenever the traditional
            // name is a polarity nobody remembers (see `LineOverflow`, and the
            // window splits named for the side they land on). `from_token`
            // still reads the Emacs spellings, so a binding copied out of an
            // `.emacs` is understood — it is only not what `token` writes.
            Key::PageUp => "<pageup>".into(),
            Key::PageDown => "<pagedown>".into(),
            Key::Delete => "<delete>".into(),
            Key::F(n) => format!("<f{n}>"),
        }
    }

    // --- lisp-api: the inverse of `token` -----------------------------------

    /// The key a keymap token names, or `None`. The exact inverse of
    /// [`Key::token`] for everything `token` can produce.
    ///
    /// `token` could always *spell* a key and nothing could read one back, which
    /// is precisely why [`EditorCommand::TermKey`] was unreachable from Lisp: a
    /// primitive can carry a string and had no way to turn one into a `Key`.
    ///
    /// One token, never a sequence — `"g d"` is two keys and is
    /// [`normalize_keys`]' business. Case is kept for a plain character (`"A"`
    /// is shift-a) and folded for a control chord, exactly as `token` writes
    /// them. The handful of aliases are the spellings a config already types in
    /// `define-key`.
    pub fn from_token(s: &str) -> Option<Key> {
        // Exactly one character, so `"C-xy"` is rejected rather than silently
        // meaning `C-x`.
        fn one(s: &str) -> Option<char> {
            let mut it = s.chars();
            let c = it.next()?;
            it.next().is_none().then_some(c)
        }
        Some(match s {
            "SPC" | "<spc>" => Key::Char(' '),
            "<ret>" | "RET" | "<cr>" => Key::Enter,
            "<tab>" | "TAB" => Key::Tab,
            "<backtab>" | "S-<tab>" => Key::BackTab,
            "<bs>" | "<backspace>" => Key::Backspace,
            "<esc>" | "ESC" => Key::Esc,
            "<left>" => Key::Left,
            "<right>" => Key::Right,
            "<up>" => Key::Up,
            "<down>" => Key::Down,
            "C-<ret>" => Key::CtrlEnter,
            "C-M-<ret>" => Key::CtrlMetaEnter,
            "M-<ret>" => Key::MetaEnter,
            "M-<bs>" => Key::MetaBackspace,
            "M-<left>" => Key::MetaLeft,
            "M-<right>" => Key::MetaRight,
            // Spelled `M-S-`, never `S-M-`: one order, so a keymap cannot hold
            // the same chord twice under two names. Emacs' order too.
            "S-<ret>" => Key::ShiftEnter,
            "M-S-<ret>" => Key::MetaShiftEnter,
            "S-<left>" => Key::ShiftLeft,
            "S-<right>" => Key::ShiftRight,
            "S-<up>" => Key::ShiftUp,
            "S-<down>" => Key::ShiftDown,
            "<home>" => Key::Home,
            "<end>" => Key::End,
            "<pageup>" | "<prior>" => Key::PageUp,
            "<pagedown>" | "<next>" => Key::PageDown,
            "<delete>" | "<del>" => Key::Delete,
            "M-S-<left>" => Key::MetaShiftLeft,
            "M-S-<right>" => Key::MetaShiftRight,
            "M-<up>" => Key::MetaUp,
            "M-<down>" => Key::MetaDown,
            "M-S-<up>" => Key::MetaShiftUp,
            "M-S-<down>" => Key::MetaShiftDown,
            // `<f1>`…`<f12>`, and nothing outside that range: `zemacs-term` has
            // sequences for exactly these twelve, so an `<f13>` would be a
            // binding that parses and can then never be pressed.
            _ if s.starts_with("<f") && s.ends_with('>') => Key::F(
                s[2..s.len() - 1]
                    .parse()
                    .ok()
                    .filter(|n| (1..=12).contains(n))?,
            ),
            // Order matters: `C-M-` has to be tried before `C-`.
            _ if s.starts_with("C-M-") => Key::CtrlMeta(one(&s[4..])?.to_ascii_lowercase()),
            _ if s.starts_with("C-") => Key::Ctrl(one(&s[2..])?.to_ascii_lowercase()),
            _ if s.starts_with("M-") => Key::Meta(one(&s[2..])?),
            _ => Key::Char(one(s)?),
        })
    }

    // --- end of the lisp-api block ------------------------------------------
}

/// Canonical spacing for a key sequence: `"g  d"` and `"gd"` both become `"g d"`.
pub fn normalize_keys(s: &str) -> String {
    // Spaces already separate the tokens.
    if s.contains(' ') {
        return s.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    // A single token that merely *looks* like several characters: a bracketed
    // name (`<tab>`), a modifier chord (`C-x`, `C-M-j`, `M-+`), or the leader.
    // Splitting these per character turned `<tab>` into `< t a b >`, which no
    // keystroke could ever produce.
    if s.starts_with('<') || s.contains('-') || s == "SPC" {
        return s.to_string();
    }
    // ponytail: `gg` means the sequence `g g`, so an unseparated mix like
    // `g<tab>` is not supported — write `g <tab>`.
    s.chars().map(|c| c.to_string()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keys_handles_both_forms() {
        assert_eq!(normalize_keys("gd"), "g d");
        assert_eq!(normalize_keys("SPC f f"), "SPC f f");
        assert_eq!(normalize_keys("C-x C-f"), "C-x C-f");
        // Named keys are one token, not five characters.
        for named in [
            "<tab>", "<backtab>", "<ret>", "<esc>", "<bs>", "<left>", "<home>", "<end>",
            "<pageup>", "<pagedown>", "<delete>", "<f1>", "<f12>",
        ] {
            assert_eq!(normalize_keys(named), named);
        }
        // ...and each still matches what the key actually produces.
        assert_eq!(normalize_keys(&Key::Tab.token()), Key::Tab.token());
        // `<backtab>` is a key of its own, so a config can bind it and it can
        // never be mistaken for the `<tab>` it used to arrive as.
        assert_eq!(Key::from_token("<backtab>"), Some(Key::BackTab));
        assert_eq!(Key::from_token("S-<tab>"), Some(Key::BackTab));
        assert_ne!(Key::BackTab.token(), Key::Tab.token());
        assert_eq!(normalize_keys("C-M-j"), "C-M-j");
        assert_eq!(normalize_keys("M-+"), "M-+");
        assert_eq!(normalize_keys("SPC"), "SPC");
        assert_eq!(normalize_keys("-"), "-");
    }

    /// `from_token` is only worth having if it is the *exact* inverse of
    /// `token`: the string a config reads out of `(key-bindings)` is the string
    /// it sends to the shell, and a vocabulary that agreed only mostly would be
    /// worse than none.
    #[test]
    fn every_key_survives_being_spelled_and_read_back() {
        let all = [
            Key::Char('a'),
            Key::Char('A'),
            Key::Char(' '),
            Key::Char('-'),
            Key::Ctrl('c'),
            Key::Meta('x'),
            Key::CtrlMeta('j'),
            Key::CtrlEnter,
            Key::CtrlMetaEnter,
            Key::MetaEnter,
            Key::MetaBackspace,
            Key::MetaLeft,
            Key::MetaRight,
            Key::ShiftEnter,
            Key::MetaShiftEnter,
            Key::ShiftLeft,
            Key::ShiftRight,
            Key::ShiftUp,
            Key::ShiftDown,
            Key::MetaShiftLeft,
            Key::MetaShiftRight,
            Key::MetaUp,
            Key::MetaDown,
            Key::MetaShiftUp,
            Key::MetaShiftDown,
            Key::Enter,
            Key::Tab,
            Key::BackTab,
            Key::Backspace,
            Key::Esc,
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Delete,
            Key::F(1),
            Key::F(9),
            Key::F(12),
        ];
        for key in all {
            assert_eq!(Key::from_token(&key.token()), Some(key), "{}", key.token());
        }
        // Emacs' names for the page keys are read but not written — a binding
        // copied out of an `.emacs` works, and `token` still answers with the
        // spelling that says which way it goes.
        assert_eq!(Key::from_token("<prior>"), Some(Key::PageUp));
        assert_eq!(Key::from_token("<next>"), Some(Key::PageDown));
        assert_eq!(Key::PageUp.token(), "<pageup>");
        // Only the twelve the terminal has sequences for, so a binding that
        // parses is a binding that can be pressed.
        assert_eq!(Key::from_token("<f13>"), None);
        assert_eq!(Key::from_token("<f0>"), None);
        assert_eq!(Key::from_token("<f>"), None);
        assert_eq!(Key::from_token("<fx>"), None);
        // A chord is folded to lower case on the way out, so that is what comes
        // back — `token` is the canonical spelling and this agrees with it.
        assert_eq!(Key::from_token("C-A"), Some(Key::Ctrl('a')));
        // The shifted spellings have exactly one order, so `S-M-<ret>` is a typo
        // rather than a second name for a chord already in the map.
        assert_eq!(Key::from_token("S-M-<ret>"), None);
        // A *sequence* is not a key. `normalize_keys` owns those.
        assert_eq!(Key::from_token("g d"), None);
        assert_eq!(Key::from_token("C-xy"), None);
        assert_eq!(Key::from_token("M-"), None);
        assert_eq!(Key::from_token(""), None);
    }
}
