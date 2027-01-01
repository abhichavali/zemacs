//! Keys: an SDL keydown translated to a [`Key`], and SDL text input switched
//! on only in the modes that type text.

use sdl3::keyboard::Scancode;

use super::*;

impl App {
    /// Toggle SDL text input to match the mode. This is what stops macOS
    /// press-and-hold: the accent panel is a text-input-client feature, so
    /// with text input off, holding `j` repeats the keystroke natively
    /// instead of offering ĵ. Insert mode and prompts keep it on, where
    /// layout-correct characters and dead keys are what you actually want.
    pub(crate) fn sync_text_input(&mut self, editor: &Editor) {
        let want_text = wants_text_input(editor);
        if want_text == self.text_input_on {
            return;
        }
        self.apply_text_input(want_text);
        self.text_input_on = want_text;
    }

    /// Tell *every* window, because SDL3 made text input a property of a window
    /// rather than of the application.
    ///
    /// Two consequences the guarded `sync_text_input` above cannot see on its
    /// own: a frame opened later starts at SDL's default rather than at ours, so
    /// the loop re-applies this after pushing a renderer; and the mode is global
    /// to the editor, so telling only the focused window would leave Insert mode
    /// dead the moment you clicked into another frame.
    pub(crate) fn apply_text_input(&self, on: bool) {
        for renderer in &self.renderers {
            if on {
                self.text_input.start(renderer.window());
            } else {
                self.text_input.stop(renderer.window());
            }
        }
    }
}

/// Where a character comes from depends on the mode.
///
/// With text input on (Insert, prompts) the keyboard layout and any dead keys
/// or IME get their say, and printable characters arrive as `TextInput` — so
/// this only handles the keys that produce no text.
///
/// With it off (Normal, Visual, Dashboard) there are no `TextInput` events at
/// all, so `raw` makes this synthesise the character itself from the keycode.
/// That is the modal half of the editor, where keys are commands rather than
/// text, and where holding one has to repeat.
pub(crate) fn key_from_keydown(kc: Keycode, keymod: Mod, raw: bool) -> Option<Key> {
    let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    let ctrl = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    // Command is Meta, and *only* Command — the macOS Emacs convention, and
    // unlike Option it does not compose text, so `⌘-` needs no special handling.
    //
    // Option is deliberately absent: the config sets `mac-option-modifier 'none`
    // because Option is how you type –, ≠ and ü. Claiming it as a Meta fallback
    // meant `M--` fired *and* the composed – had to be thrown away to stop it
    // being inserted twice over, so the key was worth one duplicate binding and
    // cost the whole compose layer. With it dropped, ⌥- reaches `TextInput` as –
    // wherever text is being typed, and is simply not a modifier anywhere else.
    //
    // ponytail: not configurable — one line, and nobody has asked for the
    // Linux-style `Alt is Meta`. The knob, if it is ever wanted, is a bool set
    // from Lisp and read here, next to the existing `Set*` commands.
    let meta = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD);
    // Enter has a multi-character key name, so `combo_char` cannot spell it —
    // but `C-<ret>` and `C-M-<ret>` are the window splits and `M-<ret>` is org's
    // "another one of these". Without the third arm `⌘⏎` fell through to the
    // `Meta(char)` case below, which has no character to make and answered
    // `None`, so the keystroke reached nothing at all.
    //
    // Shift joins them for the same reason one step later: org's `M-S-<ret>` is
    // "another one of these, but a task", and a modifier the vocabulary cannot
    // spell is a binding nobody can write. Ctrl still ignores it — `C-<ret>` and
    // `C-⇧<ret>` are one key, as `C-a` and `C-A` are.
    if matches!(kc, Keycode::Return | Keycode::KpEnter) {
        match (ctrl, meta, shift) {
            (true, true, _) => return Some(Key::CtrlMetaEnter),
            (true, false, _) => return Some(Key::CtrlEnter),
            (false, true, true) => return Some(Key::MetaShiftEnter),
            (false, true, false) => return Some(Key::MetaEnter),
            (false, false, true) => return Some(Key::ShiftEnter),
            _ => {}
        }
    }
    // Same reason, for `⌘⌫` — kill the word before point.
    if kc == Keycode::Backspace && meta {
        return Some(Key::MetaBackspace);
    }
    // ...and for the modified arrows. Named keys, so `combo_char` below cannot
    // spell them and they would otherwise be dropped on the floor — which is
    // exactly what `⌘←` used to do.
    //
    // One arm per key that exists rather than a table over both modifiers:
    // `M-<up>`/`M-<down>` and `M-S-<up>`/`M-S-<down>` are the four this
    // deliberately does *not* name, since a key nothing binds is a match arm in
    // four crates for nothing. Ctrl is excluded from the whole block, as above.
    if !ctrl {
        let modified = match (kc, meta, shift) {
            (Keycode::Left, true, false) => Some(Key::MetaLeft),
            (Keycode::Right, true, false) => Some(Key::MetaRight),
            (Keycode::Left, true, true) => Some(Key::MetaShiftLeft),
            (Keycode::Right, true, true) => Some(Key::MetaShiftRight),
            (Keycode::Left, false, true) => Some(Key::ShiftLeft),
            (Keycode::Right, false, true) => Some(Key::ShiftRight),
            (Keycode::Up, false, true) => Some(Key::ShiftUp),
            (Keycode::Down, false, true) => Some(Key::ShiftDown),
            _ => None,
        };
        if modified.is_some() {
            return modified;
        }
    }
    match (ctrl, meta) {
        // Shift is not consulted for Ctrl combos: `C-a` and `C-A` are one key,
        // as in Emacs. Meta keeps it so `M-+` can be spelled the way it's typed.
        (true, true) => return combo_char(kc, false).map(Key::CtrlMeta),
        (true, false) => return combo_char(kc, false).map(Key::Ctrl),
        (false, true) => return combo_char(kc, shift).map(Key::Meta),
        (false, false) => {}
    }
    // F1–F12, by position rather than by twelve match arms below. `combo_char`
    // cannot spell `"F1"` any more than it can spell `"Left"`, so before this
    // every F-key answered `None` and no config could bind one at all.
    const FN_KEYS: [Keycode; 12] = [
        Keycode::F1,
        Keycode::F2,
        Keycode::F3,
        Keycode::F4,
        Keycode::F5,
        Keycode::F6,
        Keycode::F7,
        Keycode::F8,
        Keycode::F9,
        Keycode::F10,
        Keycode::F11,
        Keycode::F12,
    ];
    if let Some(i) = FN_KEYS.iter().position(|&f| f == kc) {
        return Some(Key::F(i as u8 + 1));
    }
    match kc {
        Keycode::Escape => Some(Key::Esc),
        Keycode::Return | Keycode::KpEnter => Some(Key::Enter),
        Keycode::Backspace => Some(Key::Backspace),
        // Shift is consulted here and nowhere else among the named keys: `⇧⇥`
        // is not a shifted Tab but a key of its own, and a shell, a pager and
        // an agent's input box all read it as "backwards". Discarding the bit
        // meant `⇧⇥` typed a plain tab into whatever was running.
        Keycode::Tab if shift => Some(Key::BackTab),
        Keycode::Tab => Some(Key::Tab),
        Keycode::Left => Some(Key::Left),
        Keycode::Right => Some(Key::Right),
        Keycode::Up => Some(Key::Up),
        Keycode::Down => Some(Key::Down),
        // The block above them, dropped on the floor until now for the arrows'
        // reason — a name `combo_char` cannot spell. Worst in a shell, where
        // Home and End are readline's line-start and line-end, the page keys
        // move a full-screen TUI and `⌦` is forward-delete.
        Keycode::Home => Some(Key::Home),
        Keycode::End => Some(Key::End),
        Keycode::PageUp => Some(Key::PageUp),
        Keycode::PageDown => Some(Key::PageDown),
        Keycode::Delete => Some(Key::Delete),
        // Space has a multi-character key name, so `combo_char` cannot produce
        // it — but it is the leader key, so it has to work.
        Keycode::Space if raw => Some(Key::Char(' ')),
        _ if raw => combo_char(kc, shift).map(Key::Char),
        _ => None,
    }
}

