//! The player on macOS: `player.m` from this side, and the thread that takes
//! the pictures out of it.

use std::ffi::{c_char, c_int, c_void, CString};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::{is_movie, wake, Frame, Planes, State};

#[repr(C)]
#[derive(Default)]
struct Look {
    position: f64,
    duration: f64,
    fps: f64,
    width: c_int,
    height: c_int,
    degrees: c_int,
    ready: c_int,
    failed: c_int,
    ended: c_int,
    seeking: c_int,
}

extern "C" {
    fn zv_open(path: *const c_char, woke: extern "C" fn()) -> *mut c_void;
    fn zv_close(player: *mut c_void);
    fn zv_rate(player: *mut c_void, rate: f32);
    fn zv_sound(player: *mut c_void, volume: f32, muted: c_int);
    fn zv_seek(player: *mut c_void, seconds: f64);
    fn zv_look(player: *mut c_void, out: *mut Look);
    fn zv_why(player: *mut c_void, out: *mut c_char, size: usize);
    fn zv_output(player: *mut c_void) -> *mut c_void;
    fn zv_release(object: *mut c_void);
    fn zv_take(output: *mut c_void, shown: *mut f64, now: *mut f64) -> *mut c_void;
    fn zv_buffer_width(buffer: *mut c_void) -> c_int;
    fn zv_buffer_height(buffer: *mut c_void) -> c_int;
    fn zv_buffer_lock(buffer: *mut c_void, planes: *mut *const u8, pitches: *mut usize) -> c_int;
    fn zv_buffer_unlock(buffer: *mut c_void);
    fn zv_pump();
}

/// How long the thread looks for the picture a seek or an opening should bring,
/// before it takes there to be none: a file of sound alone, say.
const LOOK_FOR: Duration = Duration::from_secs(2);

/// Turn the main run loop once. For a process with no window; see `player.m`.
pub fn pump() {
    unsafe { zv_pump() }
}

extern "C" fn woke() {
    wake();
}

/// A decoded picture, held for as long as anybody is drawing it.
pub struct Pixels(*mut c_void);

// A `CVPixelBuffer` is reference counted with atomics and read under its own
// lock; nothing here writes to one.
unsafe impl Send for Pixels {}
unsafe impl Sync for Pixels {}

impl Pixels {
    pub fn with_planes<T>(&self, height: usize, f: impl FnOnce(Planes) -> T) -> Option<T> {
        let (mut planes, mut pitches) = ([std::ptr::null(); 2], [0usize; 2]);
        // SAFETY: the two arrays are of two, and while the lock is held each
        // plane is its pitch times its rows long: all of them for the first, half
        // of them, rounded up, for the second.
        unsafe {
            if zv_buffer_lock(self.0, planes.as_mut_ptr(), pitches.as_mut_ptr()) == 0 {
                return None;
            }
            let out = f(Planes {
                y: std::slice::from_raw_parts(planes[0], pitches[0] * height),
                y_pitch: pitches[0],
                uv: std::slice::from_raw_parts(planes[1], pitches[1] * height.div_ceil(2)),
                uv_pitch: pitches[1],
            });
            zv_buffer_unlock(self.0);
            Some(out)
        }
    }
}

impl Drop for Pixels {
    fn drop(&mut self) {
        unsafe { zv_release(self.0) }
    }
}

/// What the main thread has told the frame thread, and what it answered.
#[derive(Default)]
struct Wanted {
    /// Every picture, as it falls due.
    all: bool,
    /// One, for a film that stands still: after opening and after a seek.
    one_until: Option<Instant>,
    rate: f64,
    fps: f64,
    degrees: u16,
    stop: bool,
    frame: Option<Arc<Frame>>,
}

#[derive(Default)]
struct Shared {
    wanted: Mutex<Wanted>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn tell(&self, f: impl FnOnce(&mut Wanted)) {
        f(&mut self.lock());
        self.changed.notify_one();
    }
}

/// See the crate's header. Every method is the main thread's; dropping it stops
/// the sound and frees the decoder.
pub struct Player {
    raw: *mut c_void,
    shared: Arc<Shared>,
}

