//! The vim state that outlives a keystroke, used: the literal after `"`, `m`,
//! `` ` ``, `'`, `q` and `@`; macro recording and replay; marks and the jump
//! list; paste and what each register holds.

use super::*;

impl Editor {
    // --- registers, macros, marks ----------------------------------------

    /// The second half of `"x`, `mx`, `` `x ``, `'x`, `qx` and `@x`: the key is
    /// data, not a command.
    pub(super) fn literal_key(&mut self, kind: char, key: Key) -> Vec<EditorCommand> {
        let n = self.pending.count();
        let op = self.pending.op;
        let Key::Char(c) = key else {
            self.pending.clear();
            return vec![];
        };
        match kind {
            // A register names the *next* verb, so this is the one literal that
            // leaves `count` and `op` alone: `"a2dd` and `2"add` are the same
            // two lines into the same register.
            '"' => {
                self.vim.pending = Some(c);
                self.pending.keys.clear();
                vec![]
            }
            'm' => {
                self.pending.clear();
                self.set_mark(c)
            }
            // A mark is a motion, which is why it goes through `resolve`:
            // ``d`a`` deletes to the exact position and `d'a` deletes lines.
            '`' | '\'' => {
                self.pending.clear();
                match self.mark_motion(kind == '\'', c) {
                    // A mark is a jump, so where you *were* goes on the list —
                    // and only after the target has been read, because `` `` ``
                    // reads the very entry this is about to push and would
                    // otherwise answer with the place you are standing.
                    Some(m) => {
                        if op.is_none() {
                            self.push_jump();
                        }
                        self.resolve(op, m)
                    }
                    None => vec![EditorCommand::Message(format!("mark not set: {c}"))],
                }
            }
            'q' => {
                self.pending.clear();
                self.vim.recording = Some((c, Vec::new()));
                vec![EditorCommand::Message(format!("recording @{c}"))]
            }
            '@' => {
                self.pending.clear();
                self.replay(c, n)
            }
            _ => {
                self.pending.clear();
                vec![]
            }
        }
    }

    /// The register a macro is being recorded into, for the modeline.
    pub fn recording(&self) -> Option<char> {
        self.vim.recording.as_ref().map(|(name, _)| *name)
    }

    /// True where a `q` would end a recording rather than mean a letter.
    pub(super) fn recording_here(&self) -> bool {
        self.vim.recording.is_some()
            && self.prompt.is_none()
            && self.ace.is_none()
            // ...and avy, for ace's reason: `q` aimed at a label is a label.
            && self.grab_key.is_none()
            && self.pending.literal.is_none()
            && self.pending.find.is_none()
            && !self.pending.replace
            && (self.mode == Mode::Normal || self.mode.is_visual())
    }

    pub(super) fn stop_recording(&mut self) -> Vec<EditorCommand> {
        let Some((name, keys)) = self.vim.recording.take() else {
            return vec![];
        };
        let n = keys.len();
        // The lead's keys are the macro: another cursor sat some of them out.
        if !self.extra() {
            self.vim.macros.insert(name, keys);
        }
        vec![EditorCommand::Message(format!("recorded {n} keys into @{name}"))]
    }

    /// `@a`, and `@@` for whatever ran last. The keys go back through
    /// [`Editor::run_keys`], which is where the replay is explained.
    fn replay(&mut self, name: char, count: usize) -> Vec<EditorCommand> {
        let name = match name {
            '@' => match self.vim.last_macro {
                Some(n) => n,
                None => return vec![EditorCommand::Message("no macro to repeat".into())],
            },
            n => n,
        };
        let Some(keys) = self.vim.macros.get(&name).cloned() else {
            return vec![EditorCommand::Message(format!("empty macro: @{name}"))];
        };
        if self.vim.depth >= MACRO_DEPTH {
            return vec![EditorCommand::Message(format!("@{name} nested too deeply"))];
        }
        self.vim.last_macro = Some(name);
        self.vim.depth += 1;
        let out = self.run_keys(&keys, count);
        self.vim.depth -= 1;
        out
    }

