//! `leetcode-mode`, against `scripts/fake_leetcode.py` standing in for a server.
//!
//! What is pinned is what makes it seamless. A picked problem becomes a Python
//! file with its page beside it and the cursor still in the code; a test sends
//! the buffer as it is, unsaved, and the answer lands on the page while Insert
//! goes on in the code; the line an error names is the line that is marked, and
//! the mark waits for the buffer when you are looking at another; a renamed file
//! is still known by its first lines; and a click on the site opens a problem
//! with no key pressed. Nothing the server says is read as Lisp. Signing in is a
//! click in the browser, and what you asked for goes on by itself after it. A
//! track's problem is a C file with the same keys, its statement is Markdown, and
//! the answers to its interview questions stay hidden until asked for.
//!
//! The child's own promises — the token, file names, redirects, the poll's
//! recovery — are `scripts/test_leetcode.py`'s, which needs no editor.
//!
//! Needs `python3` on PATH (standard library only).
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

struct Site(Child, u16);

impl Drop for Site {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Site {
    fn start() -> Site {
        let mut child = Command::new("python3")
            .arg(root("scripts/fake_leetcode.py"))
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3 runs the stand-in server");
        let mut port = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut port).unwrap();
        Site(child, port.trim().parse().unwrap())
    }

    /// One request to the stand-in's own controls, and all it answers.
    fn ask(&self, what: &str) -> String {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", self.1)).unwrap();
        write!(s, "{what} HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        answer
    }
}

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

/// The application's duties to the image: mode hooks, the JSON-RPC child's
/// messages, and here also `find-file` and a prompt's answer, which are commands
/// the app performs and this mode is made of.
fn pump(shared: Shared, lisp: Arc<zemacs_lisp::Lisp>, rx: crossbeam_channel::Receiver<EditorCommand>) {
    std::thread::spawn(move || loop {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                EditorCommand::OpenFile(path) => {
                    // `load' switches to a file that is already open.
                    let text = std::fs::read_to_string(&path).unwrap();
                    let lang = match path.extension().and_then(|e| e.to_str()) {
                        Some("py") => "python",
                        Some(e) => e,
                        None => "text",
                    };
                    let lang = Some(lang.to_string());
                    shared.lock().unwrap().load(&text, Some(path), lang);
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

/// The page's words, wherever its buffer is.
fn page(ed: &Editor) -> String {
    let Some(b) = ed.buffers().find(|b| b.name() == "*leetcode*") else { return String::new() };
    b.scene.as_ref().map_or(String::new(), |s| format!("{s:?}"))
}

#[test]
fn a_problem_opens_beside_its_page_and_a_result_lands_without_taking_the_cursor() {
    let site = Site::start();
    let dir = std::env::temp_dir().join(format!("zemacs_leetcode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let init = dir.join("init.lisp");
    let mut forms = format!("(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n", root("runtime"));
    for file in ["library.lisp", "gui.lisp", "rpc.lisp", "lsp.lisp", "modes/org-modern.lisp",
                 "modes/org-frozen.lisp", "modes/math-code.lisp", "modes/leetcode.lisp",
                 "modes/ide.lisp"] {
        forms += &format!("(load {:?} :verbose nil :print nil)\n", root(&format!("runtime/{file}")));
    }
    // No language server underneath the test, and nobody's browser on top of it.
    forms += &format!(
        "(clrhash *lsp-servers*)\n(setf *browse-url-program* \"true\" *leetcode-url* \"http://127.0.0.1:{}\" \
         *leetcode-token-file* \"{1}/token\" *leetcode-directory* \"{1}/solutions\")\n\
         (message \"leetcode test init loaded\")\n",
        site.1,
        dir.display()
    );
    std::fs::write(&init, forms).unwrap();

    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init));
    pump(shared.clone(), lisp.clone(), rx);
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "leetcode test init loaded").then_some(())
    });
    // Set the solution's text from outside, as typing would.
    let write = |body: &str| {
        let mut ed = shared.lock().unwrap();
        let (id, version, n) = (ed.buffer.id, ed.buffer.change_count(), ed.buffer.text.len_chars());
        let text = format!("# leetcode: two-sum\nclass Solution:\n    def twoSum(self, nums, target):\n{body}");
        assert!(ed.replace_buffer_range(id, version, 0, n, &text));
    };
    let said = |what: &'static str| {
        wait(&shared, what, |ed| ed.messages.last().filter(|m| m.starts_with(what)).cloned())
    };

    // Not signed in: the first thing asked for opens a page and waits, and the
    // click there is enough for it to go on — here, to the list.
    lisp.eval("(leetcode)".into());
    wait(&shared, "the code to compare", |ed| {
        ed.notice.as_ref().filter(|n| format!("{n:?}").contains("KTRW-BXCM")).map(|_| ())
    });
    site.ask("POST /approve");
    wait(&shared, "the list that was asked for", |ed| {
        ed.prompt.as_ref().filter(|p| p.items.iter().any(|i| i.contains("Median of Two"))).map(|_| ())
    });
    {
        let mut ed = shared.lock().unwrap();
        assert!(ed.notice.is_none(), "the code outlived its use");
        ed.prompt = None;
    }

    // Startup's hook is what starts listening, in the next session as in this
    // one; then a click on the site is a file.
    lisp.eval("(progn (rpc-stop *lc-bridge*) (em-changed-hook))".into());
    wait(&shared, "a second child", |_| {
        let seen = site.ask("GET /seen");
        let polls = seen.rsplit("events?client=zemacs\"").next()?.contains("after=");
        (seen.matches("events?client=zemacs\"").count() == 2 && polls).then_some(())
    });
    // `after=' is the poll that waits, so a click from here on is not missed.
    site.ask("POST /click/two-sum");
    wait(&shared, "the page beside the code", |ed| page(ed).contains("Example 1:").then_some(()));
    let id = {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.path.as_deref(), Some(&*dir.join("solutions/0001-two-sum.py")));
        assert_eq!(ed.buffer.major_mode, "python-mode");
        assert_eq!(ed.buffer.minor_modes, ["leetcode-mode"]);
        assert_eq!(ed.frame().windows.len(), 2, "the code and its page");
        ed.buffer.id
    };

