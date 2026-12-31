//! The surfaces drawn over the frame rather than in it — the completion popup,
//! the right-click menu, the hover box and the notice — and what the editor
//! answers about each: whether it still describes where you are, what was
//! picked, what the line under the pointer has to say. Where each one sits is
//! the renderer's, in its own `popup.rs`.

use super::*;
use crate::buffer::line_col_of;

/// The in-buffer completion popup: candidates for the word being typed, drawn
/// at point rather than in the minibuffer.
///
/// **Not overlays**, and this is the third time that answer has been the wrong
/// one (see [`EditorCommand::WhichKey`] and `which-key.lisp`). An overlay is
/// anchored to a *range of buffer text* and slides when you type in front of
/// it — which sounds right here, since the popup is about the word under point,
/// and is not: an overlay's payload is drawn *in the cell grid, in the flow of
/// the line*, so a ten-candidate list would have to be ten lines of the
/// document that are not in the file. The popup floats over lines it is not
/// about. That is a frame-level surface, which is what `ace` and `which_key`
/// already are, so this is filed beside them.
///
/// **Not a prompt** either, for which-key's reason turned inside out: a prompt
/// owns the keyboard, and here the keyboard has to keep reaching the *buffer* —
/// the whole feature is that you go on typing and the list narrows.
///
/// The one thing it has that which-key does not is a position, since it is
/// anchored to the document rather than to the frame. `at` is a buffer offset
/// and the renderer turns it into pixels, because where a character is on
/// screen depends on wrapping, folds, a window's zoom and an overlay's type
/// scale — none of which core knows and all of which the renderer has just
/// finished computing in order to draw the caret.
#[derive(Clone, Debug, Default)]
pub struct Completion {
    /// Where the text being completed starts. Both the popup's anchor and the
    /// start of the range a candidate replaces, which is deliberately one
    /// number: a popup that pointed at one word while accepting over another
    /// is the failure mode worth designing out.
    pub at: usize,
    pub rows: Vec<String>,
    /// Index into `rows`. Kept clamped by [`Editor::apply`] rather than trusted,
    /// since it arrives from the image and the renderer indexes with it.
    pub selected: usize,
    /// The selected candidate's documentation, one line per entry, drawn in a
    /// second box beside the list — vscode's shape, and the one thing a bare
    /// list of identifiers cannot tell you.
    pub doc: Vec<String>,
    /// Highlight spans over `doc` joined by newlines, filled in by the *app*
    /// layer: core cannot parse (`zemacs-syntax` depends on core, not the other
    /// way round) and the renderer has no parser either.
    ///
    /// `None` means "nobody has parsed this yet" and draws as plain text;
    /// `Some(vec![])` means "parsed, and there was nothing to colour". Two
    /// states rather than one empty vector, because a doc that is pure prose
    /// would otherwise look unparsed forever and be re-parsed every frame.
    pub doc_spans: Option<Vec<Span>>,
    /// True from the moment a key asked the image to accept a candidate until
    /// the image takes the popup down.
    ///
    /// Set in core and cleared in core, because the round trip through Lisp is
    /// a queue turn wide (`docs/threading.org`) and `RET RET` is faster than
    /// that: without it the second `RET` sees a popup that is still up, accepts
    /// the same candidate a second time, and eats the newline that was meant.
    pub accepting: bool,
}

impl Completion {
    /// The rows to draw, and where in `rows` they start — scrolled to keep the
    /// selection visible, as [`minibuffer::Prompt::visible`] does for the other
    /// popup. Separate from that one because a `Prompt` row carries an index
    /// into `items` for the highlighter and a `selected` flag per row; here
    /// there is one list and one integer, so the caller subtracts.
    pub fn visible(&self, max: usize) -> (usize, &[String]) {
        if max == 0 || self.rows.is_empty() {
            return (0, &[]);
        }
        let first = self
            .selected
            .saturating_sub(max - 1)
            .min(self.rows.len().saturating_sub(max));
        (first, &self.rows[first..(first + max).min(self.rows.len())])
    }
}