/// The keys that are down at this moment, each as pressing it alone would spell
/// it: what a game goes by. Asked of SDL rather than kept from the events, so
/// that a key let go over another application, or with ⌘ down, cannot be held for
/// ever. None at all with ⌃ or ⌘ down, which is somebody talking to the editor.
pub(crate) fn held_keys() -> Vec<Key> {
    let mods = Mod::from_bits_truncate(unsafe { sdl3::sys::keyboard::SDL_GetModState() }.0);
    if mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LGUIMOD | Mod::RGUIMOD) {
        return Vec::new();
    }
    keys_down(keyboard())
}

/// Whether the key at one place on the keyboard is down at this moment.
pub(crate) fn key_is_down(at: Scancode) -> bool {
    keyboard().get(at as usize).copied().unwrap_or(false)
}

/// SDL's own account of the keyboard: a flag for each scancode, in an array it
/// keeps for the life of the process.
fn keyboard() -> &'static [bool] {
    let mut count = 0;
    let state = unsafe { sdl3::sys::keyboard::SDL_GetKeyboardState(&mut count) };
    if state.is_null() {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(state, count.max(0) as usize) }
}

/// The keys of a keyboard's state, which has a flag for each scancode: a place on
/// the keyboard, and so not a letter until the layout has said which.
pub(crate) fn keys_down(down: &[bool]) -> Vec<Key> {
    (0..)
        .zip(down)
        .filter(|&(_, &down)| down)
        .filter_map(|(code, _)| Scancode::from_i32(code))
        .filter_map(|code| Keycode::from_scancode(code, sdl3::sys::keycode::SDL_KMOD_NONE, false))
        .filter_map(|kc| key_from_keydown(kc, Mod::NOMOD, true))
        .collect()
}

/// Text input is for typing text. Everywhere else keys are commands, and
/// turning it off is what gives us native key repeat and no accent panel.
pub(crate) fn wants_text_input(editor: &Editor) -> bool {
    editor.mode == zemacs_core::Mode::Insert || editor.prompt.is_some() || editor.typing_in_scene()
}

/// The character a `C-`/`M-` combo names. `None` when the key's name is a word
/// (`Left`, `F1`, `Space`) — those have no `C-x` style spelling here.
///
/// SDL keycodes are layout-aware but always *unshifted*, so `⌥⇧=` arrives as
/// `=` plus a shift bit; [`shifted`] is what lets a binding be written `M-+`,
/// the way it is typed.
fn combo_char(kc: Keycode, shift: bool) -> Option<char> {
    let name = kc.name();
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(if shift {
            shifted(c)
        } else {
            c.to_ascii_lowercase()
        }),
        _ => None,
    }
}

/// US-layout shifted symbols. Only used to *spell* a binding: the unshifted
/// forms (`M-=`, `M--`) work on every layout, so a different layout costs you
/// the punctuation spellings, not the feature.
fn shifted(c: char) -> char {
    match c {
        '=' => '+',
        '-' => '_',
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        other => other.to_ascii_uppercase(),
    }
}
