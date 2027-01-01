//! `runtime/document.lisp`: Markdown and org read into the same blocks, and the blocks drawn
//! with the toolkit's widgets.
//!
//! The blocks are what is looked at, being data. Markdown is what Claude answers in, a piece
//! at a time, so a listing that has not been closed and a mark with no partner have to be
//! what they will turn out to be, or plain, and never an error.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, Shared};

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

/// The value of `form`, printed on one line.
fn value(shared: &Shared, lisp: &zemacs_lisp::Lisp, tag: &str, form: &str) -> String {
    lisp.eval(format!("(message (format nil \"{tag}=~a\" (let ((*print-pretty* nil)) (prin1-to-string {form}))))"));
    let tag = format!("{tag}=");
    wait(shared, form, |ed| ed.messages.iter().find_map(|m| m.strip_prefix(&tag)).map(str::to_string))
}

#[test]
fn markdown_and_org_are_read_into_the_same_blocks_and_drawn() {
    let init = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/init.lisp")).unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "init.lisp", |ed| ed.messages.iter().any(|m| m.contains("is driving the editor")).then_some(()));

    let quote = |text: &str| format!("{:?}", text).replace("\\n", "\n");
    let mut n = 0;
    let mut blocks = |syntax: &str, text: &str| {
        n += 1;
        value(&shared, &lisp, &format!("v{n}"), &format!("(doc-blocks {} {syntax})", quote(text)))
    };

    let both = [
        ("# A `b` c", "* A =b= c", r#"((:HEADING 1 ("A " (:CODE "b") " c")))"#),
        ("one\ntwo\n\nthree", "one\ntwo\n\nthree", r#"((:PARA ("one two")) (:PARA ("three")))"#),
        ("**bold** and *it*", "*bold* and /it/", r#"((:PARA ((:BOLD "bold") " and " (:ITALIC "it"))))"#),
        ("```python\nx = 1\n\n# y\n```\nz", "#+begin_src python\nx = 1\n\n# y\n#+end_src\nz", "((:CODE \"python\" \"x = 1\n\n# y\") (:PARA (\"z\")))"),
        ("| a | b |\n|---|---|\n| 1 | 2 |", "| a | b |\n|---+---|\n| 1 | 2 |", r#"((:TABLE (((("a") ("b")))) ((("1") ("2")))))"#),
        ("- one\n  more\n- two\n  - in", "- one\n  more\n- two\n  - in", r#"((:LIST (("-" (:PARA ("one more"))) ("-" (:PARA ("two")) (:LIST (("-" (:PARA ("in")))))))))"#),
        ("see [x](https://y.z)", "see [[https://y.z][x]]", r#"((:PARA ("see " (:LINK "https://y.z" "x"))))"#),
    ];
    for (markdown, org, want) in both {
        let want = want.replace("((((\"a\")", "(((\"a\")").replace("(\"b\"))))", "(\"b\")))");
        assert_eq!(blocks(":markdown", markdown), want, "{markdown}");
        assert_eq!(blocks(":org", org), want, "{org}");
    }

    // Names with a `_` in them, arithmetic, and marks whose other half has yet to come.
    assert_eq!(blocks(":markdown", "a_name_of_it is 2 * 3 * 4"), r#"((:PARA ("a_name_of_it is 2 * 3 * 4")))"#);
    assert_eq!(blocks(":markdown", "so **bol"), r#"((:PARA ("so **bol")))"#);
    assert_eq!(blocks(":markdown", "so `cod"), r#"((:PARA ("so `cod")))"#);
    assert_eq!(blocks(":markdown", "see [the do"), r#"((:PARA ("see [the do")))"#);
    assert_eq!(blocks(":markdown", "```sh\nls"), r#"((:CODE "sh" "ls"))"#);
    assert_eq!(blocks(":markdown", "| a |"), r#"((:TABLE NIL ((("a")))))"#);
    assert_eq!(blocks(":markdown", "-"), r#"((:LIST (("-"))))"#);
    // A step with a listing under it, and the next one still of the same list.
    assert_eq!(
        blocks(":markdown", "1. do\n\n   ```\n   x\n     y\n   ```\n2. then"),
        "((:LIST ((\"1.\" (:PARA (\"do\")) (:CODE \"\" \"x\n  y\")) (\"2.\" (:PARA (\"then\"))))))"
    );
    assert_eq!(blocks(":markdown", "in\n2026. That year"), r#"((:PARA ("in 2026. That year")))"#);
    assert_eq!(blocks(":markdown", "> a\n> b\n\nc"), r#"((:QUOTE ((:PARA ("a b")))) (:PARA ("c")))"#);
    assert_eq!(blocks(":org", "# a comment\n#+name: x\ntext"), r#"((:PARA ("text")))"#);

    // And every kind of them can be drawn, and its words are then on the page.
    lisp.eval("(create-buffer \"*page*\")".into());
    let text = "# T\n\np **b** `c` [l](http://x)\n\n> q\n\n- i\n\n| h |\n|---|\n| r |\n\n***\n\n```lisp\n(car x)\n```";
    lisp.eval(format!("(let ((*doc-follow* (constantly (lambda () nil)))) (scene-set (apply #'ui-page (doc-nodes (doc-blocks {} :markdown)))))", quote(text)));
    wait(&shared, "the page", |ed| ed.buffer.scene.is_some().then_some(()));
    assert_eq!(value(&shared, &lisp, "words", "(scene-words)"), "\"T\np b c l\nq\n•\ni\nh\nr\nlisp\nCopy\n(car x)\n\"");
}
