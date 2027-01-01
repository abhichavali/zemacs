//! The debugger's Lisp half, against a child that stands in for `dap_bridge.py`.
//!
//! What is pinned is what you would notice. A breakpoint stays on its line while
//! you edit around it, through having the line retyped and the file reformatted,
//! and goes when the line is deleted. What is started is what is on disk, saved
//! first. A stop lights its line up in the right file, opened if it was not, with
//! the keyboard left where it was. The panel is a page: what `RET' is on opens a
//! value or goes to a frame, a button with nothing to do cannot be pressed, and a
//! breakpoint turned off is kept and not stopped at. How a session ended, or that it
//! never began and why, is said there. The console takes output above the line being typed without disturbing it.
//! Nothing a program says is read as Lisp.
//!
//! The real adapters, and that nothing is left running, are
//! `scripts/test_debugger.py`'s, which needs no editor.
//!
//! Needs `python3` on PATH (standard library only).
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Buffer, Editor, EditorCommand, HlKind, Shared};
use zemacs_gui::{Node, Run, Scene};

const PATIENCE: Duration = Duration::from_secs(20);

/// The stand-in. It writes down what it is asked, answers as the bridge does, and
/// says what the last request makes a program do.
const CHILD: &str = r##"#!/usr/bin/env python3
import json, os, sys
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(sys.argv[1]))
from dap_bridge import frame, receive
here = os.path.dirname(os.path.abspath(__file__))
def say(**m):
    sys.stdout.buffer.write(frame(dict(m, jsonrpc="2.0"))); sys.stdout.buffer.flush()
def tell(method, **p): say(method=method, params=p)
def row(name, value, path, **k): return dict(k, name=name, value=value, type="", path=path)
def view(file, line, opened=()):
    kids = [row("0", "7", "Locals\x1fxs\x1f0", more=False)]
    xs = row("xs", "[7]", "Locals\x1fxs", more=True)
    if "Locals\x1fxs" in opened: xs.update(open=True, children=kids)
    return dict(frames=[dict(id=1, name="here", path=file, line=line),
                        dict(id=2, name="caller", path=here + "/prog.py", line=4)],
                frame=0, thread=1, threads=[dict(id=1, name="main")], watches=[],
                scopes=[row("Locals", "", "Locals", more=True, open=True, children=[
                    xs, row("trap", "#.(setf *trapped* t)", "Locals\x1ftrap", more=False, changed=True)])])
def stop(file, line, **k):
    v = view(file, line)
    tell("stopped", **dict(dict(reason="breakpoint", text="", frames=v["frames"], frame=0), **k))
    tell("view", **v)
while (m := receive(sys.stdin.buffer)) is not None:
    p, method, result = m.get("params") or {}, m["method"], True
    if method == "start": p["on_disk"] = open(p["file"]).read()
    with open(here + "/log", "a") as f: f.write(json.dumps([method, p], sort_keys=True) + "\n")
    if method == "view": result = dict(view(here + "/prog.py", 3, p["open"]), frame=p.get("frame", 0))
    if method == "evaluate": result = dict(value="#.(setf *trapped* t)", type="", inside=[])
    say(id=m["id"], result=result)
    if method == "start":
        tell("breakpoint", path=p["file"], line=3, ok=True, at=3, text="")
        tell("output", kind="stdout", text="half a ")
        stop(p["file"], 3)
    if method == "resume" and p["how"] == "stepIn": stop(here + "/other.py", 2, reason="step")
    if method == "resume" and p["how"] == "next":
        tell("output", kind="stdout", text="line\nnext\n")
        stop(here + "/other.py", 3, reason="exception", text="ValueError: no")
    if method == "resume" and p["how"] == "continue" or method == "stop":
        tell("ended", code=0, text=""); break
