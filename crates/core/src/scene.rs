//! What core knows about a scene, which is deliberately almost nothing.
//!
//! A [`Scene`] is the other thing a window can show: a tree laid out in pixels
//! rather than a sequence of lines counted in cells. `crates/gui` owns the
//! model and the layout engine, `crates/render` owns the paint, and this crate
//! owns exactly one fact — *which buffer is showing one* — because that is the
//! only part of it the editor has to remember between frames.
//!
//! # There is no scene table
//!
//! An earlier draft of `docs/gui.org` gave scenes an id and an `Editor`-side
//! table to resolve it, and both were answers to a question nobody asks: Lisp
//! never names a scene, it names a *buffer* — `(scene-set (current-buffer) ...)`
//! — and a buffer already has somewhere to put one. So the scene lives on
//! [`Buffer::scene`](crate::Buffer::scene), an id space stops existing, and
//! killing a buffer takes its scene with it for free rather than by a sweep
//! somebody has to remember to write.
//!
//! # What is here
//!
//! [`HlKind::face_id`] and [`HlKind::from_face_id`], because `crates/gui`
//! cannot depend on core and so names colours by number; [`images`], the one
//! walk that says where in a scene an [`ImageId`] can sit; and
//! [`Editor::with_image_sizes`], which is the one place a scene is *read* here
//! rather than stored — a figure whose size only the image table knows.

use zemacs_gui::{FaceId, Field, Node, Run, Scene};

use crate::{Editor, EditorCommand, HlKind, ImageId, Key};

/// Every image `scene` names, as `(id, width, height)` and in arena order:
/// a figure at block level, a fragment inside a sentence, and nowhere else.
///
/// Written once and read for two opposite reasons, which is the whole argument
/// for it being a function. [`Editor::with_image_sizes`] asks in order to *fill
/// a missing size in*; [`Editor::prune_images`](crate::Editor) asks in order to
/// *keep the bitmap alive*. Two hand-written walks would be two chances for a
/// node kind added later to be visible to one and invisible to the other, and
/// the half that goes wrong there is the half that drops a texture a page is
/// still drawing — a scene naming a LaTeX preview no overlay names, pruned the
/// next time any overlay was deleted, painting an id that resolves to nothing.
///
/// Repeats are not removed: both callers want them. The size comes along
/// because the only question either caller asks about a figure after its id is
/// whether it has one.
pub(crate) fn images(scene: &Scene) -> impl Iterator<Item = (ImageId, u32, u32)> + '_ {
    (0..scene.len())
        .filter_map(move |id| scene.node(id))
        .flat_map(node_images)
}

/// Every image that `scene` draws with: in a canvas, and behind or round a box. Apart from
/// [`images`] because these have no size to fill in; what keeps bitmaps asks both.
pub(crate) fn painted(scene: &Scene, found: &mut dyn FnMut(ImageId)) {
    for node in (0..scene.len()).filter_map(|id| scene.node(id)) {
        match node {
            Node::Canvas { canvas, .. } => canvas.items.iter().for_each(|i| i.images(found)),
            Node::Block(b) => b.skin.iter().filter_map(|s| s.style.as_ref()).for_each(|s| s.images(found)),
            _ => {}
        }
    }
}

/// [`images`] for one node — the two shapes an [`ImageId`] comes in.
fn node_images(node: &Node) -> impl Iterator<Item = (ImageId, u32, u32)> + '_ {
    let figure = match node {
        Node::Image {
            image,
            width,
            height,
            ..
        } => Some((*image, *width, *height)),
        _ => None,
    };
    let runs: &[Run] = match node {
        Node::Text { runs, .. } => runs,
        _ => &[],
    };
    figure
        .into_iter()
        .chain(runs.iter().filter_map(|r| match r {
            Run::Image {
                image,
                width,
                height,
                ..
            } => Some((*image, *width, *height)),
            _ => None,
        }))
}

