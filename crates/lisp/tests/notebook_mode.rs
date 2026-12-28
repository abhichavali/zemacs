//! A notebook opens as cells and saves as the notebook it was.
//!
//! What is pinned: a `.ipynb` reaches `notebook-mode` from its name alone; the
//! bridge's parse turns its JSON into `# %% [kind] id` cells with the outputs
//! under the code that made them; the buffer claims the notebook codec and is
//! unmodified with no undo to walk back into JSON; and `:save` answers with the
//! file *byte for byte* as nbformat wrote it — `false` and `{}` in the metadata
//! included, which the editor's own JSON decoder cannot tell from `null` — and
//! with exactly the edited line changed once a cell is edited. A markdown
//! cell is drawn as org: its `*text*` shows as emphasis, stars hidden. A
//! language server is shown the code cells line for line, and org's keys are
//! on in a markdown cell and off in a code cell.
//!
//! Needs `python3` on PATH (standard library only). Running a kernel needs
//! Jupyter and is not tested here.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

/// Written by `nbformat.write`, so it is what Jupyter itself puts on disk.
const NOTEBOOK: &str = r##"{
 "cells": [
  {
   "cell_type": "markdown",
   "id": "1161fb9e",
   "metadata": {},
   "source": [
    "# Title\n",
    "Some *text* — ünïcode 😀\n"
   ]
  },
  {
   "cell_type": "code",
   "execution_count": 1,
   "id": "0bd715e2",
   "metadata": {},
   "outputs": [
    {
     "name": "stdout",
     "output_type": "stream",
     "text": [
      "hi\n",
      "there\n"
     ]
    },
    {
     "data": {
      "text/plain": [
       "2"
      ]
     },
     "execution_count": 1,
     "metadata": {},
     "output_type": "execute_result"
    }
   ],
   "source": [
    "import sys\n",
    "print('hi')\n",
    "1+1"
   ]
  },
  {
   "cell_type": "code",
   "execution_count": null,
   "id": "ba4e897d",
   "metadata": {},
   "outputs": [],
   "source": []
  }
 ],
 "metadata": {
  "empty": {},
  "flag": false,
  "kernelspec": {
   "display_name": "Python 3",
   "language": "python",
   "name": "python3"
  }
 },
 "nbformat": 4,
 "nbformat_minor": 5
}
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

