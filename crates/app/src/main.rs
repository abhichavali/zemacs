//! zemacs — the application.
//!
//! Owns the SDL2 event loop, the single mutable `Editor`, and one OS window per
//! frame; spawns the Common Lisp image and drains its commands each frame.
//!
//! Command flow, in one place: the keyboard, the mouse and Lisp all produce
//! [`EditorCommand`]s, and every one of them goes through [`App::dispatch`].
//! Most land in `Editor::apply` (the single document writer); three are
//! *effects* the pure core cannot perform — evaluating Lisp, reading a file,
//! writing a file — and this layer performs them.
//!
//! The invariant worth stating out loud: **`renderers[i]` draws
//! `editor.frames[i]`**. Frames appear from the core (`M-x new-frame`) and the
//! loop opens a window for each one it has not got a window for yet; frames
//! disappear only through [`close_frame`], which drops the matching renderer in
//! the same breath. Everything else — event routing, focus — is an index into
//! both vectors at once, so nothing may remove from one alone.
//!
//! The files, each one more `impl App` block plus the free functions it leans
//! on, over the types declared here:
//!
//! - `main.rs` — `main` and the loop it runs, `App`, `Batch`, the perf report,
//!   and [`App::dispatch`]. Also `Grep`, `Remote` and `Revert`, whose fields
//!   are read from more than one file.
//! - `boot.rs` — before the loop: SDL's hints, `$HOME` and the login `PATH`,
//!   where the config and the runtime live, the first `init.lisp`, and the
//!   dashboard's recent files and footer.
//! - `events.rs` — one SDL event routed ([`App::route_event`]), the mouse and
//!   divider drags, pointer shapes and the hover box, which frame a window
//!   is and closing one, and which terminal cell a pixel lands on.
//! - `sheet.rs` — the mouse on a page whose lines are things: what a click
//!   presses, and the row under the pointer.
//! - `drawings.rs` — the pointer on a `canvas`: what a press, a drag and a hover
//!   tell the Lisp that asked.
//! - `carry.rs` — files dragged out of a listing, and what a drop on each part
//!   of a window does.
//! - `floating.rs` — the mouse on what floats over the page: the palette,
//!   which-key, a transient, the completion at the cursor and the notice.
//! - `keys.rs` — an SDL keydown to a [`Key`], and text input on or off per
//!   mode.
//! - `repeat.rs` — a movement key held down, repeated at the editor's pace.
//! - `readers.rs` — what the image and the syntax thread are told each frame:
//!   `after-edit-hook`, `point-moved-hook`, mode hooks, JSON-RPC events,
//!   parse requests and adopted highlights.
//! - `phases.rs` — the rest of an iteration: `housekeep`, `draw`, `present`,
//!   how long to park, and each OS window's title.
//! - `files.rs` — opening and saving a file, the atomic write and backups,
//!   and the recent-files list.
//! - `autosave.rs` — auto-save copies, the thread that writes them, and the
//!   recovery offer.
//! - `auto_revert.rs` — a buffer following its file when it changes on disk.
//! - `remote.rs` — `/ssh:` files: the jobs sent to the IO thread and what is
//!   done with the replies.
//! - `prompt.rs` — what fills the prompt from outside core: file completion,
//!   grep, and the completion doc's colours.
//! - `clipboard.rs` — the system clipboard, and pasting its image.
//! - `restart.rs` — `load-new-build`: handing the session to a new build of
//!   this binary, the old process on screen until the new one is.
//! - `control.rs`, `dired.rs`, `dock.rs`, `magit/`, `project.rs`, `term.rs`,
//!   `video.rs`, `watch.rs` — the halves of `--control`, dired, the dock menu,
//!   magit, projects, terminals, films and the file watcher that need the OS.
//! - `git_gutter.rs` — the marks beside changed lines and the inline blame:
//!   when git is asked, and the thread that asks it.
//! - `tests/` — the unit tests, by topic.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::{Keycode, Mod};
use sdl3::mouse::{Cursor, MouseButton, MouseWheelDirection, SystemCursor};

use zemacs_core::frame::{Arrange, Button, Divider, Grip, Hold, Placement, Split};
use zemacs_core::{
    BufferId, BufferKind, Change, Editor, EditorCommand, Frame, Key, PromptKind, Rect, WindowId,
};
use zemacs_lisp::Lisp;
use zemacs_render::Renderer;
use zemacs_tramp as tramp;

mod auto_revert;
mod autosave;
mod boot;
mod carry;
mod clipboard;
mod control;
mod dired;
mod drawings;
#[cfg(target_os = "macos")]
mod dock;
mod events;
mod files;
mod floating;
mod git_gutter;
mod keys;
mod magit;
mod phases;
mod project;
mod prompt;
mod readers;
mod remote;
mod repeat;
mod restart;
mod sheet;
mod term;
mod video;
mod watch;
#[cfg(test)]
mod tests;
use dired::Dired;
use magit::Magit;
use project::Project;
use term::Term;
use video::Videos;
use auto_revert::*;
use autosave::*;
use boot::*;
use clipboard::*;
use events::*;
use files::*;
use keys::*;
use phases::*;
use prompt::*;
use readers::*;
use remote::*;

/// How long a quit waits for a codec buffer's save to come back from Lisp — a
/// notebook's `:wq`. Milliseconds is the normal case; this bounds a codec that
/// errors and never answers.
const CODEC_SAVE_GRACE: Duration = Duration::from_secs(3);

const RECENT_LIMIT: usize = 10;

const RECENT_ON_DASHBOARD: usize = 5;

/// Lines per wheel notch.
const SCROLL_LINES: i32 = 3;

/// Size of every window, the first and the ones `new-frame` opens.
const WINDOW_W: u32 = 1100;

const WINDOW_H: u32 = 760;

/// The size of the first window. Under `ZEMACS_DENSITY` it is that many times as
/// many pixels, which on the dummy driver is what makes it the same window on a
/// denser display.
fn first_size() -> (u32, u32) {
    let n = std::env::var("ZEMACS_DENSITY").ok().and_then(|n| n.parse::<f32>().ok()).unwrap_or(1.0).clamp(1.0, 4.0);
    ((WINDOW_W as f32 * n) as u32, (WINDOW_H as f32 * n) as u32)
}

// --- instrumentation -------------------------------------------------------

/// Where the frame went. Off unless `ZEMACS_PERF` is set, in which case it is
/// the reporting interval in seconds — `ZEMACS_PERF=1 zemacs` puts a line on
/// stderr once a second and nothing else changes.
///
/// This lives in the loop rather than in a benchmark because the number that
/// matters is not reproducible off-screen: `present` blocks until the display's
/// next vertical blank, so what a frame costs depends on the monitor, the
/// compositor and how many windows are open. It stays in the tree for the same
/// reason — the next time the editor feels slow, this is the difference between
/// a measurement and an argument.
///
/// The `Instant::now` calls are unconditional. Six of them a frame is on the
/// order of a hundred nanoseconds against a sixteen *millisecond* budget, and
/// paying it always is worth not having two versions of the loop.
struct Perf {
    every: Option<Duration>,
    since: Instant,
    frames: u32,
    /// Parked waiting for the user. On an idle editor this should be nearly the
    /// whole interval; if it is not, something is redrawing for no reason.
    idle: Duration,
    /// Events, keys, commands, hooks and the per-frame housekeeping — and the
    /// wait for the editor lock, which is where a slow Lisp primitive shows up.
    input: Duration,
    /// `render` for every window — the glyphs, on the CPU side.
    draw: Duration,
    /// `present` for every window that needed one. Vertical blanks, mostly.
    present: Duration,
    worst: Duration,
    presents: u32,
    /// Frames drawn to a picture the digest said was already on screen: work
    /// the generation asked for and nobody saw.
    discards: u32,
    draws: u64,
    /// The number the user actually feels: from SDL stamping a keystroke to the
    /// frame answering it reaching the screen. Everything above is where the
    /// time went; this is whether it mattered.
    latency: Duration,
    worst_latency: Duration,
    keys: u32,
}

