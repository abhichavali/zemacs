//! A movement key held down, going on at the editor's own pace.
//!
//! macOS repeats a held key as fast as one slider in System Settings says, for
//! every application and every key at once. On the owner's Mac that was 180 ms, or
//! five lines a second: sensible for a letter, and a slow way down a file. So the system still decides *when* a key counts as held, by sending its
//! first repeat, and from there `key-repeat` decides how often it is pressed.
//!
//! Movement only. A held `x` or `u` changes the text, and going five times as
//! fast there is a surprise rather than a help.

use sdl3::keyboard::Scancode;

use super::*;

/// The key being repeated, if one is.
#[derive(Default)]
pub(crate) struct Held(Option<Repeating>);

struct Repeating {
    key: Key,
    /// Where it is on the keyboard, which is what says that it has come up: the
    /// letter on it is the layout's business and may change while it is down.
    at: Scancode,
    due: Instant,
    /// Whether the last press was made here rather than sent by the system.
    ours: bool,
}

impl Held {
    /// A keydown from SDL, and whether it should reach the editor.
    ///
    /// The system's repeats keep coming while ours do, and one that lands between
    /// two of ours is dropped, or the cursor would stutter. Only then: a system
    /// set to repeat faster than `every` is left to it, so that this can speed a
    /// key up and never slow it down.
    pub(crate) fn pressed(
        &mut self,
        key: Option<Key>,
        at: Scancode,
        repeat: bool,
        every: Duration,
        now: Instant,
    ) -> bool {
        let Some(key) = key.filter(|&k| repeat && !every.is_zero() && moves(k)) else {
            self.0 = None; // another key, or this one pressed afresh
            return true;
        };
        if self.0.as_ref().is_some_and(|r| r.ours && r.key == key && now < r.due) {
            return false;
        }
        self.0 = Some(Repeating { key, at, due: now + every, ours: false });
        true
    }

    /// The press that is due by `now`. One at most, however late the loop is: a
    /// slow frame must not leave a queue that goes on after the key is let go.
    pub(crate) fn tick(&mut self, every: Duration, now: Instant) -> Option<Key> {
        let r = self.0.as_mut().filter(|r| now >= r.due)?;
        // From when it was due, so that being a little late each time does not
        // add up to a slower key.
        r.due = if now - r.due < every { r.due + every } else { now + every };
        r.ours = true;
        Some(r.key)
    }

    pub(crate) fn let_go(&mut self, at: Scancode) {
        if self.0.as_ref().is_some_and(|r| r.at == at) {
            self.0 = None;
        }
    }

    pub(crate) fn stop(&mut self) {
        self.0 = None;
    }

    /// When the loop has to come round for the next one.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.0.as_ref().map(|r| r.due)
    }
}

/// The arrows, with Shift too, and vim's four. Those arrive as characters only
/// in the modes where they are commands (see [`key_from_keydown`]): a letter
/// being typed comes as text, and never here.
fn moves(key: Key) -> bool {
    use Key::*;
    matches!(
        key,
        Up | Down | Left | Right | ShiftUp | ShiftDown | ShiftLeft | ShiftRight | Char('h' | 'j' | 'k' | 'l')
    )
}

impl App {
    /// Press the held key again when its time has come.
    pub(crate) fn repeat_held(&mut self, editor: &Editor, batch: &mut Batch) {
        let Some(r) = &self.held.0 else { return };
        // The keyboard is asked as well as listened to. A key that comes up over
        // another application is never heard of here, and the cost of missing one
        // is a cursor that runs to the end of the file by itself.
        if !self.focused || editor.playing() || !key_is_down(r.at) {
            return self.held.stop();
        }
        let every = Duration::from_millis(editor.settings.key_repeat.into());
        batch.keys.extend(self.held.tick(every, Instant::now()));
    }
}
