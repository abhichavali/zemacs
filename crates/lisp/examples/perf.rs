//! Where the Lisp side's time goes: boot, each runtime module, and what one
//! typed character costs at several file sizes.
//!
//!     cargo run --release -p zemacs-lisp --example perf [boot|open|type|hooks]
//!
//! CPU time as well as wall time, because a machine that is compiling something
//! else makes wall time mean nothing. No window: drawing is `ZEMACS_PERF`'s.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zemacs_core::{Editor, EditorCommand, Key, Shared};

extern "C" {
    fn clock_gettime_nsec_np(clock: u32) -> u64;
}

/// CPU time this process has used, in milliseconds.
fn cpu() -> f64 {
    const CLOCK_PROCESS_CPUTIME_ID: u32 = 12;
    unsafe { clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID) as f64 / 1e6 }
}

fn settle(lisp: &zemacs_lisp::Lisp) {
    while !lisp.settled() {
        std::thread::sleep(Duration::from_micros(100));
    }
}

fn ask(lisp: &zemacs_lisp::Lisp, shared: &Shared, form: &str) -> String {
    shared.lock().unwrap().messages.clear();
    lisp.eval(format!(
        "(message (format nil \"PERF ~a\" (handler-case {form} (error (e) (format nil \"ERROR ~a\" e)))))"
    ));
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(m) = shared.lock().unwrap().messages.iter().find(|m| m.starts_with("PERF ")) {
            return m[5..].to_string();
        }
        assert!(Instant::now() < end, "no answer to {form}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn hook(lisp: &zemacs_lisp::Lisp, name: &str) {
    lisp.eval(format!(
        "(let ((h (find-symbol \"{name}\" :zemacs))) (when (and h (fboundp h)) (funcall h)))"
    ));
}

/// Source of about `lines` lines, for whichever language is asked for.
fn source(lang: &str, lines: usize) -> String {
    let unit = match lang {
        "python" => "def f_@(a, b):\n    # A comment about @.\n    if a > b:\n        return {\"k\": [a, b, \"s\"]}\n    return a + b\n\n\n",
        "rust" => "/// Says @.\nfn f_@(a: i32, b: i32) -> i32 {\n    if a > b {\n        return a; // yes\n    }\n    a + b\n}\n\n",
        "org" => "* Heading @\nSome *bold* text and a [[file:x.org][link]] with $x^2$ in it.\n- item one\n- item two\n\n#+begin_src python\nprint(@)\n#+end_src\n",
        _ => "plain text line @\n",
    };
    let per = unit.lines().count();
    (0..lines / per).map(|i| unit.replace('@', &i.to_string())).collect()
}

fn open(shared: &Shared, lisp: &zemacs_lisp::Lisp, lang: &str, lines: usize) {
    let hooks = {
        let mut ed = shared.lock().unwrap();
        let text = source(lang, lines);
        ed.load(&text, Some(format!("/tmp/perf-{lines}.{lang}").into()), (lang != "text").then(|| lang.into()));
        let mid = ed.buffer.line_start(ed.buffer.len_lines() / 2);
        ed.apply(EditorCommand::MoveTo(mid));
        std::mem::take(&mut ed.pending_hooks)
    };
    for h in hooks {
        hook(lisp, &h.to_uppercase());
    }
    hook(lisp, "AFTER-CHANGE-HOOK");
    hook(lisp, "POINT-MOVED-HOOK");
    settle(lisp);
}

/// What the image does when a file is opened. With a pane of the size the
/// renderer would have measured, because core counts rows once there is one.
fn opening(shared: &Shared, lisp: &zemacs_lisp::Lisp) {
    println!("\nopening a file           Lisp ms (CPU)   overlays   scans ms a frame");
    for lang in ["python", "rust", "org"] {
        for lines in [200, 5_000, 20_000] {
            let c = cpu();
            open(shared, lisp, lang, lines);
            let spent = cpu() - c;
            let ed = shared.lock().unwrap();
            let t = Instant::now();
            let top = ed.buffer.len_lines() / 2;
            for _ in 0..20 {
                for l in top..top + 45 {
                    let (a, b) = (ed.buffer.line_start(l), ed.buffer.line_end(l));
                    std::hint::black_box(ed.buffer.fold_over(l));
                    std::hint::black_box(zemacs_core::rows::line_style(ed.buffer.overlays_on(a, b), a, b));
                    std::hint::black_box(zemacs_core::display::line_cells("", 4, ed.buffer.overlays_on(a, b), a, b));
                }
            }
            println!("{lang:>8} {lines:>6} lines   {spent:12.1}   {:8}   {:8.2}",
                ed.buffer.overlays().len(), t.elapsed().as_secs_f64() * 1e3 / 20.0);
        }
    }
}

fn typing(shared: &Shared, lisp: &zemacs_lisp::Lisp) {
    const KEYS: usize = 40;
    println!("\none typed character      core ms   hooks ms (CPU)   hooks ms (wall)");
    for lang in ["text", "python", "rust", "org"] {
        for lines in [200, 5_000, 50_000] {
            open(shared, lisp, lang, lines);
            {
                let mut ed = shared.lock().unwrap();
                for c in ed.handle_key(Key::Char('i')) {
                    ed.apply(c);
                }
            }
            let (mut core, mut wall) = (Vec::new(), Vec::new());
            let c0 = cpu();
            for i in 0..KEYS {
                let t = Instant::now();
                let forms = {
                    let mut ed = shared.lock().unwrap();
                    let key = Key::Char(if i % 6 == 5 { ' ' } else { 'x' });
                    let mut forms = Vec::new();
                    for c in ed.handle_key(key) {
                        match c {
                            EditorCommand::CallLisp(f) => forms.push(f),
                            c => ed.apply(c),
                        }
                    }
                    forms
                };
                core.push(t.elapsed().as_secs_f64() * 1e3);
                let t = Instant::now();
                forms.into_iter().for_each(|f| lisp.eval(f));
                hook(lisp, "AFTER-CHANGE-HOOK");
                hook(lisp, "POINT-MOVED-HOOK");
                settle(lisp);
                wall.push(t.elapsed().as_secs_f64() * 1e3);
            }
            let spent = cpu() - c0;
            let mid = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                v[v.len() / 2]
            };
            let core = mid(&mut core);
            println!("{lang:>8} {lines:>6} lines   {core:8.3}   {:14.2}   {:15.2}", spent / KEYS as f64 - core, mid(&mut wall));
            let mut ed = shared.lock().unwrap();
            for c in ed.handle_key(Key::Esc) {
                ed.apply(c);
            }
        }
    }
}

