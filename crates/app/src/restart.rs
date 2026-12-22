//! `M-x load-new-build`: hand the session to the binary now on disk.
//!
//! *Seamless* is the requirement, and it decides the shape. Replacing this
//! process with `exec` would take its window down the moment it ran, and the new
//! one would come up on the dashboard in the default theme and turn into your
//! session as the config loaded — two seconds of the editor visibly not being
//! itself. So the old process stays on screen and **spawns** the new build:
//!
//! 1. *Old*: write the model down (`zemacs_core::session::snapshot`) and every
//!    window's geometry, release the server socket, start the new binary with
//!    three variables naming them, and stop taking keys — what you type during
//!    the handoff would otherwise be typed into a session that is about to end.
//! 2. *New*: open its windows **hidden**, where the old ones are; rebuild the
//!    model through the app's own `open_file` (so modes, notebook codecs and
//!    language servers come back exactly as they do for a file you open); wait
//!    for the image to settle — the config loaded, every restored buffer's mode
//!    hook run, so the theme and the org decorations are already there — draw,
//!    show the windows and say so by creating the ready file.
//! 3. *Old*: sees the file and quits through the ordinary exit.
//!
//! The order is also the safety net. If the new build crashes on the way up,
//! the old process sees its child exit, takes the server back and carries on
//! with nothing lost; a broken build cannot end the session you started it from.
//!
//! Under `--control` stdin and stdout are the protocol and two processes cannot
//! share them, so there it is `exec` after all: the client sees a fresh `ready`.
//!
//! ponytail: terminals, `SPC a c` agents and Jupyter kernels are children of
//! the old process and end with it; their buffers do not come back (a notebook
//! does, without its kernel). So does undo history. Carrying a PTY across means
//! handing its descriptor and its grid to the new process; that is the upgrade
//! if losing shells on a rebuild becomes the thing you notice.

use super::*;

use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// The snapshot to restore. Its presence is what makes a start a restart.
const SESSION_ENV: &str = "ZEMACS_RESTORE";
/// The file the new process creates once its windows are up.
const READY_ENV: &str = "ZEMACS_RESTORE_READY";
/// Each OS window's geometry, in frame order.
const WINDOWS_ENV: &str = "ZEMACS_RESTORE_WINDOWS";

/// The longest the new process keeps its windows hidden waiting for the image
/// to settle. A cold LaTeX pass over a large org file can outlast any honest
/// wait; past this the windows come up and the equations arrive in them.
const SETTLE_CAP: Duration = Duration::from_secs(8);
/// The longest the old process waits for the new one to say it is up before
/// giving up on it and carrying on.
const HANDOFF_CAP: Duration = Duration::from_secs(60);
/// How often a waiting process looks, in place of parking until an event.
pub(crate) const RESTART_POLL_MS: u32 = 20;

/// `$ZEMACS_RUNTIME` as this process was given it, before `main` set it to the
/// compiled-in path. The new build must find *its own* runtime unless the user
/// chose one, so the variable is passed on only if it was inherited.
static INHERITED_RUNTIME: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();

/// Called first in `main`, before anything sets the environment.
pub(crate) fn note_environment() {
    let _ = INHERITED_RUNTIME.set(std::env::var_os("ZEMACS_RUNTIME"));
}

/// One OS window's place on screen: position and size in window coordinates,
/// and whether it was maximised or fullscreen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl Geometry {
    fn of(window: &sdl3::video::Window) -> Self {
        let (x, y) = window.position();
        let (w, h) = window.size();
        Self {
            x,
            y,
            w,
            h,
            maximized: window.is_maximized(),
            fullscreen: !matches!(window.fullscreen_state(), sdl3::video::FullscreenType::Off),
        }
    }

    pub(crate) fn apply(self, window: &mut sdl3::video::Window) {
        use sdl3::video::WindowPos::Positioned;
        let _ = window.set_size(self.w.max(200), self.h.max(150));
        window.set_position(Positioned(self.x), Positioned(self.y));
        if self.maximized {
            window.maximize();
        }
        if self.fullscreen {
            let _ = window.set_fullscreen(true);
        }
    }

    fn format_all(all: &[Self]) -> String {
        all.iter()
            .map(|g| {
                format!("{},{},{},{},{},{}", g.x, g.y, g.w, g.h, g.maximized as u8, g.fullscreen as u8)
            })
            .collect::<Vec<_>>()
            .join(";")
    }

    /// The inverse of `format_all`. A malformed entry is dropped rather than
    /// failing the rest: a window in the default place is not worth a refusal.
    pub(crate) fn parse_all(s: &str) -> Vec<Self> {
        s.split(';')
            .filter_map(|one| {
                let f: Vec<&str> = one.split(',').collect();
                if f.len() != 6 {
                    return None;
                }
                Some(Self {
                    x: f[0].parse().ok()?,
                    y: f[1].parse().ok()?,
                    w: f[2].parse().ok()?,
                    h: f[3].parse().ok()?,
                    maximized: f[4] == "1",
                    fullscreen: f[5] == "1",
                })
            })
            .collect()
    }
}