impl Perf {
    fn new() -> Self {
        // Anything unparseable means "on, once a second", so `ZEMACS_PERF=1` and
        // `ZEMACS_PERF=yes` both do the obvious thing.
        let every = std::env::var("ZEMACS_PERF").ok().map(|v| {
            Duration::from_secs_f64(v.parse::<f64>().ok().filter(|s| *s > 0.0).unwrap_or(1.0))
        });
        Self {
            every,
            since: Instant::now(),
            frames: 0,
            idle: Duration::ZERO,
            input: Duration::ZERO,
            draw: Duration::ZERO,
            present: Duration::ZERO,
            worst: Duration::ZERO,
            presents: 0,
            discards: 0,
            draws: 0,
            latency: Duration::ZERO,
            worst_latency: Duration::ZERO,
            keys: 0,
        }
    }

    /// A keystroke that reached the screen this frame. `ms` is SDL's own clock
    /// from the event's timestamp to the present returning, so it counts the
    /// time the key spent queued while the loop was busy elsewhere — which is
    /// the half that a faster redraw cannot fix.
    fn key(&mut self, ms: u32) {
        if self.every.is_none() {
            return;
        }
        self.keys += 1;
        self.latency += Duration::from_millis(u64::from(ms));
        self.worst_latency = self.worst_latency.max(Duration::from_millis(u64::from(ms)));
    }

    /// One iteration is over. Reports and resets when the interval is up.
    fn frame(&mut self, started: Instant, presents: u32, discards: u32, draws: u32) {
        let Some(every) = self.every else { return };
        self.frames += 1;
        self.presents += presents;
        self.discards += discards;
        self.draws += u64::from(draws);
        self.worst = self.worst.max(started.elapsed());
        let elapsed = self.since.elapsed();
        if elapsed < every {
            return;
        }
        let n = f64::from(self.frames.max(1));
        let ms = |d: Duration| d.as_secs_f64() * 1000.0 / n;
        eprintln!(
            "perf: {:.0} fps ({} frames in {:.1}s) | per frame: wait {:.2} input {:.2} draw {:.2} present {:.2} ms, worst {:.1} ms | {:.1} presents, {:.1} discarded, {:.0} draw calls",
            n / elapsed.as_secs_f64(),
            self.frames,
            elapsed.as_secs_f64(),
            ms(self.idle),
            ms(self.input),
            ms(self.draw),
            ms(self.present),
            self.worst.as_secs_f64() * 1000.0,
            f64::from(self.presents) / n,
            f64::from(self.discards) / n,
            self.draws as f64 / n,
        );
        // Only when somebody typed — an idle interval has nothing to say here,
        // and a zero would read as "instant" rather than "not measured".
        if self.keys > 0 {
            eprintln!(
                "perf: {} keys, key to screen {:.1} ms average, {:.0} ms worst",
                self.keys,
                self.latency.as_secs_f64() * 1000.0 / f64::from(self.keys),
                self.worst_latency.as_secs_f64() * 1000.0,
            );
        }
        *self = Self {
            every: self.every,
            since: Instant::now(),
            ..Self::new()
        };
    }
}

/// What the command line asked for.
///
/// Parsed by hand. Two flags and an optional file is not a case for a CLI
/// crate: `clap` is a build-time dependency, a derive macro and a help format
/// to keep in step, and what it would buy here is a `match` on three strings.
#[derive(Default)]
struct Args {
    /// Protocol on stdin/stdout, and no window unless `show` says otherwise.
    control: bool,
    /// With `control`, open a real window as well — for watching an automated
    /// session happen, which is the one thing the plain-text `screen` op and a
    /// PNG cannot give you.
    show: bool,
    file: Option<PathBuf>,
}

fn args() -> Args {
    let mut args = Args::default();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--control" => args.control = true,
            "--show" => args.show = true,
            // The first non-flag is the file to open, exactly as it was when
            // the whole of this was `args().nth(1)`. Made absolute here, while
            // the directory the shell was in is still the one it is relative
            // to: `zemacs .` and `zemacs notes.org` name a place, and a buffer
            // holding a relative path saves wherever the process has since
            // wandered. A remote name is not a path on this machine and is
            // left as typed.
            _ if args.file.is_none() => {
                let path = PathBuf::from(&arg);
                args.file = Some(match tramp::parse(&arg) {
                    Some(_) => path,
                    None => std::path::absolute(&path).unwrap_or(path),
                });
            }
            _ => {}
        }
    }
    args
}

