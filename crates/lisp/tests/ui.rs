//! The widgets of `runtime/gui.lisp`, as an application's page is built of them: a
//! list whose rows are a table and not nodes, a filter that is typed into, the keyboard
//! going from item to item, and two pages up at once whose buttons both work.

use std::path::Path;
use std::time::Duration;

use zemacs_core::{Key, Shared};
use zemacs_gui::{Block, Node, Run, Scene};

mod support {
    use super::*;

    pub fn wait<T>(shared: &Shared, what: &str, mut f: impl FnMut(&mut zemacs_core::Editor) -> Option<T>) -> T {
        for _ in 0..1000 {
            if let Some(t) = f(&mut shared.lock().unwrap()) {
                return t;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let ed = shared.lock().unwrap();
        panic!("timed out waiting for {what}; messages: {:?}", ed.messages);
    }

    /// What the app does with a key: apply what core can, and hand Lisp the rest.
    pub fn press(shared: &Shared, lisp: &zemacs_lisp::Lisp, keys: &[Key]) {
        for &key in keys {
            let mut ed = shared.lock().unwrap();
            for cmd in ed.handle_key(key) {
                match cmd {
                    zemacs_core::EditorCommand::CallLisp(form) => lisp.eval(form),
                    cmd => ed.apply(cmd),
                }
            }
        }
    }
}
use support::*;

fn blocks(scene: &Scene) -> impl Iterator<Item = &Block> {
    (0..scene.len()).filter_map(|id| match scene.node(id) {
        Some(Node::Block(b)) => Some(b),
        _ => None,
    })
}

/// Every word on a page, in order.
fn words(scene: &Scene) -> String {
    let mut out = String::new();
    for id in 0..scene.len() {
        if let Some(Node::Text { runs, .. }) = scene.node(id) {
            for run in runs {
                if let Run::Text { text, .. } = run {
                    out.push_str(text);
                }
            }
            out.push('\n');
        }
    }
    out
}

const PAGE: &str = r#"
(defvar *picked* nil)
(defvar *table* (scene-table '(("1" "Two Sum" "Easy") ("2" "Add Two	Numbers" "Medium") ("3" "Longest" "Medium"))))
(defun draw-list (&optional keep)
  (scene-set
    (ui-page :placeholder "Search" :select 0 :width :fill
      :header (ui-bar (ui-heading "Problems") (ui-space) (ui-field) (text (tally-run))
                      (ui-button "Medium" :kind :primary :key "m"
                                 :tag (lambda () (draw-list '((2 "Medium"))))))
      (ui-list *table* (list (list 40 (cell 0 :face "tertiary"))
                             (list :fill (cell 1))
                             (list 80 (cell 2 (cell-when "Easy" (run "easy!" :face "git-added")))))
               :search '(0 1) :keep keep
               :tag (lambda (row) (message (format nil "OPEN ~s" (scene-row *table* row))))))))
"#;

#[test]
fn a_page_of_widgets_is_filtered_walked_and_clicked() {
    let runtime = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime")).unwrap();
    let init = std::env::temp_dir().join(format!("zemacs_test_ui-{}.lisp", std::process::id()));
    let load = |file: &str| format!("(load {:?})\n", runtime.join(file).display().to_string());
    let load = ["(in-package :zemacs)\n", &load("library.lisp"), &load("modes/modes.lisp"), &load("gui.lisp"), PAGE, "(ui-keys \"normal\")\n(message \"LOADED\")\n"].concat();
    std::fs::write(&init, load).unwrap();
    let (tx, _rx): (_, crossbeam_channel::Receiver<_>) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    let said = |what: &str| wait(&shared, what, |ed| ed.messages.iter().any(|m| m == what).then_some(()));
    said("LOADED");
    // The editor starts on the dashboard, which has keys of its own.
    lisp.eval("(create-buffer \"*list*\")".into());
    wait(&shared, "a buffer", |ed| (ed.buffer.name() == "*list*").then_some(()));

    // --- a list is one node, and what it shows is worked out from its table ------
    lisp.eval("(draw-list)".into());
    let tally = wait(&shared, "the page", |ed| ed.buffer.scene.as_ref().map(Scene::tally));
    assert_eq!(tally, 3);
    {
        let ed = shared.lock().unwrap();
        let scene = ed.buffer.scene.as_ref().unwrap();
        assert!(scene.app());
        let lists = (0..scene.len()).filter(|&id| matches!(scene.node(id), Some(Node::List(_)))).count();
        assert_eq!(lists, 1);
        assert_eq!(blocks(scene).filter(|b| b.scroll).count(), 1, "the list scrolls and its header does not");
        // A tab in a cell would have made another column of what follows it.
        let Some(Node::List(list)) = (0..scene.len()).find_map(|id| scene.node(id).filter(|n| matches!(n, Node::List(_)))) else {
            unreachable!()
        };
        assert_eq!((list.rows.cell(1, 1), list.rows.cell(1, 2)), ("Add Two Numbers", "Medium"));
    }

    // --- typing, which Rust answers -------------------------------------------------
    // `/` goes into the field, and then a `j` is a letter.
    press(&shared, &lisp, &[Key::Char('/')]);
    wait(&shared, "the field to have the keyboard", |ed| ed.typing_in_scene().then_some(()));
    press(&shared, &lisp, &"two j".chars().map(Key::Char).collect::<Vec<_>>());
    assert_eq!(shared.lock().unwrap().buffer.scene.as_ref().unwrap().tally(), 0);
    press(&shared, &lisp, &[Key::Backspace, Key::Backspace]);
    assert_eq!(shared.lock().unwrap().buffer.scene.as_ref().unwrap().tally(), 2);
    // Down to the second of the two, and Enter opens it: by its number in the table.
    press(&shared, &lisp, &[Key::Down, Key::Enter]);
    said("OPEN (\"2\" \"Add Two Numbers\" \"Medium\")");
    assert!(!shared.lock().unwrap().typing_in_scene(), "and the keyboard is the editor's again");

    // --- a button that draws the page again leaves what was typed ----------------------
    let tag = {
        let ed = shared.lock().unwrap();
        let scene = ed.buffer.scene.as_ref().unwrap();
        let tag = blocks(scene).find(|b| b.skin.as_ref().is_some_and(|s| s.background == Some(33))).and_then(|b| b.tag);
        tag.expect("a primary button is on the accent")
    };
    lisp.eval(format!("(%scene-click {tag})"));
    let left = wait(&shared, "only the medium ones", |ed| {
        let scene = ed.buffer.scene.as_ref()?;
        (scene.tally() == 1).then(|| scene.field().unwrap().text.clone())
    });
    assert_eq!(left, "two");

    // --- two pages at once ----------------------------------------------------------------
    // Drawing one must not take away what the buttons of the other do.
    let here = shared.lock().unwrap().buffer.id;
    lisp.eval("(create-buffer \"*other*\")".into());
    let other = wait(&shared, "another buffer", |ed| (ed.buffer.id != here).then_some(ed.buffer.id));
    lisp.eval(r#"(scene-set (ui-page (ui-button "Hello" :tag (lambda () (message "HELLO")))))"#.into());
    let hello = wait(&shared, "its page", |ed| blocks(ed.buffer.scene.as_ref()?).find_map(|b| b.tag));
    lisp.eval(format!("(scene-set-in {here} (ui-page (ui-button \"Again\" :tag (lambda () (message \"AGAIN\")))))"));
    wait(&shared, "the first page drawn again", |ed| {
        words(ed.buffer_by_id(here)?.scene.as_ref()?).contains("Again").then_some(())
    });
    lisp.eval(format!("(%scene-click {hello})"));
    said("HELLO");
    assert_ne!(here, other);

    // --- every widget makes a page that can be read ------------------------------------------
    let from = shared.lock().unwrap().messages.len();
    lisp.eval(
        r#"(scene-set
             (ui-page :header (ui-tabs 1 (list (list "One" #'scene-set) (list "Two" #'scene-set :icon "book" :count 3 :key "2")))
                      :footer (ui-bar (ui-key "C-c C-c")) :width 500
               (ui-chips (ui-chip "Easy" :tone :good) (ui-chip "Array" :icon "code" :current t) (ui-spinner "Running"))
               (ui-segments 0 (list (list "A" #'scene-set) (list "B" #'scene-set)))
               (ui-card (ui-heading "Title" 2) (ui-text (run "10") (run "4" :size 80 :rise 40)))
               (ui-callout :warn "Mind" (ui-label "the gap")) (ui-progress 1 3) (ui-progress 0 0)
               (ui-section "More" t (lambda ()) (ui-divider)) (ui-section "Less" nil (lambda ()) (ui-label "hidden"))
               (ui-table '((60 nil :title "When") (:fill nil :title "What" :align :end :above 200))
                         (list (list nil (ui-label "now") (ui-label "this")) (list #'scene-set (ui-icon "check") (ui-label "that"))))
               (ui-code (format nil "def f():~%~%    return 1") :language "python" :title "f.py" :numbers 7 :mark 9
                        :on-line (lambda (n) (when (= n 9) (lambda () (message (format nil "LINE ~d" n)))))
                        :actions (ui-button nil :icon "copy" :help "Copy" :busy t))
               (ui-state "pause" :warn "Stopped" :words "line 3" :said "division by zero")
               (ui-section "Counted" t (lambda ()) :count 41 :actions (list (ui-switch t (lambda ()) :help "on") (ui-act "cross" (lambda ()) "Away")) :inset 0 (ui-aside "beside" :face "warning"))
               (ui-branch 2 t (lambda ()) (ui-mono "xs") (ui-aside "list")) (ui-branch 0 :leaf nil (ui-mono "leaf"))
               (ui-tools (list "play" (lambda ()) :help "Go" :key "F5" :tone :good) nil
                         (list "stop" (lambda ()) :help "Stop" :disabled t) (list "refresh" (lambda ()) :help "Over" :busy t))
               (ui-button "Greyed" :tag (lambda ()) :help "Greyed" :disabled t)
               (ui-empty "offline" "Nothing" "Nobody home." (ui-button "Again" :icon "refresh"))))"#
            .into(),
    );
    let (page, line) = wait(&shared, "a page of everything", |ed| {
        let scene = ed.buffer.scene.as_ref()?;
        let line = blocks(scene).filter(|b| b.skin.as_ref().is_some_and(|s| s.tint == 14 && s.background == Some(28))).find_map(|b| b.tag);
        words(scene).contains("Nobody home.").then(|| (words(scene), line))
    });
    for there in ["One", "Two", "Easy", "Running", "Title", "the gap", "When", "return", "7", "9", "Again", "Stopped", "division by zero", "41", "beside", "leaf", "F5"] {
        assert!(page.contains(there), "no {there:?} in {page}");
    }
    assert!(!page.contains("hidden"), "a section that is shut");
    // What cannot be used is there, and is not a button.
    {
        let ed = shared.lock().unwrap();
        let can = |help: &str| {
            let it = blocks(ed.buffer.scene.as_ref().unwrap()).find(|b| b.help.as_deref() == Some(help));
            it.map(|b| b.tag.is_some())
        };
        let want = [("Go", true), ("Stop", false), ("Over", false), ("Greyed", false), ("on", true), ("Away", true)];
        assert_eq!(want.map(|(help, _)| can(help)), want.map(|(_, is)| Some(is)));
    }
    lisp.eval(format!("(%scene-click {})", line.expect("the marked line can be clicked")));
    said("LINE 9");
    let ed = shared.lock().unwrap();
    let wrong: Vec<_> = ed.messages[from..].iter().filter(|m| m.contains("scene") || m.contains("rror")).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}
