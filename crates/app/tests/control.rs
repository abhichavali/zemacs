//! `--control`, end to end: the binary, the real `init.lisp`, a pipe.
//!
//! Deliberately the whole process rather than a unit test of the op table.
//! Everything this mode is for lives in the seams — that the image loads before
//! `ready` is announced, that a Lisp value comes back as a `message` event and
//! not as a return, that stdout carries protocol frames and nothing else — and
//! a test that called the op function directly would check none of them. It is
//! also the check that fails if anyone puts a `println!` on the startup path.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

/// Booting ECL and loading the shipped config takes a second or two on a warm
/// machine and rather longer on a cold CI box.
const PATIENCE: Duration = Duration::from_secs(60);

/// The editor under test, killed on drop so a failed assertion cannot leave a
/// headless editor running.
struct Zemacs {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for Zemacs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Zemacs {
    fn start() -> Zemacs {
        Self::launch(Command::new(env!("CARGO_BIN_EXE_zemacs")))
    }

    /// With a home directory of its own unless `command` has one: an editor opens
    /// and saves files, and remembers them, and yours should not hear of these.
    fn launch(mut command: Command) -> Zemacs {
        if !command.get_envs().any(|(name, _)| name == "HOME") {
            let home = std::env::temp_dir().join(format!("zhome-{}", std::process::id()));
            std::fs::create_dir_all(&home).expect("a scratch home");
            command.env("HOME", &home);
        }
        command.env_remove("XDG_DATA_HOME");
        let mut child = command
            .arg("--control")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Inherited, so that a failure shows the editor's own complaint —
            // which is the whole point of stderr being where everything that is
            // not protocol goes.
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the zemacs binary is built by `cargo test`");
        let stdin = child.stdin.take().expect("piped");
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        Zemacs {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").expect("the editor is still reading stdin");
        self.stdin.flush().expect("flush");
    }

    /// Read frames until `f` answers. Every frame is JSON, and a frame that is
    /// not is the failure this mode exists to make impossible.
    fn until<T>(&mut self, what: &str, f: impl FnMut(&serde_json::Value) -> Option<T>) -> T {
        until(&mut self.stdout, what, f)
    }
}

/// Read frames off `from` until `f` answers — stdout, or an attached socket.
fn until<T>(from: &mut impl BufRead, what: &str, mut f: impl FnMut(&serde_json::Value) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        let mut line = String::new();
        let n = from.read_line(&mut line).expect("read a frame");
        assert!(n > 0, "the editor hung up while waiting for {what}");
        let frame: serde_json::Value = serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("the stream carried something that is not a frame: {line:?} ({e})"));
        if let Some(v) = f(&frame) {
            return v;
        }
    }
}