    /// `ma`. A *marker*, so the mark still names its character after an edit
    /// above it — which is the whole difference between this and remembering an
    /// offset.
    fn set_mark(&mut self, name: char) -> Vec<EditorCommand> {
        self.set_mark_at(name, self.buffer.cursor);
        vec![EditorCommand::Message(format!("mark {name} set"))]
    }

    /// The same, at a given offset and without the report — which is what the
    /// marks vim sets *for* you need: `` `[ `` and `` `] `` bracket the last
    /// change, `` `. `` is where it started and `` `^ `` is where the last
    /// insert ended. Ordinary entries in the same map, because the only thing
    /// unusual about them is who presses `m`.
    pub(super) fn set_mark_at(&mut self, name: char, at: usize) {
        if self.extra() {
            return;
        }
        let slot = (self.buffer.id, name);
        // Replacing a mark frees the marker it used, or `ma` in a loop leaves
        // one dead marker per press in the buffer for `splice` to walk — and the
        // letter in the gutter with it, or the old line keeps saying `a`.
        if let Some((old, ov)) = self.vim.marks.remove(&slot) {
            self.delete_marker(old);
            self.buffer.overlays.edit(OverlayEdit::Delete(ov));
        }
        let at = at.min(self.buffer.len_chars());
        let id = self.make_marker(at, Insertion::Stay);
        // A letter in the margin, so a mark is something you can see rather than
        // something you have to remember setting.
        //
        // Only for a mark *you* set. The four vim writes for itself — `` `[ ``,
        // `` `] ``, `` `. `` and `` `^ `` — come through this same function, and
        // they are rewritten by every change and every exit from Insert: drawing
        // those would put three pieces of punctuation in the gutter of whatever
        // line you last touched and churn an overlay per keystroke. They are
        // punctuation and a mark you can press `m` for is a letter, which is the
        // whole of the test.
        //
        // The *line's own text* is what the overlay covers, which is
        // `%lsp-draw-diagnostics`' rule and is load-bearing twice over: an
        // overlay dies with the text it is on, so deleting the line takes the
        // mark with it, and `Overlays::drop_collapsed` retires anything an edit
        // squeezes to nothing — so a zero-width overlay would not survive the
        // next keystroke. An empty line has no text and falls back to the
        // newline it does have.
        let ov = if name.is_alphabetic() {
            let line = self.buffer.line_of(at);
            let beg = self.buffer.line_start(line);
            let end = self
                .buffer
                .line_end(line)
                .max((beg + 1).min(self.buffer.len_chars()));
            self.make_overlay_with(beg, end, |o| o.gutter = Some(name.to_string()))
        } else {
            0
        };
        self.vim.marks.insert(slot, (id, ov));
    }

    /// Where a mark is, letters and the ones vim writes itself alike.
    ///
    /// `'<` and `'>` come out of the last selection and `` ` `` out of the jump
    /// list rather than out of the map, because both of those already exist and
    /// a second copy is a second thing to keep in step.
    pub(super) fn mark_at(&self, name: char) -> Option<usize> {
        match name {
            '<' => self.vim.last_selection.map(|(a, _)| a),
            '>' => self
                .vim
                .last_selection
                .map(|(_, b)| b.saturating_sub(1).min(self.buffer.len_chars())),
            // `` ` `` and `''` — where you were before the last jump, which is
            // the entry `C-o` would take you to. Read *before* the jump this
            // motion is itself about to file, which is what makes pressing it
            // twice a round trip rather than a fixpoint.
            '`' | '\'' => self.next_jump(self.vim.jump_at, true).map(|(_, pos)| pos),
            _ => self
                .vim
                .marks
                .get(&(self.buffer.id, name))
                .map(|(id, _)| *id)
                .and_then(|id| self.marker_position(id)),
        }
    }