fn hooks(shared: &Shared, lisp: &zemacs_lisp::Lisp) {
    for (lang, lines) in [("python", 5_000), ("org", 5_000), ("org", 50_000)] {
        open(shared, lisp, lang, lines);
        println!("\n{lang}, {lines} lines: ms a call, by hook\n{}", ask(lisp, shared,
            "(let ((out nil)) \
               (dolist (l '(*after-change-functions* *point-moved-functions* *buffer-switch-functions*)) \
                 (dolist (f (symbol-value l)) \
                   (let ((s (get-internal-run-time)) (n 10)) \
                     (dotimes (i n) (ignore-errors (funcall f))) \
                     (push (list (/ (* 1000.0 (- (get-internal-run-time) s)) \
                                    (* n internal-time-units-per-second)) f l) out)))) \
               (setf out (remove-if (lambda (r) (< (car r) 0.02)) (sort out #'> :key #'car))) \
               (format nil \"~{~{~8,3f  ~(~a  ~a~)~}~%~}\" out))"));
    }
}

fn main() {
    let what = std::env::args().nth(1).unwrap_or_default();
    let wants = |s: &str| what.is_empty() || what == s;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let init = std::env::args().nth(2).map(PathBuf::from).unwrap_or(root.join("runtime/init.lisp"));
    let shared: Shared = Arc::new(Mutex::new(Editor::default()));
    shared.lock().unwrap().view.pane =
        zemacs_core::rows::Pane { rows: 45, text_w: 1000, cell_w: 10, line_h: 20, ascent: 15, ..Default::default() };
    let (tx, rx) = crossbeam_channel::unbounded::<EditorCommand>();
    std::thread::spawn(move || for _ in rx {});
    let (t, c) = (Instant::now(), cpu());
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    settle(&lisp);
    println!("boot to config loaded    {:8.1} ms CPU  {:8.1} ms wall", cpu() - c, t.elapsed().as_secs_f64() * 1e3);
    for m in shared.lock().unwrap().messages.iter().filter(|m| m.contains("not loaded")) {
        println!("!! {m}");
    }
    if wants("boot") {
        println!("{}", ask(&lisp, &shared,
            "(let ((out nil)) \
               (dolist (n (list* \"library.lisp\" \"modes/library.lisp\" *runtime-modules*)) \
                 (let ((p (runtime-file n)) (s (get-internal-run-time))) \
                   (load p :verbose nil :print nil) \
                   (push (list (/ (* 1000.0 (- (get-internal-run-time) s)) internal-time-units-per-second) n) out))) \
               (format nil \"modules, loaded again: ~,1f ms CPU~%~{~{~8,1f  ~a~}~%~}\" (reduce #'+ out :key #'car) \
                 (subseq (sort out #'> :key #'car) 0 8)))"));
    }
    if wants("open") {
        opening(&shared, &lisp);
    }
    if wants("hooks") {
        hooks(&shared, &lisp);
    }
    if wants("type") {
        typing(&shared, &lisp);
    }
}
