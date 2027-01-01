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
//! What a run says is drawn: queued, running and for how long, how long it took,
//! failed and at which line, in the traceback and in the cell. A data frame is laid
//! out from its cells, a long output is folded until `TAB`, and the cell point is in
//! is marked. Cells move with their outputs, and the modeline has the kernel.
//!
//! Needs `python3` on PATH (standard library only). No kernel is run: what the bridge
//! would say of one is said here. That it does say it is `scripts/test_notebook.py`'s,
//! against a stand-in server.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, HlKind, Shared};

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

    // --- a run, as the bridge reports one ---------------------------------------------------
    // `%nb-call` is what would ask for a kernel. It answers nothing, so cells stay queued
    // until they are said to have got further.
    let text = || shared.lock().unwrap().buffer.text.to_string();
    let drawn = |ed: &Editor| -> Vec<String> {
        // What stands for the headers, with how the cell stands after its number.
        let text = ed.buffer.text.to_string();
        let mut on: Vec<_> = ed.buffer.overlays().iter().filter(|o| o.display.is_some()).collect();
        on.sort_by_key(|o| o.start);
        let chars: Vec<char> = text.chars().collect();
        let mut out: Vec<String> = Vec::new();
        for o in on {
            let line: String = chars[..o.start].iter().rev().take_while(|c| **c != '\n').collect();
            match (line.ends_with('#'), chars[o.start]) {
                (false, '#') => out.push(o.display.clone().unwrap()),
                (true, _) => *out.last_mut().unwrap() += o.display.as_deref().unwrap(),
                _ => {}
            }
        }
        out
    };
    let heads = |what: &str, want: &[&str]| {
        wait(&shared, &format!("{what}: {want:?}, not {:?}", drawn(&shared.lock().unwrap())), |ed| {
            (drawn(ed) == want).then_some(())
        })
    };
    let code = |at: &str| {
        let ed = shared.lock().unwrap();
        let text = ed.buffer.text.to_string();
        ed.buffer.text.byte_to_char(text.find(at).unwrap_or_else(|| panic!("{at:?} in {text}")))
    };
    let kernel = |want: &str| {
        wait(&shared, &format!("the modeline to say {want:?}"), |ed| (ed.buffer.mode_process == want).then_some(()))
    };
    lisp.eval("(defun %nb-call (method params on-ok &optional on-fail) (declare (ignore method params on-ok on-fail)))".into());
    lisp.eval(format!(
        "(defun say (method &rest more) (%nb-notify nil method (apply #'jobj \"key\" \"{id}\" more)))\n\
         (let ((nb (gethash {id} *notebooks*))) (setf (notebook-kernel nb) \"k\" (notebook-name nb) \"python3\") \
           (%nb-redecorate nb))"
    ));
    kernel("python3");
    lisp.eval(format!("(progn (goto-char {}) (notebook-run-below))", code("import sys")));
    heads("both are queued", &["Markdown", "In [*]:  queued", "Out[*]:", "In [*]:  queued"]);
    kernel("python3, 2 to run");
    let output = |cell: &str, state: &str, took: &str, count: u32, display: &str| {
        let done = if state == "running" { "nil" } else { "t" };
        lisp.eval(format!(
            "(say \"jupyter/output\" \"cell\" {cell:?} \"state\" {state:?} \"took\" {took} \"count\" {count} \
               \"done\" {done} \"display\" '({display}) \
               \"pairs\" '((\"execution_count\" \"{count}\") (\"outputs\" \"[]\")))"
        ));
    };
    output("0bd715e2", "running", "0.01", 5, "(\"text\" \"hi\")");
    heads("one runs", &["Markdown", "In [*]:  running", "Out[*]:", "In [*]:  queued"]);
    lisp.eval("(say \"jupyter/tick\" \"cell\" \"0bd715e2\" \"took\" 2.01)".into());
    heads("and says for how long", &["Markdown", "In [*]:  running 2 s", "Out[*]:", "In [*]:  queued"]);

    // It fails at its second line, called from its last.
    let trace = "-----\nZeroDivisionError      Traceback (most recent call last)\n\
                 Cell In[5], line 4\n      2 print('hi')\n      3 1+1\n----> 4 2+2\n\n\
                 Cell In[5], line 2\n      1 import sys\n----> 2 print('hi')\n\n\
                 ZeroDivisionError: division by zero";
    output("0bd715e2", "failed", "2.5", 5, &format!("(\"text\" \"hi\") (\"traceback\" {trace:?} \"ZeroDivisionError\")").replace("\\n", "\n"));
    output("ba4e897d", "skipped", "nil", 0, "");
    lisp.eval("(say \"jupyter/closed\")".into());
    heads("one failed", &["Markdown", "In [5]:  failed after 2.5 s", "Out[5]:", "In [0]:  not run: one before it failed"]);
    kernel("python3 is gone");
    wait(&shared, "the line that failed marked, in the cell and in each frame", |ed| {
        let line = |at: usize| ed.buffer.text.char_to_line(at);
        let of = |o: &zemacs_core::Overlay| ed.buffer.text.line(line(o.start)).to_string();
        let in_cell: Vec<_> = ed.buffer.overlays().iter().filter(|o| o.gutter.as_deref() == Some("▶")).map(of).collect();
        let lit: Vec<_> = ed.buffer.overlays().iter()
            .filter(|o| o.line_background == Some(HlKind::Region) && o.gutter.is_none()).map(of).collect();
        (in_cell == ["print('hi')\n"] && lit == ["----> 4 2+2\n", "----> 2 print('hi')\n"]).then_some(())
    });

    // --- a data frame ------------------------------------------------------------------------
    let frame = r#"("table" "raw" (("head" ("" "city" "people")) ("rows" ("0" "Oslo" "709037") ("1" "Å" "41")) ("foot" . "2 rows × 2 columns")))"#;
    output("ba4e897d", "done", "0.5", 6, frame);
    wait(&shared, "a table in columns, its numbers in line on the right", |ed| {
        ed.buffer.text.to_string().ends_with(
            "# %% [out] ba4e897d\n   city  people\n───────────────\n0  Oslo  709037\n1  Å         41\n2 rows × 2 columns\n",
        ).then_some(())
    });
    heads("it took a while", &["Markdown", "In [5]:  failed after 2.5 s", "Out[5]:", "In [6]:  500 ms", "Out[6]:"]);

    // --- a long output -----------------------------------------------------------------------
    let folds = |ed: &Editor| -> Vec<String> {
        ed.buffer.overlays().iter().filter(|o| o.display.as_deref().is_some_and(|d| d.contains(" more line")))
            .filter_map(|o| o.display.clone()).collect()
    };
    let hidden = |ed: &Editor| {
        let row = |l: &usize| ed.buffer.text.line(*l).to_string().starts_with("row ");
        (0..ed.buffer.len_lines()).filter(|l| row(l) && ed.buffer.fold_over(*l).is_some()).count()
    };
    let long: String = (1..=100).map(|n| format!("row {n}\n")).collect();
    output("ba4e897d", "done", "0.5", 7, &format!("(\"text\" {:?})", long.trim_end()).replace("\\n", "\n"));
    wait(&shared, "the rest of a long output folded away", |ed| {
        (folds(ed) == ["80 more lines, TAB shows all"] && hidden(ed) == 79).then_some(())
    });
    lisp.eval(format!("(progn (goto-char {}) (notebook-toggle-output))", code("row 7\n")));
    wait(&shared, "all of it", |ed| (folds(ed).is_empty() && hidden(ed) == 0).then_some(()));
    lisp.eval("(notebook-toggle-output)".into());
    wait(&shared, "its first lines again", |ed| (hidden(ed) == 79).then_some(()));

    // --- the cell point is in, and moving it ---------------------------------------------------
    let marked = |ed: &Editor| {
        let o = ed.buffer.overlays().iter().find(|o| o.line_bar.is_some())?;
        Some((ed.buffer.slice_string(o.start, o.start + 15), ed.buffer.cursor))
    };
    lisp.eval(format!("(progn (goto-char {}) (%nb-org-keys-follow))", code("import sys") + 3));
    wait(&shared, "its cell marked", |ed| (marked(ed)?.0 == "# %% [code] 0bd").then_some(()));
    lisp.eval("(notebook-move-cell-up)".into());
    wait(&shared, "it above the prose", |ed| ed.buffer.text.to_string().starts_with("# %% [code] 0bd715e2\nimport sys").then_some(()));
    let moved = text();
    assert!(moved.find("# %% [out] 0bd715e2").unwrap() < moved.find("# %% [markdown]").unwrap(), "its output with it: {moved}");
    wait(&shared, "point still in the same place of it", |ed| {
        (ed.buffer.cursor == "# %% [code] 0bd715e2\nimp".len() && marked(ed)?.0 == "# %% [code] 0bd").then_some(())
    });
    lisp.eval("(progn (notebook-move-cell-up) (notebook-move-cell-down) (notebook-move-cell-down) (notebook-move-cell-down))".into());
    wait(&shared, "it is the last one", |ed| {
        let t = ed.buffer.text.to_string();
        (t.find("ba4e897d").unwrap() < t.find("0bd715e2").unwrap() && ed.status.contains("last cell")).then_some(())
    });

    let _ = std::fs::remove_dir_all(&dir);
}
