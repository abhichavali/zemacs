//! `--control` — the editor driven by a program instead of a person.
//!
//! The point is not scripting. It is that an agent trying to fix a bug in this
//! editor has, until now, had exactly one way to find out what the editor did:
//! run it and look at it. That works for a human at a keyboard and for nobody
//! else. This is the same editor — the same event loop, the same Lisp image,
//! the same renderer measuring the same panes — with a pipe where the keyboard
//! and the screen were.
//!
//! # It is the real editor, not a stub
//!
//! `--control` sets `SDL_VIDEODRIVER=dummy` and otherwise changes nothing. SDL
//! still opens a window, the renderer still lays panes out and writes
//! `viewport_lines` and `wrap_cols` back onto every one of them, `term.sync`
//! still has a pane geometry to size a child against, and the frame still
//! presents. All of that has to keep happening or the thing being debugged is
//! not the thing that ships: half the interesting bugs in an editor are in the
//! arithmetic between a font and a rectangle, and a headless mode that skipped
//! drawing would be blind to every one of them.
//!
//! # The protocol
//!
//! Newline-delimited JSON, stdin in and stdout out, and **stdout carries
//! nothing else**. Requests are `{"id": <int>, "op": "<name>", ...}` and are
//! answered `{"id": <int>, "ok": true, "result": ...}` or `{"id": <int>, "ok":
//! false, "error": "..."}`. Anything the editor volunteers is an *event* —
//! `{"event": "<name>", ...}`, never with an `id`, so a client can tell the two
//! apart without tracking what it asked for.
//!
//! # One request per frame
//!
//! [`Control::poll`] takes at most one line off the queue per turn of the main
//! loop, and that is deliberate rather than lazy. A request is answered from
//! the editor as it stands *after* everything the previous request set in
//! motion has been dispatched and drawn, so `keys` then `state` reports the
//! state the keys produced. Draining the queue in one pass would answer both
//! from the same pre-keystroke editor, which is the single most confusing thing
//! a driver of this protocol could be handed.
//!
//! # Waking up
//!
//! The main loop parks in `SDL_WaitEventTimeout`, which knows nothing about a
//! pipe. The reader thread therefore pushes a registered user event after every
//! line it queues, so a request lands as promptly as a keystroke does; and the
//! loop skips the wait entirely while [`Control::pending`] is true, so a burst
//! of requests runs at loop speed instead of one per wakeup. The alternative —
//! shortening the timeout into a poll tick — would have cost a wakeup, a lock
//! and a frame's worth of drawing several hundred times a second to notice a
//! pipe that is usually empty. Trading two lines of SDL for that was easy.
//!
//! # Attaching: `(server-start)`
//!
//! The same protocol on a Unix socket, so a program can drive the editor a
//! person is sitting in rather than one it spawned. Off until the image asks —
//! `server-start` in `runtime/library.lisp` is a `%do` verb that lands in
//! [`Control::command`] — and every connection is one more client of the *same*
//! op table: a line from a socket and a line from stdin are both an
//! [`Incoming::Line`] tagged with who to answer, so there is no second protocol
//! to drift. Each connection costs two threads, a reader that queues lines and
//! wakes the loop exactly as stdin's does, and a writer fed by a channel — the
//! main thread never writes to a socket itself, because a client that stops
//! reading would otherwise stop the editor. Events go to every client.
//!
//! **Anything that can connect can evaluate any Lisp as the user.** That is the
//! security model in one sentence, and why [`bind`] is as fussy as it is.
//!
//! `eval_value` is the one op whose answer comes from the image rather than
//! from this thread: the form is queued with a token, and the image hands the
//! token back with its answer through the `control-reply` verb, which reaches
//! [`Control::command`] on the main loop's command channel like any app-bound
//! `%do`. A form that never finishes is answered by [`Control::expire`] instead.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use crossbeam_channel::{Receiver, Sender};
use sdl3::event::Event;
use serde_json::{json, Value};
use zemacs_core::dashboard::Row;
use zemacs_core::{normalize_keys, BufferKind, Editor, EditorCommand, Key, MESSAGE_LIMIT};
use zemacs_lisp::Lisp;

use crate::{App, Batch};

/// Who sent a request, and so where its answer goes. stdin/stdout is
/// [`STDIO`]; each socket connection takes the next number from [`NEXT_PEER`],
/// process-wide so that a stopped server's late `Left` can never name a
/// connection made after a restart.
type Client = u64;
const STDIO: Client = 0;
static NEXT_PEER: AtomicU64 = AtomicU64::new(1);

/// How long `eval_value` waits for the image when the request names no
/// `timeout`, in seconds.
const EVAL_TIMEOUT: f64 = 10.0;

/// What the reader threads hand the main loop.
enum Incoming {
    Line(Client, String),
    /// Sent by the accept thread *before* it starts the connection's reader, so
    /// the main loop knows where to answer before the first request can arrive.
    Joined(Client, Peer),
    /// End of input. For [`STDIO`] that is the parent going away, which ends
    /// the editor; for a socket it is one client hanging up.
    Left(Client),
}

struct Peer {
    /// Into the connection's writer thread, newline included.
    out: Sender<String>,
    /// Kept to shut the connection down on `server-stop`, which is what ends
    /// its reader thread.
    stream: UnixStream,
}

struct Listening {
    path: PathBuf,
    stop: Arc<AtomicBool>,
}

/// An `eval_value` the image has not answered yet.
struct Waiting {
    client: Client,
    id: Value,
    deadline: Instant,
}

/// The message whose arrival means `init.lisp` has finished loading.
///
/// There is no flag to read: `zemacs_lisp::spawn` loads the init file and only
/// *then* starts draining its request channel, so the first thing queued on
/// that channel cannot run until the config is up. That ordering is the signal.
/// We queue one form at startup, before any client can get a word in, and the
/// message it produces is `ready`.
///
/// It is a `message` and not something quieter because a message is the one
/// thing the image can say that reaches [`Editor::messages`], which is the
/// stream this module is watching anyway. The cost is that a client sees this
/// string as message 0; the benefit is no second mechanism.
const READY: &str = "zemacs: control mode ready";

/// How many lines a pane is assumed to show in [`screen`] before the renderer
/// has measured a real one. Only reachable in the first frame or two.
const ASSUMED_VIEWPORT: usize = 24;