fn main() -> anyhow::Result<()> {
    restart::note_environment();
    let args = args();
    // Before anything else reads the environment: a restart's session, and
    // where its windows were. See `restart.rs`.
    let arriving = restart::arriving();
    // **The first statement, and it has to be.** SDL3 does not read `environ`
    // when it wants a hint; it reads a *copy* it takes the first time anything
    // asks for one — and `mac_window_hints` below is exactly such a call. A
    // `set_var` after it is set in this process and invisible to SDL, which
    // shows up as `--control` cheerfully opening a window on your screen.
    // Belt and braces: the hint is set too, because that path is immune to the
    // ordering entirely and the two names are different vintages of SDL.
    //
    // Everything downstream — the window, the renderer, the pane arithmetic,
    // `term.sync`, the present — runs exactly as it does with a display
    // attached; the dummy driver just has nowhere to put the pixels. That is
    // what makes this a headless *editor* rather than a stub of one.
    //
    // Except that the dummy driver has no graphics card either. Asked for that by
    // name, the window is a real one that is never shown, of an application that
    // is not in the dock: the way to a picture of what the card draws.
    let headless = args.control && !args.show;
    let unseen = headless && std::env::var("ZEMACS_RENDERER").is_ok_and(|r| r == "gpu");
    if unseen {
        sdl3::hint::set("SDL_MAC_BACKGROUND_APP", "1");
    } else if headless {
        std::env::set_var("SDL_VIDEODRIVER", "dummy");
        sdl3::hint::set("SDL_VIDEO_DRIVER", "dummy");
    }
    start_in_home();
    inherit_login_path();
    // An editor is not a game. SDL's default is to hold a "no display sleep"
    // assertion for as long as the video subsystem is up — sensible for
    // something played with a joystick, and the reason a Mac with zemacs open
    // never went to sleep on its own (`pmset -g assertions` named it: "zemacs
    // using SDL_DisableScreenSaver"). Before `init`, because that is when the
    // assertion is taken; on X11 and Wayland the same hint keeps SDL from
    // inhibiting the idle timer.
    sdl3::hint::set("SDL_VIDEO_ALLOW_SCREENSAVER", "1");
    mac_window_hints();
    let sdl = sdl3::init().map_err(|e| anyhow::anyhow!("SDL init: {e}"))?;
    // One renderer per frame, in frame order. See the module docs.
    //
    // Hidden when this is a restart: it is shown, where the old one was, once
    // the session is back and drawn.
    let (first_w, first_h) = arriving
        .as_ref()
        .and_then(|a| a.windows.first())
        .map_or_else(first_size, |g| (g.w, g.h));
    let hidden = unseen || arriving.as_ref().is_some_and(|a| a.ready.is_some());
    let mut renderers = vec![Renderer::open(&sdl, "zemacs", first_w, first_h, hidden)?];
    if unseen {
        // As many pixels as the dummy driver's would have, so that the two can be
        // laid one on the other.
        let window = renderers[0].window_mut();
        let n = window.size_in_pixels().0 as f32 / window.size().0.max(1) as f32;
        let _ = window.set_size((first_w as f32 / n) as u32, (first_h as f32 / n) as u32);
    }
    if let Some(g) = arriving.as_ref().and_then(|a| a.windows.first()) {
        g.apply(renderers[0].window_mut());
    }
    // After the first renderer, because that is what brings the video subsystem
    // up, and the delegate the dock menu attaches to does not exist before it.
    #[cfg(target_os = "macos")]
    dock::install();
    // Ask for the keyboard, exactly as a new frame does. macOS hands focus to a
    // window the application opened itself only when the application is already
    // the active one — so `zemacs` typed at a shell put a window on screen and
    // left the keystrokes going to whatever was in front, which reads as the
    // editor ignoring every key you press.
    renderers[0].focus();
    let _pump = sdl
        .event_pump()
        .map_err(|e| anyhow::anyhow!("SDL event pump: {e}"))?;

    // The loop below parks until something happens rather than on a frame
    // clock, and this is how everything that is not a keyboard says
    // "something happened". Threads reach the editor through the shared mutex
    // and raise no window event, so without this the only way to notice one was
    // to wake on a timer and look — sixty times a second, forever, for the once
    // in a thousand that anything was there. See `zemacs_core::set_waker`.
    //
    // Held in `_events` for the whole run: an `EventSender` does not keep the
    // subsystem alive, and a shut-down subsystem turns every wakeup into a
    // silent error — which would be a stale screen with no way to explain it.
    let _events = sdl
        .event()
        .map_err(|e| anyhow::anyhow!("SDL event subsystem: {e}"))?;
    // Safe in spite of the signature, for the reason `control` gives at its own
    // call: the only contract on `SDL_RegisterEvents` is that the number comes
    // back as an event type, which is all it is used as.
    let wake_type = unsafe { _events.register_event() }
        .map_err(|e| anyhow::anyhow!("register the wakeup event: {e}"))?;
    // Whether an unanswered wakeup is already in the queue. Coalescing is not
    // an optimisation here, it is the thing that makes waking per *write*
    // affordable: a Lisp loop making ten thousand overlays would otherwise push
    // ten thousand events into a queue that is finite and whose overflow drops
    // the keystroke behind them.
    let woken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let woken = woken.clone();
        let sender = _events.event_sender();
        zemacs_core::set_waker(move || {
            if !woken.swap(true, std::sync::atomic::Ordering::AcqRel) {
                let _ = sender.push_event(Event::User {
                    timestamp: 0,
                    window_id: 0,
                    type_: wake_type,
                    code: 0,
                    data1: std::ptr::null_mut(),
                    data2: std::ptr::null_mut(),
                });
            }
        });
    }
    // The PTY thread is the one producer that lives in a crate with no idea an
    // editor exists, so it gets the same waker by hand. What it buys is the
    // whole of a terminal's idle cost: the loop used to come round at the
    // display's rate for as long as any session existed, to see whether the
    // child had printed. Now the child printing is what wakes it. Not the quiet
    // wake: new colours, a cursor that moved and a screen in some other pane are
    // all drawn from the grid, and nothing on the editor changes with them.
    zemacs_term::set_waker(zemacs_core::wake);
    // ...and the two other producers in crates that know no editor: a language
    // server's reply and a remote file arriving. Without these they waited for
    // the revert tick to drain them. A server's message is handed to Lisp and
    // nothing else, so what it changes is drawn because Lisp wrote it.
    zemacs_rpc::set_waker(zemacs_core::wake_quietly);
    // A picture falling due, on the thread that takes it out of the decoder.
    zemacs_video::set_waker(zemacs_core::wake);
    tramp::set_waker(zemacs_core::wake);
    // Only the perf report reads the clock, but it has to be SDL's own: an
    // event's timestamp is in it, and the interesting part of a keystroke's life
    // is over before this loop ever sees the event.
    //
    // SDL3 retired the timer *subsystem* and moved the clock to free functions —
    // and moved event timestamps to **nanoseconds** while `ticks()` stayed in
    // milliseconds. Subtracting one from the other is the kind of mistake that
    // compiles and then reports nonsense forever, so `now_ns` is the only clock
    // this file reads and it is the one events are stamped in.
    let video = sdl.video().map_err(|e| anyhow::anyhow!("SDL video: {e}"))?;

    // Both before the image starts, and in this order. The image reads
    // `$ZEMACS_RUNTIME` while it boots — that is how `init.lisp` finds
    // `library.lisp` — and `seed_user_init` reads the same path to find the
    // default it copies, so the variable has to be set first.
    std::env::set_var("ZEMACS_RUNTIME", runtime_dir());
    seed_user_init();

    let init_path = resolve_init_path();
    let (tx, rx): (Sender<EditorCommand>, Receiver<EditorCommand>) =
        crossbeam_channel::unbounded();

    // The editor is shared with the Lisp image, which reads and edits it
    // directly rather than only being able to shout commands at it. Seeded
    // before `spawn` so `init.lisp` cannot observe a half-built dashboard.
    let shared: zemacs_core::Shared = Default::default();
    // Built out here for one reason: `zemacs /ssh:host:/etc/nginx.conf` is a
    // `find-file` like any other, and the request it queues has to go to the
    // worker the loop will poll rather than to one dropped on the next line.
    let mut remote = Remote::default();
    {
        let mut editor = shared.lock().expect("fresh mutex");
        seed_dashboard(&mut editor, &init_path, &renderers[0].backend());
        // Any file named on the command line opens instead of the dashboard.
        // A directory is dired's, and dired lives in `App`, which does not
        // exist yet — so `zemacs .` is queued as the `find-file` it is and
        // listed on the loop's first turn, by the arm every other directory
        // goes through.
        match &args.file {
            Some(path) if path.is_dir() => {
                let _ = tx.send(EditorCommand::OpenFile(path.clone()));
            }
            Some(path) => open_file(&mut editor, path, &init_path, &mut remote),
            None => {}
        }
    }
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init_path.clone());

    // Immediately after `spawn` and before the loop: the probe it queues has to
    // be the first thing in the image's request channel, or a client's own
    // `eval` could be answered before the config it depends on has loaded.
    // Made without `--control` too, for `(server-start)` — see its docs.
    let mut control = control::Control::start(&sdl, &lisp, init_path.clone(), args.control)?;

    // Thread three: highlighting. The main thread owns input and drawing, the
    // Lisp thread owns the image, and neither ever waits on a parse.
    let highlighter = zemacs_syntax::spawn_worker();

    // Everything else the loop needs, in one place — see [`App`]. The `sdl`
    // handle goes in with it, because `pump`, `timer` and `video` above are all
    // it was wanted for out here and the one remaining caller — opening a window
    // for a frame core pushed — belongs to the app rather than to this function.
    let mut app = App::new(sdl, &video, renderers, lisp, init_path, remote);
    if let Some(arriving) = arriving {
        let mut editor = shared.lock().unwrap_or_else(|e| e.into_inner());
        let said = app.arrive(&mut editor, arriving);
        editor.apply(EditorCommand::Message(said));
    }
    // Set by `load-new-build` under `--control`, where the way to the new build
    // is `exec` on the way out rather than a handoff. See `restart.rs`.
    let mut exec_new_build = false;
    let mut batch = Batch::default();
    let mut perf = Perf::new();
    // Whether the last iteration put anything on screen, which is the same
    // question as "has this one already been paced": a present blocks until the
    // display's next vertical blank, and one that did not happen has to be paced
    // some other way. True to begin with so the first frame goes up at once.
    let mut presented = true;
    // How many frames in a row turned out to be the one already there, and when the last
    // of them was drawn.
    let mut wasted = (0, Instant::now());

    let mut quit_asked: Option<Instant> = None;
    'main: loop {
        // Before the lock: this is over when a hand lets go of the mouse.
        app.carry_files(&shared);

        // The one place this loop is allowed to be idle, and most of what "the
        // cursor feels slow" turned out to be. `wait_event_timeout` returns the
        // *instant* a key, a click or a window event arrives, so a keystroke
        // that lands here starts its redraw immediately — instead of sitting in
        // SDL's queue until the loop came back round from a present it was
        // spending on an unchanged picture anyway.
        //
        // The timeout is not a frame clock and no longer pretends to be one.
        // It used to be one display frame, because a change made by the *Lisp
        // thread* — which reaches the editor through the shared mutex and
        // raises no SDL event — could otherwise sit undrawn, and looking sixty
        // times a second was the only way to find out. The image now says so
        // itself through `zemacs_core::wake`, so what is left to wake for is
        // timers, and the park is as long as the nearest one. See
        // [`App::park_ms`], which is where that arithmetic lives.
        //
        // Before the lock, and that is load-bearing. Parking here holding the
        // editor would put every Lisp primitive behind the user's next
        // keystroke, which is precisely what `docs/threading.org` promises never
        // happens.
        //
        // A queued control request is the third reason not to park, beside a
        // frame that has already been paced. The request woke us with a pushed
        // SDL event, so the *first* of a burst always arrives at once; this is
        // what keeps the second through tenth from each costing a wakeup.
        let idle = Instant::now();
        let queued = control.pending();
        let mut waited = (!presented && !queued)
            .then(|| next_event(Some(app.park_ms())))
            .flatten();
        // Lisp at work wakes us with every write, and most of what it writes is not on
        // the screen: a frame drawn for each, and thrown away, was four thousand a
        // second while an org file opened, and the lock of this loop in the way of the
        // work it was drawing. Anything but that wake-up ends the wait as it always did,
        // and one such frame is let pass: a key that Lisp answers has drawn nothing yet.
        let ours = |e: &InputEvent| matches!(e, InputEvent::Sdl(Event::User { type_, .. }) if *type_ == wake_type);
        while let Some(left) = WASTED_EVERY.checked_sub(wasted.1.elapsed()) {
            if wasted.0 < 2 || !waited.as_ref().is_some_and(ours) || control.pending() {
                break;
            }
            waited = next_event(Some(left.as_micros().div_ceil(1000) as u32)).or(waited);
        }
        let frame_start = Instant::now();
        perf.idle += frame_start - idle;

        // Held for this whole iteration except the present at the bottom, which
        // is where the frame's idle time actually is. A Lisp primitive waits at
        // most for one iteration's worth of input handling and drawing, never
        // for the display — that is what keeps a slow config from being felt.
        //
        // Every `app.` call below takes `&mut editor`, and that is the whole
        // statement of the discipline: each one is a phase of *this* iteration,
        // run under *this* lock, in this order. The only one that does not is
        // `present`, below the `drop`.
        let mut editor = shared.lock().unwrap_or_else(|e| e.into_inner());
        batch.start();

        // The event the wait above returned is the first of the batch — dropping
        // it would lose exactly the keystroke that woke us.
        for event in waited.into_iter().chain(std::iter::from_fn(|| next_event(None))) {
            // Our own wakeup, whose whole job was to end the wait. What it was
            // for is in the channels below and in `take_news`.
            if matches!(event, InputEvent::Sdl(Event::User { type_, .. }) if type_ == wake_type) {
                continue;
            }
            if app.route_event(&mut editor, event, &mut batch).is_break() {
                break 'main;
            }
        }
        // Here, and not a line earlier or a line later. This is the whole
        // correctness of the coalescing in `set_waker` above.
        //
        // The flag means "an unanswered wakeup is already in the queue", which
        // is what lets a producer that finds it set push nothing. Clearing it
        // *after* the queue has been drained is what makes that sentence true
        // again: from here on, a thread that touches the editor either pushes
        // an event — which the park below picks up — or found the flag set by
        // someone whose event is still queued, which comes to the same thing.
        // Clearing before the drain leaves a window in which the event that
        // made the flag true has just been eaten while the flag is still set,
        // and the change behind the *next* wakeup then sits undrawn until a
        // timer happens to notice it.
        //
        // A swap and not a store, so that it *reads* the flag a producer found
        // set: that is what makes everything the producer did before it, the
        // result it sent and the news it left, visible from here down.
        woken.swap(false, std::sync::atomic::Ordering::AcqRel);
        if zemacs_core::take_news() {
            editor.touch();
        }

        // After the events, which are what say that it has come up.
        app.repeat_held(&editor, &mut batch);

        if let Some(i) = batch.closing {
            app.mouse.release(); // whatever was being dragged may be going away
            close_frame(&mut editor, &mut app.renderers, i);
        }

        // The dock menu's **New Frame**. It cannot reach the editor from the
        // AppKit callback — see `dock` — so it raises a flag and this is where
        // the flag is spent, on the same command `M-x new-frame` sends.
        #[cfg(target_os = "macos")]
        if dock::wanted() {
            app.dispatch(&mut editor, EditorCommand::NewFrame);
        }

        // Above the key drain, and that is the whole of why `keys` is honest: a
        // request that feeds keystrokes puts them in `batch.keys` and they go
        // through `handle_key` and `dispatch` on the next four lines, exactly
        // as the ones SDL produced do.
        if !control.poll(&mut app, &mut editor, &mut batch) {
            break 'main;
        }

        // A restart in flight: keys typed now would go into a session that is
        // about to end, so none are taken until it has handed over or failed.
        match app.poll_handoff() {
            restart::HandoffNews::Waiting => {}
            restart::HandoffNews::Arrived => {
                app.handoff = None;
                editor.should_quit = true;
            }
            restart::HandoffNews::Failed(why) => {
                if let Some(name) = app.handoff.take().and_then(|h| h.server) {
                    control.command(&mut editor, EditorCommand::Server(Some(name)));
                }
                editor.apply(EditorCommand::Message(format!("load-new-build: {why}; still running this build")));
            }
        }
        if app.handoff.is_some() {
            batch.keys.clear();
        }
        // Before the keys, so that a frame which has both ends on the key's
        // move: the renderer tells the two apart by which came last, and slides
        // only the key's.
        app.glide(&mut editor);
        for key in batch.keys.drain(..) {
            if app.key_while_dragging(&mut editor, key) {
                editor.touch();
                continue;
            }
            // The hand is on the keyboard: what the pointer was left on goes dark.
            app.renderers.iter_mut().for_each(|r| r.point_at(None));
            for cmd in editor.handle_key(key) {
                app.dispatch(&mut editor, cmd);
            }
        }
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                // The control server's, and only ever sent by the image, so
                // they are taken off here rather than given to `App`, which
                // does not hold `control`.
                cmd @ (EditorCommand::Server(_) | EditorCommand::ControlReply { .. }) => {
                    control.command(&mut editor, cmd)
                }
                // Here rather than in `App` for the server: the new build's init
                // will want the socket, so it is released for it — and taken
                // back if the new build never comes up.
                EditorCommand::Restart if args.control => {
                    // The same refusal as the windowed path: a snapshot cannot
                    // carry a codec buffer's unsaved edits.
                    let unsafe_ = zemacs_core::session::unsafe_to_restart(&editor);
                    // Checked before anything is shut down: past this point a
                    // failed `exec` leaves no editor at all.
                    let binary = std::env::current_exe().ok().filter(|b| b.is_file());
                    if binary.is_none() {
                        editor.apply(EditorCommand::Message("load-new-build: this binary is not on disk".into()));
                    } else if unsafe_.is_empty() {
                        // `exec` skips the exit path that unlinks the socket, and
                        // the new image's init will want it.
                        control.release_server();
                        exec_new_build = true;
                        editor.should_quit = true;
                    } else {
                        editor.apply(EditorCommand::Message(format!(
                            "load-new-build: save first: {}",
                            unsafe_.join(", ")
                        )));
                    }
                }
                EditorCommand::Restart => {
                    let server = control.release_server();
                    if server.is_some() {
                        editor.server_socket = None;
                    }
                    if let Err(e) = app.begin_restart(&mut editor, server.clone()) {
                        if let Some(name) = server {
                            control.command(&mut editor, EditorCommand::Server(Some(name)));
                        }
                        editor.apply(EditorCommand::Message(format!("load-new-build: {e}")));
                    }
                }
                cmd => app.dispatch(&mut editor, cmd),
            }
        }

        app.sync_text_input(&editor);

        // The last window going away is a quit even if core has not said so.
        // A notebook's `:wq` has asked Lisp for the file and must not quit
        // before the answer is written — but a codec that never answers costs
        // a few seconds, not the quit.
        let codec_wait = editor.should_quit
            && editor.codec_saves > 0
            && quit_asked.get_or_insert_with(Instant::now).elapsed() < CODEC_SAVE_GRACE;
        // Mid-handoff this process is the fallback if the new build dies, so a
        // ⌘Q or closing the last window waits for the handoff, which quits it.
        if editor.should_quit && app.handoff.is_some() {
            editor.should_quit = false;
            editor.apply(EditorCommand::Message("loading the new build — this one quits when it is up".into()));
        }
        if (editor.should_quit && !codec_wait) || app.renderers.is_empty() {
            break 'main;
        }

        app.tell_readers(&mut editor, &highlighter);
        app.tell_hand();
        app.housekeep(&mut editor, &highlighter)?;

        // Park the live cursor and scroll on the focused window, once, so every
        // pane in every frame can be drawn from its own `Window`.
        editor.sync_focused_window();
        perf.input += frame_start.elapsed();

        // Whether to draw at all. `Editor::generation` moves on every keystroke,
        // every command, every Lisp primitive that writes and every writer in this layer
        // that reaches around them; if it has not moved, nothing on screen can
        // have changed and the frame is two milliseconds spent proving it.
        //
        // A screenshot request draws regardless: `shoot` reads back the frame
        // buffer below, and reading back one we declined to fill would hand out
        // whatever was in it.
        //
        // ...and so does a frame that has not been drawn for `DRAW_AT_LEAST`,
        // which is the safety net rather than a clock. `generation` is a list of
        // writers rather than a property of the editor, so a writer added later
        // that forgets to touch costs at most that long of staleness — a lag
        // somebody notices and reports — instead of a pane that silently
        // stops updating, which is the failure nobody can describe.
        // ...and only while somebody is looking. It is a net under a *bug* —
        // a writer that forgot to `touch` — and the cost of one going unnoticed
        // behind another window is a window that is right again the moment it
        // comes forward, because a focus event invalidates the renderer anyway.
        let due = app.focused && app.last_draw.elapsed() >= DRAW_AT_LEAST;
        let shooting = control.shooting();
        // ...but not while Lisp is half-way through a redraw: see
        // `zemacs_core::frame_held`. Finishing wakes the loop, so the frame is
        // late by the length of the redraw and never lost. A screenshot is not
        // held, since it reads back this frame and nothing else.
        let held = !shooting && zemacs_core::frame_held(LISP_HOLD);
        // ...and a slide moves the picture with nothing in the editor changing.
        let sliding = app.renderers.iter().any(Renderer::sliding);
        let drew = (editor.generation != app.drawn_generation || due || shooting || sliding) && !held;

        let drawing = Instant::now();
        let draws = match drew {
            false => 0,
            true => {
                // One grid per terminal buffer on screen, not one for "the"
                // terminal: see `Term::screens`. Gathered after
                // `sync_focused_window`, so a session that just became visible
                // is measured against the window it is actually in.
                //
                // Inside this arm rather than above the decision, which is
                // where it used to sit. `screens` copies `rows * cols` cells
                // per visible terminal out from under alacritty's lock, and it
                // has exactly one consumer — the `draw` on the next line. Above
                // the decision it ran on the sixty iterations a second that
                // draw nothing, and took the PTY reader's lock to do it. It
                // reads the grid and advances nothing, so the only thing
                // gathering it here changes is that the copy is fresher.
                let screens = app.term.screens(&editor);
                let mut n = app.draw(&mut editor, &screens)?;
                // A picture is of where the view is, not of a frame on the way.
                if control.shooting_settled() && app.renderers.iter().any(Renderer::lively) {
                    app.renderers.iter_mut().for_each(Renderer::finish_slides);
                    n += app.draw(&mut editor, &screens)?;
                }
                // *After* the draw, not before: the renderer parks each pane's
                // width and height back on the editor and `settle_scene` may
                // fix up a scene's offset, so a generation read before the draw
                // would differ from the one after it and every frame would
                // redraw its own bookkeeping for ever.
                app.drawn_generation = editor.generation;
                app.last_draw = Instant::now();
                app.draw_cost = drawing.elapsed();
                n
            }
        };
        perf.draw += drawing.elapsed();
        app.play_art(&mut editor);
        app.poll_arrival(&mut editor);

        // Between the draw and the present, because that is the one moment the
        // frame being asked for exists in a buffer that can be read back — see
        // `Renderer::save_png`, which presents on the caller's behalf for
        // exactly this reason.
        control.shoot(&mut app, &editor);

        // Drawing is done; the editor is nobody's until the next iteration.
        // Presenting parks this thread until the next vertical blank, which is
        // most of the frame, and holding the lock across it would put every
        // Lisp primitive behind the display.
        drop(editor);
        let presenting = Instant::now();
        // Nothing was drawn, so there is nothing new to show. Skipped rather
        // than left to `present`'s own digest test, which would answer the same
        // and flush an empty command list per renderer to do it.
        let (presents, discards) = if drew { app.present() } else { (0, 0) };
        presented = presents > 0;
        if drew {
            wasted = (if presented || discards == 0 { 0 } else { wasted.0 + 1 }, presenting);
        }
        perf.present += presenting.elapsed();
        // A keystroke that changed nothing on screen — `k` at the top of the
        // buffer — has no latency to report, only a frame that decided not to
        // happen.
        if let Some(stamped) = batch.typed.filter(|_| presented) {
            perf.key((now_ns().saturating_sub(stamped) / 1_000_000) as u32);
        }
        perf.frame(frame_start, presents, discards, draws);
    }
    // Language servers are children of this process and outlive it otherwise —
    // one stray `clangd` indexing a repository per session, which is the kind of
    // thing you only notice when the fan starts.
    zemacs_rpc::stop_all();
    // And so does a `:!`, for a different reason: it is not a PTY child, so the
    // `SIGHUP` the note below relies on never reaches it. By name rather than by
    // `Drop`, because `_exit` runs no destructors.
    app.term.hangup();
    // The sound of a film would end with the process, but after everything below.
    app.videos.stop();
    // Auto-save writes on a thread of its own now, and a thread is exactly what
    // `_exit` takes down without asking. This is the wait that keeps the
    // promise the synchronous sweep used to keep for free: quitting in the
    // moment between a sweep and its writes must not be how you lose them.
    autosave_flush();
    // `load-new-build` under `--control`: become the new build. Everything
    // above has been done, which is everything `_exit` would skip; the client
    // is not told the editor exited, because it has not — it hears `ready`.
    let mut code = 0;
    if exec_new_build {
        let mut editor = shared.lock().unwrap_or_else(|e| e.into_inner());
        let why = restart::exec_in_place(&mut editor);
        // ponytail: nothing to fall back to once the loop has shut down; the
        // binary was checked before it did, so this is a binary broken in the
        // moments between. The snapshot, if written, stays in ~/.zemacs.d/restart.
        eprintln!("zemacs: load-new-build: {why}");
        code = 1;
    }
    // Every way out of the loop, not just the `quit` op: a client waiting on
    // this also hears about the window being closed and about the editor
    // quitting itself.
    control.exit(code);
    // Everything the protocol promised is on the wire before the process is
    // taken down without running a single `atexit` handler.
    {
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
    }
    // `_exit` and not `exit`, and not a plain `return`.
    //
    // This process embeds two runtimes that outlive `main`: ECL, with a GC
    // marker pool and an asynchronous signal servicer, and AppKit, with its
    // event thread. Returning normally left the process alive with its own main
    // thread already gone — every response written, the exit event flushed, and
    // nothing to reap it but `SIGKILL`, which is also the only signal it would
    // take. `std::process::exit` did not help either: it runs `atexit`, and that
    // is where the wait actually is. Only skipping the handlers ends it.
    //
    // Reproducible, and worth keeping reproducible: take a screenshot, then
    // quit. Without a readback the process happens to come down on its own,
    // which is why this survived a suite that never asked for a picture. Under
    // `--control` the cost was a leaked editor per session.
    //
    // Nothing is lost by skipping the handlers, but only because everything
    // that genuinely outlives this process is taken by name above:
    // `zemacs_rpc::stop_all` for the language servers, `Term::hangup` for an
    // outstanding `:!`, `autosave_flush` for writes still queued on the
    // auto-save thread. A PTY's child needs none of it — it gets its `SIGHUP`
    // from the kernel. Anything else that comes to own a process, or a thread
    // holding work nobody can redo, must be added there too; a `Drop` will not
    // run.
    unsafe { libc::_exit(code) }
}