impl Editor {
    /// The same scene with every image that named no size taking the size of
    /// the bitmap this editor already holds.
    ///
    /// `(image ID)` is the whole form a document wants to write: the id came
    /// back from `latex-preview`, and how big the bitmap is is a fact core
    /// has had in its image table since it rasterised it. Without this, a node
    /// that gave no size lays out to a 0×0 box and the equation is invisible —
    /// `crates/gui` cannot ask how big a texture is, by design, and the person
    /// writing the document should not have to know either.
    ///
    /// Only when *both* dimensions are zero, so a figure a document
    /// deliberately scaled keeps the number it chose. `depth` comes across with
    /// them rather than separately, because a size taken from the bitmap and a
    /// baseline taken from nowhere would drop an inline fragment onto the line
    /// instead of through it.
    ///
    /// The rows of its lists are filled in the same way, from the tables
    /// `(scene-table)` handed over: a page is built again for every click on a
    /// filter, and thirty thousand cells are not printed and read back for it.
    pub(crate) fn with_image_sizes(&self, mut scene: Scene) -> Scene {
        let sizes = images(&scene).any(|(_, w, h)| w == 0 && h == 0);
        let lists = (0..scene.len()).any(|id| matches!(scene.node(id), Some(Node::List(_))));
        if !sizes && !lists {
            return scene;
        }
        for node in scene.nodes_mut() {
            match node {
                Node::Image { image, width: w @ 0, height: h @ 0, depth } => {
                    // An id naming no bitmap is left exactly as it came, for
                    // the reason every other unknown id in this editor is:
                    // it reached Rust from arithmetic in Lisp, and a size
                    // invented for it would be a figure of the wrong shape
                    // rather than a figure that is visibly missing.
                    if let Some(bitmap) = self.image(*image) {
                        (*w, *h, *depth) = (bitmap.width, bitmap.height, bitmap.depth);
                    }
                }
                Node::Text { runs, .. } => runs.iter_mut().for_each(|r| *r = self.sized_run(r)),
                Node::List(list) => {
                    if let Some(rows) = self.tables.get(&list.table) {
                        list.rows = rows.clone();
                    }
                }
                _ => {}
            }
        }
        if lists {
            scene.filter();
        }
        scene
    }

    /// [`Editor::with_image_sizes`] for one run — an image *in a sentence*,
    /// which is the case the whole thing exists for: `$x_1$` mid-line is the
    /// document this is being built against.
    fn sized_run(&self, run: &Run) -> Run {
        match run {
            Run::Image { image, width: 0, height: 0, tag, .. } => match self.image(*image) {
                Some(bitmap) => Run::Image {
                    image: *image,
                    width: bitmap.width,
                    height: bitmap.height,
                    depth: bitmap.depth,
                    tag: *tag,
                },
                None => run.clone(),
            },
            other => other.clone(),
        }
    }
}

/// Every word `scene` has on it, a paragraph to a line and in the order they are written:
/// what a page says, for whoever would read it or test it without looking. The rows of a
/// list are theirs, cells apart.
pub(crate) fn words(scene: &Scene) -> String {
    let mut out = String::new();
    for node in (0..scene.len()).filter_map(|id| scene.node(id)) {
        match node {
            Node::Text { runs, .. } => {
                let start = out.len();
                for run in runs {
                    match run {
                        Run::Text { text, .. } => out.push_str(text),
                        Run::Field { .. } => out.push_str(scene.field().map_or("", |f| &f.text)),
                        Run::Tally { .. } => out.push_str(&scene.tally().to_string()),
                        _ => {}
                    }
                }
                if out.len() > start {
                    out.push('\n');
                }
            }
            Node::List(list) => {
                for &row in list.shown.iter() {
                    for col in 0..list.rows.columns() {
                        out.push_str(if col > 0 { "\t" } else { "" });
                        out.push_str(list.rows.cell(row as usize, col));
                    }
                    out.push('\n');
                }
            }
            _ => {}
        }
    }
    out
}