    // Unsaved text is what runs, and the answer leaves Insert and the focus alone.
    write("        print(\"seen\")\n        return [0, 1]\n");
    lisp.eval("(leetcode-test)".into());
    wait(&shared, "the page to say so at once", |ed| page(ed).contains("Testing").then_some(()));
    shared.lock().unwrap().apply(EditorCommand::SetMode(zemacs_core::Mode::Insert));
    said("Wrong answer — 1 of 2 cases");
    {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.id, id);
        assert_eq!(ed.mode, zemacs_core::Mode::Insert);
        let page = page(&ed);
        assert!(page.contains("[1, 2]") && page.contains("seen") && page.contains("✗"), "{page}");
        assert!(ed.buffer.overlays().iter().all(|o| o.gutter.is_none()), "a wrong answer has no line");
    }

    // The line that is wrong, and not its neighbour — drawn when the buffer is
    // back on screen, because the result came while it was not.
    write("        x = = 1\n");
    lisp.eval("(progn (leetcode-test) (create-buffer \"elsewhere\"))".into());
    said("Error — 0 of 2 cases");
    lisp.eval("(switch-to-buffer \"0001-two-sum.py\")".into());
    let marked = wait(&shared, "the mark", |ed| {
        let o = ed.buffer.overlays().iter().find(|o| o.gutter.is_some())?;
        Some(ed.buffer.slice_string(o.start, o.end))
    });
    assert_eq!(marked, "        x = = 1");

    // Known by its first lines, whatever the file is called; and solved.
    shared.lock().unwrap().buffer.path = Some(dir.join("renamed.py"));
    write("        for i, n in enumerate(nums):\n            if target - n in nums[i + 1:]:\n                \
           return [i, nums.index(target - n, i + 1)]\n");
    lisp.eval("(leetcode-submit)".into());
    said("Accepted — 3 of 3 cases");
    {
        let ed = shared.lock().unwrap();
        assert!(page(&ed).contains("✓ solved"));
        assert!(ed.buffer.overlays().iter().all(|o| o.gutter.is_none()), "the mark outlived its error");
    }

    // A track goes on to its first unsolved problem: C, with the same mode on it,
    // and a statement whose Markdown is drawn and not shown.
    lisp.eval("(%lc-next \"cpp\")".into());
    wait(&shared, "the track's page", |ed| page(ed).contains("Idea 1").then_some(()));
    {
        let mut ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.path.as_deref(), Some(&*dir.join("solutions/10001-smallest-and-largest.c")));
        assert_eq!(ed.buffer.major_mode, "c-mode");
        assert_eq!(ed.buffer.minor_modes, ["leetcode-mode"]);
        let page = page(&ed);
        assert!(page.contains("\"two pointers\"") && page.contains("\"at least\""), "{page}");
        assert!(page.contains("neither is 2 * 3 * 4\"") && !page.contains("```") && !page.contains("## "), "{page}");
        assert!(page.contains("Interview"), "{page}");
        let (id, version, n) = (ed.buffer.id, ed.buffer.change_count(), ed.buffer.text.len_chars());
        assert!(ed.replace_buffer_range(id, version, 0, n, "// leetcode: smallest-and-largest\nint x = ;\n"));
    }
    lisp.eval("(leetcode-test)".into());
    said("Error — 0 of 2 cases · 3.2 ms, line 2");
    let marked = wait(&shared, "the compiler's line", |ed| {
        let o = ed.buffer.overlays().iter().find(|o| o.gutter.is_some())?;
        Some(ed.buffer.slice_string(o.start, o.end))
    });
    assert_eq!(marked, "int x = ;");

    // One answer at a time, and none before it is asked for.
    lisp.eval("(leetcode-interview)".into());
    let asked = wait(&shared, "the questions", |ed| Some(page(ed)).filter(|p| p.contains("And ")));
    assert!(!asked.contains("promise") && !asked.contains("aliasing"), "{asked}");
    lisp.eval("(leetcode-interview)".into());
    let told = wait(&shared, "the first answer", |ed| Some(page(ed)).filter(|p| p.contains("promise")));
    assert!(!told.contains("aliasing"), "{told}");

    let _ = std::fs::remove_dir_all(&dir);
}
