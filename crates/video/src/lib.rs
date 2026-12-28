//! A video file, played.
//!
//! One [`Player`] is one file: it decodes, plays the sound and keeps the clock,
//! all of it on threads of its own, and hands over the picture due now as a
//! [`Frame`]. It knows no editor, no window and no key. What is playing, how
//! fast and from where is `zemacs_core::Video`, which Lisp writes; the app
//! (`crates/app/src/video.rs`) keeps a player in step with it and the renderer
//! uploads the frames.
//!
//! # Who does what, on which thread
//!
//! AVFoundation decodes on its own threads and is told what to do from the main
//! one, in calls that return at once. Taking a finished picture out of it is
//! usually a third of a millisecond and now and then four, which is a quarter
//! of a frame of typing, so a thread per player does that and nothing else. It
//! sleeps until the next picture is due rather than looking at every turn of a
//! clock, wakes the loop when it has one, and is parked for good while nothing
//! is playing or nobody is looking.
//!
//! # Other platforms
//!
//! [`Player::open`] answers an error saying that there is no video there.
//! Everything else compiles and is never reached.

use std::sync::OnceLock;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{pump, Player};
#[cfg(target_os = "macos")]
use mac::Pixels;

#[cfg(not(target_os = "macos"))]
mod none;
#[cfg(not(target_os = "macos"))]
pub use none::{pump, Player};
#[cfg(not(target_os = "macos"))]
use none::Pixels;

/// What a player says of itself. Times are in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// The file has been read far enough to play; the rest of this is empty
    /// until then.
    pub ready: bool,
    /// See [`Player::why`].
    pub failed: bool,
    pub ended: bool,
    /// A [`Player::seek`] is still finding its picture.
    pub seeking: bool,
    pub position: u64,
    /// 0 when the file does not say.
    pub duration: u64,
    /// As it is to be shown: turned upright, with square pixels. `(0, 0)` for a
    /// file with sound alone.
    pub size: (u32, u32),
}

/// One picture, in the decoder's own memory: brightness, then colour at half
/// the size, BT.709 in the video range (what SDL calls NV12).
pub struct Frame {
    pixels: Pixels,
    /// Of the planes, which is not how it is to be shown: see `degrees`.
    pub width: u32,
    pub height: u32,
    /// How far to turn it clockwise, for a film from a phone held upright.
    pub degrees: u16,
    /// Different for every frame of every player.
    pub serial: u64,
}

/// A frame's two planes, each a row of bytes every `pitch`.
pub struct Planes<'a> {
    pub y: &'a [u8],
    pub y_pitch: usize,
    pub uv: &'a [u8],
    pub uv_pitch: usize,
}

impl Frame {
    /// Read the pixels. `None` when the decoder will not lend them.
    pub fn with_planes<T>(&self, f: impl FnOnce(Planes) -> T) -> Option<T> {
        self.pixels.with_planes(self.height as usize, f)
    }
}

static WAKE: OnceLock<fn()> = OnceLock::new();

/// Who to tell that there is a new picture, or that a file is ready, broken or
/// over. The second call is ignored, and with none installed nobody is told.
pub fn set_waker(f: fn()) {
    let _ = WAKE.set(f);
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn wake() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

/// Whether a file that begins with `head` is a film, by what every `.mp4`,
/// `.mov` and `.m4v` begins with: the length of a first part, and its name.
///
/// Asked before a file is read as text, since the answer otherwise costs reading
/// all of it, and a film is what a machine's memory is measured in. The length
/// is there as well as the name because a text file may well say `free` in its
/// first line, and none begins with a zero byte.
pub fn is_movie(head: &[u8]) -> bool {
    const FIRST: [&[u8]; 7] = [b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip", b"pnot"];
    head.first() == Some(&0) && head.get(4..8).is_some_and(|name| FIRST.contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_is_known_by_its_first_bytes_and_text_is_not_taken_for_one() {
        assert!(is_movie(b"\0\0\0\x1cftypisom\0\0\x02\0"));
        assert!(is_movie(b"\0\0\0\x08wide\0\0"));
        assert!(!is_movie(b"not free of charge"));
        assert!(!is_movie(b"\0\0\0"));
        assert!(!is_movie(b""));
    }
}
