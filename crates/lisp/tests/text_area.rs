//! A page with the buffer's own text in it: `text-area` in `runtime/gui.lisp`, and the
//! parts of such a page that are kept from one drawing of it to the next, `scene-keep`.
//!
//! The text is the buffer's, so the page is typed in with every key the buffer has, and
//! what arrives above it while somebody types moves nothing of theirs. The layout of one is
//! `crates/gui/src/tests.rs`.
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
}

#[test]
fn a_page_is_typed_in_and_keeps_what_is_kept() {
    let mut image = Image::start();
    image.eval("(create-buffer \"*area*\")");
    image.eval(
        "(defun t-page (words) (page (ui-column (ui-text (run words)) \
           (block :name \"kept\" (car *t-kept*)) (ui-input :rows 1 :most 5 :placeholder \"Write\"))))",
    );
    image.eval("(defvar *t-clicked* 0)");
    image.eval("(defvar *t-kept* (scene-keep (lambda () (ui-button \"Count\" :tag (lambda () (incf *t-clicked*))))))");
    image.eval("(scene-set (t-page \"one\"))");

    // A page is read and not written in, but for one with a place to write.
    assert_eq!(image.value("(buffer-read-only-p)"), "NIL");
    image.type_in("ihello");
    image.press(&[Key::Enter]);
    image.type_in("you");
    image.eval("(scene-set (t-page \"two\"))");
    image.type_in("!");
    assert_eq!(image.value("(buffer-string)"), "\"hello\nyou!\"");
    assert_eq!(image.value("(scene-words)"), "\"two\nCount\n\"");
    image.press(&[Key::Esc]);
    image.type_in("kdd");
    assert_eq!(image.value("(buffer-string)"), "\"you!\"", "and edited as any text is");

    // What was kept still does what it did, on a page that was built since; the rest of
    // the page before is forgotten with it; and forgotten, it is as the rest is.
    image.eval("(dolist (tag (cdr *t-kept*)) (%scene-click tag))");
    assert_eq!(image.value("*t-clicked*"), "1");
    image.eval("(let ((tags (cdr *t-kept*))) (scene-forget *t-kept*) (dolist (tag tags) (%scene-click tag)))");
    assert_eq!(image.value("*t-clicked*"), "1");

    image.eval("(scene-set)");
    assert_eq!(image.value("(list (scene-words) (buffer-read-only-p))"), "(NIL NIL)");
}