// --- the app ---------------------------------------------------------------

/// Everything the loop carries from one turn to the next, and everything a
/// command needs in order to be carried out.
///
/// These were nineteen locals in `main`, seven of which `dispatch` re-listed at
/// every one of its fifteen call sites — the same bindings in the same order
/// every time, wrapped across three lines because they did not fit on one. They
/// share a lifetime (built before the loop, dropped when it ends) and they are
/// the *app's* half of the editor, the half the pure core cannot reach: a Lisp
/// image, a window per frame, a git working tree, a directory, a PTY, a project,
/// the clipboard. So they are one struct — and with a name to hang them on,
/// each phase of the loop becomes a method here rather than six hundred lines
/// inline.
///
/// **Every `App` method is called with the editor lock held**, which is what the
/// `&mut Editor` in each signature says out loud: `main` takes the lock once at
/// the top of an iteration and drops it before presenting, so nothing in here
/// has to think about where the lock is. [`App::present`] is the exception and
/// takes no editor at all, because by the time it runs there is none to take. So
/// is [`App::carry_files`], which lasts as long as somebody holds the button.
/// `docs/threading.org` is the contract; the comments in `main` are where the
/// lock is taken and where it goes.
struct App {
    /// Kept for [`App::housekeep`] alone: a frame core pushed needs an OS
    /// window, and opening one needs the video subsystem back.
    sdl: sdl3::Sdl,
    lisp: Lisp,
    init_path: PathBuf,
    /// One renderer per frame, in frame order. See the module docs.
    renderers: Vec<Renderer>,
    magit: Magit,
    dired: Dired,
    term: Term,
    videos: Videos,
    project: Project,
    mouse: Mouse,
    /// The pointer on a drawing, as Lisp is told of it.
    hand: drawings::Hand,
    /// A window to go to once the listing that was left has been drawn. See
    /// [`App::follow_drop`].
    follow_drop: Option<carry::Follow>,
    /// The gutter row [`App::hover`] last resolved — `(frame, window, row)` —
    /// and whether it left a box up. Purely a cache: see `hover`, which is where
    /// both halves are argued for. Beside `mouse` because it is the same kind of
    /// thing, a fact about the pointer that outlives one event.
    hovered: (Option<(usize, zemacs_core::frame::WindowId, usize)>, bool),
    cursors: Option<Cursors>,
    clipboard: Clipboard,
    /// Text input is toggled per mode — see [`wants_text_input`]. It is off to
    /// begin with because the editor opens on the dashboard.
    text_input: sdl3::keyboard::TextInputUtil,
    text_input_on: bool,
    last_revision: u64,
    /// How much of the live buffer's change log each reader has already acted
    /// on, as `(buffer, count)`. Two watermarks and not one, because the two
    /// readers are fed on different conditions — the parser only for a buffer
    /// with a language — and a shared one would hand whichever of them had been
    /// skipped a list of edits starting after text it never saw. `None`, and a
    /// buffer that does not match, both mean "start again".
    told_lisp: Option<(BufferId, u64)>,
    told_syntax: Option<(BufferId, u64)>,
    /// Where point was when the image was last told, as `(buffer, offset)`.
    /// The pair and not the offset alone, for the same reason the two above are
    /// pairs: an offset means nothing without the document it indexes into, and
    /// two buffers sit at the same one far too often to treat "unchanged" as
    /// "unmoved". `None` is "never told", so the first pass through the loop
    /// always reports — which is what makes a config see the cursor it started
    /// next to. See [`queue_point_moved`].
    last_point: Option<(BufferId, usize, bool)>,
    last_file_query: Option<String>,
    grep: Grep,
    last_autosave: Instant,
    last_revert: Instant,
    /// When a person last did anything — see [`App::revert_every`].
    last_input: Instant,
    /// The movement key being held down. See `repeat.rs`.
    held: repeat::Held,
    /// The theme's animation on the dashboard. See [`App::play_art`].
    picture: phases::Picture,
    /// What the last draw took.
    draw_cost: Duration,
    /// [`Editor::generation`] as it stood when the last frame was drawn. A frame
    /// whose generation matches this one is a frame nothing could have changed
    /// in, and is skipped whole. `MAX` so the first one always draws.
    drawn_generation: u64,
    /// When that was, for the safety net beside it — see [`DRAW_AT_LEAST`].
    last_draw: Instant,
    /// A restart in flight, from either end: this process waiting for the new
    /// build to come up, or this process *being* the new build with its windows
    /// still hidden. See `restart.rs`.
    handoff: Option<restart::Handoff>,
    arrival: Option<restart::Arrival>,
    /// Wheel distance not yet scrolled, in pixels, and when it was last spent.
    /// See [`App::glide`].
    glide: f32,
    glide_at: Instant,
    /// How fast it is spent, by what is scrolling. See [`wheel_tau`].
    glide_tau: f32,
    revert_watch: Revert,
    gutter: git_gutter::Gutter,
    /// Whether any of this application's windows has the keyboard.
    ///
    /// Two things hang off it, both of which are "nobody is looking at this":
    /// the `DRAW_AT_LEAST` safety net, which is a net against a bug rather than
    /// anything a person waits for, and how often files are checked for having
    /// changed underneath. Neither is worth a wakeup on a laptop in a bag.
    ///
    /// True to begin with because the first thing `main` does with a window is
    /// `focus()` it, and a focus we asked for ourselves raises no event on
    /// every platform.
    focused: bool,
    /// Reads, writes and listings on other machines. Inert — no thread, no
    /// socket — until the first `/ssh:` name of the session.
    remote: Remote,
    /// Each path's OS window title, so the project climb runs once per path
    /// and not once per frame. See [`frame_title`].
    ///
    /// ponytail: never evicted, so a `git init` under an open file renames its
    /// frame after a restart. A session titles tens of paths, not thousands.
    titles: std::collections::HashMap<PathBuf, String>,
}