/// What a start was handed by the restart that made it, read and *removed*
/// from the environment first thing: a terminal or a `:!` started later must
/// not inherit a session to restore.
pub(crate) struct Arriving {
    pub session: PathBuf,
    /// `None` under `--control`, where nothing is hidden and nobody is waiting.
    pub ready: Option<PathBuf>,
    pub windows: Vec<Geometry>,
}

pub(crate) fn arriving() -> Option<Arriving> {
    let session = std::env::var_os(SESSION_ENV).map(PathBuf::from);
    let ready = std::env::var_os(READY_ENV).map(PathBuf::from);
    let windows = std::env::var(WINDOWS_ENV).map(|s| Geometry::parse_all(&s)).unwrap_or_default();
    for var in [SESSION_ENV, READY_ENV, WINDOWS_ENV] {
        std::env::remove_var(var);
    }
    Some(Arriving { session: session?, ready, windows })
}

/// The old process, waiting on the new one.
pub(crate) struct Handoff {
    child: Child,
    ready: PathBuf,
    session: PathBuf,
    /// The server this process released for the new one, to take back if the
    /// new one never arrives.
    pub server: Option<String>,
    started: Instant,
}

/// The new process, its windows hidden until the image settles.
pub(crate) struct Arrival {
    ready: PathBuf,
    since: Instant,
    /// When the image was first seen settled. The windows are shown on the
    /// first frame *drawn after* this, so what appears has the decorations in.
    settled: Option<Instant>,
}

/// What a waiting old process learned this turn.
pub(crate) enum HandoffNews {
    Waiting,
    /// The new process is on screen: quit.
    Arrived,
    /// It is not coming; carry on, and say why.
    Failed(String),
}

/// The paths a restart from this process uses: `~/.zemacs.d/restart/`, per pid
/// so two editors restarting at once do not trade sessions.
fn paths() -> Result<(PathBuf, PathBuf), String> {
    let dir = config_dir().ok_or("no $HOME")?.join("restart");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let pid = std::process::id();
    Ok((dir.join(format!("session-{pid}")), dir.join(format!("ready-{pid}"))))
}

/// The flags this process was started with, for the new one; a file named on
/// the command line is not passed on, since the session already holds it.
fn flags() -> Vec<String> {
    std::env::args().skip(1).filter(|a| a.starts_with("--")).collect()
}

fn new_build_command(binary: &Path, session: &Path) -> Command {
    let mut cmd = Command::new(binary);
    cmd.args(flags()).env(SESSION_ENV, session);
    match INHERITED_RUNTIME.get().cloned().flatten() {
        Some(dir) => cmd.env("ZEMACS_RUNTIME", dir),
        None => cmd.env_remove("ZEMACS_RUNTIME"),
    };
    cmd
}