pub struct Control {
    /// Held only to keep the event subsystem alive: an `EventSender` does not,
    /// and a shut-down subsystem turns every wakeup into a silent error.
    _events: sdl3::EventSubsystem,
    /// Kept so the channel never disconnects and so the accept thread has one
    /// to clone; the end of stdin is an explicit [`Incoming::Left`] instead.
    tx: Sender<Incoming>,
    rx: Receiver<Incoming>,
    /// Whether this is `--control`: stdin/stdout is a client. Without it the
    /// only clients are sockets, and there may be none.
    stdio: bool,
    peers: HashMap<Client, Peer>,
    server: Option<Listening>,
    waiting: HashMap<u64, Waiting>,
    next_token: u64,
    /// Every message the editor has produced, oldest first and **uncapped** —
    /// which is the whole reason it exists. [`Editor::messages`] drops its
    /// oldest at [`MESSAGE_LIMIT`], and a client asking "what happened since
    /// message 900" has to be answerable in a session that produced 3000.
    ///
    /// Its last [`MESSAGE_LIMIT`] entries are, by construction, exactly what
    /// `editor.messages` held at the previous poll — which is what makes
    /// [`appended`] able to work out what is new without core keeping a
    /// counter for us.
    ///
    /// ponytail: unbounded. A session that produces enough messages to matter
    /// wants a ring and a `dropped` count in the `messages` reply, not a
    /// bigger `Vec`.
    log: Vec<String>,
    /// Screenshots asked for this frame, answered after the draw. See
    /// [`Control::shoot`].
    shots: Vec<(Client, Value, PathBuf)>,
    /// Whether any of them wants the view at rest, which is unless it said
    /// `"settle": false`.
    settle: bool,
    /// Whether the last `drag` left the button down.
    button_down: bool,
    ready: bool,
    init: PathBuf,
}

