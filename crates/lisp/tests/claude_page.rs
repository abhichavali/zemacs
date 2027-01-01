//! The window of `runtime/modes/claude.lisp`: a conversation as a page round the box a
//! question is written in.
//!
//! The agent is not started. What it says is said here, as `%claude-notify` hears it, so
//! this is the editor's half alone: that each part of an answer is one thing on the page
//! however often it is told, that only what changed is built again, that an edit is
//! answered from the page, and that a long conversation is not all on it.
//! `scripts/test_claude.py` is the whole of it, with an agent and an API.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Key, Shared};

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(5)..];
            panic!("timed out waiting for {what}; last={seen:#?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The image, and how many questions it has been asked, which is what tells two answers
/// to the same one apart.
struct Image {
    shared: Shared,
    lisp: zemacs_lisp::Lisp,
    asked: u32,
}

impl Image {
    /// The shipped config, loaded, with an empty buffer on screen.
    fn start() -> Self {
        let init = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/init.lisp")).unwrap();
        let (tx, _rx) = crossbeam_channel::unbounded();
        let shared: Shared = Default::default();
        let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
        wait(&shared, "init.lisp", |ed| ed.messages.iter().any(|m| m.contains("is driving the editor")).then_some(()));
        Self { shared, lisp, asked: 0 }
    }

    /// The value of `form`, printed on one line.
    fn value(&mut self, form: &str) -> String {
        self.asked += 1;
        let tag = format!("v{}=", self.asked);
        self.lisp.eval(format!("(message (format nil \"{tag}~a\" (let ((*print-pretty* nil)) (prin1-to-string {form}))))"));
        wait(&self.shared, form, |ed| ed.messages.iter().find_map(|m| m.strip_prefix(&tag)).map(str::to_string))
    }

    /// Do `form`, and check that it went well.
    fn eval(&mut self, form: &str) {
        assert_eq!(self.value(&format!("(progn {form} t)")), "T", "{form}");
    }

    /// What the app does with a key: apply what core can, and hand Lisp the rest.
    fn press(&mut self, keys: &[Key]) {
        for &key in keys {
            let mut ed = self.shared.lock().unwrap();
            for cmd in ed.handle_key(key) {
                match cmd {
                    EditorCommand::CallLisp(form) => self.lisp.eval(form),
                    cmd => ed.apply(cmd),
                }
            }
        }
    }

    fn type_in(&mut self, words: &str) {
        let keys: Vec<Key> = words.chars().map(Key::Char).collect();
        self.press(&keys);
    }

    fn words(&mut self) -> String {
        self.value("(scene-words)").replace("\\\"", "\"")
    }
}

#[test]
fn a_conversation_is_a_page_round_what_is_being_written() {
    let mut image = Image::start();
    // Nobody to send to, and nothing asked of the machine this runs on.
    image.eval("(defun %claude-ant () \"/bin/echo\")");
    image.eval("(defun %claude-look () nil)");
    image.eval("(defun t-hear (method &rest params) (%claude-notify nil method (apply #'jobj params)))");
    image.eval("(defun t-ask (words) (push (make-claude-turn :question words) *claude-chat*) (setf *claude-busy* t) (%claude-draw))");
    image.eval("(claude-window)");
    let page = image.words();
    assert!(page.contains("Ask Claude") && page.contains("M-RET"), "{page}");
    image.type_in("a draft");
    let clicks = image.value("(hash-table-count *scene-tags*)");

    // An answer as it arrives: each part told again is the same part.
    image.eval("(t-ask \"why\")");
    image.eval("(t-hear \"status\" \"text\" \"thinking…\")");
    image.eval("(t-hear \"say\" \"text\" \"Looking.\" \"part\" 0 \"note\" t)");
    for state in ["writing", "running"] {
        image.eval(&format!(
            "(t-hear \"tool\" \"part\" 1 \"name\" \"grep\" \"input\" (jobj \"pattern\" \"defun why\") \"state\" {state:?})"
        ));
    }
    image.eval(
        "(t-hear \"tool\" \"part\" 1 \"name\" \"grep\" \"input\" (jobj \"pattern\" \"defun why\") \"state\" \"ok\" \"answer\" \"a.lisp:1\")",
    );
    image.eval("(t-hear \"say\" \"text\" \"Because *it\" \"part\" 2)");
    image.eval("(t-hear \"say\" \"text\" \"Because *it* is `so`.\n\n```\nlook\n```\n\n## And\n\nmore\" \"part\" 2)");
    let page = image.words();
    assert!(page.contains("why\nLooking.\ngrep defun why\nBecause it is so.\nCopy\nlook\nAnd\nmore\nthinking…\n"), "{page}");
    assert_eq!(image.value("(buffer-string)"), "\"a draft\"");
    assert_eq!(image.value("(evil-state)"), "\"insert\"");

    // Words added at the end leave the blocks before them as they were built.
    let kept = "(cddr (first (cdr (%part-kept (third (%turn-parts (first *claude-chat*)))))))";
    image.eval(&format!("(defvar *t-was* nil) (setf *t-was* {kept})"));
    image.eval("(t-hear \"say\" \"text\" \"Because *it* is `so`.\n\n```\nlook\n```\n\n## And\n\nmore of it\" \"part\" 2)");
    assert_eq!(image.value(&format!("(eq *t-was* {kept})")), "T");
    assert!(image.words().contains("more of it"));

    // Done. The tool is a line that opens, by the mouse or `SPC m t`.
    image.eval("(%claude-finish \"Because it is so.\")");
    let page = image.words();
    assert!(!page.contains("thinking…") && !page.contains("a.lisp"), "{page}");
    image.eval("(claude-tools)");
    assert!(image.words().contains("answered\na.lisp:1"));
    image.eval("(claude-tools)");
    assert!(!image.words().contains("a.lisp"));

    // An edit is asked about on the page, and answered from Insert.
    image.eval("(t-ask \"change it\")");
    image.eval("(defvar *t-answer* nil)");
    image.eval(
        "(%claude-confirm-edit nil 1 (jobj \"file\" \"/x/init.lisp\" \"old\" \"(a 1)\" \"new\" \"(a 2)\") \
           (lambda (answer) (setf *t-answer* answer)))",
    );
    let page = image.words();
    assert!(page.contains("Claude wants to change init.lisp\n- (a 1)\n+ (a 2)\nApply it"), "{page}");
    image.type_in(" and");
    image.press(&[Key::Ctrl('c'), Key::Ctrl('c')]);
    assert_eq!(image.value("(list *t-answer* *claude-confirm*)"), "(\"yes\" NIL)");
    assert_eq!(image.value("(buffer-string)"), "\"a draft and\"");
    assert!(!image.words().contains("wants to change"));
    // Pressed once more it is a yes to nothing.
    image.press(&[Key::Ctrl('c'), Key::Ctrl('c')]);
    wait(&image.shared, "nothing to apply", |ed| ed.status.contains("no edit is waiting").then_some(()));

    // What went wrong says what to do, and may be asked again.
    image.eval("(%claude-finish \"claude: connection refused -- is there a network?\" \"network\")");
    let page = image.words();
    assert!(page.contains("could not be reached") && page.contains("connection refused\nAsk it again"), "{page}");

    // The log has the form that ran and what it came to, and goes back where it was from.
    image.eval("(%claude-eval \"(+ 1 2)\") (claude-log)");
    let page = image.words();
    assert!(page.contains("What Claude did") && page.contains("(+ 1 2)"), "{page}");
    image.press(&[Key::Char('q')]);
    assert_eq!(image.value("(buffer-name)"), "\"*ask-claude*\"");

    // A long conversation: the end of it, and a button for what is before.
    image.eval(
        "(dotimes (i 60) (t-ask (format nil \"question ~d\" i)) \
           (t-hear \"say\" \"text\" (make-string 1000 :initial-element #\\x) \"part\" 0) (%claude-finish \"x\"))",
    );
    let page = image.words();
    assert!(page.contains("question 59") && !page.contains("question 9\n") && page.contains("before this"), "{page}");
    image.eval("(claude-new)");
    assert!(image.words().contains("Ask Claude"));
    assert_eq!(image.value("(buffer-string)"), "\"a draft and\"", "what is being written is nobody's to forget");
    assert_eq!(image.value("(hash-table-count *scene-tags*)"), clicks, "and no button of it is remembered");
}
