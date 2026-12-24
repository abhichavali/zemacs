//! `SPC m t`, in `runtime/modes/ide-test.lisp`: which test is run, and what is read
//! out of the report.
//!
//! Nothing is run here: `terminal` is the app's, so the command line it would be
//! given is looked at, and the two reports are ones pytest 8 and CTest 3.31 wrote.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Mode, Shared};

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

const PYTEST: &str = r#"<?xml version="1.0" encoding="utf-8"?><testsuites name="pytest tests"><testsuite name="pytest" errors="0" failures="2" skipped="1" tests="6" time="0.021"><testcase classname="tests.test_a" name="test_one" file="tests/test_a.py" line="3" time="0.000" /><testcase classname="tests.test_a" name="test_many[1-&lt;x&gt;]" file="tests/test_a.py" line="7" time="0.000" /><testcase classname="tests.test_a" name="test_many[2]" file="tests/test_a.py" line="7" time="0.000"><failure message="assert 4 == 5&#10; +  where 4 = f(&quot;a&quot;)">def test_many(n):
&gt;       check(n)

tests/test_a.py:9:
_ _ _
    def check(n):
&gt;       assert n == 5
E       assert 4 == 5

tests/test_a.py:6: AssertionError</failure></testcase><testcase classname="tests.test_a.TestB" name="test_c" file="tests/test_a.py" line="12" time="0.000"><failure message="ValueError: boom">tests/test_a.py:14: ValueError</failure></testcase><testcase classname="tests.test_a" name="test_off" file="tests/test_a.py" line="16" time="0.000"><skipped type="pytest.skip" message="no">x</skipped></testcase></testsuite></testsuites>"#;

const CTEST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuite name="(empty)" tests="2" failures="1">
	<testcase name="Sum.Adds" classname="Sum.Adds" time="0.01" status="run"/>
	<testcase name="Sum.Wrong" classname="Sum.Wrong" time="0.01" status="fail">
		<failure message=""/>
		<system-out>[ RUN      ] Sum.Wrong
DIR/tests/sum.cpp:11: Failure
Expected equality of these values:
  got
    Which is: 4
  5

[  FAILED  ] Sum.Wrong (0 ms)
</system-out>
	</testcase>
	<testcase name="Values/Many.Positive/0" classname="x" time="0.01" status="run"/>
</testsuite>"#;

