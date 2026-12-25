//! Key translation: what each SDL keydown becomes in each mode, which
//! modifiers count, and where text input is on.

use super::*;

#[test]
fn ctrl_keys_translate() {
    assert_eq!(
        key_from_keydown(Keycode::R, Mod::LCTRLMOD, false),
        Some(Key::Ctrl('r'))
    );
    assert_eq!(key_from_keydown(Keycode::Escape, Mod::NOMOD, false), Some(Key::Esc));
    // printable keys are left to TextInput
    assert_eq!(key_from_keydown(Keycode::A, Mod::NOMOD, false), None);
}

/// The press-and-hold fix: in modal modes there are no `TextInput` events,
/// so the keycode itself has to yield the character — that is what lets a
/// held `j` repeat instead of opening the macOS accent panel.
#[test]
fn modal_modes_read_characters_from_the_keycode() {
    for (kc, want) in [
        (Keycode::J, 'j'),
        (Keycode::K, 'k'),
        (Keycode::D, 'd'),
        (Keycode::_4, '4'),
    ] {
        assert_eq!(
            key_from_keydown(kc, Mod::NOMOD, true),
            Some(Key::Char(want)),
            "{kc:?} should produce {want} with text input off"
        );
    }
    // shifted punctuation and letters, so `$`, `:` and `ZZ` still work
    assert_eq!(
        key_from_keydown(Keycode::_4, Mod::LSHIFTMOD, true),
        Some(Key::Char('$'))
    );
    assert_eq!(
        key_from_keydown(Keycode::Semicolon, Mod::LSHIFTMOD, true),
        Some(Key::Char(':'))
    );
    assert_eq!(
        key_from_keydown(Keycode::Z, Mod::LSHIFTMOD, true),
        Some(Key::Char('Z'))
    );
    // the leader key, whose key name is a word rather than a character
    assert_eq!(
        key_from_keydown(Keycode::Space, Mod::NOMOD, true),
        Some(Key::Char(' '))
    );
    // named keys keep working either way
    assert_eq!(key_from_keydown(Keycode::Escape, Mod::NOMOD, true), Some(Key::Esc));
}

/// `⇧⇥` is the one named key that reads its shift bit. Both raw states,
/// because Insert mode takes the other path and an agent's input box is
/// typed into exactly like one.
#[test]
fn shift_tab_is_backtab_and_plain_tab_is_not() {
    for raw in [true, false] {
        assert_eq!(
            key_from_keydown(Keycode::Tab, Mod::LSHIFTMOD, raw),
            Some(Key::BackTab)
        );
        assert_eq!(
            key_from_keydown(Keycode::Tab, Mod::RSHIFTMOD, raw),
            Some(Key::BackTab)
        );
        assert_eq!(key_from_keydown(Keycode::Tab, Mod::NOMOD, raw), Some(Key::Tab));
    }
}

/// The block above the arrows, every one of which used to arrive here and
/// leave as `None`: their key names are words, so `combo_char` could not
/// spell them and nothing downstream ever saw the keystroke. Both raw
/// states, because none of them produces text and Insert takes the other
/// path — a shell reached through Insert must still get its Home key.
#[test]
fn the_navigation_block_survives_the_keydown() {
    for raw in [true, false] {
        let m = |kc| key_from_keydown(kc, Mod::NOMOD, raw);
        assert_eq!(m(Keycode::Home), Some(Key::Home));
        assert_eq!(m(Keycode::End), Some(Key::End));
        assert_eq!(m(Keycode::PageUp), Some(Key::PageUp));
        assert_eq!(m(Keycode::PageDown), Some(Key::PageDown));
        assert_eq!(m(Keycode::Delete), Some(Key::Delete));
        // Numbered from one, and the table is in order — an off-by-one here
        // is a config binding `<f5>` and getting F6.
        assert_eq!(m(Keycode::F1), Some(Key::F(1)));
        assert_eq!(m(Keycode::F5), Some(Key::F(5)));
        assert_eq!(m(Keycode::F12), Some(Key::F(12)));
        // Forward delete is not Backspace, whatever the key is labelled.
        assert_ne!(m(Keycode::Delete), m(Keycode::Backspace));
    }
}

/// Shift on the keys that have no character to carry it. Without these the
/// keystroke reached nothing at all: `combo_char` cannot spell `<ret>` or an
/// arrow, so org's `M-S-<ret>` was a binding that could not be written down.
#[test]
fn shift_is_a_modifier_on_the_named_keys() {
    let m = |kc, keymod| key_from_keydown(kc, keymod, false);
    assert_eq!(m(Keycode::Return, Mod::LSHIFTMOD), Some(Key::ShiftEnter));
    assert_eq!(
        m(Keycode::Return, Mod::LGUIMOD | Mod::LSHIFTMOD),
        Some(Key::MetaShiftEnter)
    );
    assert_eq!(m(Keycode::Left, Mod::RSHIFTMOD), Some(Key::ShiftLeft));
    assert_eq!(m(Keycode::Up, Mod::LSHIFTMOD), Some(Key::ShiftUp));
    assert_eq!(
        m(Keycode::Right, Mod::LGUIMOD | Mod::LSHIFTMOD),
        Some(Key::MetaShiftRight)
    );
    // Ctrl still swallows the bit, so `C-<ret>` splits a window however the
    // hand that pressed it was holding shift.
    assert_eq!(
        m(Keycode::Return, Mod::LCTRLMOD | Mod::LSHIFTMOD),
        Some(Key::CtrlEnter)
    );
    // ...and the unshifted keys are untouched.
    assert_eq!(m(Keycode::Left, Mod::LGUIMOD), Some(Key::MetaLeft));
    assert_eq!(m(Keycode::Left, Mod::NOMOD), Some(Key::Left));
}