/// The menu a right-click puts under the pointer.
///
/// **Pixels, in core**, which is unusual here and is the same exception
/// [`frame::Frame::divider_at`] already is: this is anchored to *the pointer*
/// and not to anything in the document, so there is no offset for the renderer
/// to convert. A [`Completion`] carries a buffer offset for the opposite
/// reason.
///
/// **A short list.** The verbs are the ones a mouse is plausibly reaching for —
/// a second window, a split, closing one — and they are built-ins, so a menu
/// works in a build with no config at all. [`Editor::open_context_menu`] adds
/// dired's **New File** on top of them in a listing, which is the only place
/// the list is not the same everywhere. ponytail: not extensible from Lisp. The
/// upgrade path is the `which-key`/`completion-row` idiom, one string per call,
/// and it is worth building the first time somebody wants their own entry in
/// here rather than a keybinding.
#[derive(Clone, Debug)]
pub struct ContextMenu {
    pub x: i32,
    pub y: i32,
    pub items: Vec<MenuItem>,
    /// The row under the pointer, for hover. `None` between the rows and in the
    /// padding, which is the honest answer and stops a click there picking the
    /// nearest one.
    pub hover: Option<usize>,
}

/// A row of the [`ContextMenu`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    pub label: &'static str,
    /// Run through [`Editor::run_action`], which is the same door a keybinding
    /// uses — so a menu entry cannot do anything a key could not.
    pub verb: &'static str,
    /// The keys that do the same, as a keymap spells them, for the row's far end.
    /// Looked up as the menu opens: a menu is where people learn them.
    pub keys: String,
    /// There is nothing for it to do here, so it is shown faint and cannot be
    /// picked. Better than leaving it out: a menu whose rows move is one that
    /// has to be read every time.
    pub off: bool,
    /// The first of a group, with a line above it.
    pub ruled: bool,
}

impl MenuItem {
    /// `keys` are the grammar's own, for a verb no keymap has.
    fn new(label: &'static str, verb: &'static str, keys: &str) -> Self {
        MenuItem { label, verb, keys: keys.into(), ..Default::default() }
    }
}

impl Default for ContextMenu {
    fn default() -> Self {
        let item = MenuItem::new;
        ContextMenu {
            x: 0,
            y: 0,
            items: vec![
                item("New Window", "new-frame", ""),
                MenuItem { ruled: true, ..item("Split Right", "split-window-right", "C-w v") },
                item("Split Below", "split-window-below", "C-w s"),
                item("Float Window", "float-window", ""),
                MenuItem { ruled: true, ..item("Close Window", "delete-window", "C-w c") },
            ],
            hover: None,
        }
    }
}

/// The box the pointer resting on something puts under itself — a diagnostic's
/// message when you hover its mark in the gutter.
///
/// The fourth surface drawn *over* the frame rather than in it, after
/// [`Editor::ace`], [`EditorCommand::WhichKey`] and [`Completion`], and the
/// second one anchored in **pixels** — [`ContextMenu`] is the first, for the
/// identical reason: this hangs off *the pointer* and not off anything in the
/// document, so there is no offset for the renderer to convert. A `Completion`
/// carries a buffer offset because it is anchored to a word.
///
/// **Not an `after-string` overlay**, which is what `lsp.lisp` predicted the
/// answer would be, and it is worth saying why the prediction does not survive
/// contact with the word *hover*. That note was written for an **inline**
/// message — text sitting permanently at the end of the offending line, the way
/// some editors show diagnostics — and both halves of it are wrong here. An
/// `after-string` is pinned to the end of a line, and a hover box belongs at the
/// pointer, which may be forty columns away in the margin; and an `after-string`
/// is *on* until something removes it, where the entire contract of a hover is
/// that it is gone the moment you look away. A property that is permanent and
/// line-anchored cannot express a thing that is transient and pointer-anchored.
/// The inline-message feature is still an `after-string` and is still unbuilt.
///
/// **Not the echo area**, which already does this: `SPC l e` puts the same text
/// in [`Editor::status`]. That is the keyboard's answer to the question and it
/// stays; a message in the echo area is not "over the thing you are pointing
/// at", it is at the bottom of the frame, and it survives until the next message
/// overwrites it rather than until the pointer moves.
///
/// **Text, not rows.** Deliberately one string and not a `Vec<String>`: where a
/// paragraph of prose breaks depends on how many cells the box has, which is the
/// renderer's arithmetic and nobody else's — the same division of labour that
/// keeps [`Completion::at`] a buffer offset. It carries newlines, because a
/// server that sends a two-paragraph diagnostic meant them.
///
/// Filling it is [`Editor::help_echo_at`] plus whoever is holding the pointer;
/// emptying it is *four* places, and that is the design rather than an
/// oversight — see the callers, and see [`Completion`] for why a hook was not
/// good enough at exactly this.
#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    /// Which OS window's pixels `x` and `y` are in. [`ContextMenu`] gets away
    /// without one because a right-click focuses the frame it landed in first,
    /// and *pointing* at a window deliberately does not focus it — so without
    /// this, hovering a mark in a second frame draws the box in the first one,
    /// at coordinates that mean nothing there.
    pub frame: usize,
    pub x: i32,
    pub y: i32,
    pub text: String,
}

