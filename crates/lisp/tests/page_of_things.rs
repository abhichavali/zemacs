//! `%draw-page` and `%dress-page` with rows that say how they are drawn.
//!
//! How each of it looks is the renderer's and is tested there. What is pinned here
//! is the way from Lisp to it: every property of a row and of a cell under the name
//! `docs/reference.org` gives it, that one nobody knows is no error, and that a text
//! somebody is writing can be dressed without a character of it changing.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::overlay::Align;
use zemacs_core::page::{CellLook, Ink, Shape, Trim};
use zemacs_core::page_style::{columns, CellRole, RowRole};
use zemacs_core::{Editor, EditorCommand, HlKind, RowLook, Shared};

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            panic!("timed out waiting for {what}; status={:?} text={:?}", ed.status, ed.buffer.text.to_string());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_page_says_how_its_rows_and_cells_are_drawn() {
    let dir = std::env::temp_dir().join(format!("zemacs_page_of_things-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(&init, "(in-package :zemacs)\n(message \"ready\")\n").unwrap();
    let (_tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(_tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "ready").then_some(()));
    let ask = |tag: &str, form: &str| {
        lisp.eval(format!("(message (format nil \"{tag} ~s\" {form}))"));
        wait(&shared, tag, |ed| ed.messages.iter().rev().find_map(|m| m.strip_prefix(&format!("{tag} ")).map(String::from)))
    };

    shared.lock().unwrap().apply(EditorCommand::CreateBuffer("*things*".into()));
    let here = shared.lock().unwrap().buffer.id;
    let rows = r#"'(((0 :tall 200 :skip t) ("Chores" :ui 160 :weight "bold"))
        ((7 :tall 150 :above 20 :below 40 :card 2 :part 5 :head t :tone "warning" :ground "diff-added" :rule t :inset 2
            :old 12 :new 14 :old-digits 2 :digits 3 :wrap t :colour-of-the-sky "blue")
         ("sweep" :ui 100 :ink "quiet" :shape "chip" :tint "type" :wide 8 :place "right" :right 3 :cut "front" :point t
            :click "chore-done")
         ("s" :ink "faint") ("go" :shape "button" :cut "back") ("*" :shape "graph") ("hidden" :display "")))"#;
    assert_eq!(ask("drawn", &format!("(%draw-page {here} {rows} t)")), "T");
    {
        let ed = shared.lock().unwrap();
        assert!(ed.buffer.is_sheet());
        assert_eq!(ed.buffer.text.to_string(), "Chores\nsweepsgo*hidden");
        assert_eq!((ed.buffer.row_key(0), ed.buffer.row_key(1)), (0, 7));
        assert_eq!(ed.buffer.row_look(0), Some(RowLook { tall: 200, above: 30, skip: true, ..Default::default() }));
        // It is the first line of a card, and has at least the air of one.
        let row = RowLook {
            tall: 150,
            above: 30,
            below: 40,
            card: 2,
            part: 5,
            ground: Some(HlKind::DiffAdded),
            numbers: (12, 14),
            digits: (2, 3),
            inset: 2,
            wrap: true,
            rule: true,
            head: true,
            tone: Some(HlKind::Warning),
            skip: false,
        };
        assert_eq!(ed.buffer.row_look(1), Some(row));
        let cells: Vec<CellLook> = ed.buffer.overlays().iter().filter_map(|o| o.cell.as_deref().cloned()).collect();
        let sweep = CellLook {
            ui: 100,
            ink: Ink::Quiet,
            shape: Shape::Chip,
            tint: Some(HlKind::Type),
            wide: 8,
            place: Some(Align::Right),
            right: 3,
            cut: Some(Trim::Front),
            click: Some("chore-done".into()),
        };
        assert_eq!(cells[1], sweep);
        let rest: Vec<(Ink, Shape, Option<Trim>)> = cells[2..].iter().map(|c| (c.ink, c.shape, c.cut)).collect();
        let plain = Ink::Full;
        assert_eq!(rest, [(Ink::Faint, Shape::None, None), (plain, Shape::Button, Some(Trim::Back)), (plain, Shape::Graph, None)]);
        let hidden = ed.buffer.overlays().iter().find(|o| o.display.is_some()).expect("the text that is not shown");
        assert_eq!(hidden.display.as_deref(), Some(""));
    }

    // By what it is, and by what it is but for what is said after that.
    let named = r#"'(((1 :as "heading") ("main" :as "current" :face "type") ("3" :as "count" :ink "faint" :letters 7 :right 2))
        ((2 :as "item" :tall 300 :card 1) ("x" :as "no-such-thing")))"#;
    assert_eq!(ask("named", &format!("(%draw-page {here} {named} t)")), "T");
    {
        let ed = shared.lock().unwrap();
        let (heading, item) = (RowRole::Heading.look(), RowRole::Item.look());
        assert_eq!(ed.buffer.row_look(0), Some(RowLook { above: 30, ..heading }));
        assert_eq!(ed.buffer.row_look(1), Some(RowLook { tall: 300, card: 1, above: 30, below: 30, ..item }));
        let cells: Vec<CellLook> = ed.buffer.overlays().iter().filter_map(|o| o.cell.as_deref().cloned()).collect();
        let (name, count) = (CellRole::Current.style(), CellRole::Count.style());
        assert_eq!(cells[0], CellLook { ui: name.ui, ink: name.ink, shape: name.shape, ..Default::default() });
        assert_eq!(cells[1], CellLook { ui: count.ui, ink: Ink::Faint, shape: count.shape, wide: columns(7, count.ui) as u8, right: 2, ..Default::default() });
        assert_eq!(cells.len(), 2, "a role nobody knows is no look");
    }

    // A page drawn again with nothing said is a page of text.
    assert_eq!(ask("plain", &format!("(%draw-page {here} '((1 \"one\")) t)")), "T");
    assert!(!shared.lock().unwrap().buffer.is_sheet());

    // A text is dressed where it is, and keeps its words and its cursor.
    shared.lock().unwrap().load("pick one\npick two", None, None);
    shared.lock().unwrap().apply(EditorCommand::MoveTo(12));
    let text = shared.lock().unwrap().buffer.id;
    let steps = r#"'(((1 :tall 140) ("pick" :shape "chip") " one") ((2 :tall 140) ("pick" :shape "chip") " too"))"#;
    assert_eq!(ask("dressed", &format!("(%dress-page {text} {steps})")), "T");
    {
        let ed = shared.lock().unwrap();
        assert_eq!((ed.buffer.text.to_string().as_str(), ed.buffer.cursor), ("pick one\npick two", 12));
        assert_eq!(ed.buffer.row_look(1).unwrap().tall, 140);
        assert_eq!(ed.buffer.overlays().len(), 1, "the line that says something else gets its height and no more");
    }
    assert_eq!(ask("undressed", &format!("(%dress-page {text} nil)")), "T");
    assert!(!shared.lock().unwrap().buffer.is_sheet());
    assert_eq!(ask("nowhere", "(%dress-page 99999 nil)"), "NIL");
    std::fs::remove_dir_all(&dir).unwrap();
}