"##;

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!("timed out waiting for {what}; status={:?} last={seen:#?}", ed.status);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The application's duties to the image: mode hooks, the child's messages, and the
/// commands it performs of those this mode is made of. A file opens and is saved
/// here a moment after it is asked for, as it does there.
fn pump(shared: Shared, lisp: Arc<zemacs_lisp::Lisp>, rx: crossbeam_channel::Receiver<EditorCommand>) {
    std::thread::spawn(move || loop {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                EditorCommand::OpenFile(path) => {
                    let text = std::fs::read_to_string(&path).unwrap();
                    shared.lock().unwrap().load(&text, Some(path), Some("python".into()));
                    lisp.eval("(buffer-switch-hook)".into());
                }
                EditorCommand::SaveFile(None) => {
                    let mut ed = shared.lock().unwrap();
                    std::fs::write(ed.buffer.path.as_ref().unwrap(), ed.buffer.text.to_string()).unwrap();
                    ed.buffer.modified = false;
                }
                EditorCommand::CallLisp(form) => lisp.eval(form),
                _ => {}
            }
        }
        let hooks = std::mem::take(&mut shared.lock().unwrap().pending_hooks);
        for hook in hooks {
            lisp.eval(format!(
                "(let ((h (find-symbol {:?} :zemacs))) (when (and h (fboundp h)) (funcall h)))",
                hook.to_uppercase()
            ));
        }
        while let Some((conn, event)) = zemacs_rpc::poll() {
            let (kind, form) = match event {
                zemacs_rpc::Event::Message(v) => (":message", zemacs_rpc::lisp::to_lisp(&v)),
                zemacs_rpc::Event::Protocol(e) => (":error", zemacs_rpc::lisp::string(&e)),
                zemacs_rpc::Event::Exited(e) => (":exit", zemacs_rpc::lisp::string(&e)),
            };
            lisp.eval(format!(
                "(let ((h (find-symbol \"%RPC-EVENT\" :zemacs))) \
                   (when (and h (fboundp h)) (funcall h {conn} {kind} '{form})))"
            ));
        }
        std::thread::sleep(Duration::from_millis(2));
    });
}

fn root(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(file))
        .unwrap_or_else(|e| panic!("{file} must exist: {e}"))
        .display()
        .to_string()
}

/// The marks beside the lines of the file called NAME: (line from 1, mark).
fn marks(b: &Buffer) -> Vec<(usize, String)> {
    let mut out: Vec<_> = (b.overlays().iter())
        .filter_map(|o| Some((b.text.char_to_line(o.start) + 1, o.gutter.clone()?)))
        .collect();
    out.sort();
    out
}

fn named<'a>(ed: &'a Editor, name: &str) -> Option<&'a Buffer> {
    ed.buffers().find(|b| b.name() == name)
}

fn text(ed: &Editor, name: &str) -> String {
    named(ed, name).map_or(String::new(), |b| b.text.to_string())
}

/// The panel's words, a `|` after each box of them.
fn panel(ed: &Editor) -> String {
    let scene = named(ed, "*debug*").and_then(|b| b.scene.as_ref());
    scene.and_then(|s| Some(words(s, s.root()?))).unwrap_or_default()
}

fn words(scene: &Scene, id: usize) -> String {
    match scene.node(id) {
        Some(Node::Block(b)) => b.children.iter().map(|&c| words(scene, c)).collect(),
        Some(Node::Text { runs, .. }) => {
            let of = |r: &Run| match r {
                Run::Text { text, .. } => text.clone(),
                _ => String::new(),
            };
            let said: String = runs.iter().map(of).collect();
            if said.is_empty() { said } else { said + "|" }
        }
        _ => String::new(),
    }
}

/// The item of the panel whose words start like this, which `j` and `k` go to.
fn item(ed: &Editor, starts: &str) -> Option<usize> {
    let scene = named(ed, "*debug*")?.scene.as_ref()?;
    (0..scene.count()).find(|&n| words(scene, scene.item(n).unwrap().0).starts_with(starts))
}

/// Whether the button that says this when it is pointed at can be pressed.
fn can(ed: &Editor, help: &str) -> Option<bool> {
    let scene = named(ed, "*debug*")?.scene.as_ref()?;
    (0..scene.len()).find_map(|id| match scene.node(id)? {
        Node::Block(b) if b.help.as_deref() == Some(help) => Some(b.tag.is_some()),
        _ => None,
    })
}