/// A block of text the image put up over the frame — a Claude answer that does
/// not fit the one-line status area.
///
/// The fifth floating surface, and the first whose *content* is free prose
/// from Lisp: which-key is rows of keys, a [`Tooltip`] belongs to the pointer.
/// This belongs to nothing on screen, so it is anchored to the frame's
/// bottom-right corner and the renderer wraps it, for [`Tooltip`]'s reason —
/// where prose breaks is a fact about cells.
///
/// **Not a buffer**, which was the alternative: a buffer takes a window, and
/// a window takes focus or a split, and the whole point is an answer you can
/// read while you go on typing. **Not a prompt**, for which-key's reason. So it
/// owns no keys at all; Esc takes it down on its way to doing whatever Esc
/// does ([`Editor::handle_key`]), and so does the image.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notice {
    /// Drawn bold above the text. Empty for none.
    pub title: String,
    pub text: String,
    /// The text is code, a diff or a value from a debugger, and keeps the coding
    /// font and its columns. Prose is set in the editor's own face.
    pub code: bool,
}

impl Editor {
    // --- corfu ------------------------------------------------------------

    /// The in-buffer completion popup, but only while it still describes where
    /// you are typing: Insert mode, and point at or after the anchor on the
    /// anchor's own line.
    ///
    /// **A predicate rather than a `clear` somewhere, and the difference is
    /// timing.** which-key is retired by a question asked in `handle_key` —
    /// "is anything still pending?" — because what makes it stale is core's own
    /// [`evil::Pending`], which `dispatch_key` has already updated by then. What
    /// makes *this* stale is the mode and the cursor, and those live in
    /// [`EditorCommand`]s that `handle_key` has produced and nobody has applied
    /// yet. A check there would be a frame behind on every key that matters —
    /// the `Esc` leaving Insert, the backspace off the front of the word — and
    /// a popup that outlives the word it is about by one keystroke is a popup
    /// you accept the wrong candidate from.
    ///
    /// Asked where the editor is *read*, it is exact: everything has landed by
    /// then. It is also one site, which is the property `handle_key` was
    /// protecting — there is no list of "commands that retire the popup" to keep
    /// in step with the grammar.
    ///
    /// [`Editor::retire_completion`] is the other half, and only the other half:
    /// it stops a hidden popup coming *back*.
    pub fn completion(&self) -> Option<&Completion> {
        let c = self.completion.as_ref()?;
        let cursor = self.buffer.cursor;
        let live = self.mode == Mode::Insert
            && cursor >= c.at
            // Same line. A prefix cannot span one, so this is both "point is
            // still in the word" and "the popup is beside the word" at once —
            // and it is what makes `j` take the popup down without core having
            // to know that `j` moves the cursor.
            && line_col_of(&self.buffer, c.at).0 == line_col_of(&self.buffer, cursor).0;
        live.then_some(c)
    }

    // --- the right-click menu ----------------------------------------------
    //
    // Called by the app rather than driven by an `EditorCommand`, the way
    // `Frame::divider_at` and `adopt_window` are: the whole gesture is a
    // pointer position and a hit test, and neither is a thing a keybinding or
    // the image can produce. What a picked entry *does* goes back through
    // `run_action`, which is the door everything else uses.