/// The application's three duties to the image, as `crates/app/src/readers.rs`
/// does them: mode hooks, codec calls, and the JSON-RPC child's messages.
fn pump(shared: Shared, lisp: Arc<zemacs_lisp::Lisp>) {
    std::thread::spawn(move || loop {
        let (hooks, forms) = {
            let mut ed = shared.lock().unwrap();
            (std::mem::take(&mut ed.pending_hooks), std::mem::take(&mut ed.pending_lisp))
        };
        for hook in hooks {
            lisp.eval(format!(
                "(let ((h (find-symbol {:?} :zemacs))) (when (and h (fboundp h)) (funcall h)))",
                hook.to_uppercase()
            ));
        }
        for form in forms {
            lisp.eval(form);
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

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

#[test]
fn a_notebook_opens_as_cells_and_saves_back_byte_for_byte() {
    let dir = std::env::temp_dir().join(format!("zemacs_notebook_mode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("analysis.ipynb");
    std::fs::write(&path, NOTEBOOK).unwrap();

    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n\
             (load {:?} :verbose nil :print nil)\n(load {:?} :verbose nil :print nil)\n\
             (load {:?} :verbose nil :print nil)\n(load {:?} :verbose nil :print nil)\n\
             (load {:?} :verbose nil :print nil)\n(load {:?} :verbose nil :print nil)\n\
             (clrhash *lsp-servers*)\n(message \"notebook test init loaded\")\n",
            runtime(""),
            runtime("library.lisp"),
            runtime("rpc.lisp"),
            // For the view a language server is shown; `clrhash` so no real
            // pylsp is started underneath the test.
            runtime("lsp.lisp"),
            // Markdown cells are drawn as org, by these two.
            runtime("modes/org-latex.lisp"),
            runtime("modes/org-modern.lisp"),
            runtime("modes/notebook.lisp"),
        ),
    )
    .unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init));
    pump(shared.clone(), lisp.clone());
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "notebook test init loaded").then_some(())
    });

    // What `open_file` does.
    shared.lock().unwrap().load(NOTEBOOK, Some(path.clone()), None);
    let text = wait(&shared, "the JSON to become cells", |ed| {
        let t = ed.buffer.text.to_string();
        t.starts_with("# %%").then_some(t)
    });
    assert_eq!(
        text,
        "# %% [markdown] 1161fb9e\n# Title\nSome *text* — ünïcode 😀\n\n\
         # %% [code] 0bd715e2\nimport sys\nprint('hi')\n1+1\n\
         # %% [out] 0bd715e2\nhi\nthere\n2\n\
         # %% [code] ba4e897d\n\n"
    );
    {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.major_mode, "notebook-mode");
        assert_eq!(ed.buffer.codec.as_deref(), Some("ZEMACS::NOTEBOOK-CODEC"));
        assert!(!ed.buffer.modified, "a notebook just opened has nothing to save");
    }
    // Waited for: the language is set after the text, by the same function, and a
    // Lisp function is not atomic.
    wait(&shared, "the kernel's language", |ed| {
        (ed.buffer.language.as_deref() == Some("python")).then_some(())
    });
    wait(&shared, "the cell headers drawn as Jupyter draws them, the markdown as org", |ed| {
        let shown: Vec<_> = ed.buffer.overlays().iter().filter_map(|o| o.display.clone()).collect();
        // `text' is the markdown cell's `*text*', drawn as org emphasis with
        // its stars hidden: markdown cells are org.
        (shown == ["Markdown", "text", "In [1]:", "Out[1]:", "In [ ]:"]).then_some(())
    });
    // A language server is the kernel language's, shown the code cells and
    // every other line as a bare comment, so its lines are the buffer's lines.
    lisp.eval(r#"(message (format nil "LSPVIEW ~a ~s" (%lsp-mode) (%lsp-text)))"#.into());
    let view = wait(&shared, "the LSP view", |ed| {
        ed.messages.iter().find_map(|m| m.strip_prefix("LSPVIEW ").map(str::to_owned))
    });
    assert_eq!(
        view,
        "python-mode \"# %% [markdown] 1161fb9e\n#\n#\n#\n\
         # %% [code] 0bd715e2\nimport sys\nprint('hi')\n1+1\n\
         # %% [out] 0bd715e2\n#\n#\n#\n\
         # %% [code] ba4e897d\n\n\""
    );

    // Org's keys in a markdown cell: a minor mode holding org-mode's bindings,
    // on while point is in prose — less the cell's own keys — and off in code.
    let prose = |at: usize, tag: &str| {
        lisp.eval(format!(
            "(progn (goto-char {at}) (%nb-org-keys-follow) \
               (message (format nil \"{tag} ~:[off~;on~]\" (minor-mode-p \"notebook-prose\"))))"
        ));
        let want = tag.to_owned();
        wait(&shared, tag, |ed| {
            ed.messages.iter().rev().find_map(|m| m.strip_prefix(&format!("{want} ")).map(str::to_owned))
        })
    };
    let in_title = text.find("# Title").unwrap() + 2;
    assert_eq!(prose(in_title, "PROSE-IN"), "on");
    {
        let ed = shared.lock().unwrap();
        let bound = |k: &str| ed.mode_keymap.get(&("notebook-prose".into(), k.into())).cloned();
        assert_eq!(bound("SPC m M").as_deref(), Some("org-modern"), "org's own keys are copied");
        assert_eq!(bound("SPC m m"), None, "a cell key stays the notebook's");
    }
    let in_code = text.find("import sys").unwrap();
    assert_eq!(prose(in_code, "PROSE-OUT"), "off");

    shared.lock().unwrap().apply(EditorCommand::Undo);
    assert!(
        shared.lock().unwrap().buffer.text.to_string().starts_with("# %%"),
        "undo walked back into the file's JSON"
    );

    let id = shared.lock().unwrap().buffer.id;
    let save = |want: &str| {
        lisp.eval(format!("(notebook-codec :save {id} {:?})", path.display().to_string()));
        let deadline = Instant::now() + PATIENCE;
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(EditorCommand::SaveText { buffer, path: to, text, .. }) => {
                    assert_eq!((buffer, to.as_path()), (id, path.as_path()));
                    assert_eq!(text, want, "the file a save would write");
                    return;
                }
                Ok(_) => {}
                Err(_) => assert!(Instant::now() < deadline, "no save-text came back"),
            }
        }
    };
    save(NOTEBOOK);

    // An edit to a cell is an edit to that cell's source in the file, and to
    // nothing else.
    {
        let mut ed = shared.lock().unwrap();
        let at = ed.buffer.text.to_string().find("1+1").unwrap() + 3;
        let at = ed.buffer.text.byte_to_char(at);
        ed.apply(EditorCommand::InsertAt(at, "\n2+2".into()));
    }
    save(&NOTEBOOK.replace("    \"1+1\"\n", "    \"1+1\\n\",\n    \"2+2\"\n"));

    let _ = std::fs::remove_dir_all(&dir);
}