#[test]
fn text_input_is_on_only_where_text_is_typed() {
    let mut ed = Editor::new();
    assert!(!wants_text_input(&ed)); // dashboard
    ed.mode = zemacs_core::Mode::Normal;
    assert!(!wants_text_input(&ed));
    ed.mode = zemacs_core::Mode::Visual;
    assert!(!wants_text_input(&ed));
    ed.mode = zemacs_core::Mode::Insert;
    assert!(wants_text_input(&ed));
    // and prompts type text whatever the mode
    ed.mode = zemacs_core::Mode::Normal;
    ed.open_prompt(PromptKind::Command);
    assert!(wants_text_input(&ed));
}

#[test]
fn command_is_the_only_meta() {
    // ⌘= and ⌘⇧= (which is how you type ⌘+)
    assert_eq!(
        key_from_keydown(Keycode::Equals, Mod::LGUIMOD, false),
        Some(Key::Meta('='))
    );
    assert_eq!(
        key_from_keydown(Keycode::Equals, Mod::LGUIMOD | Mod::LSHIFTMOD, false),
        Some(Key::Meta('+'))
    );
    assert_eq!(
        key_from_keydown(Keycode::Minus, Mod::LGUIMOD, false),
        Some(Key::Meta('-'))
    );
    // The bindings people actually press: `M-x` and `M-o`, from ⌘.
    assert_eq!(
        key_from_keydown(Keycode::X, Mod::LGUIMOD, false),
        Some(Key::Meta('x'))
    );
    assert_eq!(
        key_from_keydown(Keycode::O, Mod::RGUIMOD, false),
        Some(Key::Meta('o'))
    );
    // Ctrl+Command is its own key, `C-M-`, not either one alone.
    assert_eq!(
        key_from_keydown(Keycode::J, Mod::LGUIMOD | Mod::LCTRLMOD, false),
        Some(Key::CtrlMeta('j'))
    );
    assert_eq!(Key::CtrlMeta('j').token(), "C-M-j");
    // the window splits
    assert_eq!(
        key_from_keydown(Keycode::Return, Mod::LCTRLMOD, false),
        Some(Key::CtrlEnter)
    );
    assert_eq!(
        key_from_keydown(Keycode::Return, Mod::LCTRLMOD | Mod::LGUIMOD, false),
        Some(Key::CtrlMetaEnter)
    );
    // plain Enter is unaffected
    assert_eq!(
        key_from_keydown(Keycode::Return, Mod::NOMOD, false),
        Some(Key::Enter)
    );
}

/// `mac-option-modifier 'none`: Option composes characters and must not be
/// read as Meta, or ⌥- fires `M--` instead of typing –.
#[test]
fn option_is_not_a_modifier() {
    // Where text is being typed (Insert, a prompt) Option produces *nothing*
    // from the keydown, so the `TextInput` macOS composed — – for ⌥-, ≠ for
    // ⌥=, ü for ⌥u then u — is the only thing that reaches the buffer.
    for kc in [Keycode::Minus, Keycode::Equals, Keycode::U, Keycode::N] {
        assert_eq!(key_from_keydown(kc, Mod::LALTMOD, false), None, "{kc:?}");
        assert_eq!(key_from_keydown(kc, Mod::RALTMOD, false), None, "{kc:?}");
    }
    // Shift with it is the same story: ⌥⇧= is ±, not `M-+`.
    assert_eq!(
        key_from_keydown(Keycode::Equals, Mod::LALTMOD | Mod::LSHIFTMOD, false),
        None
    );
    // In a modal mode there is no text input to compose into, so Option is
    // simply ignored and the key is the key: `⌥j` moves down.
    assert_eq!(
        key_from_keydown(Keycode::J, Mod::LALTMOD, true),
        Some(Key::Char('j'))
    );
    // Ctrl still wins on its own, and Option adds nothing to it — this used
    // to be `C-M-j`.
    assert_eq!(
        key_from_keydown(Keycode::J, Mod::LALTMOD | Mod::RCTRLMOD, false),
        Some(Key::Ctrl('j'))
    );
    // ...and it takes ⌘ to make that `C-M-j` again.
    assert_eq!(
        key_from_keydown(Keycode::J, Mod::LALTMOD | Mod::RCTRLMOD | Mod::LGUIMOD, false),
        Some(Key::CtrlMeta('j'))
    );
}

/// What a game goes by: every key that is down, however many, spelled as pressing
/// it alone would be. Shift is a key held too, and names nothing.
#[test]
fn the_keys_held_down_are_read_off_the_keyboard() {
    use sdl3::keyboard::Scancode;
    let mut down = [false; 512];
    assert_eq!(keys_down(&down), []);
    for code in [Scancode::H, Scancode::F, Scancode::Down, Scancode::Space, Scancode::LShift] {
        down[code as usize] = true;
    }
    let held = keys_down(&down);
    for key in [Key::Char('h'), Key::Char('f'), Key::Down, Key::Char(' ')] {
        assert!(held.contains(&key), "{key:?} in {held:?}");
    }
    assert_eq!(held.len(), 4, "{held:?}");
}