    /// Put the menu under the pointer.
    ///
    /// The window verbs are the whole of it everywhere except a listing, which
    /// gets **New File** on top: `C-c n` is the one dired gesture with no key a
    /// hand on the mouse would guess at, and a menu is where you look for it.
    /// Same verb the binding runs, so it prompts for a name and creates it in
    /// the directory on screen.
    pub fn open_context_menu(&mut self, x: i32, y: i32) {
        // The two surfaces anchored to the pointer cannot both be under it. Here
        // rather than at the call site so every door into the menu closes the
        // box, which is the same argument `pick_context_menu` makes for taking
        // the menu itself down in exactly one place.
        self.tooltip = None;
        let mut menu = ContextMenu { x, y, ..Default::default() };
        if self.mode == Mode::Dired {
            menu.items.insert(0, MenuItem::new("New File", "dired-create-file", ""));
        }
        let only = self.frame().windows.len() < 2;
        for item in &mut menu.items {
            if let Some(keys) = self.keys_for(item.verb) {
                item.keys = keys;
            }
            item.off = only && item.verb == "delete-window";
        }
        self.context_menu = Some(menu);
    }

    /// The shortest keys in reach that run `verb`: the ones to tell somebody.
    fn keys_for(&self, verb: &str) -> Option<String> {
        let of_mode = self.mode_keymap.iter().filter(|((m, _), v)| {
            v.as_str() == verb && (*m == self.buffer.major_mode || self.buffer.minor_modes.contains(m))
        });
        let modes: Vec<Mode> = self.keymaps().collect();
        let of_state = self.keymap.iter().filter(|((m, _), v)| v.as_str() == verb && modes.contains(m));
        of_mode.map(|((_, k), _)| k).chain(of_state.map(|((_, k), _)| k)).min_by_key(|k| (k.len(), k.as_str())).cloned()
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu = None;
    }