impl HlKind {
    /// The number a scene names this face by.
    ///
    /// A `match` with no wildcard arm rather than `self as u8`, and that is the
    /// whole design of this function: `HlKind` carries no discriminants and no
    /// `#[repr]`, so `as` would silently renumber every face below any variant
    /// somebody inserted in the middle — a theme would keep compiling and a
    /// scene would come out the wrong colour, on a document nobody was editing
    /// at the time. Written out, the compiler refuses the function instead and
    /// the person adding the face is the person who picks its number.
    ///
    /// The numbers are the order of [`HlKind::ALL`], which is the order
    /// `face-list` is in — so a `FaceId` is an index into the table Lisp
    /// already talks about, and not a third naming scheme.
    pub fn face_id(self) -> FaceId {
        match self {
            HlKind::Keyword => 0,
            HlKind::Function => 1,
            HlKind::Type => 2,
            HlKind::String => 3,
            HlKind::Number => 4,
            HlKind::Comment => 5,
            HlKind::Constant => 6,
            HlKind::Variable => 7,
            HlKind::Operator => 8,
            HlKind::Punctuation => 9,
            HlKind::Default => 10,
            HlKind::Modeline => 11,
            HlKind::ModelineInactive => 12,
            HlKind::ModelineText => 13,
            HlKind::Heading1 => 14,
            HlKind::Heading2 => 15,
            HlKind::Heading3 => 16,
            HlKind::Bold => 17,
            HlKind::Italic => 18,
            HlKind::Link => 19,
            HlKind::Code => 20,
            HlKind::Markup => 21,
            HlKind::Region => 22,
            HlKind::Cursor => 23,
            HlKind::CurrentLine => 24,
            HlKind::LineNumber => 25,
            HlKind::LineNumberCurrent => 26,
            HlKind::Divider => 27,
            HlKind::Error => 28,
            HlKind::Warning => 29,
            HlKind::Match => 30,
            HlKind::Popup => 31,
            HlKind::PopupBorder => 32,
            HlKind::Accent => 33,
            HlKind::GitAdded => 34,
            HlKind::GitChanged => 35,
            HlKind::GitRemoved => 36,
            HlKind::DiffAdded => 37,
            HlKind::DiffRemoved => 38,
            HlKind::DiffAddedWord => 39,
            HlKind::DiffRemovedWord => 40,
            HlKind::DiffHunk => 41,
        }
    }

    /// The face a scene's number names, or `None` for a number naming none.
    ///
    /// `None` rather than falling back to [`HlKind::Default`], for the reason
    /// [`Scene::node`] answers `None` for an id naming no node: the number
    /// reached Rust from arithmetic in Lisp and can be anything, and a colour
    /// quietly substituted is a bug you find by squinting at a screenshot.
    ///
    /// Derived from [`HlKind::face_id`] rather than written out a second time,
    /// exactly as [`HlKind::from_name`] is derived from [`HlKind::name`]: two
    /// hand-written tables are two tables to forget to keep in step, and this
    /// way the round trip cannot drift even by one face.
    pub fn from_face_id(id: FaceId) -> Option<HlKind> {
        HlKind::ALL.into_iter().find(|k| k.face_id() == id)
    }
}

/// What to do to the page a buffer shows, short of a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneEdit {
    /// Go to an item by its number, or by so many from the one the keyboard is on.
    Select(i64),
    Move(i64),
    /// Put the keyboard in the page's field, or take it out.
    Focus(bool),
    /// What is typed in it.
    Type(String),
    /// Bring the part of the page by this name to the top.
    Go(String, i32),
}

/// The verbs [`Editor::scene_action`] has, which are nothing where there is no page.
const SCENE_VERBS: [&str; 7] =
    ["scene-search", "scene-next", "scene-previous", "scene-down", "scene-up", "scene-top", "scene-bottom"];

impl Editor {
    /// Whether what is typed goes into a field of the page being looked at.
    pub fn typing_in_scene(&self) -> bool {
        self.buffer.scene.as_ref().and_then(|s| s.field()).is_some_and(|f| f.active)
    }

    pub(crate) fn edit_scene(&mut self, edit: SceneEdit) {
        let Some(scene) = self.buffer.scene.as_mut() else { return };
        match edit {
            SceneEdit::Select(n) => scene.select(n),
            SceneEdit::Move(by) => scene.select(match scene.selected {
                Some(at) => at as i64 + by,
                None if by < 0 => i64::MAX,
                None => 0,
            }),
            SceneEdit::Focus(on) => scene.focus_field(on),
            SceneEdit::Type(text) => scene.type_in(|f| (f.caret, f.text) = (text.len(), text)),
            SceneEdit::Go(name, above) => scene.go.push((name.into(), above)),
        }
    }

