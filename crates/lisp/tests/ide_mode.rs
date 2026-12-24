//! `runtime/modes/ide.lisp`, without a server: what is done with the answers.
//!
//! A formatter's edits land in the buffer as one undo with point on the text it
//! was on; a signature shows which argument is next; and the line length and
//! indent are the project's while one of its files is on screen, and the mode's
//! own again afterwards. The keystroke half is core's, `evil/tests/code.rs`.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, Shared};

const PATIENCE: Duration = Duration::from_secs(30);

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

/// FORM's value, printed. Tagged by a count, so no answer is an earlier one's.
fn value(shared: &Shared, lisp: &zemacs_lisp::Lisp, form: &str) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let tag = format!("V{} ", N.fetch_add(1, Ordering::Relaxed));
    lisp.eval(format!(
        "(message (format nil \"{tag}~s\" (handler-case (progn {form}) (error (e) (format nil \"ERROR ~a\" e)))))"
    ));
    wait(shared, form, |ed| ed.messages.iter().find_map(|m| m.strip_prefix(tag.as_str()).map(String::from)))
}

/// The shipped library and every module of it, as a config loads them.
fn boot(name: &str) -> (Shared, zemacs_lisp::Lisp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("zemacs_{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n(load {:?} :verbose nil :print nil)\n\
             (load-runtime-modules)\n(message \"booted\")\n",
            runtime.display(),
            runtime.join("library.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "booted").then_some(()));
    let ed = shared.lock().unwrap();
    assert!(!ed.messages.iter().any(|m| m.contains("not loaded")), "{:#?}", ed.messages);
    drop(ed);
    (shared, lisp, dir)
}

#[test]
fn a_projects_style_and_its_formatters_edits_reach_the_buffer() {
    let (shared, lisp, dir) = boot("ide_mode");
    let v = |form: &str| value(&shared, &lisp, form);
    let open = |path: &str, text: &str, language: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        shared.lock().unwrap().load(text, Some(path), Some(language.into()));
    };

    // --- a formatter's edits ------------------------------------------------
    open("bare/a.cpp", "int  f(int a,int b)\n{ return a+b; }\n", "cpp");
    assert_eq!(v("(cpp-mode-hook) (list (major-mode) (and (derived-mode-p 'c-mode) t))"), "(\"cpp-mode\" T)");
    let edit = |l0, c0, l1, c1, text: &str| format!(
        "(jobj \"range\" (jobj \"start\" (jobj \"line\" {l0} \"character\" {c0}) \"end\" (jobj \"line\" {l1} \"character\" {c1})) \"newText\" \"{text}\")");
    // In the order a server sends them, two of them inserts at one place.
    let edits = format!("(list {} {} {} {} {})", edit(0, 3, 0, 5, " "), edit(0, 13, 0, 13, " "),
        edit(0, 19, 1, 1, " {"), edit(1, 1, 1, 1, "\n"), edit(1, 1, 1, 1, "   "));
    assert_eq!(v(&format!("(goto-char 31) (list (char (buffer-string) (point)) (%lsp-apply-edits (buffer-file-name) {edits}) (char (buffer-string) (point)))")),
        "(#\\b 5 #\\b)");
    assert_eq!(v("(buffer-string)"), "\"int f(int a, int b) {\n    return a+b; }\n\"");
    assert_eq!(v("(undo) (buffer-string)"), "\"int  f(int a,int b)\n{ return a+b; }\n\"", "one undo");

    // --- a signature ----------------------------------------------------------
    let help = "(jobj \"signatures\" (list (jobj \"label\" \"b(a: int, b: int)\" \"parameters\" (list (jobj \"label\" \"a: int\") (jobj \"label\" \"b: int\")))) \"activeParameter\" 1)";
    assert_eq!(v(&format!("(%ide-signature-text {help})")), "\"b(a: int, \u{ab}b: int\u{bb})\"");
    assert_eq!(v("(%ide-signature-text nil)"), "NIL");

    // --- the project's style, and the mode's own when it has none ---------------
    std::fs::create_dir_all(dir.join("styled")).unwrap();
    std::fs::write(dir.join("styled/pyproject.toml"), "[tool.ruff]\nline-length = 100\n").unwrap();
    std::fs::write(dir.join("styled/.clang-format"), "BasedOnStyle: Google\nIndentWidth: 2\nColumnLimit: 0\n").unwrap();
    let style = "(list (tab-width) (fill-column))";
    v("(set-mode-local 'python-mode 'fill-column 88)");
    open("styled/src/m.py", "x = 1\n", "python");
    assert_eq!(v(&format!("(python-mode-hook) (buffer-switch-hook) {style}")), "(4 100)");
    open("bare/m.py", "x = 1\n", "python");
    assert_eq!(v(&format!("(python-mode-hook) {style}")), "(4 88)", "what the config claimed is back");
    open("styled/b.cpp", "int x;\n", "cpp");
    assert_eq!(v(&format!("(cpp-mode-hook) {style}")), "(2 400)", "no limit is a limit nothing meets");
    open("bare/b.cpp", "int x;\n", "cpp");
    assert_eq!(v(&format!("(cpp-mode-hook) {style}")), "(4 79)");

    // --- whose formatter the project says it uses --------------------------------
    std::fs::create_dir_all(dir.join("black")).unwrap();
    std::fs::write(dir.join("black/pyproject.toml"), "[tool.black]\n[tool.ruff.lint]\n").unwrap();
    for (path, formats) in [("styled/src/m.py", "T"), ("bare/m.py", "NIL"), ("black/m.py", "NIL")] {
        open(path, "x = 1\n", "python");
        assert_eq!(v("(python-mode-hook) (and (%ide-project-formats-p (buffer-file-name)) t)"), formats, "{path}");
    }

    // --- a program uv installed, on nobody's $PATH ------------------------------
    // Rust's `HOME` is the real one, so the image is told of another.
    let bin = dir.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("only-here"), "").unwrap();
    assert_eq!(
        v(&format!("(progn (ext:setenv \"HOME\" \"{}/\") (%lsp-program-for \"only-here\" \"/\"))", dir.display())),
        format!("\"{}/only-here\"", bin.display())
    );
    assert_eq!(v("(%lsp-program-for \"sh\" \"/\")"), "\"sh\"");

    let _ = std::fs::remove_dir_all(&dir);
}
