//! The Lisp half of the control server: `server-start`, `server-stop` and the
//! `control-reply` verb reach the app's channel as the commands
//! `crates/app/src/control.rs` acts on, `eval-to-string` answers a value, its
//! output and an error the way `eval_value` reports them, and the
//! `server-socket` reader and `server-running-p` read the path the app writes.
//! The socket itself is `crates/app/tests/control.rs`.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{EditorCommand, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

#[test]
fn the_server_verbs_reach_the_app_and_eval_to_string_answers_a_value() {
    let dir = std::env::temp_dir().join(format!("zemacs_server-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let library = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/library.lisp")).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(&init, format!("(in-package :zemacs)\n(load {:?} :verbose nil :print nil)\n", library.display())).unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);

    // Only the two kinds under test: the library's load sends others down the
    // same channel.
    let recv = |what: &str| -> EditorCommand {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Ok(cmd @ (EditorCommand::Server(_) | EditorCommand::ControlReply { .. })) =
                rx.recv_timeout(Duration::from_millis(50))
            {
                return cmd;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
        }
    };

    lisp.eval("(server-start)".into());
    assert_eq!(recv("server-start"), EditorCommand::Server(Some("server".into())));
    lisp.eval(r#"(server-start "second")"#.into());
    assert_eq!(recv("a named server-start"), EditorCommand::Server(Some("second".into())));
    lisp.eval("(server-stop)".into());
    assert_eq!(recv("server-stop"), EditorCommand::Server(None));

    // What an `eval_value` request queues, with three different forms behind it.
    let reply = |form: &str, token: u64| {
        lisp.eval(format!(
            "(multiple-value-bind (s e) (eval-to-string {form:?}) (%do \"control-reply\" (or e s) {token} (if e 1 0)) nil)"
        ));
        recv("a control-reply")
    };
    assert_eq!(reply("(+ 1 2)", 7), EditorCommand::ControlReply { token: 7, text: "3".into(), error: false });
    assert_eq!(
        reply(r#"(princ "hi") (list 1 "two")"#, 8),
        EditorCommand::ControlReply { token: 8, text: r#"hi(1 "two")"#.into(), error: false }
    );
    match reply("(car 1)", 9) {
        EditorCommand::ControlReply { token: 9, text, error: true } => {
            assert!(text.contains("CAR") && !text.starts_with("ERROR:"), "{text}")
        }
        other => panic!("an error came back as {other:?}"),
    }

    // The reader reads what the app writes.
    assert_eq!(reply("(list (server-socket) (server-running-p))", 10),
        EditorCommand::ControlReply { token: 10, text: "(NIL NIL)".into(), error: false });
    shared.lock().unwrap().server_socket = Some("/x/server.sock".into());
    assert_eq!(reply("(list (server-socket) (server-running-p))", 11),
        EditorCommand::ControlReply { token: 11, text: r#"("/x/server.sock" T)"#.into(), error: false });
    let _ = std::fs::remove_dir_all(&dir);
}