    /// What the keys of a page do, by the name a keymap has for it; `false` for a name
    /// that is not one of these.
    ///
    /// Here and not in Lisp, though it is Lisp that binds them: what is typed after `/`
    /// has to find the field already there, and a form is run a moment later.
    ///
    /// A list is gone through by its rows. Any other page with items is too, and
    /// scrolls where there is no further one, since there is more on it than those.
    pub(crate) fn scene_action(&mut self, name: &str) -> bool {
        let height = self.viewport_px.1;
        let Some(scene) = self.buffer.scene.as_mut() else { return SCENE_VERBS.contains(&name) };
        let (by, part) = match name {
            "scene-search" => {
                scene.focus_field(true);
                return true;
            }
            "scene-top" | "scene-bottom" => {
                let end = name == "scene-bottom";
                scene.scroll = if end { i32::MAX / 4 } else { 0 };
                if scene.count() > 0 {
                    scene.select(if end { i64::MAX } else { 0 });
                }
                return true;
            }
            "scene-next" => (1, height / 10),
            "scene-previous" => (-1, -height / 10),
            "scene-down" => (8, height / 2),
            "scene-up" => (-8, -height / 2),
            _ => return false,
        };
        let (was, step) = (scene.selected, by == 1 || by == -1);
        if scene.count() > 0 && (step || scene.tally() > 0) {
            self.edit_scene(SceneEdit::Move(by));
        }
        if let Some(scene) = self.buffer.scene.as_mut() {
            if scene.selected == was {
                scene.scroll = (scene.scroll + part).max(0);
            }
        }
        true
    }

    /// A key while the page's field has the keyboard: the letters and what edits
    /// them, the arrows for the rows under it, Enter for the row chosen. `None` for
    /// one it has no use for, which then does what it always does.
    pub(crate) fn scene_key(&mut self, key: Key) -> Option<Vec<EditorCommand>> {
        let scene = self.buffer.scene.as_mut()?;
        let field = scene.field()?;
        let (tag, was) = (field.tag, field.text.clone());
        let back = |f: &Field| f.text[..f.caret].char_indices().next_back().map_or(0, |(at, _)| at);
        let word = |f: &Field| {
            let kept = f.text[..f.caret].trim_end();
            kept.rfind(char::is_whitespace).map_or(0, |at| at + kept[at..].chars().next().map_or(1, char::len_utf8))
        };
        let cut = |f: &mut Field, from: usize| {
            f.text.replace_range(from..f.caret, "");
            f.caret = from;
        };
        match key {
            Key::Char(c) => scene.type_in(|f| {
                f.text.insert(f.caret, c);
                f.caret += c.len_utf8();
            }),
            Key::Backspace => scene.type_in(|f| cut(f, back(f))),
            Key::Ctrl('w') | Key::MetaBackspace => scene.type_in(|f| cut(f, word(f))),
            Key::Ctrl('u') => scene.type_in(|f| cut(f, 0)),
            Key::Left => scene.type_in(|f| f.caret = back(f)),
            Key::Right => scene.type_in(|f| {
                f.caret += f.text[f.caret..].chars().next().map_or(0, char::len_utf8);
            }),
            Key::Ctrl('a') => scene.type_in(|f| f.caret = 0),
            Key::Ctrl('e') => scene.type_in(|f| f.caret = f.text.len()),
            Key::Down | Key::Ctrl('n' | 'j') => self.edit_scene(SceneEdit::Move(1)),
            Key::Up | Key::Ctrl('p' | 'k') => self.edit_scene(SceneEdit::Move(-1)),
            Key::Esc => scene.focus_field(false),
            Key::Enter => {
                scene.focus_field(false);
                return Some(vec![EditorCommand::CallLisp("(scene-activate)".into())]);
            }
            _ => return None,
        }
        let now = self.buffer.scene.as_ref()?.field()?;
        Some(match tag {
            Some(tag) if now.text != was => {
                vec![EditorCommand::CallLisp(format!("(%scene-click {tag} {})", crate::query::lisp_string(&now.text)))]
            }
            _ => vec![],
        })
    }
}