    /// The verb on row `i`, and the menu taken down. `None` for a click that
    /// landed on no row, which closes the menu and does nothing else — the way
    /// a click outside a menu does everywhere — and for one on a row that is off,
    /// which leaves it up: that was a miss and not a change of mind.
    pub fn pick_context_menu(&mut self, i: Option<usize>) -> Option<&'static str> {
        let menu = self.context_menu.as_ref()?;
        if i.and_then(|i| menu.items.get(i)).is_some_and(|item| item.off) {
            return None;
        }
        let menu = self.context_menu.take()?;
        Some(menu.items.get(i?)?.verb)
    }

    /// What the pointer resting on the line containing `at` has to say, out of
    /// the overlays there — `None` when nothing there carries a message.
    ///
    /// **The whole line**, not the character, and that is what makes the answer
    /// agree with what is on screen: a gutter mark is drawn from an overlay
    /// *overlapping the line* (`overlays_for_line` in the renderer, on the line's
    /// first row only), so a message that answered per character would be
    /// available in some columns of a marked line and not others.
    ///
    /// Creation order, last one wins, which is the rule the renderer already
    /// resolves every other overlay attribute by. ponytail: so two diagnostics on
    /// one line show the newer one's message, exactly as they already show only
    /// the newer one's glyph. The upgrade path is joining them the way
    /// `lsp-diagnostics-at-point` does — but it belongs on the Lisp side, since
    /// deciding that two overlays are *both* about the same complaint is not a
    /// fact core has.
    pub fn help_echo_at(&self, at: usize) -> Option<&str> {
        let buf = &self.buffer;
        let line = buf.text.char_to_line(at.min(buf.len_chars()));
        // The newline counts: `%lsp-diagnostic-overlay` falls back to it on an
        // empty line, which is exactly where an unclosed bracket is reported.
        let start = buf.line_start(line);
        buf.overlays_on(start, start + buf.line_len(line))
            .into_iter()
            .filter_map(|o| o.help_echo.as_deref())
            .next_back()
    }

    /// The documentation the popup is showing, and whether anybody has coloured
    /// it yet. `None` when there is no popup or it has no doc.
    ///
    /// The app's half of [`Completion::doc_spans`]: this is the read, and
    /// [`Editor::set_completion_doc_spans`] is the write. A pair of narrow
    /// methods rather than a public field, so the invariant — spans are offsets
    /// into `doc` joined by newlines — has exactly one place it can be broken.
    pub fn completion_doc_to_colour(&self) -> Option<&[String]> {
        let c = self.completion.as_ref()?;
        (!c.doc.is_empty() && c.doc_spans.is_none()).then_some(&c.doc[..])
    }

    pub fn set_completion_doc_spans(&mut self, spans: Vec<Span>) {
        if let Some(c) = self.completion.as_mut() {
            c.doc_spans = Some(spans);
        }
    }

    /// Latch [`Completion::accepting`]: a key has asked the image to take the
    /// highlighted candidate, and the popup is no longer the keyboard's.
    pub(crate) fn completion_accepting(&mut self) {
        if let Some(c) = self.completion.as_mut() {
            c.accepting = true;
        }
    }

    /// Take candidate `i`, which somebody has clicked: what `RET` does for the
    /// highlighted one, with the row said along with it, because the image keeps
    /// its own count of which one that is.
    pub fn pick_completion(&mut self, i: usize) -> Vec<EditorCommand> {
        if self.completion().is_none_or(|c| c.accepting || i >= c.rows.len()) {
            return vec![];
        }
        self.completion_accepting();
        vec![EditorCommand::CallLisp(format!("(lsp-complete-accept {i})"))]
    }

    /// Forget a popup that [`Editor::completion`] is already hiding.
    ///
    /// Without this, hidden is not gone: `Esc` then `i` puts you back in Insert
    /// with the cursor where it was, and the popup — never emptied, only
    /// invisible — would come back holding the candidates for a word you have
    /// stopped typing. Run *before* the key is interpreted, so it sees the
    /// previous key's outcome and fires ahead of the key that would resurrect it.
    pub(crate) fn retire_completion(&mut self) {
        if self.completion.is_some() && self.completion().is_none() {
            self.completion = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{feed, fresh};

    /// The notice survives typing and is taken down by Esc, which still leaves
    /// Insert — one key, both jobs.
    #[test]
    fn a_notice_outlives_typing_and_esc_takes_it_down_and_leaves_insert() {
        let mut ed = fresh("");
        ed.apply(EditorCommand::Notice(Some(Notice { title: "t".into(), text: "x".into(), code: false })));
        feed(&mut ed, &[Key::Char('i'), Key::Char('a')]);
        assert!(ed.notice.is_some());
        assert_eq!(ed.mode, Mode::Insert);
        feed(&mut ed, &[Key::Esc]);
        assert!(ed.notice.is_none());
        assert_eq!(ed.mode, Mode::Normal);
    }

    /// The menu is the window verbs everywhere, plus the one gesture a listing
    /// has that no mouse would guess at. Through `run_action`, so the entry
    /// cannot do anything the key could not.
    #[test]
    fn a_listing_gets_new_file_on_top_of_the_window_verbs() {
        let mut ed = fresh("a\n");
        ed.open_context_menu(10, 10);
        let plain = ed.context_menu.as_ref().unwrap().items.clone();
        assert!(!plain.iter().any(|item| item.label == "New File"));

        ed.apply(EditorCommand::SetMode(Mode::Dired));
        ed.open_context_menu(10, 10);
        assert_eq!(ed.context_menu.as_ref().unwrap().items[0].label, "New File");
        assert_eq!(ed.context_menu.as_ref().unwrap().items[1..], plain[..]);
        assert_eq!(ed.pick_context_menu(Some(0)), Some("dired-create-file"));
        assert_eq!(
            ed.run_action("dired-create-file"),
            vec![EditorCommand::Dired("create-file".into())]
        );
    }

    /// The far end of a row is where people learn the keys, so it says what the keymap
    /// says now, the shortest way there; a verb no keymap has shows the grammar's own.
    #[test]
    fn a_menu_row_shows_the_shortest_keys_that_do_the_same() {
        let mut ed = fresh("a\n");
        let keys_of = |ed: &mut Editor, verb: &str| {
            ed.open_context_menu(10, 10);
            let menu = ed.context_menu.take().unwrap();
            menu.items.into_iter().find(|i| i.verb == verb).unwrap().keys
        };
        assert_eq!(keys_of(&mut ed, "split-window-right"), "C-w v");
        assert_eq!(keys_of(&mut ed, "new-frame"), "");
        for keys in ["SPC w v l", "SPC v"] {
            ed.apply(EditorCommand::BindKey { mode: "normal".into(), keys: keys.into(), command: "split-window-right".into() });
        }
        assert_eq!(keys_of(&mut ed, "split-window-right"), "SPC v");
    }

    /// The one window of a frame cannot be closed. The row stays where it is, faint,
    /// and a click on it is a miss that leaves the menu up.
    #[test]
    fn a_row_with_nothing_to_do_is_shown_and_cannot_be_picked() {
        let mut ed = fresh("a\n");
        let close = |ed: &Editor| ed.context_menu.as_ref().unwrap().items.iter().position(|i| i.verb == "delete-window").unwrap();
        ed.open_context_menu(10, 10);
        let i = close(&ed);
        assert!(ed.context_menu.as_ref().unwrap().items[i].off);
        assert_eq!(ed.pick_context_menu(Some(i)), None);
        assert!(ed.context_menu.is_some(), "still up");
        assert_eq!(ed.pick_context_menu(None), None);
        assert!(ed.context_menu.is_none(), "a click outside takes it down");

        for cmd in ed.run_action("split-window-right") {
            ed.apply(cmd);
        }
        ed.open_context_menu(10, 10);
        assert_eq!(ed.pick_context_menu(Some(i)), Some("delete-window"));
    }

    // --- corfu -----------------------------------------------------------

    /// A buffer mid-word in Insert mode with a popup up, which is the only
    /// state any of this is about.
    fn completing(text: &str, at: usize, cursor: usize, rows: &[&str]) -> Editor {
        let mut ed = fresh(text);
        ed.mode = Mode::Insert;
        ed.buffer.cursor = cursor;
        ed.apply(EditorCommand::Completion(CompletionEdit::Show(Some((at, 0)))));
        for r in rows {
            ed.apply(EditorCommand::Completion(CompletionEdit::Row(Some(
                r.to_string(),
            ))));
        }
        ed
    }

    /// A clicked row goes to the image by its number, which keeps its own count of the
    /// highlight, and a second click before it has answered inserts nothing twice.
    #[test]
    fn a_clicked_completion_is_accepted_by_its_row_and_once() {
        let mut ed = completing("let foo", 4, 7, &["format!", "foo_bar"]);
        assert_eq!(ed.pick_completion(2), vec![], "there is no such row");
        assert_eq!(ed.pick_completion(1), vec![EditorCommand::CallLisp("(lsp-complete-accept 1)".into())]);
        assert_eq!(ed.pick_completion(1), vec![]);
        assert_eq!(fresh("").pick_completion(0), vec![], "no popup, no row");
    }

    /// The three keys core answers *instead of* the image, and the reason it
    /// has to: a Lisp command bound to `RET` could not insert the newline in
    /// the no-popup case without landing a queue turn late. Asked here, the
    /// question is exact and the fallback is the ordinary arm below it.
    #[test]
    fn tab_and_ret_drive_the_popup_while_one_is_up_and_mean_themselves_otherwise() {
        let lisp_of = |cmds: &[EditorCommand]| {
            cmds.iter().find_map(|c| match c {
                EditorCommand::CallLisp(s) => Some(s.clone()),
                _ => None,
            })
        };

        let mut ed = completing("let foo", 4, 7, &["format!", "foo_bar"]);
        assert_eq!(
            lisp_of(&ed.handle_key(Key::Tab)).as_deref(),
            Some("(lsp-complete-next)"),
            "TAB cycles rather than typing whitespace"
        );
        assert_eq!(
            lisp_of(&ed.handle_key(Key::BackTab)).as_deref(),
            Some("(lsp-complete-previous)")
        );
        assert_eq!(
            lisp_of(&ed.handle_key(Key::Enter)).as_deref(),
            Some("(lsp-complete-accept)")
        );

        // ...and the second `RET`, pressed before the image has had its queue
        // turn, is a newline and not a second accept. Without the latch it
        // would insert the same candidate twice and eat the line break.
        assert!(
            ed.handle_key(Key::Enter)
                .contains(&EditorCommand::InsertNewline),
            "an accept already in flight hands RET back to the document"
        );

        // With no popup at all both keys are themselves, on the same keystroke
        // rather than a frame later.
        let mut ed = fresh("let foo");
        ed.mode = Mode::Insert;
        assert!(ed.handle_key(Key::Enter).contains(&EditorCommand::InsertNewline));
        assert!(matches!(
            ed.handle_key(Key::Tab).as_slice(),
            [EditorCommand::InsertText(_)]
        ));
    }

    #[test]
    fn a_completion_popup_is_only_shown_while_point_is_still_in_the_word_it_describes() {
        let mut ed = completing("let foo\nbar", 4, 7, &["format!", "foo_bar"]);
        assert_eq!(ed.completion().map(|c| c.rows.len()), Some(2));

        // Typing further into the word keeps it: that is the feature.
        ed.buffer.cursor = 7;
        assert!(ed.completion().is_some());

        // Backspacing off the front of the word does not.
        ed.buffer.cursor = 3;
        assert!(ed.completion().is_none(), "point is before the anchor");

        // Nor does landing on another line, which is how `j` retires the popup
        // without core knowing anything about `j`.
        ed.buffer.cursor = 9;
        assert!(ed.completion().is_none(), "point is on another line");

        // Nor does leaving Insert.
        ed.buffer.cursor = 7;
        ed.mode = Mode::Normal;
        assert!(ed.completion().is_none(), "a popup is an Insert-mode thing");
    }

    #[test]
    fn a_hidden_completion_popup_does_not_come_back_when_insert_does() {
        let mut ed = completing("let foo", 4, 7, &["format!"]);
        // Esc, then `i`: the mode is what hid it and the mode is coming back, so
        // without `retire_completion` the candidates for a word you stopped
        // typing would reappear.
        feed(&mut ed, &[Key::Esc]);
        assert!(ed.completion().is_none());
        feed(&mut ed, &[Key::Char('i')]);
        assert!(
            ed.completion().is_none(),
            "hidden has to mean gone, not merely invisible"
        );
    }

    #[test]
    fn showing_at_the_same_anchor_keeps_the_rows_and_moving_it_drops_them() {
        let mut ed = completing("let foo", 4, 7, &["format!", "foo_bar"]);
        // A selection change is one command and must not cost the list.
        ed.apply(EditorCommand::Completion(CompletionEdit::Show(Some((4, 1)))));
        assert_eq!(ed.completion().map(|c| c.selected), Some(1));
        assert_eq!(ed.completion().map(|c| c.rows.len()), Some(2));

        // A new word cannot inherit the last one's candidates, even if whoever
        // filled it in forgot to clear them.
        ed.apply(EditorCommand::Completion(CompletionEdit::Show(Some((5, 0)))));
        assert_eq!(ed.completion().map(|c| c.rows.len()), Some(0));
    }

    #[test]
    fn a_selection_out_of_the_image_is_clamped_rather_than_indexed_with() {
        let mut ed = completing("let foo", 4, 7, &["format!"]);
        ed.apply(EditorCommand::Completion(CompletionEdit::Show(Some((4, 99)))));
        assert_eq!(ed.completion().map(|c| c.selected), Some(0));
    }

    #[test]
    fn the_visible_rows_scroll_to_hold_the_selection() {
        let mut c = Completion {
            at: 0,
            rows: (0..8).map(|i| i.to_string()).collect(),
            ..Default::default()
        };
        assert_eq!(c.visible(3), (0, &c.rows[0..3]));
        // Still in the first window.
        c.selected = 2;
        assert_eq!(c.visible(3).0, 0);
        // Past it, so the window follows rather than the selection leaving.
        c.selected = 5;
        let (first, rows) = c.visible(3);
        assert_eq!(first, 3);
        assert_eq!(rows, ["3", "4", "5"]);
        // The last row never scrolls past the end of the list.
        c.selected = 7;
        assert_eq!(c.visible(3), (5, &c.rows[5..8]));
        // A box with no room draws nothing rather than panicking on a slice.
        assert_eq!(c.visible(0), (0, &[] as &[String]));
    }
}