impl App {
    /// `EditorCommand::Restart`, old side: write the session down and start the
    /// new build. `server` is the socket name released for it, if there was one.
    /// Answers the reason when it does not start, having changed nothing.
    pub(crate) fn begin_restart(
        &mut self,
        editor: &mut Editor,
        server: Option<String>,
    ) -> Result<(), String> {
        if self.handoff.is_some() {
            return Err("already loading the new build".into());
        }
        let unsafe_ = zemacs_core::session::unsafe_to_restart(editor);
        if !unsafe_.is_empty() {
            return Err(format!("save first, a restart cannot carry their edits: {}", unsafe_.join(", ")));
        }
        let binary = std::env::current_exe().map_err(|e| format!("cannot find this binary: {e}"))?;
        if !binary.is_file() {
            return Err(format!("{} is not there", binary.display()));
        }
        let (session, ready) = paths()?;
        let _ = std::fs::remove_file(&ready);
        // The live cursor and scroll live on the editor until the loop parks
        // them on the focused window; the snapshot reads windows.
        editor.sync_focused_window();
        write_private(&session, &zemacs_core::session::snapshot(editor))
            .map_err(|e| format!("{}: {e}", session.display()))?;
        let windows: Vec<Geometry> = self.renderers.iter().map(|r| Geometry::of(r.window())).collect();
        let child = new_build_command(&binary, &session)
            .env(READY_ENV, &ready)
            .env(WINDOWS_ENV, Geometry::format_all(&windows))
            // Its own process group, so closing the terminal the old editor was
            // started from does not take the new one with it.
            .process_group(0)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| {
                let _ = std::fs::remove_file(&session);
                format!("cannot start {}: {e}", binary.display())
            })?;
        self.handoff = Some(Handoff { child, ready, session, server, started: Instant::now() });
        editor.apply(EditorCommand::Message("loading the new build…".into()));
        Ok(())
    }

    /// Old side, each turn while a handoff is in flight.
    pub(crate) fn poll_handoff(&mut self) -> HandoffNews {
        let Some(h) = &mut self.handoff else {
            return HandoffNews::Waiting;
        };
        if h.ready.exists() {
            let _ = std::fs::remove_file(&h.ready);
            return HandoffNews::Arrived;
        }
        let failed = match h.child.try_wait() {
            Ok(Some(status)) => Some(format!("the new build exited ({status}) before it was up")),
            Err(e) => Some(format!("lost the new build: {e}")),
            Ok(None) if h.started.elapsed() > HANDOFF_CAP => {
                // The whole group: its language servers and bridges are in it.
                unsafe { libc::killpg(h.child.id() as i32, libc::SIGKILL) };
                let _ = h.child.wait();
                Some(format!("the new build did not come up in {}s", HANDOFF_CAP.as_secs()))
            }
            Ok(None) => None,
        };
        match failed {
            Some(why) => {
                let _ = std::fs::remove_file(&h.session);
                HandoffNews::Failed(why)
            }
            None => HandoffNews::Waiting,
        }
    }

    /// New side, once `App` exists: put the session back, open its windows
    /// where they were, and start waiting for the image to settle. Answers how
    /// the restore went, for the status line.
    pub(crate) fn arrive(&mut self, editor: &mut Editor, arriving: Arriving) -> String {
        let mut failed = false;
        let said = match std::fs::read_to_string(&arriving.session) {
            Err(e) => {
                failed = true;
                format!("new build, but its session could not be read: {e}")
            }
            Ok(text) => {
                let restored = zemacs_core::session::restore(editor, &text, &mut |ed, path| {
                    self.dispatch(ed, EditorCommand::OpenFile(path.to_path_buf()));
                    // Opened means it is now the live buffer. A remote file
                    // arrives a few frames later and is not, so it is skipped
                    // rather than standing in for whatever was live before.
                    ed.buffer.path.as_deref() == Some(path)
                        || (ed.buffer.kind == BufferKind::Dired && path.is_dir())
                });
                match restored {
                    Ok(n) => {
                        self.rerun_mode_hooks(editor);
                        let _ = std::fs::remove_file(&arriving.session);
                        format!("new build: {n} buffer{} back", if n == 1 { "" } else { "s" })
                    }
                    // Kept: it holds whatever unsaved text there was.
                    Err(e) => {
                        failed = true;
                        format!(
                            "new build, but the session did not restore ({e}); it is kept at {}",
                            arriving.session.display()
                        )
                    }
                }
            }
        };
        // With the old editor still up and holding everything, a restore that
        // failed must not become the session it hands over to: going away
        // before any window is shown is how the old one hears "failed" and
        // carries on. `_exit` for the reason at the bottom of `main`.
        if failed && arriving.ready.is_some() {
            eprintln!("zemacs: load-new-build: {said}");
            unsafe { libc::_exit(3) }
        }
        let focus = editor.focus_frame;
        let hidden = arriving.ready.is_some();
        if let Err(e) = self.open_frames(editor, hidden) {
            eprintln!("zemacs: opening a restored frame: {e:#}");
        }
        for (renderer, g) in self.renderers.iter_mut().zip(&arriving.windows) {
            g.apply(renderer.window_mut());
        }
        editor.focus_frame = focus.min(self.renderers.len().saturating_sub(1));
        match arriving.ready {
            Some(ready) => self.arrival = Some(Arrival { ready, since: Instant::now(), settled: None }),
            None => self.show_frames(editor),
        }
        said
    }

    /// Every restored buffer's mode hook, run *in that buffer*.
    ///
    /// Opening a file queues its mode's hook by name, and the queue is handed to
    /// the image once a frame — so a restore that opens a dozen files in one
    /// frame queued a dozen hooks that would all have run against whichever
    /// buffer was live by then. For an org file that is decorations in a Python
    /// buffer; for a notebook it is its codec claimed by another file, which is
    /// a save written through the wrong encoder. So the queue is dropped and each
    /// hook goes to the image as "switch to buffer ID, then run it", ending on
    /// the buffer that should be live. The windows are still hidden; nobody sees
    /// the switching.
    fn rerun_mode_hooks(&mut self, editor: &mut Editor) {
        editor.pending_hooks.clear();
        let live = editor.buffer.id;
        let todo: Vec<(BufferId, String)> = editor
            .buffers()
            .filter(|b| !b.kind.is_generated() || b.kind == BufferKind::Dired)
            .map(|b| (b.id, b.major_mode.clone()))
            .collect();
        // Oldest first, so each switch leaves the switcher's order as it was:
        // the buffer visited last is at the top, and the last one is `live`.
        for (id, mode) in todo.into_iter().rev() {
            let hook = crate::readers::lisp_call(&format!("{mode}-hook").to_uppercase(), "");
            self.lisp.eval(format!("(progn (zemacs::%do \"switch-buffer-id\" nil {id} 0) {hook})"));
        }
        self.lisp.eval(format!("(zemacs::%do \"switch-buffer-id\" nil {live} 0)"));
    }

    /// New side, after each draw: show the windows once the image has settled
    /// and a frame has been drawn since, then tell the old process.
    pub(crate) fn poll_arrival(&mut self, editor: &mut Editor) {
        let Some(a) = &mut self.arrival else { return };
        let settled = self.lisp.settled() && editor.pending_hooks.is_empty();
        if a.settled.is_none() && (settled || a.since.elapsed() > SETTLE_CAP) {
            a.settled = Some(Instant::now());
            // A frame drawn after this point is the one worth showing.
            editor.touch();
            return;
        }
        let Some(at) = a.settled else { return };
        if self.last_draw <= at {
            return;
        }
        let ready = a.ready.clone();
        self.arrival = None;
        self.show_frames(editor);
        let _ = std::fs::write(&ready, b"");
    }

    fn show_frames(&mut self, editor: &mut Editor) {
        for r in self.renderers.iter_mut() {
            r.window_mut().show();
        }
        if let Some(r) = self.renderers.get_mut(editor.focus_frame) {
            r.focus();
        }
        // Hidden windows were drawn into but never put on screen.
        editor.touch();
    }
}

/// Owner-only: it holds every unsaved edit in the session.
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?
        .write_all(text.as_bytes())
}

/// `--control`: the protocol owns stdin and stdout, so this process becomes
/// the new build rather than handing over to it. Called on the way out, after
/// everything `_exit` would have skipped has been done. Returns only if `exec`
/// failed.
pub(crate) fn exec_in_place(editor: &mut Editor) -> String {
    let result = (|| -> Result<(), String> {
        let binary = std::env::current_exe().map_err(|e| e.to_string())?;
        let (session, _) = paths()?;
        editor.sync_focused_window();
        write_private(&session, &zemacs_core::session::snapshot(editor)).map_err(|e| e.to_string())?;
        Err(new_build_command(&binary, &session).exec().to_string())
    })();
    result.err().unwrap_or_default()
}