#[test]
fn control_mode_answers_over_a_pipe() {
    let mut z = Zemacs::start();

    // Nothing may be sent before this. `ready` is the promise that `init.lisp`
    // has finished loading, and a client that jumps the gun gets whichever
    // half of its config happened to be up.
    let init = z.until("ready", |f| {
        (f["event"] == "ready").then(|| f["init"].as_str().unwrap_or_default().to_string())
    });
    assert!(init.ends_with("init.lisp"), "ready named {init:?} as the init file");

    // The round trip the whole mode is for: a form goes in, and its effect
    // comes back out as an event rather than as a reply.
    z.send(r#"{"id":1,"op":"eval","form":"(message \"pong\")"}"#);
    z.until("the eval reply", |f| (f["id"] == 1).then_some(()));
    z.until("pong as an event", |f| {
        (f["event"] == "message" && f["text"] == "pong").then_some(())
    });

    // And the same fact, from the log rather than from the stream — because a
    // client that connected late, or that missed an event, has to be able to
    // ask.
    z.send(r#"{"id":2,"op":"messages","since":0}"#);
    let logged = z.until("the messages reply", |f| {
        (f["id"] == 2).then(|| f["result"]["messages"].as_array().cloned().unwrap_or_default())
    });
    assert!(
        logged.iter().any(|m| m == "pong"),
        "`pong` is not in the message log: {logged:?}"
    );

    z.send(r#"{"id":3,"op":"quit"}"#);
    z.until("the exit event", |f| (f["event"] == "exit").then_some(()));
    let status = z.child.wait().expect("wait");
    assert!(status.success(), "the editor exited {status}");
}

/// org's structure editing, in the real editor with a real buffer.
///
/// Here rather than in `crates/lisp/tests/org_lists.rs` because that harness
/// gets a bare `Editor` — its live buffer is the generated dashboard, which
/// refuses every edit — so it can only exercise the *pure* readers. What the
/// commands do to a buffer needs a buffer, and this mode is how you get one.
///
/// The two claims that no amount of testing the readers would have caught:
///
///   - A headline's checkbox and its TODO keyword are one state. Ticking the
///     box moves the keyword and cycling the keyword moves the box, so the two
///     can never be seen disagreeing.
///   - **Point stays where it was.** `replace-region` sets the cursor to the
///     start of what it replaced, and recounting a statistics cookie rewrites
///     an *ancestor's* line — so before this was guarded, `C-c C-c` on a
///     checkbox left the cursor up on the parent heading and the next key you
///     pressed edited that. Nothing in the resulting text records it.
#[test]
fn org_structure_edits_an_outline() {
    let dir = std::env::temp_dir().join(format!("zemacs_org_structure-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let path = dir.join("plan.org");
    std::fs::write(&path, "* Release [/]\n** TODO [ ] docs\n** [ ] ship\n").expect("write");

    let mut z = Zemacs::start();
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, args: &str| {
        id += 1;
        z.send(&format!(r#"{{"id":{id},"op":"{op}"{args}}}"#));
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };

    /// Wait for the buffer to read as WANT, then assert it.
    ///
    /// `keys` answers as soon as the keystrokes are *fed*. The org commands they
    /// trigger — the TODO cycle, the checkbox, the cookie recount — run on the
    /// Lisp thread and land a queue turn later, so reading `text` on the very
    /// next request reads the buffer before the command has touched it. That is
    /// the same asynchrony the `find-file` below already waits out, and for the
    /// same reason it is waited out the same way: paced at 20ms rather than
    /// spun, so the poll does not compete with the work it is waiting for.
    ///
    /// Asserting straight after the press passed alone and failed about one run
    /// in four under a loaded parallel suite, reporting the *untouched* fixture
    /// — which is the signature of this race rather than of a wrong command.
    macro_rules! text_becomes {
        ($want:expr) => {{
            let want = serde_json::json!($want);
            let deadline = Instant::now() + PATIENCE;
            loop {
                let got = req(&mut z, "text", "")["text"].clone();
                if got == want {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "the buffer never became {want}; it is {got}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }};
    }

    /// Wait for a command that ends in insert mode to have got there.
    ///
    /// The mode is the Lisp thread's to change and the keys do not wait for it:
    /// `t e s t s` sent on the heels of `M-<ret>` was read in *normal* mode one
    /// run in four on a busy machine, where `t e` is a motion and `s` deletes.
    macro_rules! typing {
        () => {{
            let deadline = Instant::now() + PATIENCE;
            while req(&mut z, "state", "")["mode"] != "INSERT" {
                assert!(Instant::now() < deadline, "the new heading never took the keyboard");
                std::thread::sleep(Duration::from_millis(5));
            }
        }};
    }

    req(
        &mut z,
        "eval",
        &format!(r#","form":"(find-file \"{}\")""#, path.display()),
    );
    // `eval` is asynchronous, so the file is open when the editor says it is.
    //
    // Paced rather than spun. Unpaced, this sends `state` as fast as the pipe
    // will carry it and competes with the very work it is waiting for — which
    // is how it came to time out twice under a loaded parallel run while
    // passing every time on its own. A poll that starves its subject is a test
    // that reports load as a failure.
    let deadline = Instant::now() + PATIENCE;
    while req(&mut z, "state", "")["major_mode"] != "org-mode" {
        assert!(Instant::now() < deadline, "the org file never opened");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Onto `** TODO [ ] docs`, into the middle of the word so a cursor that
    // moves is a cursor that shows up below.
    req(&mut z, "keys", r#","keys":"<esc> g g j w w""#);
    let before = req(&mut z, "state", "");
    let (line, col) = (before["line"].clone(), before["col"].clone());
    assert_eq!(line, 2, "the fixture puts the cursor on the second line");

    // Tick it: the box and the keyword move together, and the parent counts.
    req(&mut z, "keys", r#","keys":"C-c C-c""#);
    text_becomes!("* Release [1/2]\n** DONE [X] docs\n** [ ] ship\n");
    // Where the cursor *ends up*, read once the command is done. Read straight
    // after the keys, this caught it mid-command — at the end of a line the
    // command had just rewritten, before it put the cursor back — whenever the
    // image got to the command quickly; and when it did not, it read the cursor
    // before anything had moved it and proved nothing.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let after = req(&mut z, "state", "");
        let at = (after["line"].clone(), after["col"].clone());
        if at == (line.clone(), col.clone()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "C-c C-c moved the cursor to {at:?}; the cookie pass rewrites the parent's line"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // ...and back, through the *other* name for the same state. `C-c C-t` off
    // DONE is the end of the cycle, so the keyword goes and the box clears.
    req(&mut z, "keys", r#","keys":"C-c C-t""#);
    text_becomes!("* Release [0/2]\n** [ ] docs\n** [ ] ship\n");

    // A sibling of a task is a task, with an empty box and no keyword.
    req(&mut z, "keys", r#","keys":"<esc> M-<ret>""#);
    typing!();
    req(&mut z, "keys", r#","keys":"t e s t s <esc>""#);
    text_becomes!("* Release [0/3]\n** [ ] docs\n** [ ] tests\n** [ ] ship\n");

    // `M-S-<ret>` is the same key with a state on it: the box comes across
    // empty and the keyword comes from `%org-heading-with`, so the two cannot
    // arrive disagreeing — and the new box makes the parent's cookie wrong,
    // which is why the command recounts before you have typed anything.
    req(&mut z, "keys", r#","keys":"<esc> g g j M-S-<ret>""#);
    typing!();
    req(&mut z, "keys", r#","keys":"a p i <esc>""#);
    text_becomes!("* Release [0/4]\n** [ ] docs\n** TODO [ ] api\n** [ ] tests\n** [ ] ship\n");

    // `M-S-<left>`/`M-S-<right>` take the descendants with them, which is the
    // whole of what `M-<left>`/`M-<right>` deliberately do not do. Four lines
    // rewritten in one press, bottom-up — a top-down pass would aim its second
    // edit at offsets its first had already moved.
    req(&mut z, "keys", r#","keys":"<esc> g g""#);
    let before = req(&mut z, "state", "");
    req(&mut z, "keys", r#","keys":"M-S-<right>""#);
    text_becomes!("** Release [0/4]\n*** [ ] docs\n*** TODO [ ] api\n*** [ ] tests\n*** [ ] ship\n");
    // The demote is Lisp: the rewrite lands, then point is put back, and those
    // are two writes a `state` can fall between. So wait for point to settle as
    // `text_becomes!` waits for the text, and assert on where it settled.
    let want_col = before["col"].as_i64().unwrap() + 1;
    let deadline = Instant::now() + PATIENCE;
    let after = loop {
        let now = req(&mut z, "state", "");
        if now["col"].as_i64() == Some(want_col) || Instant::now() >= deadline {
            break now;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // The same *character*, which is one column further along: a star goes in at
    // the front of the line, so everything after it moves, and that is what
    // Emacs does too — `org-demote` inserts and every position past the insert
    // shifts with it. This used to assert the same *column*, which is the same
    // thing only until you are typing: point kept column 1 and landed back on
    // the second star instead of the space it was on, so `M-<right>' in the
    // middle of a heading put the next letter inside the last word.
    assert_eq!(after["line"], before["line"], "the demote changed the line");
    assert_eq!(
        after["col"].as_i64().unwrap(),
        before["col"].as_i64().unwrap() + 1,
        "the character under point did not survive the demote",
    );

    // ...and back, by the same delta for every heading — a descendant that
    // moved further than its root would have flattened the shape.
    req(&mut z, "keys", r#","keys":"M-S-<left>""#);
    let restored = "* Release [0/4]\n** [ ] docs\n** TODO [ ] api\n** [ ] tests\n** [ ] ship\n";
    text_becomes!(restored);
    // Level 1 is the floor, and hitting it is a no-op rather than a `*`-less
    // line that org would stop reading as a heading at all.
    req(&mut z, "keys", r#","keys":"M-S-<left>""#);
    assert_eq!(req(&mut z, "text", "")["text"], restored);

    z.send(&format!(r#"{{"id":{},"op":"quit"}}"#, id + 1));
    z.until("the exit event", |f| (f["event"] == "exit").then_some(()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file rewritten underneath a buffer you had edited, and the way to take it.
///
/// Here rather than in a unit test because the whole feature is the app's: the
/// sweep that notices, the guard that refuses, the prompt that asks and the read
/// that lands are four different layers, and the bug this closes lives in the
/// seam between the first two. `global-auto-revert-mode` deliberately never
/// clobbers a modified buffer — so an agent editing the file you are sitting in
/// says so once, on a status line, and the edit does not appear. That is correct
/// and it is not enough; `revert-buffer` is the other half.
#[test]
fn revert_buffer_takes_a_file_that_changed_under_an_edited_buffer() {
    let dir = std::env::temp_dir().join(format!("zemacs_revert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let path = dir.join("notes.txt");
    std::fs::write(&path, "one\n").expect("write");

    let mut z = Zemacs::start();
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, args: &str| {
        id += 1;
        z.send(&format!(r#"{{"id":{id},"op":"{op}"{args}}}"#));
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };

    req(
        &mut z,
        "eval",
        &format!(r#","form":"(find-file \"{}\")""#, path.display()),
    );
    let deadline = Instant::now() + PATIENCE;
    while req(&mut z, "state", "")["path"] == serde_json::Value::Null {
        assert!(Instant::now() < deadline, "the file never opened");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Edit it, so the buffer is modified — which is the whole case. An
    // unmodified buffer is taken by the sweep without anyone asking, and there
    // would be nothing here to fix.
    req(&mut z, "keys", r#","keys":"<esc> i x <esc>""#);
    let deadline = Instant::now() + PATIENCE;
    while req(&mut z, "state", "")["modified"] != serde_json::json!(true) {
        assert!(Instant::now() < deadline, "the buffer never went modified");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Now something else rewrites the file: an agent, a formatter, a checkout.
    std::fs::write(&path, "written by somebody else\n").expect("rewrite");

    // The sweep notices within 250ms and *refuses*, saying so exactly once.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let msgs = req(&mut z, "messages", "")["messages"].to_string();
        if msgs.contains("not reverted") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the sweep never reported the external change: {msgs}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // ...and the buffer still holds what was typed, which is the property that
    // must not regress: this guard is the reason unsaved work survives an agent.
    assert_eq!(req(&mut z, "text", "")["text"], serde_json::json!("xone\n"));

    // `M-x revert-buffer` asks before discarding it, because that text has never
    // been written down anywhere.
    req(&mut z, "action", r#","name":"revert-buffer""#);
    let deadline = Instant::now() + PATIENCE;
    loop {
        // The `screen` op and not `state`: a prompt is drawn on the echo line,
        // which is `status_line()`'s job, while `state.status` is the raw
        // status underneath it.
        let screen = req(&mut z, "screen", "")["screen"].to_string();
        if screen.contains("reread from disk anyway?") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "revert-buffer never asked: {screen}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Anything that is not `yes` is no — so `yes`, spelled out.
    req(&mut z, "keys", r#","keys":"y e s <ret>""#);
    let deadline = Instant::now() + PATIENCE;
    loop {
        let got = req(&mut z, "text", "")["text"].clone();
        if got == serde_json::json!("written by somebody else\n") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the buffer never took the file; it is {got}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    z.send(&format!(r#"{{"id":{},"op":"quit"}}"#, id + 1));
    z.until("the exit event", |f| (f["event"] == "exit").then_some(()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Hovering a diagnostic's mark, in the real editor with a real pointer.
///
/// Here rather than in `crates/lisp/tests/` for `which_key.rs`'s reason, which
/// bites harder in this feature than in any other: a chain is not tested by
/// testing links, and **half of this chain is arithmetic between a font and a
/// rectangle**. A headless `Editor` has no renderer, so it has no gutter width,
/// no row height and no pane — which is to say a test up there could assert that
/// the message reaches the overlay and could not assert a single thing about
/// hovering it. The links:
///
///   1. a diagnostic arrives and `%lsp-draw-diagnostics` hangs a mark on the
///      line, now carrying `help-echo` — the message travelling *on the overlay*
///      rather than being looked up when asked;
///   2. the property survives the trip through `shim.c` and `%do` and lands on
///      `Overlay::help_echo`, which nothing draws;
///   3. a pixel resolves to that gutter row — the renderer's own arithmetic,
///      through `gutter_row` and `click_target`;
///   4. `Editor::help_echo_at` finds the overlay from the *line* rather than the
///      character, which is what makes the answer agree with where the mark is;
///   5. and the box is retired exactly: by leaving the mark sideways, by leaving
///      it vertically, and by a keystroke — the failure mode this feature has.
///
/// Driven through the **seam** rather than through a language server: setting
/// `*lsp-diagnostics*` and calling `*lsp-diagnostics-functions*` is byte for byte
/// what `%lsp-publish-diagnostics` does with a server's reply, and it is the
/// documented extension point. `pylsp` proves the socket in a way this cannot and
/// is not installed everywhere. A `.rs` file, deliberately: no server is
/// registered for `rust-mode`, so nothing can race the injected diagnostics — and
/// `rust-mode` is not in `set-no-gutter-modes`, so there is a gutter to point at.
#[test]
fn hovering_a_diagnostic_mark_shows_what_is_wrong() {
    const MESSAGE: &str = "error: expected `;`, found `}` [probe]";

    let dir = std::env::temp_dir().join(format!("zemacs_hover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let path = dir.join("hover.rs");
    std::fs::write(&path, "fn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\n").expect("write");

    let mut z = Zemacs::start();
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, args: &str| {
        id += 1;
        z.send(&format!(r#"{{"id":{id},"op":"{op}"{args}}}"#));
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };

    let file = path.display().to_string();
    req(&mut z, "eval", &format!(r#","form":"(find-file \"{file}\")""#));
    let deadline = Instant::now() + PATIENCE;
    while req(&mut z, "state", "")["path"] != serde_json::json!(file) {
        assert!(Instant::now() < deadline, "the file never opened");
        std::thread::sleep(Duration::from_millis(20));
    }

    // The seam, exactly as a server's reply reaches it. Line 2, which is neither
    // the first row nor the last — a mark on the first line would pass against a
    // hit test that had lost track of the pane's top inset.
    //
    // Escaped by `serde_json` rather than by hand: the form has quotes and
    // backticks in it and lands inside a JSON string, and a hand-escaped one
    // simply produces `bad JSON` and a reply this test then waits sixty seconds
    // for.
    let inject = format!(
        r#"(progn (setf (gethash "{file}" *lsp-diagnostics*)
                        (list (list 2 0 1 "expected `;`, found `}}`" "probe")))
                  (dolist (f *lsp-diagnostics-functions*) (funcall f "{file}"))
                  (message "marks drawn"))"#
    );
    req(
        &mut z,
        "eval",
        &format!(r#","form":{}"#, serde_json::Value::from(inject)),
    );
    z.until("the marks", |f| {
        (f["event"] == "message" && f["text"] == "marks drawn").then_some(())
    });

    // Down the gutter, a pixel at a time, in the *real* window this build laid
    // out — no font metric is hard-coded here, because hard-coding one would be
    // asserting the arithmetic under test against itself.
    let mut rows: Vec<(i64, Option<String>)> = Vec::new();
    for y in (0..300).step_by(2) {
        let r = req(&mut z, "mouse", &format!(r#","x":4,"y":{y}"#));
        rows.push((
            r["line"].as_i64().unwrap_or(0),
            r["tooltip"].as_str().map(str::to_owned),
        ));
    }
    // Every row of line 2's gutter says what is wrong...
    let on_two: Vec<_> = rows.iter().filter(|(l, _)| *l == 2).collect();
    assert!(!on_two.is_empty(), "the sweep never crossed line 2: {rows:?}");
    assert!(
        on_two.iter().all(|(_, t)| t.as_deref() == Some(MESSAGE)),
        "a row of the marked line's gutter said nothing: {on_two:?}",
    );
    // ...and no other row says anything at all. This is the assertion that the
    // whole-line lookup has not become a whole-*buffer* one.
    assert!(
        rows.iter().filter(|(l, _)| *l != 2).all(|(_, t)| t.is_none()),
        "an unmarked line's gutter answered: {rows:?}",
    );

    let y = rows
        .iter()
        .position(|(l, t)| *l == 2 && t.is_some())
        .expect("a marked row") as i32
        * 2;
    // Sideways off the mark, onto the code the mark is about. The gutter is the
    // hit test, so the box goes — see the note in `TODO.org` about hovering the
    // offending *span*, which is a different overlay and is not built.
    let off = req(&mut z, "mouse", &format!(r#","x":600,"y":{y}"#));
    assert!(off["tooltip"].is_null(), "the box survived leaving the gutter: {off}");
    let back = req(&mut z, "mouse", &format!(r#","x":4,"y":{y}"#));
    assert_eq!(back["tooltip"], serde_json::json!(MESSAGE), "the box did not come back");

    // A keystroke takes it down, and it is `handle_key` that does — the pointer
    // has not moved, so nothing on the mouse's path could have noticed.
    req(&mut z, "keys", r#","keys":"j""#);
    let screen = req(&mut z, "screen", "")["screen"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        !screen.contains("tooltip:"),
        "a keystroke left the hover box up:\n{screen}",
    );
    // ...and the *same pixel* brings it back, which is the half of the cache in
    // `App::hover` that is easy to leave out: the cheap answer has not changed,
    // so only noticing that the box went takes it seriously.
    let again = req(&mut z, "mouse", &format!(r#","x":4,"y":{y}"#));
    assert_eq!(
        again["tooltip"],
        serde_json::json!(MESSAGE),
        "re-hovering the same pixel after a keystroke showed nothing",
    );

    z.send(&format!(r#"{{"id":{},"op":"quit"}}"#, id + 1));
    z.until("the exit event", |f| (f["event"] == "exit").then_some(()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `find-file` on a directory lists it and leaves the buffer it was typed from
/// alone. It used to write the directory into that buffer's path for dired to
/// find, which renamed `notes.txt` after the directory — so it could no longer
/// be switched to by name, and its next save went to the directory.
#[test]
fn opening_a_directory_leaves_the_file_you_were_in_alone() {
    let dir = std::env::temp_dir().join(format!("zemacs_open_dir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).expect("a scratch directory");
    let path = dir.join("notes.txt");
    std::fs::write(&path, "one\n").expect("write");

    let mut z = Zemacs::start();
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, args: &str| {
        id += 1;
        z.send(&format!(r#"{{"id":{id},"op":"{op}"{args}}}"#));
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };
    let mut visit = |z: &mut Zemacs, form: String, suffix: &str| {
        req(z, "eval", &format!(r#","form":"{}""#, form.replace('"', "\\\"")));
        let deadline = Instant::now() + PATIENCE;
        loop {
            let path = req(z, "state", "")["path"].as_str().unwrap_or_default().to_string();
            if path.ends_with(suffix) {
                return;
            }
            assert!(Instant::now() < deadline, "after {form} the live buffer is {path:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    visit(&mut z, format!(r#"(find-file "{}")"#, path.display()), "notes.txt");
    visit(&mut z, format!(r#"(find-file "{}")"#, dir.join("sub").display()), "/sub");
    visit(&mut z, r#"(switch-to-buffer "notes.txt")"#.into(), "notes.txt");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A key that moves the view slides the picture there: the model is already at
/// the end, the drawn offset only shrinks, and then the loop has nothing left to
/// do. A second of slide where the default is a tenth, so that a loaded machine
/// still sees the middle of it.
#[test]
fn a_view_a_key_moved_is_drawn_sliding_there_and_photographed_at_rest() {
    let dir = std::env::temp_dir().join(format!("zemacs_slide-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let path = dir.join("long.txt");
    std::fs::write(&path, (1..=500).map(|n| format!("line {n}\n")).collect::<String>()).expect("write");

    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command.env("ZEMACS_INIT", concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/init.lisp"));
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, mut args: serde_json::Value| {
        id += 1;
        (args["id"], args["op"]) = (id.into(), op.into());
        z.send(&args.to_string());
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };
    let none = || serde_json::json!({});
    let form = format!("(progn (set-scroll-animation 1000) (find-file {:?}))", path.display().to_string());
    req(&mut z, "eval_value", serde_json::json!({"form": form}));
    let deadline = Instant::now() + PATIENCE;
    while !req(&mut z, "state", none())["path"].as_str().unwrap_or_default().ends_with("long.txt") {
        assert!(Instant::now() < deadline, "the file never opened");
        std::thread::sleep(Duration::from_millis(20));
    }

    // The file's mode hooks are still to run, and one that changes the width of
    // the text ends a slide. The image takes one form at a time, so an answer
    // means they have been, and the second that what they asked for has landed.
    for _ in 0..2 {
        req(&mut z, "eval_value", serde_json::json!({"form": "1"}));
    }

    // Drawn once before the key: a buffer nobody has seen yet has nowhere to
    // slide from, and a screenshot is the one frame that waits for no one.
    let shot = dir.join("shot.png").display().to_string();
    req(&mut z, "screenshot", serde_json::json!({"path": shot}));

    req(&mut z, "keys", serde_json::json!({"keys": "C-d"}));
    let mut slides = Vec::new();
    loop {
        let state = req(&mut z, "state", none());
        assert!(state["top"][0].as_u64().unwrap() > 5, "the model does not wait: {}", state["top"]);
        match state["slide"].as_i64().unwrap() {
            0 if slides.is_empty() => {} // the key's frame is not drawn yet
            0 => break,
            px => slides.push(px),
        }
        assert!(Instant::now() < deadline, "it never came to rest");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(slides.len() > 5, "drawn on the way, not just at the end: {slides:?}");
    assert!(slides.windows(2).all(|w| w[0] >= w[1]), "one direction: {slides:?}");

    // A picture finishes the slide, unless asked not to.
    req(&mut z, "keys", serde_json::json!({"keys": "C-d"}));
    req(&mut z, "screenshot", serde_json::json!({"path": shot, "settle": false}));
    assert_ne!(req(&mut z, "state", none())["slide"], 0);
    req(&mut z, "screenshot", serde_json::json!({"path": shot}));
    assert_eq!(req(&mut z, "state", none())["slide"], 0);

    // The wheel's pixels are the model's own and are never slid as well.
    req(&mut z, "wheel", serde_json::json!({"y": 1.0}));
    let was = req(&mut z, "state", none())["top"].clone();
    loop {
        let state = req(&mut z, "state", none());
        assert_eq!(state["slide"], 0);
        if state["top"] != was {
            break;
        }
        assert!(Instant::now() < deadline, "the wheel moved nothing");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The scroll bar under a hand, on a file and on a page. Where the thumb goes is
/// `scroll_bar.rs`'s arithmetic; what only the real editor has is that a press at
/// the edge of a window is the bar's and not the text's, and that both kinds of
/// view end up where the hand took them.
#[test]
fn the_scroll_bar_takes_a_file_and_a_page_where_the_hand_does() {
    let dir = std::env::temp_dir().join(format!("zemacs_bar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let path = dir.join("long.txt");
    std::fs::write(&path, (1..=500).map(|n| format!("line {n}\n")).collect::<String>()).expect("write");
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command.env("ZEMACS_INIT", concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/init.lisp"));
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, mut args: serde_json::Value| {
        id += 1;
        (args["id"], args["op"]) = (id.into(), op.into());
        z.send(&args.to_string());
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };
    let none = || serde_json::json!({});
    req(&mut z, "eval_value", serde_json::json!({"form": format!("(find-file {:?})", path.display().to_string())}));
    let deadline = Instant::now() + PATIENCE;
    while !req(&mut z, "state", none())["path"].as_str().unwrap_or_default().ends_with("long.txt") {
        assert!(Instant::now() < deadline, "the file never opened");
        std::thread::sleep(Duration::from_millis(20));
    }
    // A picture is a frame drawn, and a frame is what knows where the bar is.
    let shot = serde_json::json!({"path": dir.join("shot.png").display().to_string()});
    req(&mut z, "screenshot", shot.clone());
    let state = req(&mut z, "state", none());
    let at = ["x", "y", "w", "h"].map(|k| state["panes"][0][k].as_i64().unwrap());
    let (edge, top, foot) = (at[0] + at[2] - 4, at[1] + 6, at[1] + at[3]);
    let first = |state: &serde_json::Value| state["top"][0].as_i64().unwrap();
    let held = serde_json::json!({"hold": true});
    let mut drag = |z: &mut Zemacs, points: &[(i64, i64)], more: &serde_json::Value| {
        let mut args = serde_json::json!({"points": points});
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        req(z, "drag", args);
        req(z, "screenshot", shot.clone());
        req(z, "state", none())
    };

    // Half of the way down the window is about half of the way down the file, and
    // point is somewhere it can be seen.
    let state = drag(&mut z, &[(edge, top), (edge, foot / 4), (edge, foot / 2)], &held);
    assert!((200..300).contains(&first(&state)), "{}", state["top"]);
    assert!(state["line"].as_i64().unwrap() > first(&state), "{state}");
    assert_eq!(state["mode"], "NORMAL", "it is not a selection");
    // The hand may leave the bar, and even the window.
    let state = drag(&mut z, &[(edge, foot / 2), (20, foot + 400)], &none());
    assert!(first(&state) > 440, "{}", state["top"]);
    let state = drag(&mut z, &[(edge, foot - 90), (edge, -50)], &none());
    assert_eq!(first(&state), 0);
    // A press beside the bar is the text's, as ever.
    let line = state["line"].clone();
    let state = drag(&mut z, &[(at[0] + at[2] / 2, foot / 2)], &none());
    assert!(first(&state) == 0 && state["line"] != line, "{state}");

    // The same hand on a page, whose scroll is pixels and its own.
    let form = "(progn (create-buffer \"page\") (scene-set (apply #'block (loop for i from 1 to 200 collect (text (run (format nil \"~d\" i)))))) 1)";
    z.send(&serde_json::json!({"id": 5000, "op": "eval_value", "form": form}).to_string());
    let made = z.until("the page", |f| (f["id"] == 5000).then(|| f.clone()));
    assert_eq!(made["result"]["value"], "1", "{made}");
    let mut n = 5000;
    let mut scroll = |z: &mut Zemacs| -> i64 {
        n += 1;
        z.send(&serde_json::json!({"id": n, "op": "eval_value", "form": "(scene-scroll)"}).to_string());
        z.until("the scroll", |f| (f["id"] == n).then(|| f["result"]["value"].clone())).as_str().unwrap().parse().unwrap()
    };
    drag(&mut z, &[(at[0] + 40, 40)], &none());
    assert_eq!(scroll(&mut z), 0);
    drag(&mut z, &[(edge, top), (edge, foot / 2)], &held);
    let half = scroll(&mut z);
    assert!(half > 500, "{half}");
    drag(&mut z, &[(edge, foot + 400)], &none());
    let end = scroll(&mut z);
    // More than half of it: the top of the thumb is halfway down, and the thumb is a
    // good part of the track.
    assert!((end / 2..end * 3 / 4).contains(&half), "{half} and then {end}");

    // And on a page of things, the first of which are three times as high as the
    // last: the ends of the track are the ends of the page all the same.
    let form = "(progn (set-scroll-past-end nil) (create-buffer \"things\")
        (%draw-page (first (%query \"buffer-text-info\" 0 0))
          (loop for i from 1 to 200 collect
            (list (list i :tall (if (< i 100) 300 100)) (list (format nil \"thing ~d\" i) :ui 100))) t))";
    z.send(&serde_json::json!({"id": 6000, "op": "eval_value", "form": form}).to_string());
    z.until("the things", |f| (f["id"] == 6000).then_some(()));
    drag(&mut z, &[(at[0] + 40, 40)], &none());
    let place = |state: &serde_json::Value| (first(state), state["top"][1].as_i64().unwrap());
    let state = drag(&mut z, &[(edge, top), (edge, foot / 2)], &held);
    assert!((60..140).contains(&first(&state)), "{}", state["top"]);
    let end = place(&drag(&mut z, &[(edge, foot + 400)], &none()));
    z.send(&serde_json::json!({"id": 6001, "op": "keys", "keys": "g g G"}).to_string());
    z.until("the keys", |f| (f["id"] == 6001).then_some(()));
    assert_eq!(place(&drag(&mut z, &[], &none())), end, "as far down as G goes");
    // Taken hold of and let go it stays where it is, and goes back to the top.
    let state = drag(&mut z, &[(edge, foot - 60)], &none());
    assert_eq!(place(&state), end);
    let state = drag(&mut z, &[(edge, foot - 60), (edge, -50)], &none());
    assert_eq!(place(&state), (0, 0));

    // And on a page with a head that stays. The bar is only as long as what scrolls,
    // so a press at the edge beside the head is the head's; and with a wide margin
    // round every text, what is clicked is still what is under the pointer.
    let mut n = 6000;
    let mut ask = |z: &mut Zemacs, form: &str| -> String {
        n += 1;
        z.send(&serde_json::json!({"id": n, "op": "eval_value", "form": form}).to_string());
        z.until("an answer", |f| (f["id"] == n).then(|| f["result"]["value"].clone())).as_str().unwrap_or("an error").into()
    };
    let form = "(progn (set-page-margin 60) (defvar *row* -1) (create-buffer \"list\")
        (scene-set (ui-page :header (ui-bar (ui-heading \"Head\"))
          (ui-list (scene-table (loop for i from 0 below 300 collect (list (format nil \"~d\" i))))
                   (list (list :fill (cell 0))) :tag (lambda (row) (setf *row* row))))) 1)";
    assert_eq!(ask(&mut z, form), "1");
    drag(&mut z, &[(edge, top)], &none());
    assert_eq!(ask(&mut z, "(scene-scroll)"), "0", "the head has no bar");
    drag(&mut z, &[(edge, foot / 3), (edge, foot + 400)], &none());
    assert!(ask(&mut z, "(scene-scroll)").parse::<i64>().unwrap() > 1000);
    drag(&mut z, &[(at[0] + at[2] / 2, foot - 120)], &none());
    let deadline = Instant::now() + PATIENCE;
    let row = loop {
        match ask(&mut z, "*row*").parse::<i64>().unwrap() {
            -1 => assert!(Instant::now() < deadline, "the click named no row"),
            row => break row,
        }
    };
    assert!((285..300).contains(&row), "{row}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A window by its modeline, from the press to every way it can end. The arithmetic
/// is `frame/moving.rs`'s; what only the real editor has is the events in their
/// order, the renderer's idea of where a modeline is, and the key that is meant for
/// the hand and not for the buffer.
#[test]
fn a_pane_is_dragged_out_called_off_docked_and_closed() {
    let home = std::env::temp_dir().join(format!("zdrag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a scratch home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command
        .env("HOME", &home)
        .env("ZEMACS_INIT", concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/init.lisp"));
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, mut args: serde_json::Value| {
        id += 1;
        (args["id"], args["op"]) = (id.into(), op.into());
        z.send(&args.to_string());
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };
    let form = "(progn (create-buffer \"one\") (insert \"text\") (split-window-right) (create-buffer \"two\") (insert \"text\") (message \"\"))";
    req(&mut z, "eval_value", serde_json::json!({"form": form}));
    // As (buffer, floating, x, y, w, h), once a frame has been drawn of them.
    type Pane = (String, bool, [i64; 4]);
    let mut panes = |z: &mut Zemacs| -> Vec<Pane> {
        let state = req(z, "state", serde_json::json!({}));
        let all = state["panes"].as_array().expect("panes").iter();
        all.map(|p| {
            let at = ["x", "y", "w", "h"].map(|k| p[k].as_i64().unwrap());
            (p["buffer"].as_str().unwrap().into(), p["floating"] == true, at)
        })
        .collect()
    };
    let was = panes(&mut z);
    assert_eq!(was.len(), 2);
    let [x, up, w, h] = was[1].2;
    assert!(up > 20 && was[0].2[1] == up, "under the strip of tabs: {was:?}");
    let mut n = 1000;
    let mut drag = |z: &mut Zemacs, points: &[(i64, i64)], more: serde_json::Value| {
        n += 1;
        let mut args = serde_json::json!({"id": n, "op": "drag", "points": points});
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        z.send(&args.to_string());
        z.until("the drag", |f| (f["id"] == n).then_some(()));
    };
    let (none, hold) = (serde_json::json!({}), serde_json::json!({"hold": true}));
    let bar = (x + w / 2, up + h - 10);

    // A click there, with a hand that is not quite still. The middle of the strip
    // is clear: on the message it would be a click that opens the log.
    drag(&mut z, &[bar, (bar.0 + 3, bar.1 - 2)], none.clone());
    assert_eq!(panes(&mut z), was);

    // Torn out, with the button still down; Escape, and the keys before it are
    // not the buffer's.
    drag(&mut z, &[bar, (bar.0 - 50, bar.1 - 50), (bar.0 - 100, bar.1 - 200)], hold.clone());
    let torn = panes(&mut z);
    assert_eq!((torn[0].0.as_str(), torn[0].2[2]), ("one", x + w), "what is left has the room");
    assert_eq!((torn[1].0.as_str(), torn[1].1), ("two", true));
    z.send(r#"{"id":1,"op":"keys","keys":"x d d <esc>"}"#);
    z.until("the keys", |f| (f["id"] == 1).then_some(()));
    assert_eq!(panes(&mut z), was);
    drag(&mut z, &[(5, 5)], none.clone());
    assert_eq!(panes(&mut z), was, "the button coming up later is nobody's");
    z.send(r#"{"id":2,"op":"text","buffer":"two"}"#);
    let text = z.until("the text", |f| (f["id"] == 2).then(|| f["result"]["text"].clone()));
    assert_eq!(text, "text");

    // Along the top edge, which the pointer overshoots into the tabs, then into the
    // other pane with the key down.
    drag(&mut z, &[bar, (bar.0, 200), (bar.0, 0)], none.clone());
    let top = panes(&mut z);
    assert_eq!((top[0].0.as_str(), &top[0].2[..3]), ("two", &[0, up, x + w][..]), "{top:?}");
    let bar = (w, up + top[0].2[3] - 10);
    drag(&mut z, &[bar, (w, up + 300), (20, up + h / 2)], serde_json::json!({"alt": true}));
    let left = panes(&mut z);
    assert_eq!((left[0].0.as_str(), left[0].2), ("two", [0, up, was[0].2[2], h]), "{left:?}");

    // Let go in the open it floats, and its last button closes it.
    drag(&mut z, &[(100, up + h - 10), (200, up + h - 100), (300, up + h - 200)], none.clone());
    let float = panes(&mut z)[1].clone();
    assert!(float.1, "{float:?}");
    let [x, y, w, _] = float.2;
    drag(&mut z, &[(x + 40, y - 12)], serde_json::json!({"clicks": 2}));
    assert_eq!(panes(&mut z).len(), 1, "all of the frame");
    drag(&mut z, &[(x + 40, up + 12)], serde_json::json!({"clicks": 2}));
    assert_eq!(panes(&mut z)[1], float);
    drag(&mut z, &[(x + w - 10, y - 12), (x, y + 50)], none.clone());
    assert_eq!(panes(&mut z).len(), 2, "let go of somewhere else");
    drag(&mut z, &[(x + w - 10, y - 12)], none);
    assert_eq!(panes(&mut z).len(), 1);
    let _ = std::fs::remove_dir_all(&home);
}

/// The dashboard's rows are where they are drawn, and nowhere else: the pointer finds
/// the one row there is somewhere down the middle of the window, a click on it does
/// what it is for, and a click beside it does nothing.
#[test]
fn a_click_on_a_dashboard_row_does_what_the_row_is_for() {
    // A home of its own, so that no other test's files are its recent ones.
    let home = std::env::temp_dir().join(format!("zdash-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a scratch home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command.env("HOME", &home);
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));
    z.send(
        r#"{"id":1,"op":"eval","form":"(progn (defun say-it () (message \"picked\")) (clear-dashboard-items) (dashboard-item #\\x \"Say it\" \"say-it\") (message \"one row\"))"}"#,
    );
    z.until("the menu", |f| (f["event"] == "message" && f["text"] == "one row").then_some(()));
    // A picture is a frame drawn, and rows are where the last frame drew them.
    let shot = home.join("shot.png");
    z.send(&format!(r#"{{"id":2,"op":"screenshot","path":{:?}}}"#, shot.display().to_string()));
    let (w, h) = z.until("a frame", |f| {
        (f["id"] == 2).then(|| {
            let bytes = std::fs::read(&shot).expect("the picture it said it took");
            let at = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()) as i64;
            (at(16), at(20))
        })
    });

    // Whether a click at `y`, down the middle, picks the row. What a row is for is
    // done on Lisp's thread, so it is over when a form sent after it has been run.
    let click = |z: &mut Zemacs, y: i64| {
        z.send(&format!(r#"{{"id":10,"op":"drag","points":[[{},{y}]]}}"#, w / 2));
        z.send(&format!(r#"{{"id":11,"op":"eval","form":"(message \"clicked {y}\")"}}"#));
        let (done, mut picked) = (format!("clicked {y}"), false);
        z.until("the click", |f| {
            picked |= f["event"] == "message" && f["text"] == "picked";
            (f["event"] == "message" && f["text"] == done.as_str()).then_some(())
        });
        picked
    };
    // From the top, where there is no row.
    let y = (0..h).step_by(8).find(|&y| click(&mut z, y)).expect("a row down the middle of the window");
    assert!(y > 16, "the top of the window is not a row");

    // The same place again with a window floating over it, which is what is clicked.
    z.send(
        r#"{"id":3,"op":"eval","form":"(progn (split-window-right) (create-buffer \"over\") (%do \"float-window\" nil 0 0) (message \"afloat\"))"}"#,
    );
    z.until("the float", |f| (f["event"] == "message" && f["text"] == "afloat").then_some(()));
    z.send(&format!(r#"{{"id":4,"op":"screenshot","path":{:?}}}"#, shot.display().to_string()));
    z.until("a frame of it", |f| (f["id"] == 4).then_some(()));
    z.send(r#"{"id":5,"op":"state"}"#);
    let panes = z.until("the state", |f| (f["id"] == 5).then(|| f["result"]["panes"].clone()));
    let over = panes.as_array().expect("panes").iter().any(|p| {
        let at = |k: &str| p[k].as_i64().unwrap();
        let inside = (at("x")..at("x") + at("w")).contains(&(w / 2)) && (at("y")..at("y") + at("h")).contains(&y);
        p["floating"] == true && p["buffer"] == "over" && inside
    });
    assert!(over, "the float is not over the row, at {}, {y}: {panes}", w / 2);
    let through = click(&mut z, y);
    let _ = std::fs::remove_dir_all(&home);
    assert!(!through, "a click on the float went through it");
}

/// A part of the modeline is pressed where it is drawn, under each window and where one
/// bar at the foot of the frame is for all of them: the name says its path, the block at
/// the right end where you are, and the mode's at the left end what it is.
#[test]
fn a_part_of_the_modeline_is_pressed_where_it_is_drawn() {
    let home = std::env::temp_dir().join(format!("zstrip-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a scratch home");
    let file = home.join("notes.txt").display().to_string();
    std::fs::write(&file, "one\ntwo\n").expect("write");
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command.env("HOME", &home);
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));
    let mut id = 0;
    let mut req = |z: &mut Zemacs, op: &str, args: serde_json::Value| {
        id += 1;
        let mut line = serde_json::json!({"id": id, "op": op});
        line.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        z.send(&line.to_string());
        z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()))
    };
    let run = |form: String| serde_json::json!({"form": format!("(progn {form} (message \"done\"))")});
    req(&mut z, "eval", run(format!("(find-file {file:?})")));
    for (scope, above) in [("window", true), ("frame", false)] {
        req(&mut z, "eval", run(format!("(set-modeline-scope {scope:?})")));
        // Applied when a frame has been drawn since, and a picture is one.
        let pane = settles(|| {
            req(&mut z, "screenshot", serde_json::json!({"path": home.join("s.png").display().to_string()}));
            let state = req(&mut z, "state", serde_json::json!({}));
            let scope = req(&mut z, "eval_value", serde_json::json!({"form": "(modeline-scope)"}));
            let here = scope.to_string().contains(if above { "window" } else { "frame" });
            (here && state["path"] == file.as_str()).then(|| state["panes"][0].clone())
        });
        let at = |k: &str| pane[k].as_i64().expect(k);
        // A few pixels into the bar, which is the foot of its pane or is under it.
        let y = at("y") + at("h") + if above { -8 } else { 8 };
        let mut press = |x: i64, want: &str| {
            req(&mut z, "drag", serde_json::json!({"points": [[x, y]]}));
            // What a click is for is done on Lisp's thread.
            req(&mut z, "eval_value", serde_json::json!({"form": "1"}));
            let status = req(&mut z, "state", serde_json::json!({}))["status"].to_string();
            assert!(status.contains(want), "{scope}, a click at {x}: {status}");
        };
        press(20, "Normal state");
        press(at("x") + at("w") - 20, "line 1 of");
        // The first part after the mode's block, whatever font this machine has.
        press(130, "notes.txt");
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// What `f` answers once it answers something.
fn settles<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "it never came about");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The dashboard is set as text or as a card, and a row of it is found by the pointer
/// and opened by a click in both, and where it was before is no row once the style has
/// changed under it. There is a picture over the menu too, for what the menu is under.
#[test]
fn a_dashboard_row_is_where_it_is_drawn_in_either_style() {
    let home = std::env::temp_dir().join(format!("zdashes-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a scratch home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command.env("HOME", &home);
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));
    let said = |z: &mut Zemacs, form: &str, text: &str| {
        let form = format!("(progn {form} (message {text:?}))");
        z.send(&serde_json::json!({"id": 1, "op": "eval", "form": form}).to_string());
        z.until(text, |f| (f["event"] == "message" && f["text"] == text).then_some(()));
    };
    said(
        &mut z,
        "(load-theme \"gruvbox-dark\") (clear-dashboard-items)
         (defun say-one () (message \"one\")) (defun say-two () (message \"two\"))
         (dashboard-item #\\x \"Say one\" \"say-one\" \"SPC x x\") (dashboard-item #\\y \"Say two\" \"say-two\")",
        "two rows",
    );
    // The heights down the middle of the window where the pointer is on each row.
    let rows = |z: &mut Zemacs| -> [Vec<i64>; 2] {
        // Rows are where the last frame drew them, and a picture is a frame drawn.
        let shot = home.join("shot.png").display().to_string();
        z.send(&serde_json::json!({"id": 2, "op": "screenshot", "path": shot}).to_string());
        z.until("a frame", |f| (f["id"] == 2).then_some(()));
        let mut found = [vec![], vec![]];
        for y in (0..760).step_by(4) {
            z.send(&serde_json::json!({"id": 3, "op": "mouse", "x": 550, "y": y}).to_string());
            let over = z.until("the pointer", |f| (f["id"] == 3).then(|| f["result"]["over"]["dashboard"].clone()));
            if let Some(row) = over.as_u64() {
                found[row as usize].push(y);
            }
        }
        found
    };
    let mut before = None;
    for style in ["text", "card"] {
        said(&mut z, &format!("(set-dashboard-style {style:?})"), &format!("as a {style}"));
        let found = rows(&mut z);
        for (ys, what) in found.iter().zip(["one", "two"]) {
            let (first, last) = (ys.first().expect("a row under the pointer"), ys.last().unwrap());
            assert!(last - first > 10 && last - first < 40, "{style}: {found:?}");
            z.send(&serde_json::json!({"id": 4, "op": "drag", "points": [[550, (first + last) / 2]]}).to_string());
            z.until("what the row is for", |f| (f["event"] == "message" && f["text"] == what).then_some(()));
        }
        assert!(found[0].last() < found[1].first(), "{style}: one over the other, {found:?}");
        assert_ne!(before.replace(found.clone()), Some(found), "the two styles are not one");
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// A file by its row, from the press to every place it can be let go in the editor.
/// Nothing leaves the window here: with no `NSWindow` there is nothing for macOS to
/// drag out of, and `crates/drag/tests/drag.rs` has what it would have been given.
#[test]
fn a_file_is_dragged_off_its_row_and_let_go() {
    let home = std::env::temp_dir().join(format!("zcarry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let (dir, away) = (home.join("work"), home.join("away"));
    for d in [dir.join("sub"), away.clone()] {
        std::fs::create_dir_all(d).expect("a scratch home");
    }
    for name in ["work/a.txt", "work/b.txt", "work/c.txt", "away/in.txt", "away/too.txt"] {
        std::fs::write(home.join(name), name).unwrap();
    }
    std::fs::write(dir.join("sub/b.txt"), "the other b").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command
        .arg(&dir)
        .env("HOME", &home)
        .env("ZEMACS_INIT", concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/init.lisp"));
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let id = std::cell::Cell::new(0);
    let req = |z: &mut Zemacs, op: &str, mut args: serde_json::Value| {
        id.set(id.get() + 1);
        (args["id"], args["op"]) = (id.get().into(), op.into());
        z.send(&args.to_string());
        z.until("a reply", |f| (f["id"] == id.get()).then(|| f["result"].clone()))
    };
    let none = || serde_json::json!({});
    let page = |z: &mut Zemacs| req(z, "text", none())["text"].as_str().unwrap_or_default().to_string();
    let settles = |z: &mut Zemacs, what: &str, wanted: &dyn Fn(&str) -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !wanted(&page(z)) {
            assert!(Instant::now() < deadline, "{what}: {}", page(z));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    settles(&mut z, "the listing", &|t| t.contains("a.txt") && t.contains("›"));
    let status = |z: &mut Zemacs| req(z, "state", none())["status"].as_str().unwrap_or_default().to_string();
    let mode = |z: &mut Zemacs| req(z, "state", none())["mode"].as_str().unwrap_or_default().to_string();
    // A point on the row that says NAME.
    let row = |z: &mut Zemacs, name: &str| -> (i64, i64) {
        let line = page(z).lines().position(|l| l.contains(name)).expect(name) + 1;
        let on = |y: &i64| req(z, "mouse", serde_json::json!({"x": 110, "y": y}))["line"] == line;
        let y = (0..600).step_by(4).find(on).expect("the row is on screen");
        (110, y + 6)
    };
    let drag = |z: &mut Zemacs, points: &[(i64, i64)], more: serde_json::Value| {
        let mut args = serde_json::json!({ "points": points });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        req(z, "drag", args);
    };

    // A click, with a hand that is not quite still, and only a click: it says and
    // selects nothing. Further, and the file is in hand.
    let a = row(&mut z, "a.txt");
    let said = status(&mut z);
    drag(&mut z, &[a, (a.0 + 3, a.1 + 2)], none());
    assert_eq!((mode(&mut z), status(&mut z)), ("DIRED".into(), said));
    drag(&mut z, &[a, (a.0 + 20, a.1)], serde_json::json!({"hold": true}));
    assert_eq!((mode(&mut z), status(&mut z)), ("DIRED".into(), "dragging a.txt".into()));
    // Dropped among the files it is with, it stays.
    let (b, sub) = (row(&mut z, "b.txt"), row(&mut z, "sub"));
    drag(&mut z, &[b], none());
    assert_eq!((mode(&mut z), status(&mut z)), ("DIRED".into(), String::new()));
    assert!(dir.join("a.txt").exists());
    // Escape puts it back, and the button coming up on a directory is then nobody's.
    drag(&mut z, &[a, b], serde_json::json!({"hold": true}));
    assert_eq!(status(&mut z), "dragging a.txt");
    req(&mut z, "keys", serde_json::json!({"keys": "<esc>"}));
    assert_eq!(status(&mut z), "");
    drag(&mut z, &[sub], none());
    assert!(dir.join("a.txt").exists());
    req(&mut z, "keys", serde_json::json!({"keys": "<esc>"}));
    // On a directory it goes in, unless that is over another file.
    drag(&mut z, &[a, b, sub], none());
    assert_eq!(std::fs::read_to_string(dir.join("sub/a.txt")).unwrap(), "work/a.txt");
    settles(&mut z, "a.txt has left the page", &|t| !t.contains("a.txt"));
    let b = row(&mut z, "b.txt");
    drag(&mut z, &[b, sub], none());
    assert!(status(&mut z).contains("already exists"));
    assert_eq!(std::fs::read_to_string(dir.join("sub/b.txt")).unwrap(), "the other b");
    assert!(dir.join("b.txt").exists());
    // With ⌥ it is a copy, and the cursor that ⌥ and a click leave is not left.
    let c = row(&mut z, "c.txt");
    drag(&mut z, &[c, b, sub], serde_json::json!({"alt": true}));
    assert!(dir.join("c.txt").exists() && dir.join("sub/c.txt").exists());

    // Every marked one, from any of them.
    for name in ["b.txt", "c.txt"] {
        let at = row(&mut z, name);
        drag(&mut z, &[at], none());
        req(&mut z, "keys", serde_json::json!({"keys": "m"}));
    }
    settles(&mut z, "two marks", &|t| t.contains("2 marked"));
    let c = row(&mut z, "c.txt");
    drag(&mut z, &[c, (c.0 + 20, c.1)], serde_json::json!({"hold": true}));
    assert_eq!(status(&mut z), "dragging 2 files");
    drag(&mut z, &[c], none());

    // `..` is no file, nor is the room past the end of a name: text is selected
    // from there, as it is everywhere.
    let up = row(&mut z, "  ..");
    for from in [up, (900, c.1)] {
        drag(&mut z, &[from, (from.0 - 60, from.1 + 40)], none());
        assert_eq!(mode(&mut z), "VISUAL");
        assert!(!status(&mut z).contains("dragging"));
        req(&mut z, "keys", serde_json::json!({"keys": "<esc>"}));
    }

    // Somebody else's: into the directory they are let go on, or the one listed.
    let sub = row(&mut z, "sub");
    req(&mut z, "drop", serde_json::json!({"x": sub.0, "y": sub.1, "paths": [away.join("in.txt")]}));
    assert!(dir.join("sub/in.txt").exists());
    req(&mut z, "drop", serde_json::json!({"x": c.0, "y": c.1, "paths": [away.join("too.txt")]}));
    settles(&mut z, "too.txt is on the page", &|t| t.contains("too.txt"));

    // And two presses still open what they are on.
    drag(&mut z, &[sub], none());
    drag(&mut z, &[sub], serde_json::json!({"clicks": 2}));
    settles(&mut z, "the listing of sub", &|t| t.contains("in.txt") && !t.contains("too.txt"));
    let _ = std::fs::remove_dir_all(&home);
}

/// The mouse on a page whose lines are things. What is in the coding font would be
/// found by dividing, so the button here is set in the other one, at the right edge,
/// where only the renderer knows how far along it is.
#[test]
fn a_page_of_things_is_clicked() {
    let mut z = Zemacs::start();
    z.until("ready", |f| (f["event"] == "ready").then_some(()));
    let id = std::cell::Cell::new(0);
    let req = |z: &mut Zemacs, op: &str, mut args: serde_json::Value| {
        id.set(id.get() + 1);
        (args["id"], args["op"]) = (id.get().into(), op.into());
        z.send(&args.to_string());
        z.until("a reply", |f| (f["id"] == id.get()).then(|| f["result"].clone()))
    };
    let none = || serde_json::json!({});
    let form = r#"(progn
        (defvar *pressed* nil)
        (defun press-it () (push (line-number) *pressed*) (message (format nil "PRESSED ~s" *pressed*)))
        (create-buffer "*things*")
        (%draw-page (first (%query "buffer-text-info" 0 0))
          '(((0 :tall 200 :skip t) ("Things" :ui 160 :weight "bold"))
            ((1 :tall 150) ("  ") ("the first of them" :ui 100 :point t) ("Press" :ui 88 :shape "button" :right 2 :click "press-it"))
            ((0 :tall 60 :skip t) "--")
            ((2 :tall 150) ("  ") ("the second" :ui 100 :point t) ("Press" :ui 88 :shape "button" :right 2 :click "press-it")))
          t)
        (message "DRAWN"))"#;
    req(&mut z, "eval", serde_json::json!({ "form": form }));
    z.until("the page", |f| (f["event"] == "message" && f["text"] == "DRAWN").then_some(()));
    // Drawn once, so that there is a page to point at.
    let shot = std::env::temp_dir().join(format!("zthings-{}.png", std::process::id()));
    req(&mut z, "screenshot", serde_json::json!({ "path": shot }));
    let _ = std::fs::remove_file(&shot);
    let line = |z: &mut Zemacs| req(z, "state", none())["line"].as_i64().unwrap();
    assert_eq!(line(&mut z), 2, "a page opens on the first thing on it");

    // Every place that is something to press, row by row, as the pointer finds them.
    let mut hands: Vec<Vec<(i64, i64)>> = Vec::new();
    let mut before = false;
    for y in (0..400).step_by(6) {
        let on: Vec<(i64, i64)> = (0..2400)
            .step_by(12)
            .filter(|x| req(&mut z, "mouse", serde_json::json!({ "x": x, "y": y }))["hand"] == true)
            .map(|x| (x, y))
            .collect();
        match (on.is_empty(), before) {
            (false, false) => hands.push(on.clone()),
            (false, true) => hands.last_mut().unwrap().extend(&on),
            _ => {}
        }
        before = !on.is_empty();
    }
    assert_eq!(hands.len(), 2, "two buttons: {hands:?}");
    let second = hands[1][hands[1].len() / 2];
    assert!(second.0 > 400, "at the right edge: {second:?}");

    // One on a row is about that row, wherever the cursor was.
    req(&mut z, "drag", serde_json::json!({ "points": [second] }));
    z.until("the press", |f| (f["event"] == "message" && f["text"] == "PRESSED (4)").then_some(()));
    // A click on what is no button is a click on the thing.
    req(&mut z, "drag", serde_json::json!({ "points": [(60, hands[0][0].1)] }));
    assert_eq!(line(&mut z), 2);
    // And one between two things leaves the cursor where it is.
    let between = (hands[0].last().unwrap().1 + hands[1][0].1) / 2;
    req(&mut z, "drag", serde_json::json!({ "points": [(60, between)] }));
    assert_ne!(line(&mut z), 3);
}

/// The floating surfaces under the pointer: what a click on each does, that it does it
/// once, and that the page underneath hears nothing of it.
#[test]
fn what_floats_over_the_page_answers_the_mouse_and_the_page_does_not() {
    let home = std::env::temp_dir().join(format!("zfloat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a scratch home");
    let file = home.join("page.txt");
    std::fs::write(&file, "a line of the page\n".repeat(80)).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command
        .arg(&file)
        .env("HOME", &home)
        .env("ZEMACS_INIT", concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/init.lisp"));
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let id = std::cell::Cell::new(0);
    let req = |z: &mut Zemacs, op: &str, mut args: serde_json::Value| {
        id.set(id.get() + 1);
        (args["id"], args["op"]) = (id.get().into(), op.into());
        z.send(&args.to_string());
        z.until("a reply", |f| (f["id"] == id.get()).then(|| f["result"].clone()))
    };
    let none = || serde_json::json!({});
    let settles = |z: &mut Zemacs, what: &str, wanted: &dyn Fn(&serde_json::Value) -> bool| {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let state = req(z, "state", none());
            if wanted(&state) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}: {state}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    settles(&mut z, "the file", &|s| s["lines"].as_i64().is_some_and(|n| n >= 80));
    let (w, h) = {
        let panes = req(&mut z, "state", none())["panes"].clone();
        (panes[0]["w"].as_i64().unwrap(), panes[0]["h"].as_i64().unwrap())
    };
    // The first point that is over what is wanted.
    let find = |z: &mut Zemacs, what: &str, wanted: &dyn Fn(&serde_json::Value) -> bool| -> (i64, i64) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            for x in (1..32).map(|i| w * i / 32) {
                for y in (0..h).step_by(12) {
                    if wanted(&req(z, "mouse", serde_json::json!({"x": x, "y": y}))["over"]) {
                        return (x, y);
                    }
                }
            }
            assert!(Instant::now() < deadline, "{what} is nowhere on screen");
        }
    };
    let press = |z: &mut Zemacs, at: (i64, i64), more: serde_json::Value| {
        // A hand that is not quite still: a click and not a selection.
        let mut args = serde_json::json!({ "points": [at, (at.0 + 9, at.1 + 2)] });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        req(z, "drag", args);
    };
    let eval = |z: &mut Zemacs, form: &str| {
        req(z, "eval", serde_json::json!({ "form": form }));
    };
    let status = |s: &serde_json::Value| s["status"].as_str().unwrap_or_default().to_string();

    // The palette: the wheel moves the highlight, and a press takes the row it is on,
    // whichever is highlighted.
    let ask = "(completing-read \"Pick: \" (loop for i below 40 collect (format nil \"row-~2,'0d\" i)) \
               (lambda (s) (message (format nil \"PICKED ~a\" s))))";
    eval(&mut z, ask);
    let third = find(&mut z, "the third row", &|o| o["candidate"] == 2);
    req(&mut z, "wheel", serde_json::json!({"y": 5, "at": third}));
    req(&mut z, "keys", serde_json::json!({"keys": "<ret>"}));
    settles(&mut z, "the wheel moved the highlight", &|s| status(s) == "PICKED row-05");
    eval(&mut z, ask);
    let third = find(&mut z, "the third row", &|o| o["candidate"] == 2);
    press(&mut z, third, none());
    settles(&mut z, "a press takes its row", &|s| status(s) == "PICKED row-02" && s["mode"] == "NORMAL");

    // A key of which-key is that key: here `f` and `f` again, which is `find-file`.
    req(&mut z, "keys", serde_json::json!({"keys": "SPC"}));
    for _ in 0..2 {
        let f = find(&mut z, "f", &|o| o["keys"] == "f");
        press(&mut z, f, none());
    }
    find(&mut z, "the file finder", &|o| o["panel"] == "palette");
    req(&mut z, "keys", serde_json::json!({"keys": "<esc>"}));

    // The menu: a row that cannot be used is a miss, and one that can is its verb.
    let middle = (w / 2, h / 2);
    let right = || serde_json::json!({"button": "right"});
    let windows = |n: i64| move |s: &serde_json::Value| s["windows"] == n;
    press(&mut z, middle, right());
    let close = find(&mut z, "Close Window", &|o| o["menu"] == "Close Window");
    press(&mut z, close, none());
    settles(&mut z, "the one window is still there", &windows(1));
    let split = find(&mut z, "Split Right", &|o| o["menu"] == "Split Right");
    press(&mut z, split, none());
    settles(&mut z, "a press on Split Right splits", &windows(2));
    req(&mut z, "keys", serde_json::json!({"keys": "C-w c"}));
    settles(&mut z, "one window again", &windows(1));

    // The notice goes when its cross is pressed.
    eval(&mut z, "(notice-show \"Something was done.\" \"Done\")");
    let cross = find(&mut z, "the notice's cross", &|o| o["notice"] == "close");
    press(&mut z, cross, none());
    assert_eq!(req(&mut z, "mouse", serde_json::json!({"x": cross.0, "y": cross.1}))["over"], serde_json::Value::Null);

    // The page was under every one of those.
    let state = req(&mut z, "state", none());
    assert_eq!((&state["line"], &state["mode"], &state["modified"]), (&1.into(), &"NORMAL".into(), &false.into()));

    // And with a page of widgets under it, whose own presses are done when the button
    // comes up: the press that takes the notice away is not one of the row's below it,
    // and the next at the same place is.
    let form = "(progn (create-buffer \"page\") (message \"nothing pressed\")
        (scene-set (ui-page :width :fill
          (ui-list (scene-table (loop for i below 300 collect (list (format nil \"~d\" i))))
                   (list (list :fill (cell 0))) :tag (lambda (row) (message (format nil \"ROW ~d\" row))))))
        (notice-show \"Something was done.\" \"Done\"))";
    eval(&mut z, form);
    let cross = find(&mut z, "the notice over the page", &|o| o["notice"] == "close");
    press(&mut z, cross, none());
    assert_eq!(req(&mut z, "mouse", serde_json::json!({"x": cross.0, "y": cross.1}))["over"], serde_json::Value::Null);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(status(&req(&mut z, "state", none())), "nothing pressed");
    press(&mut z, cross, none());
    settles(&mut z, "the row that was under it", &|s| status(s).starts_with("ROW "));
    let _ = std::fs::remove_dir_all(&home);
}

/// `zemacs .` lists the directory the shell was in and `zemacs new.txt` starts a
/// file that is not there yet — both as absolute paths, so neither depends on
/// where the process stands later. Each used to leave you on the dashboard with
/// an error in the status line.
#[test]
fn a_directory_or_a_new_file_named_on_the_command_line_opens() {
    let dir = std::env::temp_dir().join(format!("zemacs_cli_arg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    // Resolved, because the child's working directory is: the temporary
    // directory is behind a symlink on macOS, and `getcwd` answers the far end.
    let dir = dir.canonicalize().expect("it was just made");
    let want = |name: &str| dir.join(name).to_string_lossy().into_owned();

    for (arg, path) in [(".", want("")), ("new.txt", want("new.txt"))] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
        command.current_dir(&dir).arg(arg);
        let mut z = Zemacs::launch(command);
        z.until("ready", |f| (f["event"] == "ready").then_some(()));
        let deadline = Instant::now() + PATIENCE;
        let mut id = 0;
        loop {
            id += 1;
            z.send(&format!(r#"{{"id":{id},"op":"state"}}"#));
            let state = z.until("a reply", |f| (f["id"] == id).then(|| f["result"].clone()));
            let live = state["path"].as_str().unwrap_or_default();
            if Path::new(live) == Path::new(&path) {
                break;
            }
            assert!(Instant::now() < deadline, "`zemacs {arg}` is showing {live:?}, not {path:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert!(!dir.join("new.txt").exists(), "nothing is written until the first save");

    let _ = std::fs::remove_dir_all(&dir);
}

/// `(server-start)`: a second client attaches over the socket and speaks the
/// same protocol, `eval_value` answers with the value, and the socket is the
/// user's alone and goes away on `server-stop` and on a clean exit.
///
/// `$HOME` is a scratch directory, so the socket under test can never be — or
/// replace — the one a real editor on this machine is listening on. Short,
/// because a socket path is capped at ~104 bytes.
#[test]
fn an_attached_client_speaks_the_protocol_over_the_server_socket() {
    let home = std::env::temp_dir().join(format!("zsrv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a scratch home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command
        .env("HOME", &home)
        .env("ZEMACS_INIT", concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/init.lisp"));
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    let mut id = 0;
    let mut value = |z: &mut Zemacs, form: &str| {
        id += 1;
        let req = serde_json::json!({"id": id, "op": "eval_value", "form": form});
        z.send(&req.to_string());
        z.until("an eval_value reply", |f| (f["id"] == id).then(|| f.clone()))
    };

    // `server-start` lands a frame later, so ask until the reader says so.
    value(&mut z, "(server-start)");
    let deadline = Instant::now() + PATIENCE;
    let path = loop {
        let got = value(&mut z, "(server-socket)")["result"]["value"].as_str().unwrap_or_default().to_string();
        if got != "NIL" {
            break got.trim_matches('"').to_string();
        }
        assert!(Instant::now() < deadline, "the server never started");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(Path::new(&path), home.join(".zemacs.d/server/server.sock"));
    let mode = |p: &Path| std::fs::metadata(p).expect("stat").permissions().mode() & 0o777;
    assert_eq!(mode(Path::new(&path)), 0o600, "the socket is not the user's alone");
    assert_eq!(mode(&home.join(".zemacs.d/server")), 0o700, "its directory is traversable by others");

    let socket = UnixStream::connect(&path).expect("attach");
    socket.set_read_timeout(Some(PATIENCE)).expect("timeout");
    let mut peer = BufReader::new(socket.try_clone().expect("clone"));
    let mut out = socket;
    until(&mut peer, "ready on the socket", |f| (f["event"] == "ready").then_some(()));

    let mut n = 100;
    let mut ask = |peer: &mut BufReader<UnixStream>, out: &mut UnixStream, req: serde_json::Value| {
        n += 1;
        let mut req = req;
        req["id"] = n.into();
        writeln!(out, "{req}").expect("write to the socket");
        until(peer, "a reply on the socket", |f| (f["id"] == n).then(|| f.clone()))
    };
    let state = ask(&mut peer, &mut out, serde_json::json!({"op": "state"}));
    assert_eq!(state["ok"], true, "{state}");
    assert!(state["result"]["buffer"].is_string(), "{state}");

    // A value, printed output before it, and an error — each answered to the
    // request that asked, not to the stdio client.
    let three = ask(&mut peer, &mut out, serde_json::json!({"op": "eval_value", "form": "(+ 1 2)"}));
    assert_eq!(three["result"]["value"], "3", "{three}");
    let printed = ask(&mut peer, &mut out, serde_json::json!({"op": "eval_value", "form": "(princ \"hi\") :done"}));
    assert_eq!(printed["result"]["value"], "hi:DONE", "{printed}");
    let broken = ask(&mut peer, &mut out, serde_json::json!({"op": "eval_value", "form": "(car 1)"}));
    assert_eq!(broken["ok"], false, "{broken}");
    assert!(broken["error"].as_str().unwrap_or_default().contains("CAR"), "{broken}");

    // Events reach an attached client too.
    value(&mut z, "(message \"to everyone\")");
    until(&mut peer, "the message event on the socket", |f| {
        (f["event"] == "message" && f["text"] == "to everyone").then_some(())
    });

    // `server-stop` hangs the client up and takes the socket away.
    value(&mut z, "(server-stop)");
    let mut rest = String::new();
    while peer.read_line(&mut rest).expect("read until hang-up") > 0 {
        rest.clear();
    }
    assert!(!Path::new(&path).exists(), "server-stop left the socket behind");

    // ...and so does a clean exit, which ends in `_exit` and runs no `Drop`.
    value(&mut z, "(server-start)");
    let deadline = Instant::now() + PATIENCE;
    while !Path::new(&path).exists() {
        assert!(Instant::now() < deadline, "the server never restarted");
        std::thread::sleep(Duration::from_millis(20));
    }
    z.send(r#"{"id":999,"op":"quit"}"#);
    z.until("the exit event", |f| (f["event"] == "exit").then_some(()));
    assert!(z.child.wait().expect("wait").success());
    assert!(!Path::new(&path).exists(), "a clean exit left the socket behind");
    let _ = std::fs::remove_dir_all(&home);
}

/// `(load-new-build t)` under `--control`: the process `exec`s itself, and what
/// comes back on the same pipe is the same session.
///
/// End to end because every claim lives between two processes: the snapshot
/// the old one writes on its way out, the `ready` the new one prints on the
/// same stdout, and the restore that reads the snapshot back. The unsaved line
/// carries an emoji on purpose — the session file is the one place buffer text
/// is written outside a save, and a wrong encoding there shows up as mojibake
/// in a buffer that still claims to be the same file.
#[test]
fn load_new_build_comes_back_with_the_same_buffers_unsaved_text_and_split() {
    // Short, for the same socket-path cap as the server test; and scratch, so
    // the session file lands in a `~/.zemacs.d/restart/` nobody else uses.
    let home = std::env::temp_dir().join(format!("zlnb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a scratch home");
    let (a, b) = (home.join("a.txt"), home.join("b.txt"));
    std::fs::write(&a, "alpha\n").expect("write a");
    std::fs::write(&b, "beta\n").expect("write b");

    let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
    command
        .env("HOME", &home)
        .env("ZEMACS_INIT", concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime/init.lisp"));
    let mut z = Zemacs::launch(command);
    z.until("ready", |f| (f["event"] == "ready").then_some(()));

    /// The printed value of FORM, which must not signal.
    fn value(z: &mut Zemacs, form: &str) -> String {
        let req = serde_json::json!({"id": 7, "op": "eval_value", "form": form});
        z.send(&req.to_string());
        let reply = z.until("an eval_value reply", |f| (f["id"] == 7).then(|| f.clone()));
        assert_eq!(reply["ok"], true, "{form} failed: {reply}");
        reply["result"]["value"].as_str().unwrap_or_default().to_string()
    }
    /// `find-file` and the window commands land a frame later; ask until the
    /// reader says so, paced so the poll does not starve what it waits for.
    fn becomes(z: &mut Zemacs, form: &str, want: &str) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let got = value(z, form);
            if got == want {
                return;
            }
            assert!(Instant::now() < deadline, "{form} never became {want}; it is {got}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    becomes(&mut z, &format!("(progn (find-file {:?}) (buffer-name))", b.display().to_string()), "\"b.txt\"");
    becomes(&mut z, &format!("(progn (find-file {:?}) (buffer-name))", a.display().to_string()), "\"a.txt\"");
    value(&mut z, "(progn (goto-char (point-max)) (insert \"ünï 😀\n\"))");
    becomes(&mut z, "(buffer-modified-p)", "T");
    value(&mut z, "(split-window-right)");
    becomes(&mut z, "(length (window-list))", "2");
    // Out of the split and over all of the frame, which are two more things a
    // window can be, and the way back from both.
    value(&mut z, "(progn (%do \"float-window\" nil 0 0) (window-maximize))");
    fn panes(z: &mut Zemacs) -> serde_json::Value {
        z.send(r#"{"id":9,"op":"state"}"#);
        z.until("the state reply", |f| (f["id"] == 9).then(|| f["result"]["panes"].clone()))
    }
    let full = panes(&mut z);
    assert_eq!((full.as_array().map(Vec::len), &full[0]["floating"]), (Some(1), &true.into()), "{full}");
    let point = value(&mut z, "(point)");

    // The pid is the session file's name, and the same after: `exec` keeps it.
    let session = home.join(format!(".zemacs.d/restart/session-{}", z.child.id()));
    value(&mut z, "(load-new-build t)");
    // The client is never told the editor exited, because it did not: the next
    // thing on the pipe that matters is the new build's `ready`. An `exit`
    // before it is the exec failing and the old process leaving instead.
    z.until("the new build's ready", |f| {
        assert_ne!(f["event"], "exit", "the editor exited instead of becoming the new build");
        (f["event"] == "ready").then_some(())
    });

    // The restore runs on the new process's first turns, so the session is back
    // when the log says so rather than at `ready`.
    let deadline = Instant::now() + PATIENCE;
    loop {
        z.send(r#"{"id":8,"op":"messages","since":0}"#);
        let log = z.until("the messages reply", |f| {
            (f["id"] == 8).then(|| f["result"]["messages"].as_array().cloned().unwrap_or_default())
        });
        if log.iter().any(|m| m.as_str().is_some_and(|m| m.starts_with("new build:"))) {
            break;
        }
        assert!(Instant::now() < deadline, "the new build never said it restored: {log:?}");
        std::thread::sleep(Duration::from_millis(20));
    }

    assert_eq!(value(&mut z, "(buffer-name)"), "\"a.txt\"");
    assert_eq!(value(&mut z, "(point)"), point, "the cursor moved across the restart");
    assert_eq!(value(&mut z, "(buffer-modified-p)"), "T", "the carried edit is not marked unsaved");
    let text = value(&mut z, "(buffer-string)");
    assert!(text.contains("ünï 😀"), "the unsaved line did not come across intact: {text}");
    assert_eq!(std::fs::read_to_string(&a).expect("read a"), "alpha\n", "the restart saved a.txt");
    assert_eq!(value(&mut z, "(length (window-list))"), "2", "the split did not come back");
    // Its number may be another; its place may not.
    let place = |p: &serde_json::Value| ["buffer", "floating", "x", "y", "w", "h"].map(|k| p[k].clone());
    let back = panes(&mut z);
    assert_eq!((back.as_array().map(Vec::len), place(&back[0])), (Some(1), place(&full[0])), "{back}");
    value(&mut z, "(progn (window-maximize) (%do \"float-window\" nil 0 0))");
    let split = panes(&mut z);
    assert!(split[0]["x"] == 0 && split[1]["x"].as_i64() > Some(0) && split[1]["floating"] == false, "{split}");
    assert!(
        value(&mut z, "(buffer-names)").contains("\"b.txt\""),
        "b.txt did not come back"
    );
    assert!(!session.exists(), "the restore left its session file behind");

    // The new build leaves through the ordinary exit, like the one it replaced
    // would have: a restart that broke shutdown would hang a client here.
    z.send(r#"{"id":999,"op":"quit"}"#);
    z.until("the exit event", |f| (f["event"] == "exit").then_some(()));
    assert!(z.child.wait().expect("wait").success());
    let _ = std::fs::remove_dir_all(&home);
}