// There is deliberately no `SceneArg`. This file used to carry one, a newtype
// whose whole job was to hand-write the `Clone` and `PartialEq` that
// `EditorCommand` derives and `zemacs_gui::Scene` did not — a walk of the arena
// where a `Vec` copy would do, and a second walk to compare. `Scene` derives
// both now, and the wrapper went with the reason it existed.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fresh;
    use crate::{Buffer, EditorCommand, Image, Mode, ReadOnly};
    use zemacs_gui::{Align, Node, Run, Style};

    /// The one invariant the whole colour bridge rests on: `crates/gui` holds a
    /// number because it cannot hold an `HlKind`, so every face has to survive
    /// the trip out and back. Over *every* variant, because the failure this
    /// prevents is one face — the one somebody added last — coming back as the
    /// wrong colour or as nothing at all.
    #[test]
    fn every_face_survives_the_trip_through_a_scene_and_back() {
        for kind in HlKind::ALL {
            assert_eq!(
                HlKind::from_face_id(kind.face_id()),
                Some(kind),
                "{} did not come back",
                kind.name()
            );
        }
        // Dense from zero, which is what makes a `FaceId` an index into
        // `face-list` rather than an opaque tag. A gap here means two faces
        // were given the same number, since the round trip above already
        // passed.
        let mut ids: Vec<FaceId> = HlKind::ALL.iter().map(|k| k.face_id()).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..HlKind::ALL.len() as FaceId).collect::<Vec<_>>());
        // A number past the end of the table names no face, and says so rather
        // than picking one: it arrived from arithmetic in Lisp.
        assert_eq!(HlKind::from_face_id(HlKind::ALL.len() as FaceId), None);
        assert_eq!(HlKind::from_face_id(FaceId::MAX), None);
    }

    /// Both shapes, because the reachability walk that keeps a bitmap alive is
    /// this one: an inline fragment the walk cannot see is a texture dropped out
    /// from under a page that is still drawing it, and an inline fragment is
    /// exactly the case a walk written for figures forgets.
    #[test]
    fn the_image_walk_finds_a_figure_and_a_fragment_in_a_sentence() {
        let mut scene = Scene::default();
        scene.push(Node::Image {
            image: 11,
            width: 40,
            height: 20,
            depth: 0,
        });
        scene.push(Node::Text {
            runs: vec![
                Run::Text {
                    text: "for all ".into(),
                    style: Style::default(),
                    tag: None,
                },
                Run::Image {
                    image: 22,
                    width: 0,
                    height: 0,
                    depth: 3,
                    tag: None,
                },
            ],
            align: Align::Start,
            lines: 0,
            leading: 0,
            fit: false,
        });
        // One that is drawn with has no size for anybody to fill in, and is kept all the
        // same: in a canvas, in a mask there, and behind a box.
        let of = |image| zemacs_paint::Paint::Image { image, fit: zemacs_paint::Fit::Cover, opacity: 1.0.into() };
        let n = || zemacs_paint::Num::from(0.0);
        let mut thing = zemacs_paint::Item::new(zemacs_paint::Kind::Image { image: 31, x: n(), y: n(), w: n(), h: n() });
        thing.fill.push(of(32));
        let mut round = zemacs_paint::Item::new(zemacs_paint::Kind::Group(vec![thing.clone()]));
        thing.fill = vec![of(33)];
        round.fx.mask = Some(std::sync::Arc::new(thing));
        let canvas = zemacs_paint::Canvas { items: vec![round], ..Default::default() };
        scene.push(Node::Canvas { w: zemacs_gui::Length::Fill, h: zemacs_gui::Length::Fill, canvas: canvas.into() });
        let style = zemacs_paint::Style { fill: vec![of(34)], ..Default::default() };
        let skin = zemacs_gui::Skin { style: Some(style.into()), ..Default::default() };
        scene.push(Node::Block(zemacs_gui::Block { skin: Some(skin), ..Default::default() }));
        let mut kept = Vec::new();
        painted(&scene, &mut |id| kept.push(id));
        assert_eq!(kept, [31, 32, 31, 33, 34]);
        // A block and a spacer name no image and must not invent one.
        scene.push(Node::Block(zemacs_gui::Block::default()));
        scene.push(Node::Rect {
            w: zemacs_gui::Length::Fill,
            h: zemacs_gui::Length::Px(8),
            fill: None,
        });

        assert_eq!(
            images(&scene).collect::<Vec<_>>(),
            vec![(11, 40, 20), (22, 0, 0)]
        );
    }

    /// A scene of one paragraph, named by its own text so one buffer's page can
    /// be told from another's.
    fn page(text: &str) -> zemacs_gui::Scene {
        let mut scene = zemacs_gui::Scene::default();
        let node = scene.push(zemacs_gui::Node::Text {
            runs: vec![zemacs_gui::Run::Text {
                text: text.into(),
                style: zemacs_gui::Style::default(),
                tag: None,
            }],
            align: zemacs_gui::Align::Start,
            lines: 0,
            leading: 0,
            fit: false,
        });
        scene.set_root(node);
        scene
    }

    /// The text of the page a buffer is showing, or `None` for a buffer drawn
    /// as a grid of cells like every other one.
    fn page_text(buffer: &Buffer) -> Option<String> {
        let scene = buffer.scene.as_ref()?;
        let zemacs_gui::Node::Text { runs, .. } = scene.node(scene.root()?)? else {
            return None;
        };
        match runs.first()? {
            zemacs_gui::Run::Text { text, .. } => Some(text.clone()),
            _ => None,
        }
    }

    /// A scene is not an editing surface, and this is where that stops being a
    /// sentence in `docs/gui.org` and becomes the keyboard refusing you.
    #[test]
    fn installing_a_scene_makes_the_buffer_read_only_and_clearing_it_puts_it_back() {
        let mut ed = fresh("hello");
        assert_eq!(ed.buffer.read_only(), ReadOnly::No);
        ed.apply(EditorCommand::SetScene(Some(page("a"))));
        assert_eq!(ed.buffer.read_only(), ReadOnly::Claimed);
        // The same claim `org-frozen` makes, refused by the same one guard: no
        // way into Insert, and nothing gets typed.
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        assert_eq!(ed.mode, Mode::Normal);
        ed.apply(EditorCommand::InsertText("x".into()));
        assert_eq!(ed.buffer.text.to_string(), "hello");

        // A page rebuilt over the top of the last one is a swap, not a second
        // claim — that is what would leave the buffer frozen forever.
        ed.apply(EditorCommand::SetScene(Some(page("b"))));
        assert_eq!(page_text(&ed.buffer).as_deref(), Some("b"));
        ed.apply(EditorCommand::SetScene(None));
        assert!(ed.buffer.scene.is_none());
        assert_eq!(ed.buffer.read_only(), ReadOnly::No);

        // ...and "what was there before" is a claim as readily as the absence
        // of one: a page shown over a document a mode had already frozen
        // leaves it frozen on the way out.
        ed.apply(EditorCommand::SetReadOnly(true));
        ed.apply(EditorCommand::SetScene(Some(page("c"))));
        ed.apply(EditorCommand::SetScene(None));
        assert_eq!(ed.buffer.read_only(), ReadOnly::Claimed);
    }

    /// A scene is swapped in whole, which is the right API and would otherwise
    /// mean the reader loses their place on every re-render: a curriculum
    /// rebuilds its page when one problem's state changes, and somebody
    /// answering question nine would be thrown back to question one.
    #[test]
    fn re_installing_a_scene_keeps_the_reader_where_they_were() {
        let mut ed = fresh("");
        ed.apply(EditorCommand::SetScene(Some(page("a"))));
        // The wheel, in the pixels a scene scrolls in.
        ed.buffer.scene.as_mut().expect("a page is up").scroll = 300;

        // The incoming page carries an offset of its own and it loses: the
        // builder in Lisp described a document, not a position in one.
        let mut next = page("b");
        next.scroll = 5;
        ed.apply(EditorCommand::SetScene(Some(next)));
        assert_eq!(page_text(&ed.buffer).as_deref(), Some("b"));
        assert_eq!(ed.buffer.scene.as_ref().unwrap().scroll, 300);
    }

    /// The other half of the same rule: a scene taken away and a new one put up
    /// is a *different document arriving*, not the same one re-rendered, and it
    /// starts where a document starts.
    #[test]
    fn clearing_the_scene_and_installing_a_new_one_starts_at_the_top() {
        let mut ed = fresh("");
        ed.apply(EditorCommand::SetScene(Some(page("a"))));
        ed.buffer.scene.as_mut().expect("a page is up").scroll = 300;
        ed.apply(EditorCommand::SetScene(None));
        ed.apply(EditorCommand::SetScene(Some(page("b"))));
        assert_eq!(ed.buffer.scene.as_ref().unwrap().scroll, 0);
    }

    /// `(image ID)` with no size is the form a document wants to write, and a
    /// node of no size lays out to a box of no size — an equation nobody can
    /// see. Core is where the bitmap's real size lives, so core is where the
    /// number comes from.
    #[test]
    fn an_image_with_no_size_takes_the_size_of_its_bitmap() {
        let mut ed = fresh("");
        ed.add_image(
            7,
            Image { width: 120, height: 40, depth: 9, rgba: vec![0; 120 * 40 * 4] },
        );
        let mut scene = zemacs_gui::Scene::default();
        let figure = scene.push(zemacs_gui::Node::Image {
            image: 7,
            width: 0,
            height: 0,
            depth: 0,
        });
        // ...and the same for an image *in a sentence*, which is the case the
        // whole thing is being built for.
        let inline = scene.push(zemacs_gui::Node::Text {
            runs: vec![zemacs_gui::Run::Image {
                image: 7,
                width: 0,
                height: 0,
                depth: 0,
                tag: None,
            }],
            align: zemacs_gui::Align::Start,
            lines: 0,
            leading: 0,
            fit: false,
        });
        // A figure somebody scaled on purpose keeps the number they chose.
        let scaled = scene.push(zemacs_gui::Node::Image {
            image: 7,
            width: 60,
            height: 20,
            depth: 0,
        });
        let root = scene.push(zemacs_gui::Node::Block(zemacs_gui::Block {
            children: vec![figure, inline, scaled],
            ..Default::default()
        }));
        scene.set_root(root);
        ed.apply(EditorCommand::SetScene(Some(scene)));

        let scene = ed.buffer.scene.as_ref().expect("a page is up");
        assert_eq!(
            scene.node(figure),
            Some(&zemacs_gui::Node::Image { image: 7, width: 120, height: 40, depth: 9 })
        );
        let Some(zemacs_gui::Node::Text { runs, .. }) = scene.node(inline) else {
            panic!("the paragraph survived the pass");
        };
        assert_eq!(
            runs.first(),
            Some(&zemacs_gui::Run::Image {
                image: 7,
                width: 120,
                height: 40,
                depth: 9,
                tag: None
            })
        );
        assert_eq!(
            scene.node(scaled),
            Some(&zemacs_gui::Node::Image { image: 7, width: 60, height: 20, depth: 0 })
        );
        // An id naming no bitmap is left exactly as it came rather than given
        // an invented size: it arrived from arithmetic in Lisp.
        let mut orphan = zemacs_gui::Scene::default();
        let node = orphan.push(zemacs_gui::Node::Image { image: 99, width: 0, height: 0, depth: 0 });
        orphan.set_root(node);
        ed.apply(EditorCommand::SetScene(None));
        ed.apply(EditorCommand::SetScene(Some(orphan)));
        assert_eq!(
            ed.buffer.scene.as_ref().unwrap().node(node),
            Some(&zemacs_gui::Node::Image { image: 99, width: 0, height: 0, depth: 0 })
        );
    }

    /// The whole argument for the field living on the buffer: there is no scene
    /// table, so there is nothing to sweep and nothing to leak.
    #[test]
    fn a_killed_buffer_takes_its_scene_with_it() {
        let mut ed = Editor::new();
        ed.apply(EditorCommand::CreateBuffer("*page*".into()));
        ed.apply(EditorCommand::SetScene(Some(page("gone"))));
        let doomed = ed.buffer.id;

        // Parked rather than lost: the page follows its document out of the
        // pane, which is what a split showing it somewhere else needs.
        ed.apply(EditorCommand::CreateBuffer("*plain*".into()));
        assert!(ed.buffer.scene.is_none(), "a fresh buffer is a grid of cells");
        assert_eq!(
            ed.buffer_by_id(doomed).and_then(page_text).as_deref(),
            Some("gone")
        );

        let at = ed
            .buffer_names()
            .iter()
            .position(|n| n.starts_with("*page*"))
            .expect("*page* is open");
        ed.apply(EditorCommand::KillBuffer(at));
        assert!(ed.buffer_by_id(doomed).is_none());
        assert!(
            std::iter::once(&ed.buffer)
                .chain(ed.others.iter())
                .all(|b| page_text(b).as_deref() != Some("gone")),
            "the scene went with the buffer, because it was never anywhere else"
        );
    }

    /// A scene belongs to a document, so parking one and bringing it back has
    /// to leave both pages — and both read-only claims — exactly as they were.
    #[test]
    fn switching_buffers_leaves_each_scene_on_its_own_buffer() {
        let mut ed = Editor::new();
        ed.apply(EditorCommand::CreateBuffer("*one*".into()));
        ed.apply(EditorCommand::SetScene(Some(page("one"))));
        ed.apply(EditorCommand::CreateBuffer("*two*".into()));
        ed.apply(EditorCommand::SetScene(Some(page("two"))));

        let index = |ed: &Editor, name: &str| {
            ed.buffer_names()
                .iter()
                .position(|n| n.starts_with(name))
                .expect("buffer is open")
        };
        let back = index(&ed, "*one*");
        ed.switch_buffer(back);
        assert_eq!(page_text(&ed.buffer).as_deref(), Some("one"));
        assert_eq!(ed.buffer.read_only(), ReadOnly::Claimed);
        let forward = index(&ed, "*two*");
        ed.switch_buffer(forward);
        assert_eq!(page_text(&ed.buffer).as_deref(), Some("two"));
        assert_eq!(ed.buffer.read_only(), ReadOnly::Claimed);

        // ...and a buffer that never had one still has none, which is the half
        // of "undisturbed" that a swap of two identical things would hide.
        ed.apply(EditorCommand::CreateBuffer("*three*".into()));
        assert!(ed.buffer.scene.is_none());
        ed.switch_buffer(index(&ed, "*one*"));
        assert_eq!(page_text(&ed.buffer).as_deref(), Some("one"));
    }

    const PAGE: &str = "1\tTwo Sum\n2\tAdd Two Numbers\n3\tLongest\n";

    /// A page with a filter over a list of three rows, on the live buffer.
    fn browsing() -> Editor {
        let mut ed = fresh("");
        let mut scene = Scene::default();
        let template = scene.push(Node::Rect { w: zemacs_gui::Length::Fill, h: zemacs_gui::Length::Px(1), fill: None });
        let list = scene.push(Node::List(zemacs_gui::List {
            table: 7,
            rows: Default::default(),
            shown: [].into(),
            template,
            height: 10,
            search: vec![1],
            keep: vec![],
            tag: Some(40),
        }));
        scene.set_root(list);
        scene.set_field(Field { text: String::new(), caret: 0, placeholder: String::new().into(), active: false, tag: Some(9) });
        ed.viewport_px = (400, 300);
        ed.apply(EditorCommand::SceneTable(7, std::sync::Arc::new(zemacs_gui::Rows::new(PAGE.into()))));
        ed.apply(EditorCommand::SetScene(Some(scene)));
        ed.mode = Mode::Normal;
        ed
    }

    /// `/` opens the field at once: the letter after it is typed there, whatever Lisp is
    /// busy with. The rows are filtered here, and Enter does what the first one's click does.
    #[test]
    fn what_is_typed_after_a_slash_filters_the_page() {
        let mut ed = browsing();
        assert!(ed.run_action("scene-search").is_empty());
        let said: Vec<_> = "two".chars().flat_map(|c| ed.handle_key(Key::Char(c))).collect();
        assert_eq!(said.last(), Some(&EditorCommand::CallLisp("(%scene-click 9 \"two\")".into())), "and is told to Lisp");
        let scene = ed.buffer.scene.as_ref().unwrap();
        assert_eq!((scene.tally(), scene.field().unwrap().text.as_str()), (2, "two"));
        assert_eq!(ed.handle_key(Key::Enter), [EditorCommand::CallLisp("(scene-activate)".into())]);
        assert!(!ed.typing_in_scene());
        // Escape leaves the words there and gives the keys back.
        ed.run_action("scene-search");
        ed.handle_key(Key::Esc);
        assert_eq!((ed.typing_in_scene(), ed.buffer.scene.as_ref().unwrap().tally()), (false, 2));
        let drawn = ed.buffer.scene.as_ref().unwrap().built();
        // More rows for the table while the page of it is up, and the same words typed.
        let more = format!("{PAGE}\ntwo\ttwo\ttwo");
        ed.apply(EditorCommand::SceneTable(7, std::sync::Arc::new(zemacs_gui::Rows::new(more))));
        let scene = ed.buffer.scene.as_ref().unwrap();
        assert_eq!(scene.tally(), 3);
        assert_ne!(scene.built(), drawn, "and what was drawn of the old ones is not kept");
    }

    #[test]
    fn the_keys_go_through_a_list_and_scroll_a_page_that_has_none() {
        let mut ed = browsing();
        let on = |ed: &Editor| ed.buffer.scene.as_ref().map(|s| (s.selected, s.scroll)).unwrap();
        for (verb, at) in [("scene-next", 0), ("scene-next", 1), ("scene-bottom", 2), ("scene-previous", 1), ("scene-top", 0), ("scene-down", 2)] {
            ed.run_action(verb);
            assert_eq!(on(&ed).0, Some(at), "{verb}");
        }
        let mut page = Scene::default();
        let root = page.push(Node::Rect { w: zemacs_gui::Length::Fill, h: zemacs_gui::Length::Px(9000), fill: None });
        page.set_root(root);
        ed.apply(EditorCommand::SetScene(None));
        ed.apply(EditorCommand::SetScene(Some(page)));
        ed.run_action("scene-down");
        ed.run_action("scene-next");
        assert_eq!(on(&ed), (None, 180));
        ed.run_action("scene-up");
        ed.run_action("scene-up");
        assert_eq!(on(&ed), (None, 0), "and stops at the top");
    }
}
