//! A drawing written as a list arrives as a drawing.
//!
//! What is pinned is the bridge: `canvas` and the looks of a `block` print what
//! `crates/lisp/src/graphics.rs` reads, `backdrop-paint` puts a paint behind the text
//! and the setting follows it, a pointer on a canvas reaches the function that asked,
//! what is wrong is said and nothing is put up, and every example of the gallery is
//! one the reader takes.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::look::Backdrop;
use zemacs_core::{Editor, Shared};
use zemacs_gui::{Bevel, Node};
use zemacs_paint::{ink, Ink, Kind, Paint, Shape, Side};

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!("timed out waiting for {what}; last={seen:#?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The nodes of the page up now, once it is not the one with `was` nodes.
fn page(ed: &Editor) -> Option<Vec<Node>> {
    let scene = ed.buffer.scene.as_ref()?;
    Some((0..).map_while(|n| scene.node(n).cloned()).collect())
}

fn said(shared: &Shared, tag: &str) -> String {
    wait(shared, tag, |ed| ed.messages.iter().find_map(|m| m.strip_prefix(tag).map(str::to_string)))
}

#[test]
fn a_drawing_written_as_a_list_arrives_as_a_drawing() {
    let runtime = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime")).unwrap();
    let dir = std::env::temp_dir().join(format!("zemacs_graphics-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("shaders")).unwrap();
    std::fs::write(dir.join("shaders/mine.metal"), "float4 paint(float2 at, thread const Env& e) { return e.page; }").unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!("(in-package :zemacs)\n(load {:?} :verbose nil :print nil)\n(load-runtime-modules)\n(message \"graphics init loaded\")\n", runtime.join("library.lisp")),
    )
    .unwrap();
    std::env::set_var("ZEMACS_RUNTIME", &runtime);
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "graphics init loaded").then_some(()));

    // Shapes, computed and not; nothing for a NIL; numbers of every kind.
    lisp.eval(
        "(progn (create-buffer \"*draw*\")
           (scene-set (block :background 'accent :tint 40 :border \"text / 20%\" :radius 8 :hover '(:move (0 -2) :background \"card\")
             (block :background \"card\" :border \"line\" :corners :card)
             (canvas :width 300 :units '(100 50) :on-drag (lambda (x y p) (message (format nil \"DRAG ~,1f ~,1f ~a\" x y p)))
               '(rect 0 0 1/2 1.5d0 :fill \"#ff0000\" :tag beep)
               nil
               (loop for i from 1 to 3 collect `(circle ,i ,(* i 0.25) 2))
               '(text \"a \\\"b\\\" é\" 1 2)))))"
            .into(),
    );
    let nodes = wait(&shared, "the drawing", page);
    let Some(Node::Canvas { canvas, .. }) = nodes.iter().find(|n| matches!(n, Node::Canvas { .. })) else { panic!("{nodes:?}") };
    assert_eq!(canvas.items.len(), 5, "{:?}", canvas.items);
    assert_eq!(canvas.units.map(|u| (u[0].0, u[1].0)), Some((100.0, 50.0)));
    let Kind::Shape(Shape::Rect { w, h, .. }) = &canvas.items[0].kind else { panic!() };
    assert_eq!((w.v(), h.v()), (0.5, 1.5));
    assert!(canvas.items[0].tag.is_some());
    assert_eq!(canvas.items[1].fill, [Paint::Solid(Ink::face(ink::TEXT))]);
    assert!(matches!(&canvas.items[4].kind, Kind::Text(t) if t.text == "a \"b\" é"));
    let Some(style) = nodes.iter().find_map(|n| match n {
        Node::Block(b) => b.skin.as_ref()?.style.clone(),
        _ => None,
    }) else {
        panic!("no style in {nodes:?}")
    };
    // A face with a tint is that much of it, and the hover has another in its place.
    assert_eq!(style.fill, [Paint::Solid(Ink::Face { face: ink::ACCENT, strength: 1.0.into(), alpha: 0.4.into() })]);
    assert_eq!(style.over.as_ref().unwrap().fill, [Paint::Solid(Ink::face(ink::CARD))]);
    assert_eq!(style.border.as_ref().map(|b| b.side), Some(Side::Inside));
    assert!(style.over.is_some() && style.fx.transition.is_some());
    // One that asks for no more than a skin has is a skin still.
    assert!(nodes.iter().any(|n| matches!(n, Node::Block(b) if b.skin.as_ref().is_some_and(|s| s.style.is_none() && s.background.is_some() && s.border.is_some()))));

    // The pointer, as the app tells it.
    lisp.eval(format!("(%scene-point {} 12.5 3.5 :move)", canvas.drag.unwrap()));
    assert_eq!(said(&shared, "DRAG "), "12.5 3.5 MOVE");

    // What is wrong is said, with what it is wrong with, and the page stays.
    lisp.eval("(scene-set (block (canvas '(rect 1 2 3 4 :colour red))))".into());
    assert!(said(&shared, "scene-set: ").contains("has no `:colour`"));
    assert_eq!(page(&shared.lock().unwrap()), Some(nodes));

    // Behind the text, and a shader of the user's own by its name.
    lisp.eval("(backdrop-paint '(shader \"mine\" :fps 12 :args (0.5 2) :else (linear page accent)))".into());
    let paint = wait(&shared, "the backdrop", |ed| ed.backdrop_paint.clone());
    let Paint::Shader(s) = &*paint else { panic!("{paint:?}") };
    assert!(matches!(&s.source, zemacs_paint::Source::File(f) if f.ends_with("shaders/mine.metal")));
    assert_eq!((s.fps, s.args.len()), (12, 2));
    assert_eq!(shared.lock().unwrap().settings.look.backdrop, Backdrop::Paint);
    lisp.eval("(backdrop-paint '(shader \"nobody\"))".into());
    assert!(said(&shared, "backdrop: ").contains("no such shader"));
    lisp.eval("(backdrop-paint)".into());
    wait(&shared, "no backdrop", |ed| (ed.backdrop_paint.is_none() && ed.settings.look.backdrop == Backdrop::Plain).then_some(()));

    // The gallery: every example is on the page, and none of them says it is wrong.
    lisp.eval("(message (format nil \"EXAMPLES ~d\" (length (%gallery-examples))))".into());
    let examples: usize = said(&shared, "EXAMPLES ").parse().unwrap();
    assert!(examples >= 16);
    lisp.eval("(progn (create-buffer \"*x*\") (graphics-gallery) (message \"GALLERY up\"))".into());
    said(&shared, "GALLERY ");
    let nodes = page(&shared.lock().unwrap()).expect("a page");
    let drawn = nodes.iter().filter(|n| matches!(n, Node::Canvas { .. })).count();
    let bevelled = usize::from(nodes.iter().any(|n| matches!(n, Node::Block(b) if b.skin.as_ref().is_some_and(|s| s.bevel == Some(Bevel::Sunken)))));
    let styled = nodes.iter().filter(|n| matches!(n, Node::Block(b) if b.skin.as_ref().and_then(|s| s.style.as_ref()).is_some())).count();
    assert_eq!(drawn + styled + bevelled, examples, "an example that draws nothing: {:?}", shared.lock().unwrap().messages.last());

    let _ = std::fs::remove_dir_all(&dir);
}