/// What one turn of the event pump produced.
///
/// Gathered rather than acted on event by event, because all three answers are
/// about the batch as a whole: the keys reach core in order once routing is
/// done, the close is deferred so the rest of the batch keeps addressing the
/// frames it was routed against, and the timestamp is the earliest of them.
#[derive(Default)]
struct Batch {
    /// There used to be a `swallow_text` flag beside this: an Alt keydown armed
    /// it and the `TextInput` macOS composed from the combo (⌥- is –, ⌥= is ≠)
    /// was dropped, because Option was a Meta fallback and `M--` had already
    /// been dispatched. The config sets `mac-option-modifier 'none`, so that was
    /// backwards — the composed character *is* the thing being asked for. Option
    /// is no longer a modifier here (see `key_from_keydown`) and the text it
    /// produces is now inserted like any other.
    keys: Vec<Key>,
    /// At most one window closes per iteration: a close shifts every later frame
    /// index down, and the rest of this batch was routed against the old ones.
    /// Deferring it keeps the whole batch consistent.
    closing: Option<usize>,
    /// When the earliest keystroke of this batch was stamped, for the perf
    /// report to subtract from the present at the bottom.
    typed: Option<u64>,
}

impl Batch {
    /// Empty, for a new iteration. `keys` is cleared rather than replaced, so
    /// the one allocation lasts the session.
    fn start(&mut self) {
        self.keys.clear();
        self.closing = None;
        self.typed = None;
    }