impl Control {
    /// Start reading stdin if `stdio`, and queue the form that says "ready".
    ///
    /// Called before [`App::new`] takes the `Sdl` handle, and before the loop
    /// starts, so the probe is the first thing in the image's request queue and
    /// no client request can overtake it. Made in every editor, `--control` or
    /// not, because that ordering is the only way to know when the init file has
    /// finished — and a server started *from* the init file has to know it
    /// before it tells a client `ready`. Without `--control` it is otherwise
    /// inert until `(server-start)`: no thread, and [`Control::stream`] keeps
    /// no log.
    pub fn start(sdl: &sdl3::Sdl, lisp: &Lisp, init: PathBuf, stdio: bool) -> anyhow::Result<Self> {
        let events = sdl
            .event()
            .map_err(|e| anyhow::anyhow!("SDL event subsystem: {e}"))?;
        let (tx, rx) = crossbeam_channel::unbounded();
        if stdio {
            // Safe in spite of the signature. The only contract on
            // `SDL_RegisterEvents` is that the number it hands back is used as
            // an event type and as nothing else, which is all the reader thread
            // does with it.
            let wake = unsafe { events.register_event() }
                .map_err(|e| anyhow::anyhow!("register the stdin wakeup event: {e}"))?;
            let sender = events.event_sender();
            let tx = tx.clone();
            std::thread::Builder::new()
                .name("zemacs-control".into())
                .spawn(move || {
                    let push = || {
                        let _ = sender.push_event(Event::User {
                            timestamp: 0,
                            window_id: 0,
                            type_: wake,
                            code: 0,
                            data1: std::ptr::null_mut(),
                            data2: std::ptr::null_mut(),
                        });
                    };
                    for line in std::io::stdin().lock().lines() {
                        // A read error and end of input are the same thing
                        // here: the parent is gone.
                        let Ok(line) = line else { break };
                        if tx.send(Incoming::Line(STDIO, line)).is_err() {
                            break;
                        }
                        // Pushed *after* the send, so the loop that this wakes
                        // always finds the line it is being woken for.
                        push();
                    }
                    let _ = tx.send(Incoming::Left(STDIO));
                    push();
                })?;

            // Two things in one form, both of which have to happen before a
            // client can see anything. The `setf` is the stdout discipline:
            // ECL's `*standard-output*` is this process's stdout, so a stray
            // `print` in a config or a command would splice garbage into the
            // protocol stream. Sending it to stderr costs nothing — an agent
            // reads stderr too — and makes the stream forgeable only by this
            // module.
            //
            // ponytail: this runs *after* `init.lisp` has loaded, so a `print`
            // in the init file itself still reaches stdout. Fixing that means
            // binding the stream inside `load-init`, in the image, which is not
            // this file.
            lisp.eval(format!(
                "(progn (setf *standard-output* *error-output*) (message {}))",
                zemacs_rpc::lisp::string(READY)
            ));
        } else {
            // The same ordering signal without the message: a person's editor
            // should not open on "control mode ready". Token 0 is reserved for
            // it in [`Control::reply`]; NIL so `eval-string` echoes nothing.
            lisp.eval(r#"(progn (%do "control-reply" "" 0 0) nil)"#.into());
        }

        Ok(Self {
            _events: events,
            tx,
            rx,
            stdio,
            peers: HashMap::new(),
            server: None,
            waiting: HashMap::new(),
            next_token: 0,
            log: Vec::new(),
            shots: Vec::new(),
            settle: false,
            button_down: false,
            ready: false,
            init,
        })
    }

    /// Whether a request is already queued, so the loop can skip its wait.
    pub fn pending(&self) -> bool {
        !self.rx.is_empty()
    }

    /// Stream any new messages, then serve at most one request.
    ///
    /// `false` means stdin closed: the parent is gone, and an editor nobody can
    /// drive and nobody can see is a process holding a font open.
    pub fn poll(&mut self, app: &mut App, editor: &mut Editor, batch: &mut Batch) -> bool {
        self.stream(editor);
        self.expire();
        // Comings and goings are bookkeeping, not requests, so they do not use
        // up this frame's one request.
        let (client, line) = loop {
            match self.rx.try_recv() {
                Ok(Incoming::Line(client, line)) => break (client, line),
                Ok(Incoming::Joined(client, peer)) => {
                    // Late joiners are told at once: the editor they attached
                    // to was ready long ago, and the protocol says wait for it.
                    if self.ready {
                        let _ = peer.out.send(format!("{}\n", self.ready_frame()));
                    }
                    self.peers.insert(client, peer);
                }
                Ok(Incoming::Left(STDIO)) => return false,
                Ok(Incoming::Left(client)) => {
                    self.peers.remove(&client);
                }
                // Never `Disconnected`: `self.tx` is a sender.
                Err(_) => return true,
            }
        };
        let request: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                self.send_to(client, &json!({"id": Value::Null, "ok": false, "error": format!("bad JSON: {e}")}));
                return true;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        match self.run(app, editor, batch, client, &id, &request) {
            // `None` is a request whose answer is not ready yet — a screenshot,
            // which has to wait for this frame to be drawn, or an `eval_value`
            // waiting on the image. Each answers itself.
            Ok(None) => {}
            Ok(Some(result)) => self.send_to(client, &json!({"id": id, "ok": true, "result": result})),
            Err(e) => self.send_to(client, &json!({"id": id, "ok": false, "error": e})),
        }
        true
    }

    /// The commands the image sends this module, off the main loop's command
    /// channel: `server-start`, `server-stop` and the answers to `eval_value`.
    pub fn command(&mut self, editor: &mut Editor, cmd: EditorCommand) {
        match cmd {
            EditorCommand::Server(Some(name)) => self.start_server(editor, &name),
            EditorCommand::Server(None) => {
                let said = match self.stop() {
                    true => "server: stopped",
                    false => "server: not running",
                };
                editor.server_socket = None;
                editor.apply(EditorCommand::Message(said.into()));
            }
            EditorCommand::ControlReply { token, text, error } => self.reply(token, text, error),
            _ => {}
        }
    }

    /// Stop the server and answer its name, so `load-new-build` can hand the
    /// socket to the new build and take it back if that never comes up.
    pub fn release_server(&mut self) -> Option<String> {
        let name = self.server.as_ref()?.path.file_stem()?.to_string_lossy().into_owned();
        self.stop();
        Some(name)
    }

    fn start_server(&mut self, editor: &mut Editor, name: &str) {
        if let Some(s) = &self.server {
            let said = format!("server: already listening on {}", s.path.display());
            return editor.apply(EditorCommand::Message(said));
        }
        let (listener, path) = match bind(name) {
            Ok(bound) => bound,
            Err(e) => return editor.apply(EditorCommand::Message(format!("server-start: {e:#}"))),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, tx) = (stop.clone(), self.tx.clone());
        if let Err(e) = std::thread::Builder::new()
            .name("zemacs-server".into())
            .spawn(move || accept(listener, flag, tx))
        {
            let _ = std::fs::remove_file(&path);
            return editor.apply(EditorCommand::Message(format!("server-start: {e}")));
        }
        editor.server_socket = Some(path.display().to_string());
        editor.apply(EditorCommand::Message(format!("server: listening on {}", path.display())));
        self.server = Some(Listening { path, stop });
    }

    /// Close the listener, hang up every socket client and remove the socket.
    /// `false` when there was no server.
    fn stop(&mut self) -> bool {
        let Some(server) = self.server.take() else { return false };
        server.stop.store(true, Ordering::Release);
        // `accept` blocks and nothing portable interrupts it, so the accept
        // thread is woken the way any client would wake it, and finds the flag.
        // Before the unlink, which would make it unreachable.
        //
        // ponytail: if something else already removed the socket file, this
        // cannot connect and the accept thread is left parked until exit. One
        // thread and one descriptor, and only after someone deleted our socket.
        let _ = UnixStream::connect(&server.path);
        let _ = std::fs::remove_file(&server.path);
        for (_, peer) in self.peers.drain() {
            let _ = peer.stream.shutdown(std::net::Shutdown::Both);
        }
        true
    }

    /// The image's answer to an `eval_value`, or — for token 0 — the probe
    /// [`Control::start`] queued, saying the init file has loaded.
    fn reply(&mut self, token: u64, text: String, error: bool) {
        if token == 0 {
            if !self.ready {
                self.ready = true;
                self.broadcast(&self.ready_frame());
            }
            return;
        }
        // Gone when it already timed out: that client has had its answer.
        let Some(w) = self.waiting.remove(&token) else { return };
        let frame = match error {
            true => json!({"id": w.id, "ok": false, "error": text}),
            false => json!({"id": w.id, "ok": true, "result": {"value": text}}),
        };
        self.send_to(w.client, &frame);
    }

    /// Answer every `eval_value` past its deadline with an error. The form is
    /// still running and nothing can stop it (`docs/threading.org`); this only
    /// frees the client. Checked once a frame, and the loop never parks for
    /// longer than `MAX_PARK`, so a deadline is honoured to within a second.
    fn expire(&mut self) {
        let now = Instant::now();
        let mut late = Vec::new();
        self.waiting.retain(|_, w| {
            let keep = w.deadline > now;
            if !keep {
                late.push((w.client, w.id.clone()));
            }
            keep
        });
        for (client, id) in late {
            let error = "eval_value timed out: the form is still running in the image, \
                         and everything queued behind it is waiting too";
            self.send_to(client, &json!({"id": id, "ok": false, "error": error}));
        }
    }

    /// One op. Errors are strings because every one of them is going straight
    /// into a JSON field a person will read.
    fn run(
        &mut self,
        app: &mut App,
        editor: &mut Editor,
        batch: &mut Batch,
        client: Client,
        id: &Value,
        req: &Value,
    ) -> Result<Option<Value>, String> {
        let op = req.get("op").and_then(Value::as_str).ok_or("no \"op\"")?;
        let ok = |v: Value| Ok(Some(v));
        match op {
            // Into `batch.keys`, which the loop drains four lines below this
            // call — so a synthetic key takes byte for byte the path a real
            // keystroke takes, through `handle_key` and `dispatch`, rather than
            // a second one written to look like it.
            "keys" => {
                let keys = req.get("keys").and_then(Value::as_str).ok_or("no \"keys\"")?;
                // Parsed in full before any of it is fed: half a key sequence
                // leaves the editor in a pending state nobody asked for, and
                // "which token was bad" is only useful if it did not also
                // happen.
                let parsed = normalize_keys(keys)
                    .split_whitespace()
                    .map(|t| Key::from_token(t).ok_or_else(|| format!("unknown key token {t:?}")))
                    .collect::<Result<Vec<_>, _>>()?;
                let fed = parsed.len();
                batch.keys.extend(parsed);
                ok(json!({ "fed": fed }))
            }
            "action" => {
                let name = req.get("name").and_then(Value::as_str).ok_or("no \"name\"")?;
                for cmd in editor.run_action(name) {
                    app.dispatch(editor, cmd);
                }
                ok(json!({"ok": true}))
            }
            // Queued, not run: `Lisp::eval` hands the form to the image's own
            // thread and returns. The *value* — and any error — comes back
            // later as a `message` event, because that is genuinely how the
            // image reports. `eval-string` messages the last form's value and
            // messages `lisp error: ...` on a condition; neither is a return.
            "eval" => {
                let form = req.get("form").and_then(Value::as_str).ok_or("no \"form\"")?;
                app.lisp.eval(form.to_string());
                ok(json!({"queued": true}))
            }
            // `eval` with an answer. The form goes to the image wrapped in
            // `eval-to-string` (`runtime/library.lisp`), which comes back through
            // the `control-reply` verb carrying `token` — so the image never
            // learns which client asked — and lands in [`Control::reply`]. NIL at
            // the end so `eval-string` has nothing to echo into the status line.
            "eval_value" => {
                let form = req.get("form").and_then(Value::as_str).ok_or("no \"form\"")?;
                // `max` first: it also turns a NaN into 0, which `from_secs_f64`
                // would panic on.
                let secs = req.get("timeout").and_then(Value::as_f64).unwrap_or(EVAL_TIMEOUT);
                let deadline = Instant::now() + Duration::from_secs_f64(secs.max(0.0).min(3600.0));
                self.next_token += 1;
                let token = self.next_token;
                self.waiting.insert(token, Waiting { client, id: id.clone(), deadline });
                app.lisp.eval(format!(
                    "(multiple-value-bind (s e) (eval-to-string {}) \
                       (%do \"control-reply\" (or e s) {token} (if e 1 0)) nil)",
                    zemacs_rpc::lisp::string(form)
                ));
                Ok(None)
            }
            "state" => {
                let b = &editor.buffer;
                let (line, col) = b.cursor_line_col();
                let slide = app.renderers.get(editor.focus_frame).map_or(0, |r| {
                    r.slide_px(editor.frames[editor.focus_frame].current)
                });
                ok(json!({
                    "mode": editor.mode.label(),
                    "buffer": b.name(),
                    "path": b.path.as_ref().map(|p| p.display().to_string()),
                    "major_mode": b.major_mode,
                    // 1-based, as the modeline counts and as `:42` means.
                    "line": line + 1,
                    "col": col + 1,
                    "lines": b.len_lines(),
                    "modified": b.modified,
                    "status": editor.status,
                    "frames": editor.frames.len(),
                    // Every pane in every frame, not the focused frame's.
                    "windows": editor.frames.iter().map(|f| f.windows.len()).sum::<usize>(),
                    // Where the focused frame's are, in the pixels `drag` takes.
                    "panes": panes(editor),
                    // The tabs along its top, left to right, where they are drawn.
                    "tabs": tabs(app, editor),
                    // Where the view starts, as line, row of it and pixel of
                    // that, and how many pixels short of there it was drawn.
                    "top": [
                        editor.view.scroll,
                        editor.view.scroll_row,
                        zemacs_core::rows::sub_row_px(editor.view.scroll, editor.view.scroll_row, editor.view.scroll_px),
                    ],
                    "slide": slide,
                }))
            }
            "text" => {
                let want = req.get("buffer").and_then(Value::as_str);
                let buf = match want {
                    Some(name) => editor
                        .buffers()
                        .find(|b| b.name() == name)
                        .ok_or_else(|| format!("no buffer named {name:?}"))?,
                    None => &editor.buffer,
                };
                ok(json!({"text": buf.text.to_string()}))
            }
            "messages" => {
                let since = req
                    .get("since")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(self.log.len() as u64) as usize;
                ok(json!({"messages": &self.log[since..], "total": self.log.len()}))
            }
            // The pointer, in **pixels of the focused frame**. Pixels and not a
            // (line, column), which is the whole reason this op is worth having:
            // everything interesting about a mouse is the arithmetic between a
            // pixel and a character — a gutter's width comes from the font, a
            // wrapped line spends several rows, a folded one spends none — and an
            // op that took a line number would answer for a chain with that
            // arithmetic cut out of it.
            //
            // Through `App::hover`, the same function the SDL motion arm calls,
            // for the reason `keys` goes through `batch.keys`: a synthetic
            // gesture that took its own path would be testing a second
            // implementation of the thing under test. What it does *not* do is
            // move a real pointer — there is none — so this is the motion
            // handler, not the event.
            //
            // `line` is what the pointer is over, so a client can move it
            // somewhere meaningful without knowing this build's font metrics;
            // `tooltip` is what came up, or NIL. `over` is the row or the key of a
            // floating surface that a click there would press: they are measured, so
            // nobody outside can work out where they are.
            "mouse" => {
                let at = |k: &str| req.get(k).and_then(Value::as_i64).map(|v| v as i32);
                let x = at("x").ok_or("no \"x\"")?;
                let y = at("y").ok_or("no \"y\"")?;
                let i = editor.focus_frame.min(app.renderers.len().saturating_sub(1));
                let r = app.renderers.get(i).ok_or("no window to point at")?;
                // Where a screenshot shows it, as `drag` takes it.
                let (x, y) = r.behind_glass((x, y));
                let hand = !app.rest_on_spot(editor, i, x, y) && {
                    app.hover(editor, i, x, y);
                    app.over_button(editor, i, x, y)
                };
                use zemacs_render::Spot;
                let row = editor.context_menu.as_ref().and_then(|m| m.items.get(m.hover?));
                let over = match (row, app.spot(editor, i, x, y)) {
                    (Some(item), _) => json!({"menu": item.label}),
                    (None, Some(spot)) => match spot {
                        Spot::Panel(name) => json!({"panel": name}),
                        Spot::Candidate(row) => json!({"candidate": row}),
                        Spot::Completion(row) => json!({"completion": row}),
                        Spot::Keys(keys) => json!({"keys": keys}),
                        Spot::NextPage => json!({"keys": "C-h"}),
                        Spot::CloseNotice => json!({"notice": "close"}),
                    },
                    (None, None) => match app.dashboard_row(editor, i, x, y) {
                        Some(row) => json!({"dashboard": row}),
                        None => Value::Null,
                    },
                };
                // ponytail: read off `editor.buffer`, so in a split this names the
                // line as the *live* buffer counts it. Right for the focused pane
                // and a lie for any other, and the fix is `buffer_by_id` on the
                // window `click_target` already answers with.
                let line = app.renderers[i].click_target(editor, i, x, y).map(|(_, at)| {
                    editor.buffer.text.char_to_line(at.min(editor.buffer.len_chars())) + 1
                });
                ok(json!({
                    "x": x,
                    "y": y,
                    "line": line,
                    "hand": hand,
                    "tooltip": editor.tooltip.as_ref().map(|t| t.text.clone()),
                    "over": over,
                }))
            }
            // The left button: down at the first of `points`, moved through the
            // rest, and up at the last unless `hold`. In pixels, like `mouse`,
            // and through `route_event` like the real one. After one that was
            // held, the button is still down, so the first point is a move too.
            "drag" => {
                let points: Vec<(f32, f32)> = req
                    .get("points")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|p| Some((p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32)))
                    .collect();
                let (&first, &last) = points.first().zip(points.last()).ok_or("no \"points\"")?;
                let i = editor.focus_frame.min(app.renderers.len().saturating_sub(1));
                let r = app.renderers.get(i).ok_or("no window to point at")?;
                let (window_id, px) = (r.window_id(), r.pixels_per_point());
                let keyboard = app.sdl.keyboard();
                let mods = keyboard.mod_state();
                let asked = |k: &str| req.get(k).and_then(Value::as_bool) == Some(true);
                let mut down = mods;
                down.set(sdl3::keyboard::Mod::LGUIMOD, asked("meta"));
                down.set(sdl3::keyboard::Mod::LALTMOD, asked("alt"));
                keyboard.set_mod_state(down);
                let clicks = req.get("clicks").and_then(Value::as_u64).unwrap_or(1) as u8;
                // The button, and the bit SDL says it is held down with.
                let (mouse_btn, bit) = match req.get("button").and_then(Value::as_str) {
                    Some("middle") => (sdl3::mouse::MouseButton::Middle, 1 << 1),
                    Some("right") => (sdl3::mouse::MouseButton::Right, 1 << 2),
                    _ => (sdl3::mouse::MouseButton::Left, 1),
                };
                let button = |(x, y): (f32, f32), down| {
                    let (x, y) = (x / px, y / px);
                    match down {
                        true => Event::MouseButtonDown { timestamp: 0, window_id, which: 0, mouse_btn, clicks, x, y },
                        false => Event::MouseButtonUp { timestamp: 0, window_id, which: 0, mouse_btn, clicks, x, y },
                    }
                };
                let held = std::mem::replace(&mut self.button_down, asked("hold"));
                let mut events: Vec<Event> = (!held).then(|| button(first, true)).into_iter().collect();
                events.extend(points[usize::from(!held)..].iter().map(|&(x, y)| Event::MouseMotion {
                    timestamp: 0,
                    window_id,
                    which: 0,
                    mousestate: sdl3::mouse::MouseState::from_sdl_state(bit),
                    x: x / px,
                    y: y / px,
                    xrel: 0.0,
                    yrel: 0.0,
                }));
                if !self.button_down {
                    events.push(button(last, false));
                }
                for event in events {
                    let _ = app.route_event(editor, crate::events::InputEvent::Sdl(event), batch);
                }
                app.sdl.keyboard().set_mod_state(mods);
                ok(json!({"ok": true}))
            }
            // Files from another application, let go at a point: what `file_drop`
            // is sent when somebody drags them out of Finder.
            "drop" => {
                let at = |k: &str| req.get(k).and_then(Value::as_f64).ok_or(format!("no {k:?}"));
                let (x, y) = (at("x")? as f32, at("y")? as f32);
                let paths = req.get("paths").and_then(Value::as_array).ok_or("no \"paths\"")?;
                let i = editor.focus_frame.min(app.renderers.len().saturating_sub(1));
                let r = app.renderers.get(i).ok_or("no window to drop on")?;
                let (window, px) = (r.window_id(), r.pixels_per_point());
                let (x, y) = ((x / px) as i32, (y / px) as i32);
                for path in paths.iter().filter_map(Value::as_str) {
                    let event = crate::events::InputEvent::FileDrop { window, x, y, path: Some(path.into()) };
                    let _ = app.route_event(editor, event, batch);
                }
                ok(json!({"ok": true}))
            }
            // A wheel turn over the middle of the focused frame, or `at` a point, through
            // `route_event` like the real one, so the glide it starts is the
            // glide a mouse starts. `y` is in notches as SDL reports them
            // with no flip: positive scrolls toward the end of the buffer.
            "wheel" => {
                let dy = req.get("y").and_then(Value::as_f64).ok_or("no \"y\"")? as f32;
                let i = editor.focus_frame.min(app.renderers.len().saturating_sub(1));
                let r = app.renderers.get(i).ok_or("no window to scroll")?;
                let a = r.content_area();
                let at = |k: usize| req.get("at").and_then(|p| p.get(k)?.as_f64()).map(|v| v as f32);
                let (px, x, y) = (r.pixels_per_point(), at(0), at(1));
                let event = Event::MouseWheel {
                    timestamp: 0,
                    window_id: r.window_id(),
                    which: 0,
                    x: 0.0,
                    y: dy,
                    direction: sdl3::mouse::MouseWheelDirection::Normal,
                    mouse_x: x.unwrap_or((a.x + a.w / 2) as f32) / px,
                    mouse_y: y.unwrap_or((a.y + a.h / 2) as f32) / px,
                    integer_x: 0,
                    integer_y: dy as i32,
                };
                let _ = app.route_event(editor, crate::events::InputEvent::Sdl(event), batch);
                ok(json!({"ok": true}))
            }
            "screen" => ok(json!({"screen": screen(editor)})),
            "screenshot" => {
                let path = req
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("no \"path\"")?;
                self.settle |= req.get("settle").and_then(Value::as_bool).unwrap_or(true);
                self.shots.push((client, id.clone(), PathBuf::from(path)));
                Ok(None)
            }
            "quit" => {
                editor.should_quit = true;
                ok(json!({"ok": true}))
            }
            other => Err(format!("unknown op {other:?}")),
        }
    }

