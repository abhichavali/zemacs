//! A held movement key: whose repeats reach the editor, how often, and when it
//! stops.

use sdl3::keyboard::Scancode;

use super::*;
use crate::repeat::Held;

const EVERY: Duration = Duration::from_millis(40);

/// Hold `key` for two seconds: the system's first repeat after 450 ms, one more
/// each `system` ms, and the loop round every millisecond. When each press landed.
fn hold(key: Key, system: u64, every: Duration) -> Vec<u64> {
    let (mut held, start) = (Held::default(), Instant::now());
    let mut landed = Vec::new();
    for ms in 0..2000 {
        let now = start + Duration::from_millis(ms);
        let repeat = ms >= 450 && (ms - 450) % system == 0;
        if (ms == 0 || repeat) && held.pressed(Some(key), Scancode::Down, repeat, every, now) {
            landed.push(ms);
        }
        if held.tick(every, now).is_some() {
            landed.push(ms);
        }
    }
    landed
}

/// The gaps between presses once it is repeating.
fn gaps(landed: &[u64]) -> Vec<u64> {
    landed[1..].windows(2).map(|w| w[1] - w[0]).collect()
}

#[test]
fn a_held_arrow_goes_at_the_editors_pace_on_a_slow_keyboard() {
    let landed = hold(Key::Down, 180, EVERY);
    assert_eq!(landed[..2], [0, 450], "the system says when a key counts as held");
    // Every one 40 ms after the last, whatever the system sends in between.
    assert!(gaps(&landed).iter().all(|&g| g == 40), "{landed:?}");
}

#[test]
fn a_keyboard_that_is_already_faster_is_left_alone() {
    assert!(gaps(&hold(Key::Down, 30, EVERY)).iter().all(|&g| g == 30));
}

#[test]
fn only_movement_is_hurried_and_only_when_asked() {
    for key in [Key::Char('x'), Key::Char('u'), Key::Backspace, Key::Ctrl('d')] {
        assert!(gaps(&hold(key, 180, EVERY)).iter().all(|&g| g == 180), "{key:?}");
    }
    assert!(gaps(&hold(Key::Down, 180, Duration::ZERO)).iter().all(|&g| g == 180));
    for key in [Key::Char('j'), Key::ShiftDown, Key::Left] {
        assert!(gaps(&hold(key, 180, EVERY)).iter().all(|&g| g == 40), "{key:?}");
    }
}

#[test]
fn it_stops_when_the_key_comes_up_or_another_goes_down() {
    let start = Instant::now();
    let later = start + EVERY * 3;
    let holding = || {
        let mut held = Held::default();
        assert!(held.pressed(Some(Key::Down), Scancode::Down, true, EVERY, start));
        held
    };
    assert_eq!(holding().tick(EVERY, later), Some(Key::Down));

    let mut held = holding();
    held.let_go(Scancode::Up);
    assert!(held.due().is_some(), "some other key coming up is not this one");
    held.let_go(Scancode::Down);
    assert_eq!(held.tick(EVERY, later), None);

    // Escape, and a key that makes no `Key` at all, such as ⌘ by itself.
    for other in [Some(Key::Esc), None] {
        let mut held = holding();
        assert!(held.pressed(other, Scancode::Escape, false, EVERY, start));
        assert_eq!(held.tick(EVERY, later), None);
    }
}

#[test]
fn a_slow_frame_owes_one_press_and_not_all_it_missed() {
    let (mut held, start) = (Held::default(), Instant::now());
    held.pressed(Some(Key::Down), Scancode::Down, true, EVERY, start);
    let late = start + Duration::from_millis(500);
    assert_eq!(held.tick(EVERY, late), Some(Key::Down));
    assert_eq!(held.tick(EVERY, late), None);
}