#[test]
fn the_test_point_is_in_is_the_one_run_and_the_report_is_shown_beside_each() {
    let dir = std::env::temp_dir().join(format!("zemacs_ide_test-{}", std::process::id()));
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
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "booted").then_some(()));
    let v = |form: &str| value(&shared, &lisp, form);

    let py = "import x\n\n\ndef test_one(): pass\n\ndef check(n): pass\n\ndef test_many(n):\n    check(n)\n\n\n\nclass TestB:\n    def test_c(self): raise\n\n\ndef test_off(): pass\n";
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    std::fs::create_dir_all(dir.join("build")).unwrap();
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join("build/CMakeCache.txt"), "").unwrap();
    // The parse is the app's; these are what it finds in the text.
    let open = |file: &str, lang: &str, text: &str, defs: &[(&str, zemacs_core::DefKind, u8)]| {
        std::fs::write(dir.join(file), text).unwrap();
        let mut ed = shared.lock().unwrap();
        ed.load(text, Some(dir.join(file)), Some(lang.into()));
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        let of = |&(name, kind, depth): &(&str, zemacs_core::DefKind, u8)| {
            let at = text.find(name).unwrap();
            let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let end = text[at..].find("\n\n").map_or(text.len(), |i| at + i);
            zemacs_core::Definition { name: name.into(), kind, start, at, end, depth }
        };
        ed.buffer.defs = defs.iter().map(of).collect();
    };
    use zemacs_core::DefKind::{Class, Function};
    let ran = || {
        let of = |c| match c {
            EditorCommand::Term(what) if what.starts_with("aside:") => Some(what),
            _ => None,
        };
        rx.try_iter().filter_map(of).last().unwrap_or_default()
    };
    let python = [
        ("test_one", Function, 0),
        ("check", Function, 0),
        ("test_many", Function, 0),
        ("TestB", Class, 0),
        ("test_c", Function, 1),
        ("test_off", Function, 0),
    ];

    // --- which test --------------------------------------------------------------
    open("tests/test_a.py", "python", py, &python);
    v("(python-mode-hook)");
    let test = |at: &str| {
        v(&format!("(goto-char (search {at:?} (buffer-string))) (ide-test)"));
        let line = ran();
        line.rsplit("test_a.py").next().unwrap().trim_end_matches('"').to_string()
    };
    assert_eq!(test("    check(n)"), "::test_many");
    assert_eq!(test("raise"), "::TestB::test_c");
    assert_eq!(test("class TestB"), "::TestB");
    assert_eq!(test("import x"), "", "in none of them: the file");
    test("raise");
    open("tests/a.py", "python", "def f(): pass\n", &[("f", Function, 0)]);
    v("(python-mode-hook)");
    assert_eq!(v("(ide-test)"), "NIL");
    assert!(ran().ends_with("::TestB::test_c\""), "from the code it tests, the last one again");

    // --- what became of them ---------------------------------------------------------
    open("tests/test_a.py", "python", py, &python);
    v("(python-mode-hook) (ide-test-all)");
    let report = |text: &str, status: u8| {
        let text = text.replace("DIR", &dir.display().to_string());
        v(&format!("(defun %test-report-file () {:?})", dir.join("r.xml")));
        std::fs::write(dir.join("r.xml"), text).unwrap();
        v(&format!("(setf *test-undrawn* nil) (ide-test-finished \"*tests*\" {status}) (car (last (messages)))"))
    };
    let marks = || {
        let ed = shared.lock().unwrap();
        let of = |o: &zemacs_core::Overlay| {
            let what = o.gutter.clone().or(o.after.clone())?;
            Some((ed.buffer.text.char_to_line(o.start) + 1, what))
        };
        let mut all: Vec<_> = ed.buffer.overlays().iter().filter_map(of).collect();
        all.sort();
        all.into_iter().map(|(l, m)| format!("{l} {m}")).collect::<Vec<_>>()
    };
    assert_eq!(report(PYTEST, 1), "\"2 failed, 2 passed. `] e' goes to what failed\"");
    assert_eq!(
        marks(),
        ["4 ✓", "6 ✗ assert 4 == 5", "8 ✗", "14 ✗", "14 ✗ ValueError: boom", "17 ○"],
        "a failure is said where it was, which for `test_many` is in `check`"
    );
    // One of them mended: the others stay as they were.
    let one = r#"<testcase classname="tests.test_a.TestB" name="test_c" file="tests/test_a.py" time="0" />"#;
    assert_eq!(report(one, 0), "\"1 passed\"");
    assert_eq!(marks(), ["4 ✓", "6 ✗ assert 4 == 5", "8 ✗", "14 ✓", "17 ○"]);
    assert_eq!(report("", 4), "\"the tests did not run; the output says why\"");

    // --- and GoogleTest's ----------------------------------------------------------
    let cpp = "TEST(Sum, Adds) {}\n\nTEST(Sum, Wrong) {\n  int a;\n}\n\nTEST_P(Many, Positive) {}\n\n\n\nx\n";
    open("tests/sum.cpp", "cpp", cpp, &[]);
    shared.lock().unwrap().buffer.defs = [("Sum.Adds", 0), ("Sum.Wrong", 20), ("Many.Positive", 53)]
        .map(|(name, at)| zemacs_core::Definition {
            name: name.into(), kind: Function, start: at, at, end: at + 25, depth: 0,
        })
        .to_vec();
    v("(c-mode-hook) (goto-line 4) (ide-test)");
    assert!(ran().ends_with(r#""-R" "(^|/)Sum\\.Wrong(/|$)""#));
    assert_eq!(report(CTEST, 8), "\"1 failed, 2 passed. `] e' goes to what failed\"");
    assert_eq!(
        marks(),
        ["1 ✓", "3 ✗", "7 ✓", "11 ✗ Expected equality of these values: got Which is: 4 5"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