    /// File the cursor on the jump list, so `C-o` can come back to it.
    ///
    /// Everything ahead of where `C-o` has already walked is dropped, exactly
    /// as vim drops it: a jump made from halfway back is a new future, and the
    /// one you were retracing is gone.
    pub(super) fn push_jump(&mut self) {
        if self.extra() {
            return;
        }
        let dropped = self.vim.jumps.split_off(self.vim.jump_at.min(self.vim.jumps.len()));
        for (_, id) in dropped {
            self.delete_marker(id);
        }
        let id = self.make_marker(self.buffer.cursor, Insertion::Stay);
        self.vim.jumps.push((self.buffer.id, id));
        if self.vim.jumps.len() > JUMP_LIMIT {
            let (_, old) = self.vim.jumps.remove(0);
            self.delete_marker(old);
        }
        self.vim.jump_at = self.vim.jumps.len();
    }

    /// The next jump-list entry from `at`, walking back or forward, as
    /// (index, offset). Entries belonging to another buffer — or to one that
    /// has since been closed — are stepped over rather than landed on, which
    /// is the whole of "the list is per editor and a marker is per buffer".
    fn next_jump(&self, mut at: usize, back: bool) -> Option<(usize, usize)> {
        loop {
            at = match back {
                true => at.checked_sub(1)?,
                false => at + 1,
            };
            let &(id, marker) = self.vim.jumps.get(at)?;
            if id == self.buffer.id {
                if let Some(pos) = self.marker_position(marker) {
                    return Some((at, pos));
                }
            }
        }
    }

    /// `C-o` and `C-i`.
    pub(super) fn jump_walk(&mut self, back: bool, n: usize) -> Vec<EditorCommand> {
        // One list, walked by the lead. The others stay where they are.
        if self.extra() {
            return vec![];
        }
        // Standing at the newest entry, `C-o` has to file where we are or
        // `C-i` has nothing to come back to — and the index then names that
        // new entry rather than sitting past it.
        if back && self.vim.jump_at == self.vim.jumps.len() {
            self.push_jump();
            self.vim.jump_at -= 1;
        }
        let (mut at, mut pos) = (self.vim.jump_at, None);
        for _ in 0..n {
            match self.next_jump(at, back) {
                Some((a, p)) => (at, pos) = (a, Some(p)),
                None => break,
            }
        }
        match pos {
            Some(p) => {
                self.vim.jump_at = at;
                vec![EditorCommand::MoveTo(p)]
            }
            None => vec![EditorCommand::Message(
                match back {
                    true => "no older jump",
                    false => "no newer jump",
                }
                .into(),
            )],
        }
    }

    /// `` `a `` is the exact position, `'a` is the line — vim's distinction,
    /// and the reason they are two keys rather than one.
    ///
    /// ponytail: no uppercase file-marks. Those name a position in a buffer you
    /// are not in, which is a cross-buffer marker table and a switch on the way
    /// to the motion — a different feature wearing this one's keys.
    fn mark_motion(&self, linewise: bool, name: char) -> Option<Motion> {
        let at = self.mark_at(name)?;
        Some(match linewise {
            true => {
                let line = self.buffer.line_of(at);
                Motion {
                    target: self.buffer.first_non_blank(line),
                    span: Span::Linewise,
                }
            }
            false => Motion {
                target: at,
                span: Span::Exclusive,
            },
        })
    }

