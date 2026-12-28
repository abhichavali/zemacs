//! A film shown in place of a buffer's text: what it has been asked to do, and
//! what its player last said of it.
//!
//! The same shape as [`scene`](crate::scene), a field on the buffer rather than
//! a kind of buffer, for the same reasons: it follows the buffer from pane to
//! pane, a split shows it twice, and switching, naming and killing it need no
//! code. The player itself is the app's (`crates/app/src/video.rs`), which looks
//! here once a turn and brings it into line. So Lisp *says what it wants* rather
//! than handing a command on: a mode hook that runs after another buffer has
//! come up, as a restart's do, still means the buffer it ran in, and a reader
//! that follows a writer sees what was written. No picture passes through here.
//!
//! Times are in milliseconds.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::{Editor, EditorCommand};

/// How long the time and the bar stay up after a key, while it plays.
const CONTROLS_FOR: Duration = Duration::from_secs(2);

/// Slower than a quarter is a slide show; faster than four times has no sound.
const SPEEDS: std::ops::RangeInclusive<u32> = 25..=400;

/// What [`EditorCommand::Video`] asks, of the live buffer's film.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoEdit {
    /// Show the film the buffer's file holds, playing or not. One already up
    /// goes on as it was, unless `again`: the file may be another one by now.
    Open { playing: bool, again: bool },
    /// Play or stop; `None` is whichever it is not doing.
    Play(Option<bool>),
    /// To a moment, or by so much from the one it is at.
    Seek(u64),
    SeekBy(i64),
    /// In percent of its own.
    Speed(u32),
    /// Nothing but the time and the bar, for a moment.
    Show,
}

/// When the time and the bar are drawn over the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoControls {
    /// While it stands still, and for a moment after a key.
    #[default]
    Auto,
    Always,
    Never,
}

/// A buffer's film. See the module docs.
#[derive(Clone, Debug)]
pub struct Video {
    /// One per opening, so the app can tell a film opened again, or another
    /// file's in a buffer used again, from the one it has a player for.
    pub id: u64,
    pub path: PathBuf,

    // Asked for.
    pub playing: bool,
    pub speed: u32,
    /// Where to go, until the app has passed it on.
    pub seek: Option<u64>,

    // Told, by the app.
    /// Where it is, or is going.
    pub position: u64,
    /// 0 until it is known, and for a film that does not say.
    pub duration: u64,
    /// As it is to be shown. `(0, 0)` until it is known, and for sound alone.
    pub size: (u32, u32),
    /// It ran to its end and stopped there.
    pub ended: bool,

    touched: Instant,
}

impl Video {
    pub fn new(path: &Path, playing: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            path: path.to_path_buf(),
            playing,
            speed: 100,
            seek: None,
            position: 0,
            duration: 0,
            size: (0, 0),
            ended: false,
            touched: Instant::now(),
        }
    }

    /// Go to `ms`. Where it *is* moves at once, so that three steps typed before
    /// the first has been found come to three steps.
    pub fn go(&mut self, ms: u64) {
        self.position = if self.duration > 0 { ms.min(self.duration) } else { ms };
        self.seek = Some(self.position);
        // It stopped because there was no more of it, not because it was told to.
        if std::mem::take(&mut self.ended) {
            self.playing = true;
        }
    }

    fn play(&mut self, on: bool) {
        self.playing = on;
        if on && self.ended {
            self.go(0);
        }
    }

    /// Whether the time and the bar are drawn now.
    pub fn controls(&self, when: VideoControls) -> bool {
        match when {
            VideoControls::Always => true,
            VideoControls::Never => false,
            // One with nothing to see has nothing for them to be in the way of.
            VideoControls::Auto => !self.playing || self.size.0 == 0 || self.touched.elapsed() < CONTROLS_FOR,
        }
    }

    /// The `video-state` reader's answer.
    pub(crate) fn describe(&self) -> String {
        let flag = |b| if b { "t" } else { "nil" };
        format!(
            "(:playing {} :position {} :duration {} :size ({} {}) :speed {} :ended {})",
            flag(self.playing),
            self.position,
            self.duration,
            self.size.0,
            self.size.1,
            self.speed,
            flag(self.ended),
        )
    }
}

/// `0:07`, `12:30`, `1:02:03`.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

