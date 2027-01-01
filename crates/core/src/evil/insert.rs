//! Insert mode: typing, `R` overwriting, leaving Insert, a `C-v` block
//! insert copied onto every line, `⌘⌫`, and the indent a new line gets.

use super::*;
use super::motion::{word_backward, word_forward};

impl Editor {
    // --- Insert ----------------------------------------------------------

    pub(super) fn insert_key(&mut self, key: Key) -> Vec<EditorCommand> {
        // The first key of a session starts `".` over. Here rather than at the
        // dozen places that enter Insert, because "the session has begun" is
        // exactly "a key arrived while we are in it".
        if !self.vim.typing {
            self.vim.typing = true;
            self.vim.inserted.clear();
        }
        if let Key::Char(c) = key {
            self.vim.inserted.push(c);
        }
        // Bindings are live in Insert mode too — that is how `M-+` or `C-s`
        // keep working while you type.
        //
        // Multi-key sequences are live as well, but only ones that *begin* with
        // a key which is not text. `C-x C-s` has to save while you are typing,
        // and pausing after `C-x` costs nothing because `C-x` was never going
        // into the buffer. A sequence beginning with a printable character
        // stays Normal-mode only, for the reason this used to refuse all of
        // them: waiting there swallows the letter you meant to type.
        if !self.pending.keys.is_empty() || !matches!(key, Key::Char(_)) {
            self.pending.keys.push(key.token());
            let seq = self.pending.keys.join(" ");
            // A minor mode's `C-c` keys come first: `C-c C-c` in the box a question to
            // Claude is typed in means what its button says, without leaving Insert.
            // Only minor modes, which are on for this buffer because of what it is for,
            // and only `C-c`, which Emacs keeps for a mode: org's `RET` would follow a
            // link under the cursor instead of breaking the line.
            if seq == "C-c" || seq.starts_with("C-c ") {
                if let Some(cmd) = self.minor_binding(&seq) {
                    self.pending.clear();
                    return self.run_action(&cmd);
                }
                if self.minor_prefix(&seq) {
                    return vec![];
                }
            }
            // The same two questions Normal mode asks, through the same two
            // readers: [`Editor::keymaps`] is the only statement anywhere of
            // which maps a key is looked up in, and Insert layers over nothing,
            // so it answers this one with Insert alone.
            if let Some(cmd) = self.keymap_lookup(&seq) {
                self.pending.clear();
                return self.run_action(&cmd);
            }
            if self.keymap_prefix(&seq) {
                return vec![]; // more of the sequence to come
            }
            // Not a binding and not a prefix. A sequence that got somewhere and
            // then died is dropped whole — `C-x z` is a typo, not two commands —
            // but a *first* key that simply is not bound falls through to be
            // handled as itself, which is how Esc and the arrows still work.
            let dead = self.pending.keys.len() > 1;
            self.pending.clear();
            if dead {
                return vec![];
            }
        }
        // `TAB` and `RET` mean the popup while there is one, and mean themselves
        // otherwise — which is corfu's binding and *not* something the image
        // could have done for itself.
        //
        // The comment this replaces was right about why: a Lisp command bound to
        // `RET` would have to insert the newline itself when no popup was up,
        // and it would land a queue turn late — `a<RET>b` coming out as `ab`
        // and a newline (`docs/threading.org`). Asked *here* the question has no
        // fallback in it at all. Core knows synchronously whether a popup is on
        // screen, because core is what decides; the branch that is not the popup
        // falls through to the tab and the newline below, on the same keystroke.
        if self.completion().is_some_and(|c| !c.accepting) {
            match key {
                Key::Tab => return self.run_action("lsp-complete-next"),
                Key::BackTab => return self.run_action("lsp-complete-previous"),
                Key::Enter => {
                    // Latched before the round trip: see
                    // [`Completion::accepting`].
                    self.completion_accepting();
                    return self.run_action("lsp-complete-accept");
                }
                _ => {}
            }
        }
        // In a language this can read, the keys an IDE answers cleverly.
        if let Some(cmds) = self.code_key(key) {
            return cmds;
        }
        if let Some(cmds) = self.prose_key(key) {
            return cmds;
        }
        match key {
            Key::Esc | Key::Ctrl('c') => self.leave_insert(),
            // `R`: the character under point goes, this one takes its place.
            // At the end of a line there is nothing to replace, so it is an
            // ordinary insert — which is what vim does and what stops `R` from
            // eating the newline and pulling the next line up.
            Key::Char(c) if self.vim.replacing => {
                let at = self.buffer.cursor;
                let (line, _) = self.buffer.cursor_line_col();
                match at < self.buffer.line_end(line) {
                    true => vec![
                        EditorCommand::DeleteRange(at, at + 1),
                        EditorCommand::MoveTo(at),
                        EditorCommand::InsertChar(c),
                    ],
                    false => vec![EditorCommand::InsertChar(c)],
                }
            }
            Key::Char(c) => vec![EditorCommand::InsertChar(c)],
            Key::Tab => vec![EditorCommand::InsertText(
                " ".repeat(self.settings.tab_width),
            )],
            // A shifted key means what the unshifted one means once the keymap
            // above has declined it, and that is the whole of the policy: shift
            // is a *spelling* for a binding, so an unbound `⇧⏎` or `⇧←` must not
            // become a dead key in the one mode where a hand is already holding
            // shift to type capitals. This editor has no shift-selection —
            // Visual state is how you select — so there is nothing else it could
            // sensibly mean.
            // The newline *and* the indentation to start the next line at, as
            // one batch — which is what makes this possible at all here rather
            // than in Lisp: a `RET` bound to a Lisp command would insert its
            // newline a queue turn late, after whatever you typed next, so
            // `a<RET>b` would come out as `ab` and a newline
            // (`docs/threading.org`). See [`Editor::indent_after`].
            Key::Enter | Key::ShiftEnter => {
                let indent = self.indent_for_next_line();
                match indent.is_empty() {
                    true => vec![EditorCommand::InsertNewline],
                    false => vec![
                        EditorCommand::InsertNewline,
                        EditorCommand::InsertText(indent),
                    ],
                }
            }
            // Not into a line that is not on the screen: under the last line of an
            // abstract is a hidden `#+end_abstract`, and joining this line to it
            // would undo the block without a word. Back past it instead, into the
            // text that looks like it is in front of the cursor.
            Key::Backspace if self.hidden_beside(false) => {
                let above = self.step_line(self.buffer.line_of(self.buffer.cursor), false);
                vec![EditorCommand::MoveTo(self.buffer.line_end(above))]
            }
            Key::Backspace if self.against_intangible() => vec![],
            Key::Backspace => vec![EditorCommand::DeleteBackward],
            Key::MetaBackspace => self.delete_word_backward(),
            Key::Left | Key::ShiftLeft => vec![EditorCommand::MoveCursor(Direction::Left)],
            Key::Right | Key::ShiftRight => vec![EditorCommand::MoveCursor(Direction::Right)],
            // A word at a time, which is what a Meta'd arrow means in readline,
            // in every text field on this platform, and — via `Input::AltLeft` —
            // inside a terminal session too.
            Key::MetaLeft => vec![EditorCommand::MoveTo(word_backward(
                &self.buffer,
                self.buffer.cursor,
                false,
            ))],
            Key::MetaRight => vec![EditorCommand::MoveTo(word_forward(
                &self.buffer,
                self.buffer.cursor,
                false,
            ))],
            Key::Up | Key::ShiftUp => vec![EditorCommand::MoveCursor(Direction::Up)],
            Key::Down | Key::ShiftDown => vec![EditorCommand::MoveCursor(Direction::Down)],
            // Home is the line start rather than the first non-blank, as it is
            // in every other text field on the machine — and as `<home>` is in
            // the Normal-mode motion table, so the key does not change meaning
            // when you press `i`.
            Key::Home => vec![EditorCommand::MoveTo(
                self.buffer.line_start(self.buffer.line_of(self.buffer.cursor)),
            )],
            Key::End => vec![EditorCommand::MoveTo(
                self.buffer.line_end(self.buffer.line_of(self.buffer.cursor)),
            )],
            // A screenful, which is `C-f`/`C-b`'s arithmetic — no count here,
            // since there is no way to type one in Insert.
            Key::PageDown => self.scroll_page(true, 1),
            Key::PageUp => self.scroll_page(false, 1),
            Key::Delete if self.hidden_beside(true) => vec![],
            Key::Delete => vec![EditorCommand::DeleteForward],
            // Nothing, rather than the tab it used to type by arriving here as
            // `Tab`: nobody presses `⇧⇥` wanting whitespace. The keymap above
            // has already had its say, so `(define-key "insert" "<backtab>" …)`
            // is what gives it a meaning in a file buffer.
            Key::BackTab => vec![],
            // `M-<ret>` among them: it is a binding or it is nothing, and the
            // keymap above has already had its say. Typing a newline is `<ret>`.
            //
            // The F-keys are here on purpose and everywhere: they have no
            // default meaning in any mode, so being bindable *is* the feature.
            Key::Ctrl(_)
            | Key::Meta(_)
            | Key::CtrlMeta(_)
            | Key::MetaEnter
            | Key::MetaShiftEnter
            | Key::MetaShiftLeft
            | Key::MetaShiftRight
            | Key::F(_) => vec![],
            Key::CtrlEnter => vec![EditorCommand::SplitWindow(frame::Split::Columns)],
            Key::CtrlMetaEnter => vec![EditorCommand::SplitWindow(frame::Split::Rows)],
        }
    }