    /// Take the screenshots this frame asked for, and answer them.
    ///
    /// Called between the draw and the present, because `save_png` reads the
    /// backbuffer and presents it itself — see its doc comment. Answering at
    /// request time instead would save whatever was on screen *before* the
    /// keystroke that the same client had just sent, which is the one picture
    /// nobody wants.
    /// A screenshot is queued, so this frame has to be drawn whether or not
    /// anything changed: [`Control::shoot`] reads the frame buffer back, and
    /// reading back one the loop declined to fill hands out whatever was in it.
    pub fn shooting(&self) -> bool {
        !self.shots.is_empty()
    }

    /// ...and wants any slide finished first. See `crates/render/src/slide.rs`.
    pub fn shooting_settled(&self) -> bool {
        self.settle
    }

    pub fn shoot(&mut self, app: &mut App, editor: &Editor) {
        self.settle = false;
        for (client, id, path) in std::mem::take(&mut self.shots) {
            let i = editor.focus_frame.min(app.renderers.len().saturating_sub(1));
            let Some(renderer) = app.renderers.get_mut(i) else {
                self.send_to(client, &json!({"id": id, "ok": false, "error": "no window to photograph"}));
                continue;
            };
            let area = renderer.window_area();
            let reply = match renderer.save_png(&path) {
                Ok(()) => json!({"id": id, "ok": true, "result": {
                    "path": path.display().to_string(), "w": area.w, "h": area.h,
                }}),
                Err(e) => json!({"id": id, "ok": false, "error": format!("{e:#}")}),
            };
            self.send_to(client, &reply);
        }
    }