    /// `p` over a visual selection: the selection goes and the register lands
    /// where it was.
    ///
    /// `InsertAt` and not `Paste`, which is the whole reason this is a function
    /// rather than two more commands on the end of `op_selection`. `Paste` puts
    /// the text at the *cursor*, and the cursor is not where the selection was:
    /// `clamp_cursor` runs at the end of every `apply` and Normal mode may not
    /// sit past the last character of a line, so deleting to the end of one
    /// leaves point one short of the hole it just made and the paste lands
    /// inside the text it was meant to follow — `alpha beta` became
    /// `alphaalpha `. `InsertAt` is the primitive for an edit whose position is
    /// computed rather than pointed at, and the position is `start`.
    ///
    /// The register is *kept*. `operate(Op::Delete, …)` would yank what it
    /// removes into the unnamed one — overwriting the text being pasted before
    /// the paste could read it — and vim's answer is to swap the two, which is
    /// why `p` over three selections in a row pastes something different each
    /// time and is the most complained-about corner of its register model.
    /// Keeping it is both the shorter code and the behaviour people reach for a
    /// plugin to get.
    ///
    /// ponytail: what was replaced is therefore not in a register afterwards.
    /// `u` has it, which is what the `Checkpoint` guarantees; the day somebody
    /// wants vim's swap it is a `Yank` in front and a `SetRegister` behind.
    pub(super) fn paste_over_selection(&mut self, n: usize) -> Vec<EditorCommand> {
        let Some((start, end)) = self.selection() else {
            return vec![];
        };
        // Which register, resolved here because `InsertAt` carries its text
        // rather than reading one. `"_p` is a delete with nothing put back,
        // which is exactly what the black hole means.
        let name = self.vim.pending.take();
        let text = match name.filter(|c| !special_register(*c)) {
            Some(named) => match self.register_text(named) {
                Some((text, _)) => text,
                None => {
                    return vec![EditorCommand::Message(format!(
                        "register {named} is empty"
                    ))]
                }
            },
            None if name == Some('_') => String::new(),
            // `"+`/`"*` are the unnamed register here — it *is* the system
            // clipboard — so they need no case of their own.
            None => self.register.to_string(),
        };
        let mut cmds = vec![
            EditorCommand::SetMode(Mode::Normal),
            EditorCommand::Checkpoint,
            EditorCommand::DeleteRange(start, end),
        ];
        if !text.is_empty() {
            // A linewise register already ends in its newline, so `n` copies of
            // it are `n` lines and the same `repeat` serves both shapes. The
            // selection it replaces was linewise too whenever this matters,
            // which is what makes `start` a line start.
            cmds.push(EditorCommand::InsertAt(start, text.repeat(n.max(1))));
        }
        cmds
    }

    /// `p`, and `"ap` out of a named register.
    ///
    /// A named paste loads the register into the unnamed one, pastes, and puts
    /// back what was there: vim leaves `""` untouched by `"ap`, and
    /// `EditorCommand::Paste` has no register to paste from otherwise.
    /// ponytail: the day `Paste` grows a register field — it lives in the one
    /// file this file cannot freely edit — these four commands become one.
    pub(super) fn paste_cmds(&mut self, after: bool, n: usize) -> Vec<EditorCommand> {
        let name = self.vim.pending.take();
        // `"_p` pastes nothing — the black hole is empty by definition — and
        // `"+`/`"*` are the unnamed register, which *is* the system clipboard
        // here, so neither needs the swap below.
        let unnamed = || {
            let mut cmds = vec![EditorCommand::Checkpoint];
            cmds.extend(std::iter::repeat_n(EditorCommand::Paste { after }, n));
            cmds
        };
        let Some(name) = name.filter(|c| !special_register(*c)) else {
            return match name {
                Some('_') => vec![],
                _ => unnamed(),
            };
        };
        let Some((text, linewise)) = self.register_text(name) else {
            return vec![EditorCommand::Message(format!("register {name} is empty"))];
        };
        let mut cmds = vec![
            EditorCommand::Checkpoint,
            EditorCommand::SetRegister { text, linewise },
        ];
        cmds.extend(std::iter::repeat_n(EditorCommand::Paste { after }, n));
        // ...and put back what `""` held: vim leaves the unnamed register alone
        // when you name another one.
        cmds.push(EditorCommand::SetRegister {
            text: self.register.to_string(),
            linewise: self.register_linewise,
        });
        cmds
    }

    /// What a register holds, including the three vim fills from somewhere
    /// else: the last search, the last `:` line and the last insert.
    ///
    /// Answered here rather than kept in the map because all three already live
    /// on the editor, and a second copy is a second thing to keep in step.
    fn register_text(&self, name: char) -> Option<(String, bool)> {
        match name {
            '/' => Some((self.last_search.clone(), false)),
            ':' => Some((self.vim.last_ex.clone(), false)),
            '.' => Some((self.vim.inserted.clone(), false)),
            '%' => Some((self.buffer.name(), false)),
            _ => self.vim.read(name).cloned(),
        }
        .filter(|(t, _)| !t.is_empty())
    }
}