/// Where the program is said to be: the line lit up, and only one is.
fn lit(ed: &Editor) -> Option<(PathBuf, usize)> {
    let mut all = ed.buffers().flat_map(|b| {
        (b.overlays().iter())
            .filter(|o| o.line_background == Some(HlKind::Region))
            .map(|o| (b.path.clone().unwrap(), b.text.char_to_line(o.start) + 1))
    });
    let one = all.next();
    assert_eq!(all.next(), None, "two lines are lit");
    one
}

#[test]
fn a_breakpoint_follows_its_line_and_a_stop_shows_where_it_is() {
    let dir = std::env::temp_dir().join(format!("zemacs_debug-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("debugpy/bin")).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (prog, other) = (dir.join("prog.py"), dir.join("other.py"));
    std::fs::write(&prog, "a = 1\nif a:\n    b = 2\nprint(a)\n").unwrap();
    std::fs::write(&other, "def f():\n    x = 1\n    return x\n").unwrap();
    std::fs::write(dir.join("debugpy/bin/python"), "").unwrap();
    std::fs::write(dir.join("child"), CHILD).unwrap();
    std::fs::set_permissions(dir.join("child"), std::fs::Permissions::from_mode(0o755)).unwrap();

    let init = dir.join("init.lisp");
    let mut forms = format!("(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n", root("runtime"));
    for file in ["library.lisp", "gui.lisp", "rpc.lisp", "lsp.lisp", "modes/which-key.lisp",
                 "modes/org-modern.lisp", "modes/math-code.lisp", "modes/ide.lisp", "modes/debug.lisp"] {
        forms += &format!("(load {:?} :verbose nil :print nil)\n", root(&format!("runtime/{file}")));
    }
    forms += &format!(
        "(clrhash *lsp-servers*)\n(defvar *trapped* nil)\n\
         (setf *debug-bridge-python* \"{0}/child\" *debug-debugpy* \"{0}/debugpy\")\n\
         (message \"debug test init loaded\")\n",
        dir.display()
    );
    std::fs::write(&init, forms).unwrap();

    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init));
    pump(shared.clone(), lisp.clone(), rx);
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "debug test init loaded").then_some(())
    });
    let log = || std::fs::read_to_string(dir.join("log")).unwrap_or_default();
    let asked = |what: &str, holding: &str| {
        let deadline = Instant::now() + PATIENCE;
        while !log().lines().any(|l| l.starts_with(&format!("[\"{what}\"")) && l.contains(holding)) {
            assert!(Instant::now() < deadline, "never asked to {what} with {holding}:\n{}", log());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // An edit of the live buffer, and what the application does after one.
    let edit = |start: usize, end: usize, new: &str| {
        let mut ed = shared.lock().unwrap();
        let (id, version) = (ed.buffer.id, ed.buffer.change_count());
        assert!(ed.replace_buffer_range(id, version, start, end, new));
        drop(ed);
        lisp.eval("(after-change-hook)".into());
        // The next edit comes after it, as anything typed does.
        while !lisp.settled() {
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let typed = |new: &str| {
        let end = shared.lock().unwrap().buffer.len_chars();
        edit(end, end, new);
    };
    let marked = |what: &str, want: &[(usize, &str)]| {
        wait(&shared, what, |ed| {
            let got = marks(named(ed, "prog.py")?);
            (got.iter().map(|(l, m)| (*l, m.as_str())).collect::<Vec<_>>() == want).then_some(())
        })
    };

    // --- breakpoints --------------------------------------------------------
    lisp.eval(format!("(find-file {:?})", prog.display().to_string()));
    wait(&shared, "the file", |ed| (ed.buffer.path.as_ref() == Some(&prog)).then_some(()));
    lisp.eval("(progn (goto-line 3) (debug-breakpoint))".into());
    marked("a breakpoint", &[(3, "●")]);
    {
        let ed = shared.lock().unwrap();
        let o = ed.buffer.overlays().iter().find(|o| o.gutter.is_some()).unwrap();
        assert_eq!((o.gutter_face, o.face), (Some(HlKind::Error), None), "the mark is red and the text is not");
    }
    // Lines above, the line retyped as `cc' does it, a newline typed before its text.
    edit(0, 0, "# one\n# two\n");
    marked("the mark two lines down", &[(5, "●")]);
    let line = |n: usize| {
        let ed = shared.lock().unwrap();
        (ed.buffer.line_start(n - 1), ed.buffer.line_end(n - 1))
    };
    let (start, end) = line(5);
    edit(start, end, "    b = 3");
    marked("the mark on the line retyped", &[(5, "●")]);
    edit(start + 4, start + 4, "\n    ");
    marked("the mark with its text", &[(6, "●")]);
    // A formatter's edit takes the overlay and the text both, and puts the text back.
    let n = shared.lock().unwrap().buffer.len_chars();
    edit(0, n, "a = 1\nif a:\n    b = 3\nprint(a)\n");
    marked("the mark after reformatting", &[(3, "●")]);
    // Deleted with its line, and set again.
    let (start, end) = line(3);
    edit(start, end + 1, "");
    marked("no mark, the line being gone", &[]);
    edit(start, start, "    b = 4\n");
    lisp.eval("(progn (goto-line 3) (debug-breakpoint))".into());
    marked("the mark set again", &[(3, "●")]);

    // --- a stop -------------------------------------------------------------
    lisp.eval("(debug-start)".into());
    // Saved before it was started, and not merely by the time the test looks.
    asked("start", "b = 4\\nprint(a)");
    asked("start", "\"lines\": [{\"condition\": null, \"line\": 3, \"log\": null}]");
    wait(&shared, "the stop", |ed| (lit(ed)? == (prog.clone(), 3)).then_some(()));
    wait(&shared, "the panel", |ed| panel(ed).contains("trap").then_some(()));
    {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.path.as_ref(), Some(&prog), "the keyboard stays in the code");
        assert_eq!(ed.frame().windows.len(), 3, "the code, the panel and the console");
        assert_eq!(ed.status, "At a breakpoint — here, line 3");
        let said = panel(&ed);
        assert!(said.starts_with("At a breakpoint|here  ·  prog.py, line 3|"), "{said}");
        assert!(said.contains("|Call stack (2)|▶|here|prog.py:3|caller|prog.py:4|"), "{said}");
        assert!(said.contains("|Variables|Locals|xs|=|[7]|trap|=|#.(setf *trapped* t)|"), "{said}");
        assert!(said.contains("|Breakpoints (1)|[x]|●|b = 4|prog.py:3|"), "{said}");
        assert_eq!(can(&ed, "Run this line, and stop at the next"), Some(true));
        let console = text(&ed, "*debug-console*");
        assert!(console.ends_with("half a \n❯ "), "{console}");
    }

    // A value opens where the keyboard is, in the panel, and stays open after.
    let on_panel = |starts: &str, command: &str| {
        let n = item(&shared.lock().unwrap(), starts).unwrap_or_else(|| panic!("{starts} is not on the panel"));
        lisp.eval(format!(
            "(progn (set-evil-state \"normal\") (select-window (first (find \"*debug*\" (window-list) \
             :key #'second :test #'string=))) (scene-select {n}) ({command}))"
        ));
    };
    lisp.eval("(debug-console)".into());
    on_panel("xs|", "debug-panel-open");
    asked("view", "Locals\\u001fxs");
    wait(&shared, "the value opened", |ed| panel(ed).contains("|xs|=|[7]|0|=|7|trap|").then_some(()));
    {
        let ed = shared.lock().unwrap();
        let on = ed.buffer.scene.as_ref().and_then(|s| s.selected);
        assert_eq!((on, on.is_some()), (item(&ed, "xs|"), true), "the keyboard is on what was opened");
    }

    // --- into a file that is not open, from the panel --------------------------
    lisp.eval("(debug-into)".into());
    asked("resume", "stepIn");
    wait(&shared, "the other file, lit", |ed| (lit(ed)? == (other.clone(), 2)).then_some(()));
    wait(&shared, "nothing said of the stop before", |ed| (!ed.status.contains("line 3")).then_some(()));
    wait(&shared, "the panel to have the keyboard back", |ed| (ed.buffer.name() == "*debug*").then_some(()));
    marked("the breakpoint, still there", &[(3, "●")]);

    // --- the console -----------------------------------------------------------
    // The newline typed is what sends a line, and output that comes while the next
    // one is being typed goes above it.
    lisp.eval("(debug-console)".into());
    wait(&shared, "the console", |ed| (ed.buffer.name() == "*debug-console*").then_some(()));
    typed("xs[0]\n");
    asked("evaluate", "\"console\": true, \"expression\": \"xs[0]\"");
    wait(&shared, "the answer", |ed| {
        text(ed, "*debug-console*").ends_with("half a \n❯ xs[0]\n#.(setf *trapped* t)\n❯ ").then_some(())
    });
    typed("dra");
    lisp.eval("(debug-over)".into());
    wait(&shared, "the exception", |ed| (lit(ed)? == (other.clone(), 3)).then_some(()));
    typed("ft");
    wait(&shared, "what was printed, above what is being typed", |ed| {
        text(ed, "*debug-console*").ends_with("line\nnext\nValueError: no\n❯ draft").then_some(())
    });
    wait(&shared, "the panel to say so", |ed| {
        panel(ed).starts_with("Stopped by an exception|here  ·  other.py, line 3|ValueError: no|").then_some(())
    });

    // --- a caller, from the panel: `RET' on it goes there ----------------------
    on_panel("caller|", "debug-panel-open");
    asked("view", "\"frame\": 1");
    wait(&shared, "the caller, lit and under the cursor", |ed| {
        (lit(ed)? == (prog.clone(), 4) && ed.buffer.path.as_ref() == Some(&prog)
            && ed.buffer.cursor_line_col().0 == 3).then_some(())
    });

    // --- the end --------------------------------------------------------------
    lisp.eval("(debug-continue)".into());
    wait(&shared, "the end", |ed| panel(ed).starts_with("Ended, exit code 0|prog.py|").then_some(()));
    assert_eq!(can(&shared.lock().unwrap(), "Run this line, and stop at the next"), Some(false));
    assert_eq!(can(&shared.lock().unwrap(), "Start"), Some(true));
    assert_eq!(lit(&shared.lock().unwrap()), None);
    marked("the breakpoint, for next time", &[(3, "●")]);

    // --- a breakpoint that is off ---------------------------------------------
    // Kept, in the margin and on the panel, and the next run is not told of it.
    on_panel("[x]|●|b = 4|", "debug-panel-switch");
    wait(&shared, "the mark, in no colour of its own", |ed| {
        let o = named(ed, "prog.py")?.overlays().iter().find(|o| o.gutter.is_some())?;
        (o.gutter_face == Some(HlKind::Comment)).then_some(())
    });
    lisp.eval("(debug-start)".into());
    asked("start", "\"lines\": []");
    lisp.eval("(debug-breakpoint-off)".into());

    // --- one that never starts -------------------------------------------------
    lisp.eval("(debug-stop)".into());
    wait(&shared, "the end of that", |ed| panel(ed).starts_with("Ended").then_some(()));
    lisp.eval(format!("(progn (setf *debug-bridge-python* \"{}/nothing\") (debug-restart))", dir.display()));
    wait(&shared, "why it did not start", |ed| panel(ed).starts_with("It could not start|prog.py|").then_some(()));

    // --- without debugpy -------------------------------------------------------
    // Asked as ever, and the panel has a button for it.
    lisp.eval(format!(
        "(progn (setf *debug-debugpy* \"{}/none\") (select-window (%db-code-window)) (setf *db-last* nil) (debug-start))",
        dir.display()
    ));
    wait(&shared, "the question", |ed| {
        ed.prompt.is_some().then_some(())?;
        panel(ed).contains("|Python needs debugpy to be debugged|").then_some(())
    });
    lisp.eval("(message (format nil \"trapped ~a\" *trapped*))".into());
    wait(&shared, "an answer", |ed| {
        ed.messages.iter().find(|m| m.starts_with("trapped ")).map(|m| assert_eq!(m, "trapped NIL"))
    });
    let _ = std::fs::remove_dir_all(&dir);
}