    /// Everything appended to [`Editor::messages`] since the last look, as
    /// `message` events, and the `ready` event if this is where it belongs.
    ///
    /// Without `--control` this does nothing until a server is up: the log is
    /// uncapped, and an editor nobody is attached to has no reason to keep one.
    fn stream(&mut self, editor: &Editor) {
        if !self.stdio && self.server.is_none() {
            return;
        }
        let seen = &self.log[self.log.len().saturating_sub(MESSAGE_LIMIT)..];
        let fresh = appended(seen, &editor.messages);
        if fresh == 0 {
            return;
        }
        let new: Vec<String> = editor.messages[editor.messages.len() - fresh..].to_vec();
        self.log.extend_from_slice(&new);
        for text in new {
            let ready = !self.ready && text == READY;
            self.broadcast(&json!({"event": "message", "text": text}));
            if ready {
                self.ready = true;
                self.broadcast(&self.ready_frame());
            }
        }
    }

    fn ready_frame(&self) -> Value {
        json!({
            "event": "ready",
            "pid": std::process::id(),
            "init": self.init.display().to_string(),
        })
    }

    /// The last frame anyone gets. Emitted from `main` on every way out, so a
    /// client waiting on it also hears about the window being closed. Also
    /// where the socket goes: `main` ends in `_exit`, so no `Drop` would.
    ///
    /// ponytail: a socket client's `exit` frame is queued to its writer thread
    /// and races that `_exit`, so it may never be written. The client sees the
    /// connection close either way; waiting on every writer is the upgrade.
    pub fn exit(&mut self, code: i32) {
        self.broadcast(&json!({"event": "exit", "code": code}));
        if let Some(server) = &self.server {
            let _ = std::fs::remove_file(&server.path);
        }
    }