    /// A keystroke or a composed character arrived, stamped on SDL's own clock.
    /// The earliest wins: what the perf report wants is how long the *first* key
    /// of the batch waited, which is the one that waited longest.
    fn stamp(&mut self, timestamp: u64) {
        self.typed = Some(self.typed.map_or(timestamp, |t| t.min(timestamp)));
    }
}

impl App {
    fn new(
        sdl: sdl3::Sdl,
        video: &sdl3::VideoSubsystem,
        renderers: Vec<Renderer>,
        lisp: Lisp,
        init_path: PathBuf,
        remote: Remote,
    ) -> Self {
        // Not stopped here: SDL3 wants a window to stop it *on*, and the windows
        // are about to be moved into `self`. The first `sync_text_input` of the
        // loop does it, from `text_input_on: false` against a dashboard that
        // wants no text input — which is the state this call was asserting.
        let text_input = video.text_input();
        Self {
            sdl,
            lisp,
            init_path,
            renderers,
            magit: Magit::default(),
            dired: Dired::default(),
            term: Term::default(),
            videos: Videos::new(video.current_video_driver()),
            project: Project::default(),
            mouse: Mouse::default(),
            hand: Default::default(),
            follow_drop: None,
            hovered: Default::default(),
            cursors: Cursors::new(),
            clipboard: Clipboard::new(video),
            titles: Default::default(),
            text_input,
            text_input_on: false,
            last_revision: u64::MAX,
            told_lisp: None,
            told_syntax: None,
            last_point: None,
            last_file_query: None,
            grep: Grep::default(),
            last_autosave: Instant::now(),
            last_revert: Instant::now(),
            last_input: Instant::now(),
            held: repeat::Held::default(),
            picture: phases::Picture::default(),
            draw_cost: Duration::ZERO,
            drawn_generation: u64::MAX,
            last_draw: Instant::now(),
            handoff: None,
            arrival: None,
            glide: 0.0,
            glide_at: Instant::now(),
            glide_tau: GLIDE_TAU,
            revert_watch: Revert {
                watch: watch::Watch::new(),
                ..Revert::default()
            },
            gutter: Default::default(),
            focused: true,
            remote,
        }
    }