impl Editor {
    /// Carry out [`EditorCommand::Video`].
    pub(crate) fn edit_video(&mut self, edit: VideoEdit) {
        if let VideoEdit::Open { playing, again } = edit {
            let Some(path) = &self.buffer.path else {
                return self.apply(EditorCommand::Message("no file here to play".into()));
            };
            if again || self.buffer.video.as_ref().is_none_or(|v| v.path != *path) {
                self.buffer.video = Some(Video::new(path, playing));
            }
            return;
        }
        let Some(v) = self.buffer.video.as_mut() else {
            self.status = "no video in this buffer".into();
            return;
        };
        v.touched = Instant::now();
        match edit {
            VideoEdit::Play(on) => v.play(on.unwrap_or(!v.playing)),
            VideoEdit::Seek(ms) => v.go(ms),
            VideoEdit::SeekBy(ms) => v.go(v.position.saturating_add_signed(ms)),
            VideoEdit::Speed(percent) => v.speed = percent.clamp(*SPEEDS.start(), *SPEEDS.end()),
            VideoEdit::Show | VideoEdit::Open { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReadOnly;

    fn film() -> Editor {
        let mut ed = Editor::new();
        ed.load("a.mp4", Some("/tmp/a.mp4".into()), None);
        ed.apply(EditorCommand::Video(VideoEdit::Open { playing: true, again: false }));
        ed.buffer.video.as_mut().unwrap().duration = 60_000;
        ed
    }

    fn at(ed: &Editor) -> u64 {
        ed.buffer.video.as_ref().unwrap().position
    }

    #[test]
    fn steps_add_up_before_the_player_has_found_the_first_and_stop_at_the_ends() {
        let mut ed = film();
        for _ in 0..3 {
            ed.apply(EditorCommand::Video(VideoEdit::SeekBy(5000)));
        }
        assert_eq!((at(&ed), ed.buffer.video.as_ref().unwrap().seek), (15_000, Some(15_000)));
        ed.apply(EditorCommand::Video(VideoEdit::SeekBy(-20_000)));
        assert_eq!(at(&ed), 0);
        ed.apply(EditorCommand::Video(VideoEdit::Seek(90_000)));
        assert_eq!(at(&ed), 60_000);
    }

    #[test]
    fn a_film_that_ran_out_plays_on_from_wherever_it_is_sent() {
        let mut ed = film();
        let over = |ed: &mut Editor| {
            let v = ed.buffer.video.as_mut().unwrap();
            (v.playing, v.ended, v.position) = (false, true, 60_000);
        };
        over(&mut ed);
        ed.apply(EditorCommand::Video(VideoEdit::Play(None)));
        let v = ed.buffer.video.as_ref().unwrap();
        assert_eq!((v.playing, v.ended, v.position), (true, false, 0), "play is play it again");
        over(&mut ed);
        ed.apply(EditorCommand::Video(VideoEdit::SeekBy(-5000)));
        let v = ed.buffer.video.as_ref().unwrap();
        assert_eq!((v.playing, v.position), (true, 55_000));
        // One that was stopped stays stopped.
        ed.apply(EditorCommand::Video(VideoEdit::Play(Some(false))));
        ed.apply(EditorCommand::Video(VideoEdit::Seek(0)));
        assert!(!ed.buffer.video.as_ref().unwrap().playing);
    }

    #[test]
    fn opening_it_twice_goes_on_and_opening_it_again_starts_over() {
        let mut ed = film();
        let first = ed.buffer.video.as_ref().unwrap().id;
        ed.apply(EditorCommand::Video(VideoEdit::Seek(9000)));
        ed.apply(EditorCommand::Video(VideoEdit::Open { playing: true, again: false }));
        assert_eq!((ed.buffer.video.as_ref().unwrap().id, at(&ed)), (first, 9000));
        ed.apply(EditorCommand::Video(VideoEdit::Open { playing: true, again: true }));
        assert_ne!(ed.buffer.video.as_ref().unwrap().id, first);
        assert_eq!(at(&ed), 0);
    }

    /// What is typed at a film is not typed into the name under it, and the name
    /// is an ordinary buffer's again when the film has gone.
    #[test]
    fn a_buffer_is_read_only_while_it_shows_one() {
        let mut ed = film();
        assert_eq!(ed.buffer.read_only(), ReadOnly::Claimed);
        ed.apply(EditorCommand::SetMajorMode("text-mode".into()));
        assert_eq!(ed.buffer.read_only(), ReadOnly::No);
        ed.apply(EditorCommand::Video(VideoEdit::Play(None)));
        assert_eq!(ed.status, "no video in this buffer");
    }

    #[test]
    fn the_controls_go_away_while_it_plays_and_come_back_when_it_stops() {
        let mut v = Video::new(Path::new("a.mp4"), true);
        v.size = (320, 180);
        assert!(v.controls(VideoControls::Auto), "just opened");
        v.touched = Instant::now().checked_sub(CONTROLS_FOR).unwrap();
        assert!(!v.controls(VideoControls::Auto) && v.controls(VideoControls::Always));
        v.playing = false;
        assert!(v.controls(VideoControls::Auto) && !v.controls(VideoControls::Never));
    }

    #[test]
    fn a_moment_reads_as_a_clock_does() {
        assert_eq!([0, 7_999, 754_000, 3_723_000].map(clock), ["0:00", "0:07", "12:34", "1:02:03"]);
    }
}