    /// Every client: stdout under `--control`, and every socket.
    fn broadcast(&self, frame: &Value) {
        self.send_to(STDIO, frame);
        let line = format!("{frame}\n");
        for peer in self.peers.values() {
            let _ = peer.out.send(line.clone());
        }
    }

    /// One frame to one client. stdout is written here and flushed; a socket is
    /// handed to its writer thread, so a client that stops reading costs memory
    /// rather than the main loop. Errors are dropped: a client that has gone
    /// has its `Left` on the way, which is the better reason to stop.
    fn send_to(&self, client: Client, frame: &Value) {
        if client != STDIO {
            if let Some(peer) = self.peers.get(&client) {
                let _ = peer.out.send(format!("{frame}\n"));
            }
        } else if self.stdio {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{frame}").and_then(|()| out.flush());
        }
    }
}

/// Where `(server-start NAME)` listens: `~/.zemacs.d/server/NAME.sock`.
///
/// **One fixed name per server, probed before it is replaced** — Emacs's
/// scheme, and chosen over a socket per pid plus a "latest" link for the case
/// that matters most: the client. A tool that attaches finds the editor at a
/// path it can know in advance, and a second editor cannot quietly take that
/// path from the first (a "latest" link would, and would dangle the moment the
/// newer one quit). So an existing socket that still answers is someone's live
/// server and this refuses, naming the way out — `(server-start "other")`; one
/// that refuses the connection was left by an editor that crashed, and is
/// replaced. Anything else at that path is left alone.
///
/// **Anything that can connect can evaluate any Lisp as you**, so the directory
/// is created 0700 and must be a real directory you own (a symlink is
/// refused), and the socket is made 0600. The directory is the protection that
/// counts — `bind` creates the socket under the umask and the `chmod` follows
/// it, but nobody else can traverse to it in between. Peer credentials are not
/// checked, as Emacs does not: the filesystem already decided who can connect.
///
/// ponytail: two editors starting the *same* name in the same instant can
/// both see a stale socket and the later `bind` wins. Distinct names, or one
/// `server-start` per editor, never meet it.
fn bind(name: &str) -> anyhow::Result<(UnixListener, PathBuf)> {
    anyhow::ensure!(
        !name.is_empty() && !name.starts_with('.') && !name.contains('/'),
        "{name:?} is not a server name"
    );
    let dir = crate::config_dir().context("no $HOME")?.join("server");
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    let meta = std::fs::symlink_metadata(&dir)?;
    // Safe: `getuid` cannot fail and touches nothing.
    let me = unsafe { libc::getuid() };
    anyhow::ensure!(
        meta.is_dir() && meta.uid() == me,
        "{} is not a directory you own",
        dir.display()
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    let path = dir.join(format!("{name}.sock"));
    if let Ok(old) = std::fs::symlink_metadata(&path) {
        anyhow::ensure!(
            old.file_type().is_socket(),
            "{} is in the way and is not a socket",
            path.display()
        );
        anyhow::ensure!(
            UnixStream::connect(&path).is_err(),
            "another editor is already listening on {}; give this one its own name with (server-start \"NAME\")",
            path.display()
        );
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path).with_context(|| format!("bind {}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok((listener, path))
}

/// The accept loop, on its own thread for the life of one server. Each
/// connection gets a writer thread fed by [`Peer::out`] and a reader thread
/// that queues its lines and wakes the main loop through `zemacs_core::wake`.
fn accept(listener: UnixListener, stop: Arc<AtomicBool>, tx: Sender<Incoming>) {
    for stream in listener.incoming() {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let Ok(stream) = stream else {
            // Out of descriptors, most likely; back off rather than spin.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let (Ok(reader), Ok(mut writer)) = (stream.try_clone(), stream.try_clone()) else {
            continue;
        };
        let id = NEXT_PEER.fetch_add(1, Ordering::Relaxed);
        let (out, lines) = crossbeam_channel::unbounded::<String>();
        if tx.send(Incoming::Joined(id, Peer { out, stream })).is_err() {
            break;
        }
        zemacs_core::wake();
        // Ends when the peer is dropped from `Control::peers`, which drops the
        // only sender.
        let _ = std::thread::Builder::new()
            .name(format!("zemacs-peer-{id}-out"))
            .spawn(move || {
                for line in lines {
                    if writer.write_all(line.as_bytes()).is_err() {
                        break;
                    }
                }
            });
        let tx = tx.clone();
        let _ = std::thread::Builder::new()
            .name(format!("zemacs-peer-{id}-in"))
            .spawn(move || {
                for line in BufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    if tx.send(Incoming::Line(id, line)).is_err() {
                        break;
                    }
                    zemacs_core::wake();
                }
                let _ = tx.send(Incoming::Left(id));
                zemacs_core::wake();
            });
    }
}

/// How many entries were pushed onto `now` since it looked like `seen`.
///
/// Not `now.len() - seen.len()`, and the difference is the whole function:
/// [`Editor::messages`] drops its oldest once it is full, so in any session
/// long enough to matter the length stops moving while the contents keep
/// scrolling — and a watermark that is an index into it silently stops
/// reporting anything at all.
///
/// So: a push shifts the vector left by one once it is full, which means `seen`
/// and `now` overlap by `len(now) - k` entries for the true `k`, and the
/// smallest `k` whose overlap matches is that `k`. Repeated identical messages
/// are why this compares the whole overlap rather than looking for the last
/// entry it remembers.
fn appended(seen: &[String], now: &[String]) -> usize {
    let (s, n) = (seen.len(), now.len());
    // `k == n` always matches, with an empty overlap, so there is always an
    // answer — that one being "everything here is new", which is right for the
    // first call and for a gap too big to bridge.
    (n.saturating_sub(s)..=n)
        .find(|&k| seen[s - (n - k)..] == now[..n - k])
        .unwrap_or(n)
}

/// The tabs of the focused frame as `state` reports them: what each says, whether it
/// is the current one or has something unsaved, and `[x, y, w, h]` of it and of the
/// cross on it.
fn tabs(app: &App, editor: &Editor) -> Vec<Value> {
    let frame = editor.frame();
    let Some(r) = app.renderers.get(editor.focus_frame) else { return Vec::new() };
    let tabs = editor.tabs(frame);
    r.tab_places()
        .into_iter()
        .filter_map(|(buffer, at, close)| {
            let t = tabs.iter().find(|t| t.buffer == buffer)?;
            let current = editor.buffer.id == buffer;
            Some(json!({
                "label": t.label, "detail": t.detail, "current": current, "unsaved": t.unsaved,
                "at": [at.x, at.y, at.w, at.h], "close": [close.x, close.y, close.w, close.h],
            }))
        })
        .collect()
}

/// The windows on screen in the focused frame, in the order they are drawn: a
/// later one is over an earlier. `y` is where the text starts, so a floating
/// one's title bar is the row of pixels above it.
fn panes(editor: &Editor) -> Vec<Value> {
    let frame = editor.frame();
    let name = |id| {
        let w = frame.window(id)?;
        editor.buffer_by_id(w.buffer).map(|b| b.name())
    };
    frame
        .panes(frame.area)
        .iter()
        .map(|p| {
            json!({
                "window": p.window, "buffer": name(p.window), "floating": frame.is_floating(p.window),
                "x": p.rect.x, "y": p.rect.y, "w": p.rect.w, "h": p.rect.h,
            })
        })
        .collect()
}

/// The visible panes as text: what is on screen, for a reader with no screen.
///
/// Built from `Editor` alone rather than from the renderer, and that is the
/// point of it — this has to work when a screenshot cannot, which is every case
/// where the interesting question is "what does the editor think it is showing"
/// rather than "what did the GPU do". It is also the cheap one: an agent will
/// ask for this after every keystroke.
///
/// ponytail: no wrapping and no truncation, so a line longer than the pane
/// reads as one row here and several on screen. Feeding it `wrap_cols` would
/// fix that, and would also mean reimplementing the renderer's line breaking a
/// second time, differently.
///
/// ponytail: a *line* window, not a row one. Folded lines are skipped, and a
/// line carrying a tall image claims rows here that it does not print, so a
/// pane with either shows fewer lines than it has room for. The honest fix is
/// the renderer's `visible_lines`, which is the function that already counts
/// rows properly — and reaching it means this taking a `Renderer`, which is the
/// dependency the whole function exists to avoid.
fn screen(editor: &mut Editor) -> String {
    use std::fmt::Write;
    // The focused pane's cursor and scroll live on the editor while it is being
    // typed into, and only reach its `Window` when the renderer asks. Parking
    // them here first is what lets every pane below be read the same way — and
    // it is the same call the loop makes before drawing, so it costs nothing.
    editor.sync_focused_window();

    let mut out = String::new();
    for (fi, frame) in editor.frames.iter().enumerate() {
        if editor.frames.len() > 1 {
            let _ = writeln!(out, "=== frame {fi}{} ===", mark(fi == editor.focus_frame));
        }
        for window in &frame.windows {
            let buf = editor.buffer_by_id(window.buffer).unwrap_or(&editor.buffer);
            let height = match window.view.viewport_lines {
                0 => ASSUMED_VIEWPORT,
                n => n,
            };
            let lines = buf.len_lines();
            let top = window.view.scroll.min(lines.saturating_sub(1));
            let bottom = (top + height).min(lines);
            let cursor = buf.text.char_to_line(window.cursor.min(buf.len_chars()));
            let _ = writeln!(
                out,
                "--- window {}{}  {}{}  lines {}-{}/{lines}  {} ---",
                window.id,
                mark(fi == editor.focus_frame && window.id == frame.current),
                buf.name(),
                if buf.modified { " [+]" } else { "" },
                top + 1,
                bottom,
                buf.major_mode,
            );
            // The dashboard is the one thing on screen with no document behind
            // it — the renderer builds it out of `Editor::dashboard` — so a
            // pane showing it would otherwise read as one blank line, which is
            // exactly the screen a client sees first.
            //
            // ponytail: the same is true of a `Scene` pane (a PDF, a figure)
            // and of the completion popup, and neither is rendered here. A
            // scene has no text to give; the popup wants the same treatment
            // `which_key` gets below, the day something needs it.
            if buf.kind == BufferKind::Dashboard {
                for row in editor.dashboard.rows() {
                    let _ = writeln!(out, "  {}", dashboard_row(&row));
                }
                continue;
            }
            // The gutter is a *decision*, not a constant: the shipped config
            // turns it off for org, prose and the tutor with
            // `set-no-gutter-modes`, and printing a number column regardless
            // made this a report of a screen nobody has. Asked through the
            // renderer's own predicate so the two cannot drift.
            let gutter = zemacs_render::gutter_on(buf, &editor.settings);
            for i in top..bottom {
                // A folded line costs no row on screen, so it costs none here.
                if buf.fold_over(i).is_some() {
                    continue;
                }
                // The same layout the renderer lays out with, overlays and all —
                // so a heading's stars read as their bullet, `[X]` as its tick,
                // an avy label as its letter, and a `display` substitution as
                // what it substitutes. Reading the rope raw was reporting the
                // file rather than the screen, which is the one thing this
                // function is for.
                let shown: String =
                    zemacs_core::rows::line_cells(buf, i, editor.settings.tab_width)
                        .iter()
                        .map(|&(c, _)| c)
                        .collect();
                let _ = match gutter {
                    true => writeln!(
                        out,
                        "{}{:>5} {}",
                        if i == cursor { '>' } else { ' ' },
                        i + 1,
                        shown.trim_end_matches('\n')
                    ),
                    false => writeln!(
                        out,
                        "{} {}",
                        if i == cursor { '>' } else { ' ' },
                        shown.trim_end_matches('\n')
                    ),
                };
            }
        }
    }
    // The echo area, which is also the prompt line when one is open — that is
    // `status_line`'s own rule, and the reason a `:` prompt shows up here
    // without this knowing anything about prompts.
    let _ = writeln!(out, "{}", editor.status_line());
    // Drawn over the frame rather than in it, so it is neither a pane nor the
    // modeline, and a client that cannot see it cannot tell why a leader key
    // appeared to do nothing.
    for row in &editor.which_key {
        let _ = writeln!(out, "which-key: {row}");
    }
    // ...and of a transient, which waits for a key in the same way. An argument
    // that is on has a `*`.
    for (title, rows) in editor.transient_panel().into_iter().flat_map(|p| p.groups) {
        let _ = writeln!(out, "transient: {title}");
        for r in rows {
            let _ = writeln!(out, "transient:  {}{} {} {}", if r.on { "*" } else { " " }, r.key, r.label, r.arg);
        }
    }
    // Same argument, one surface along: drawn over the frame, so a client that
    // cannot see it cannot otherwise tell that the pointer is being answered.
    if let Some(tip) = &editor.tooltip {
        let _ = writeln!(out, "tooltip: {}", tip.text);
    }
    out
}

/// One dashboard row, flattened. The `>` on the selected item is the only
/// thing here a client cannot get from `state`, and it is the thing `j` and `k`
/// move.
fn dashboard_row(row: &Row) -> String {
    match row {
        Row::Tagline(text) | Row::Banner(text) | Row::Footer(text) => text.clone(),
        Row::Heading(text) => (*text).to_string(),
        Row::Blank => String::new(),
        Row::Item {
            key,
            label,
            hint,
            selected,
            ..
        } => format!(
            "{} {key}  {label}  {hint}",
            if *selected { '>' } else { ' ' }
        ),
    }
}

fn mark(on: bool) -> &'static str {
    if on {
        " *"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::appended;

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// The one piece of arithmetic in here that the integration test cannot
    /// reach: getting to the capped regime would mean driving five hundred
    /// messages through a real editor.
    #[test]
    fn appended_survives_the_message_cap() {
        // Below the cap: the vector only grows.
        assert_eq!(appended(&strs(&["a", "b"]), &strs(&["a", "b", "c"])), 1);
        assert_eq!(appended(&strs(&["a", "b"]), &strs(&["a", "b"])), 0);
        // First look: everything is new.
        assert_eq!(appended(&[], &strs(&["a", "b"])), 2);

        // At the cap the length stops moving, which is exactly where a
        // watermark that is an index would go silent for the rest of the
        // session.
        assert_eq!(appended(&strs(&["a", "b", "c"]), &strs(&["b", "c", "d"])), 1);
        assert_eq!(appended(&strs(&["a", "b", "c"]), &strs(&["c", "d", "e"])), 2);
        // Repeats are why the whole overlap is compared rather than the last
        // entry looked up: "x" three times running must count as three.
        assert_eq!(appended(&strs(&["x", "x", "x"]), &strs(&["x", "x", "x"])), 0);
        assert_eq!(appended(&strs(&["a", "x", "x"]), &strs(&["x", "x", "x"])), 1);
        // Straddling the cap: one push filled it and the rest evicted.
        assert_eq!(appended(&strs(&["a", "b"]), &strs(&["c", "d", "e"])), 3);
    }
}