impl Player {
    pub fn open(path: &Path) -> Result<Self, String> {
        // Asked here because the player's own answer is "an unknown error", and
        // because the path may come out of a document somebody was sent: a pipe
        // is never opened, which would wait for its other end, and AVFoundation
        // is shown nothing that does not begin as a film does.
        if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
            return Err("it is not a file".into());
        }
        let mut head = [0; 8];
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        if file.read_exact(&mut head).is_err() || !is_movie(&head) {
            return Err("it is not an mp4 or a QuickTime film".into());
        }
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: a player and its output, each retained for the owner it goes
        // to: `Player`, which releases it in `drop`, and the thread.
        let raw = unsafe { zv_open(name.as_ptr(), woke) };
        if raw.is_null() {
            return Err("no player could be made for it".into());
        }
        let output = Output(unsafe { zv_output(raw) });
        let shared = Arc::new(Shared::default());
        let player = Self { raw, shared: shared.clone() };
        std::thread::Builder::new()
            .name("zemacs-video".into())
            .spawn(move || take_frames(output, &shared))
            .map_err(|e| e.to_string())?;
        Ok(player)
    }

    pub fn state(&self) -> State {
        let mut look = Look::default();
        unsafe { zv_look(self.raw, &mut look) };
        {
            let mut wanted = self.shared.lock();
            wanted.fps = look.fps;
            wanted.degrees = look.degrees as u16;
        }
        let ms = |seconds: f64| (seconds.max(0.0) * 1000.0).round() as u64;
        State {
            ready: look.ready != 0,
            failed: look.failed != 0,
            ended: look.ended != 0,
            seeking: look.seeking != 0,
            position: ms(look.position),
            duration: ms(look.duration),
            size: (look.width.max(0) as u32, look.height.max(0) as u32),
        }
    }

    /// Why it failed, for a person to read.
    pub fn why(&self) -> String {
        let mut text = [0u8; 1024];
        unsafe { zv_why(self.raw, text.as_mut_ptr().cast(), text.len()) };
        let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
        String::from_utf8_lossy(&text[..end]).into_owned()
    }

    /// Play at `rate` times its own speed, 0 to pause. `watched` is whether
    /// anybody can see the pictures; the sound goes on without them.
    pub fn rate(&self, rate: f32, watched: bool) {
        unsafe { zv_rate(self.raw, rate) };
        self.shared.tell(|w| {
            w.rate = f64::from(rate);
            w.all = rate > 0.0 && watched;
        });
    }

    /// Go to `ms` from the start, exactly. One at a time: ask again when
    /// [`State::seeking`] is over, or the first is thrown away half done.
    pub fn seek(&self, ms: u64) {
        unsafe { zv_seek(self.raw, ms as f64 / 1000.0) };
    }

    pub fn sound(&self, percent: u32, muted: bool) {
        unsafe { zv_sound(self.raw, percent as f32 / 100.0, c_int::from(muted)) };
    }

    /// Fetch the picture it is standing at, for one that is not playing.
    pub fn look(&self) {
        self.shared.tell(|w| w.one_until = Some(Instant::now() + LOOK_FOR));
    }

    /// The last picture taken.
    pub fn frame(&self) -> Option<Arc<Frame>> {
        self.shared.lock().frame.clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Not joined: the thread may be in the decoder for a few milliseconds,
        // and all it holds is the output, which nothing feeds after this.
        self.shared.tell(|w| w.stop = true);
        unsafe { zv_close(self.raw) };
    }
}

struct Output(*mut c_void);

// Apple documents taking pictures from any thread, a display link's by example.
unsafe impl Send for Output {}

impl Drop for Output {
    fn drop(&mut self) {
        unsafe { zv_release(self.0) }
    }
}

fn take_frames(output: Output, shared: &Shared) {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let mut misses = 0;
    let mut wanted = shared.lock();
    loop {
        let one = wanted.one_until.is_some_and(|t| Instant::now() < t);
        if wanted.stop {
            return;
        }
        if !wanted.all && !one {
            wanted.one_until = None;
            misses = 0;
            wanted = shared.changed.wait(wanted).unwrap_or_else(|e| e.into_inner());
            continue;
        }
        let (rate, fps, degrees, asked) = (wanted.rate, wanted.fps, wanted.degrees, wanted.one_until);
        drop(wanted);

        let (mut shown, mut now) = (0.0, 0.0);
        // SAFETY: the output is retained by `output`, and what comes back is
        // ours to release, which `Pixels` does.
        let buffer = unsafe { zv_take(output.0, &mut shown, &mut now) };
        let nap = if buffer.is_null() {
            // Late, or a film whose frames are not evenly spaced, like a recording
            // of a screen on which nothing moved.
            misses = (misses + 1).min(3);
            Duration::from_millis(2 << misses)
        } else {
            misses = 0;
            let frame = Frame {
                width: unsafe { zv_buffer_width(buffer) } as u32,
                height: unsafe { zv_buffer_height(buffer) } as u32,
                pixels: Pixels(buffer),
                degrees,
                serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            };
            shared.lock().frame = Some(Arc::new(frame));
            wake();
            until_next(shown, now, rate, fps)
        };

        wanted = shared.lock();
        // Unless it was asked for again meanwhile: a seek that has just finished
        // wants the picture after this one.
        if !buffer.is_null() && wanted.one_until == asked {
            wanted.one_until = None;
        }
        if !wanted.stop {
            wanted = shared.changed.wait_timeout(wanted, nap).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// How long until the frame after the one `shown`, when it is `now` in a film
/// playing at `rate`: what is left of its turn, and a hair so as not to come
/// round just before it.
fn until_next(shown: f64, now: f64, rate: f64, fps: f64) -> Duration {
    let turn = 1.0 / if fps > 0.0 { fps } else { 30.0 };
    let left = (shown + turn - now) / rate.max(0.01);
    if !left.is_finite() {
        return Duration::from_secs_f64(turn);
    }
    Duration::from_secs_f64(left.clamp(0.001, 0.25) + 0.0005)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_sleeps_until_the_next_frame_is_due_and_no_longer() {
        let ms = |shown, now, rate, fps| until_next(shown, now, rate, fps).as_secs_f64() * 1000.0;
        assert!((ms(1.0, 1.010, 1.0, 25.0) - 30.5).abs() < 0.01, "30 of its 40 ms are left");
        assert!((ms(1.0, 1.010, 2.0, 25.0) - 15.5).abs() < 0.01, "and half that at twice the speed");
        assert!(ms(1.0, 1.1, 1.0, 25.0) < 2.0, "late already");
        assert!(ms(f64::NAN, 1.0, 1.0, 25.0) <= 40.0, "a frame that does not say when it is from");
        assert!(ms(1.0, 1.0, 1.0, 0.0) < 40.0, "nor how many there are a second");
    }
}