    /// Esc out of Insert: close the session, and finish whatever opened it.
    ///
    /// The one gesture whose *end* is handled here rather than where it began
    /// is the block insert — `I` and `A` in `C-v` type once and land on every
    /// line the block touched, and there is no other moment that knows what
    /// "once" turned out to be.
    fn leave_insert(&mut self) -> Vec<EditorCommand> {
        self.vim.typing = false;
        self.vim.replacing = false;
        // vim's `` `^ ``, and what `gi` goes back to.
        self.set_mark_at('^', self.buffer.cursor);
        let mut cmds = self.finish_block();
        cmds.push(EditorCommand::SetMode(Mode::Normal));
        cmds
    }

    /// Copy what the block insert typed onto the rest of its lines.
    ///
    /// Bottom-up, for [`Editor::op_block`]'s reason: every command in the batch
    /// is measured against the buffer as it stands now, so inserting on the
    /// last line first leaves every earlier target exactly where it was read.
    ///
    /// ponytail: a session containing a newline copies the newline too, which
    /// vim refuses to do at all. Refusing is more code than doing something
    /// defensible, and what it does is at least undoable in one press.
    fn finish_block(&mut self) -> Vec<EditorCommand> {
        let Some((start, rest)) = self.vim.block.take() else {
            return vec![];
        };
        let from = self.marker_position(start);
        self.delete_marker(start);
        let mut targets: Vec<usize> = rest
            .iter()
            .filter_map(|&id| self.marker_position(id))
            .collect();
        for id in rest {
            self.delete_marker(id);
        }
        let Some(from) = from.filter(|&f| f < self.buffer.cursor) else {
            return vec![];
        };
        let text = self.buffer.slice_string(from, self.buffer.cursor);
        targets.sort_unstable();
        let mut cmds = Vec::new();
        for at in targets.into_iter().rev() {
            cmds.push(EditorCommand::MoveTo(at));
            cmds.push(EditorCommand::InsertText(text.clone()));
        }
        cmds.push(EditorCommand::MoveTo(from));
        cmds
    }