    /// What a git command leaves for this layer: files to open, which is what
    /// `RET` on a line of a diff asks for, and Lisp to call.
    fn after_magit(&mut self, editor: &mut Editor) {
        for magit::Visit { path, line } in std::mem::take(&mut self.magit.open) {
            match (line, tramp::parse(&path.to_string_lossy())) {
                // The line travels with the request; the file arrives later.
                (_, Some(there)) => self.remote.open(editor, there, line),
                (_, None) => open_file(editor, &path, &self.init_path, &mut self.remote),
            }
            if let (Some(line), Some(_)) = (line, editor.buffer.path.as_ref().filter(|p| **p == path)) {
                files::goto_hit_line(editor, line);
            }
        }
        for cmd in std::mem::take(&mut self.magit.wants) {
            self.dispatch(editor, cmd);
        }
    }

    /// The one place a command becomes an action. Everything the pure core can do
    /// goes to `apply`; the three effects it can't perform are handled here.
    ///
    /// `CloseFrame` is a fourth: core removes the frame, but only this layer can
    /// take the window down with it, and `M-x delete-frame` reaches core through
    /// here just like the window's close button does.
    fn dispatch(&mut self, editor: &mut Editor, cmd: EditorCommand) {
        match cmd {
            EditorCommand::CallLisp(form) => self.lisp.eval(form),
            // `paste-image` before the rest, because it is the one terminal verb
            // that needs something `Term` has not got: the clipboard belongs to
            // the window system, and this is the layer that owns a window.
            EditorCommand::Term(verb) if verb == "paste-image" => {
                self.paste_image(editor);
            }
            EditorCommand::Term(verb) => self.term.run(editor, &verb),
            EditorCommand::Project(verb) => self.project.run_verb(editor, &verb),
            EditorCommand::PromptSource(spec) => {
                // A remote project's listing is a round trip, so it goes to the
                // IO thread and lands in the picker a few frames later.
                if let Some(fetch) = self.project.fill_prompt(editor, &spec) {
                    self.remote.fetch(fetch);
                }
            }
            // Straight back into the image as `NAME` and `PATH` pairs, because
            // the picker that asked is Lisp and the thing that can answer is a
            // font library. Scanned on demand rather than at startup: it costs a
            // few hundred `open`s, nobody who never runs `M-x choose-font`
            // should pay them, and a font installed mid-session should show up.
            EditorCommand::ListFonts => {
                let pairs: String = zemacs_render::monospace_fonts()
                    .iter()
                    .map(|(name, path)| {
                        format!(
                            "({} . {})",
                            zemacs_rpc::lisp::string(name),
                            zemacs_rpc::lisp::string(&path.to_string_lossy())
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                self.call_lisp("%FONTS-LISTED", &format!("'({pairs})"));
            }
            // The pasteboard's picture, written down and handed back by path.
            // Same shape as the fonts above and the same reason: the clipboard
            // belongs to the window system, and this is the layer that owns a
            // window. NIL when there is no picture, which is a thing the caller
            // has to be able to tell from a path — `org-paste-image` says "no
            // image in the clipboard" rather than inserting a broken link.
            EditorCommand::ClipboardImage => {
                let arg = match write_clipboard_image(&self.clipboard) {
                    Some(path) => zemacs_rpc::lisp::string(&path.to_string_lossy()),
                    None => "nil".into(),
                };
                self.call_lisp("%CLIPBOARD-IMAGE", &arg);
            }
            // Dropped when no shell is running: a keystroke aimed at something that
            // is not there is nothing, not an error worth reporting on every key.
            EditorCommand::TermKey(key) => {
                self.term.key(editor, key);
            }
            // dired borrows the file prompt for rename/copy/mkdir, so an answer to
            // one of those is a filename for *it* rather than a file to open.
            // With the prompt still up, though, it is not the answer: something
            // else has opened a file meanwhile.
            EditorCommand::OpenFile(path) if self.dired.awaiting_input() && editor.prompt.is_none() => {
                self.dired.supply(editor, &path.to_string_lossy())
            }
            // Opening a directory lists it, as `find-file` does in Emacs.
            EditorCommand::OpenFile(path) if path.is_dir() => {
                // Remembered *before* it is listed, so that browsing to a repository
                // puts it in the project switcher's history. Without this the only
                // way into that list was opening a file inside a project, which is
                // the chicken-and-egg behind "there is no select project" — the
                // switcher could only ever offer somewhere you had already been.
                project_remember(&path);
                // Named to dired, not written into the live buffer's path for
                // `open` to find: that renamed the file you were in after the
                // directory, and its next save went there. Absolute, so a
                // directory called `up` is not the verb.
                let dir = std::path::absolute(&path).unwrap_or(path);
                self.dired.run(editor, &dir.to_string_lossy());
            }
            // A remote name reaches here rather than the arm above, because
            // `/ssh:host:/etc` is not a directory *on this machine* — which is
            // the only question `is_dir` can answer. `open_file` sorts it out.
            EditorCommand::OpenFile(path) => {
                open_file(editor, &path, &self.init_path, &mut self.remote)
            }
            EditorCommand::OpenAt(hit) => {
                // The root the prompt's hits were found under, when they came
                // from the prompt — for a remote project the only way to know
                // it without asking the host again. An absolute hit (`xref`'s)
                // ignores the root it is joined onto either way.
                let (root, pattern) = match self.grep.shown.take() {
                    Some((root, pattern)) => (root, Some(pattern)),
                    None => (self.project.search_root(editor), None),
                };
                open_at(editor, &root, &hit, pattern.as_deref(), &self.init_path, &mut self.remote);
            }
            EditorCommand::SaveFile(path) => {
                save_file(editor, path, Save::Guarded, &mut self.remote);
                self.magit.saved(editor);
            }
            EditorCommand::SaveText { buffer, path, text, at } => {
                save_text(editor, buffer, path, text, at, &mut self.remote);
                self.magit.saved(editor);
            }
            // Before the rest for `paste-image`'s reason: the buffer it acts on
            // is a file's and not the status buffer, so magit has nothing to
            // look up under the cursor.
            EditorCommand::Git(verb) if verb == "stage-hunk" => self.gutter.stage(editor),
            EditorCommand::Git(verb) => {
                self.magit.run(editor, &verb);
                self.after_magit(editor);
            }
            // The far side of a `yes`. Each arm goes to the *same* worker its
            // guarded twin does, with the guard spent — so the question is asked in
            // exactly one place and answered in exactly one place.
            EditorCommand::RevertBuffer => revert_visited(editor, Save::Guarded),
            EditorCommand::Confirmed(inner) => match *inner {
                EditorCommand::SaveFile(path) => {
                    save_file(editor, path, Save::Forced, &mut self.remote)
                }
                EditorCommand::RevertBuffer => revert_visited(editor, Save::Forced),
                EditorCommand::Git(verb) => {
                    self.magit.run_confirmed(editor, &verb);
                    self.after_magit(editor);
                }
                EditorCommand::Dired(verb) => self.dired.run_confirmed(editor, &verb),
                // Nothing else parks a command, so this is a confirmation for
                // something that never asked — a bug in the caller, not in the
                // answer, and worth saying rather than running.
                other => editor.apply(EditorCommand::Message(format!(
                    "confirmed a command that is not guarded: {other:?}"
                ))),
            },
            // What dired *asks* for — a file to open, a directory to list, a
            // write to send — is drained once a frame in `housekeep` rather
            // than here. Every verb that asks for something arrives on the far
            // side of a confirmation or a prompt, so "here" was the one arm
            // none of them come through.
            EditorCommand::Dired(verb) => self.dired.run(editor, &verb),
            EditorCommand::CloseFrame => {
                let focused = editor.focus_frame;
                close_frame(editor, &mut self.renderers, focused);
            }
            other => editor.apply(other),
        }
    }
}

/// The project-search prompt's ripgrep, on a thread of its own.
///
/// It used to run right here, under the editor lock, once per keystroke of the
/// prompt — so every character typed into `Search project:` froze the editor
/// for one whole `rg` run, which is 8 ms on a tidy tree and far more on one
/// nothing ignores. Now a changed pattern is *asked for* and the frame goes on;
/// the answer comes back through `hits` and a wakeup, the same round trip a
/// `:!` takes.
///
/// One thread rather than one per keystroke, and it only ever runs the newest
/// pattern waiting: typing `foobar` while ripgrep chews on `fo` costs two scans,
/// not five running at once.
///
/// ponytail: the scan in flight is not cancelled when the pattern moves on, so
/// a slow tree still costs one wasted run behind each pause. The upgrade is a
/// kill switch threaded into `zemacs_project::search`, which already kills the
/// child at the hit limit.
struct Grep {
    /// The pattern last asked for, so a keystroke that only moves the selection
    /// does not ask again. `None` while no grep prompt is open.
    last: Option<String>,
    /// `(where the search starts, pattern)` — a file or directory, not a root:
    /// the thread finds the root, because for a remote file that is a round
    /// trip and this end is the frame.
    ask: std::sync::mpsc::Sender<(PathBuf, String)>,
    /// `(pattern, root, hits)`, in the order they finished.
    hits: std::sync::mpsc::Receiver<(String, PathBuf, Vec<String>)>,
    /// The root the hits on screen are relative to, which is what `OpenAt`
    /// joins the chosen one onto, and the pattern that found them, which is
    /// what puts the cursor on the match. The root is carried back rather than
    /// recomputed at `Enter`, where a remote one would be a round trip on the
    /// frame.
    shown: Option<(PathBuf, String)>,
}

impl Default for Grep {
    fn default() -> Self {
        let (ask, asked) = std::sync::mpsc::channel::<(PathBuf, String)>();
        let (found, hits) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("zemacs-grep".into())
            .spawn(move || {
                let mut roots = project::Roots::default();
                while let Ok(mut job) = asked.recv() {
                    // Patterns typed past while the last scan ran are searches
                    // nobody is going to read.
                    while let Ok(newer) = asked.try_recv() {
                        job = newer;
                    }
                    let (start, pattern) = job;
                    let root = roots.of(&start);
                    let found_now = grep(&root, &pattern);
                    if found.send((pattern, root, found_now)).is_err() {
                        return; // the app is gone
                    }
                    zemacs_core::wake();
                }
            })
            .expect("failed to spawn the grep thread");
        Self { last: None, ask, hits, shown: None }
    }
}

/// The editor's end of `tramp::Worker`.
#[derive(Default)]
struct Remote {
    /// `None` until the first remote name of the session — see the header.
    worker: Option<tramp::Worker>,
    next: u64,
    /// By request id, which is the worker's contract: every request produces
    /// exactly one reply, tagged with the id it went out with, and nothing is
    /// coalesced or dropped.
    jobs: std::collections::HashMap<u64, Job>,
    /// Directories whose project has already been asked for, so that opening
    /// the tenth file of a remote project does not climb for the tenth time.
    climbed: std::collections::HashSet<String>,
    /// What those climbs found, by the directory asked from: the project's
    /// name, or `None` for none. A frame's title reads it, and never asks.
    roots: std::collections::HashMap<String, Option<String>>,
}

#[derive(Default)]
struct Revert {
    /// The modification time already accounted for, per file. A path is only
    /// ever compared against its own last-seen stamp, so the *first* sight of
    /// one records it and reverts nothing — opening a file is not a change to
    /// it. Keyed by path rather than by buffer id so switching away and back
    /// does not re-ask a question that was already answered.
    seen: std::collections::HashMap<PathBuf, std::time::SystemTime>,
    /// What tells the sweep to run *now*. Inert by default, so the tests of the
    /// rules below never wait on the filesystem; the app arms a real one.
    watch: watch::Watch,
    /// Files watched for somebody else, who looks when the sweep runs: git's
    /// indexes, for `git_gutter.rs`. Here because [`watch::Watch::sync`] takes
    /// the whole list at once.
    also: Vec<PathBuf>,
}