    /// `I` and `A` in block mode: one insert session, applied to every line.
    ///
    /// The typing goes in at the block's first line as an ordinary session, and
    /// the others get a marker each so they are still findable after it — see
    /// [`Editor::finish_block`], which is where they are filled in.
    pub(super) fn block_insert(&mut self, append: bool) -> Vec<EditorCommand> {
        let ranges = self.ranges_at(self.mode, self.visual_anchor, self.buffer.cursor);
        let Some(&first) = ranges.first() else {
            return vec![EditorCommand::SetMode(Mode::Normal)];
        };
        let edge = |(s, e): (usize, usize)| if append { e } else { s };
        let rest: Vec<MarkerId> = ranges[1..]
            .iter()
            .map(|&r| self.make_marker(edge(r), Insertion::Stay))
            .collect();
        let at = edge(first);
        let start = self.make_marker(at, Insertion::Stay);
        self.vim.block = Some((start, rest));
        vec![
            EditorCommand::SetMode(Mode::Normal),
            EditorCommand::Checkpoint,
            EditorCommand::SetMode(Mode::Insert),
            EditorCommand::MoveTo(at),
        ]
    }

    /// `⌘⌫` — kill the word before point, as one undo step.
    ///
    /// Reuses `b`'s notion of a word, so what it removes is exactly what `b`
    /// would have jumped over. Nothing at the start of the buffer, and nothing
    /// where `b` would not move, so it can never delete a zero-width range and
    /// leave a checkpoint behind for it.
    pub(super) fn delete_word_backward(&mut self) -> Vec<EditorCommand> {
        let end = self.buffer.cursor;
        let start = word_backward(&self.buffer, end, false);
        let start = self.buffer.intangible_at(start).map_or(start, |m| m.1);
        if start >= end {
            return vec![];
        }
        vec![
            EditorCommand::Checkpoint,
            EditorCommand::DeleteRange(start, end),
        ]
    }

    /// Whether the character a Backspace takes, or a Delete (`forward`), is the
    /// newline between this line and one that is hidden.
    fn hidden_beside(&self, forward: bool) -> bool {
        let (line, col) = self.buffer.cursor_line_col();
        match forward {
            true => {
                col == self.buffer.line_len(line)
                    && line < self.buffer.last_line()
                    && self.buffer.line_hidden(line + 1)
            }
            false => col == 0 && line > 0 && self.buffer.line_hidden(line - 1),
        }
    }

    /// Whether the character in front of point is markup that is drawn as something
    /// else and is not to be typed into or taken apart.
    fn against_intangible(&self) -> bool {
        self.buffer.cursor > 0 && self.buffer.intangible_at(self.buffer.cursor - 1).is_some()
    }

    /// What a newline typed at point should put on the line it opens.
    ///
    /// Measured from the line point is *on*, and only when there is nothing but
    /// whitespace ahead of it on that line — splitting a line in the middle is
    /// not opening a block under it, and pushing the tail of `foo(bar)` across
    /// and then indenting it is a surprise nobody asked for. Emacs' own
    /// `electric-indent` draws the line in the same place.
    fn indent_for_next_line(&self) -> String {
        let (line, _) = self.buffer.cursor_line_col();
        let rest = self
            .buffer
            .slice_string(self.buffer.cursor, self.buffer.line_end(line));
        match rest.trim().is_empty() {
            false => String::new(),
            true => self.buffer.indent_after(
                line,
                &self.settings.indent_openers,
                self.settings.tab_width,
            ),
        }
    }
}
