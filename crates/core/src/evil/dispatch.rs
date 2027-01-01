//! The way in: `handle_key`, the bookkeeping that turns a run of keys into
//! the change `.` repeats, `run_keys` (the one place a replay applies as it
//! goes), the switch on mode, keymap lookup, and the two layers that answer
//! before the grammar — a terminal and the dashboard.

use super::cursors::per_cursor;
use super::*;

impl Editor {
    /// Translate one key into zero or more commands.
    ///
    /// A wrapper around [`Editor::dispatch_key`] for one reason: the which-key
    /// panel is a picture of a *half-typed sequence*, so it has to be retired
    /// when the sequence is, and the sequence can end at a dozen places inside
    /// the dispatch. Asking afterwards — "is anything still pending?" — is one
    /// site instead of a dozen, and it is the right question at every one of
    /// them: a binding that fired, an `Esc`, a key that was not a prefix after
    /// all, all leave `pending.keys` empty.
    ///
    /// Only ever *emptied* here. A key that lengthens a sequence leaves the old
    /// rows up until the image sends the new ones, which is what stops the panel
    /// blinking once per keystroke on the Lisp round trip.
    pub fn handle_key(&mut self, key: Key) -> Vec<EditorCommand> {
        // A keystroke always redraws. Most of what it does never reaches
        // `apply` — the prompt's text, the pending sequence, the visual
        // selection, a mode change — so the draw loop learns about it here or
        // not at all. See [`Editor::generation`].
        self.touch();
        // corfu, and *before* the dispatch rather than after it, which is the
        // opposite of which-key below and is explained on `retire_completion`:
        // what makes a completion popup stale is the mode and the cursor, and
        // this key's effect on those is still sitting in a command list.
        self.retire_completion();
        // The next page of which-key, on the key Emacs' has it on. Not a key of the
        // sequence, which goes on waiting; and not taken from a keymap that has
        // something of its own there.
        if key == Key::Ctrl('h') && !self.which_key.is_empty() && !self.pending.keys.is_empty() {
            let seq = format!("{} C-h", self.pending.keys.join(" "));
            let bound = self.mode_binding(&seq).or_else(|| self.keymap_lookup(&seq)).is_some();
            if !bound && !self.mode_prefix(&seq) && !self.keymap_prefix(&seq) {
                self.which_key_page += 1;
                return vec![];
            }
        }
        // A menu opened by the pointer is dismissed by the keyboard, which is
        // what every menu on every platform does. Unconditional and not a key
        // test: there is no keystroke that means "keep the menu up", since the
        // menu is not on the keyboard's path at all.
        self.context_menu = None;
        // ...and so is a box the pointer opened. Here rather than in a hook for
        // `retire_completion`'s reason turned inside out: a completion popup is
        // retired by a *predicate* because whether it is still true is a question
        // about the cursor, and this one has no such question to ask — nothing
        // about the editor can tell you the pointer is still on the mark. So the
        // rule is the blunt one every platform uses, and it has to fire *before*
        // the dispatch: a key that scrolls moves the text out from under a
        // pointer that has not moved, and a box left up would then be describing
        // whatever line slid under it.
        self.tooltip = None;
        // The image's notice is the opposite case: it is up because something
        // is *talking to you*, so ordinary typing must not take it away — only
        // Esc, which then goes on to do what Esc does. Not consumed, because a
        // box that cost an Esc to dismiss would cost one more to leave Insert.
        if key == Key::Esc {
            self.notice = None;
        }
        // Set by a key that is not to be recorded, and read by `note_change` as
        // that key ends. A command that sets it can also be called from Lisp,
        // where no key ends, and it must not swallow this one.
        self.vim.just_repeated = false;
        let turn = |ed: &mut Self| {
            let cmds = ed.dispatch_key(key);
            ed.note_change(key, &cmds);
            cmds
        };
        let cmds = match self.fans_out(key) {
            true => self.at_each(turn),
            false => turn(self),
        };
        // The panel's one-line summary goes with it: "g-  d lsp-goto-definition"
        // left on the status line after `gg` describes keys nobody is typing.
        // Safe for the key that ended the sequence: what it says is in `cmds`,
        // applied after this returns, so it lands on the cleared line.
        if self.pending.keys.is_empty() && !self.which_key.is_empty() {
            self.which_key.clear();
            self.which_key_page = 0;
            self.status.clear();
        }
        cmds
    }

    /// Note `key` against `.`, and decide whether the change it belongs to has
    /// finished.
    ///
    /// Called before the key is interpreted, because whether a change is *under
    /// way* is answered by the mode we are in now and whether one has *ended*
    /// by the mode we are in after — so the recording brackets the dispatch
    /// rather than sitting inside it.
    ///
    /// What counts as a change is decided by what the key produced: a batch
    /// that mutates the document starts one, and it runs until the grammar is
    /// back in Normal mode with nothing pending. That is what folds an insert
    /// session into the change that opened it, so `.` after `cwfoo<esc>` types
    /// `foo` over the next word instead of only re-entering Insert.
    fn note_change(&mut self, key: Key, cmds: &[EditorCommand]) {
        if self.vim.repeating || std::mem::take(&mut self.vim.just_repeated) {
            return;
        }
        // `u` and `C-r` are not changes to repeat: `.` after an undo means the
        // edit you undid, which is what every vim user expects and is why this
        // is not simply "the last thing that touched the buffer".
        if matches!(
            cmds.first(),
            Some(EditorCommand::Undo | EditorCommand::Redo)
        ) {
            self.vim.candidate.clear();
            self.vim.dirty = false;
            return;
        }
        // Every key joins the candidate, because whether it turns out to be
        // part of a change is not knowable when it arrives: the `d` of `dw`
        // mutates nothing and produces no commands at all. Recording only from
        // the first mutation is what made `.` repeat the *motion*.
        self.vim.candidate.push(key);
        if cmds.iter().any(EditorCommand::mutates_document) {
            self.vim.dirty = true;
        }
        // The mode this batch *lands* in, which is not `self.mode`: the commands
        // have not been applied yet, so the `SetMode(Insert)` that `ciw` just
        // produced is still in the list rather than in the editor. Reading the
        // live mode here ended the change the instant it began — and, for the
        // Esc that closes one, never ended it at all.
        let after = cmds
            .iter()
            .rev()
            .find_map(|c| match c {
                EditorCommand::SetMode(m) => Some(*m),
                _ => None,
            })
            .unwrap_or(self.mode);
        // At rest: Normal mode with the grammar holding nothing. That is what
        // folds an insert session into the change that opened it — `cwfoo<esc>`
        // stays incomplete until the Esc, so `.` types `foo` over the next word
        // rather than merely re-entering Insert.
        let resting = after == Mode::Normal
            && self.pending.op.is_none()
            && self.pending.object.is_none()
            && self.pending.find.is_none()
            && self.pending.literal.is_none()
            && self.pending.count.is_none()
            && !self.pending.replace
            && self.pending.keys.is_empty();
        if resting {
            if self.vim.dirty {
                self.vim.change = std::mem::take(&mut self.vim.candidate);
            }
            self.vim.candidate.clear();
            self.vim.dirty = false;
        }
    }

    /// Feed `keys` back through [`Editor::handle_key`], `n` times over,
    /// applying what each one produced before the next arrives.
    ///
    /// The one place in this file that mutates the document, and it is the
    /// engine of *both* `.` and `@` — one function rather than the two copies
    /// it was, because they are the same mechanism twice: a macro and a repeat
    /// are recordings of **decisions**, so every key after the first has to see
    /// what the one before it did. The second `dw` of a replay deletes the word
    /// under the cursor *now*. Handing the whole batch back to the caller
    /// instead would compute every offset against the text as it stood before
    /// the replay started, and a two-line macro would delete the same word
    /// twice.
    ///
    /// Still not a crack in "`apply` is the only writer": it is `apply` doing
    /// the writing, with the replay driving the loop instead of the app.
    /// Commands core cannot carry out itself travel back up as usual, so a
    /// macro can still open a file or call Lisp.
    pub(super) fn run_keys(&mut self, keys: &[Key], n: usize) -> Vec<EditorCommand> {
        let mut out = Vec::new();
        for _ in 0..n {
            for key in keys.iter().copied() {
                for cmd in self.handle_key(key) {
                    // With several cursors, what happens once waits for the end:
                    // an undo or a split has no place in the middle of a macro
                    // the others have still to run.
                    if cmd.needs_app() || (self.fan.is_some() && !per_cursor(&cmd)) {
                        out.push(cmd);
                    } else {
                        self.apply(cmd);
                    }
                }
            }
        }
        out
    }

    /// `.` — the last change, again, `n` times.
    pub(super) fn repeat_change(&mut self, n: usize) -> Vec<EditorCommand> {
        let keys = self.vim.change.clone();
        if keys.is_empty() {
            return vec![EditorCommand::Message("no change to repeat".into())];
        }
        if self.vim.repeating {
            return vec![];
        }
        // The `.` itself is still sitting in the pending key sequence — this is
        // reached from inside `builtin`, which clears it only on the way out.
        // Replaying on top of that made the first key of the change read as
        // `. d` rather than `d`, and matched nothing at all.
        self.pending.clear();
        self.vim.repeating = true;
        let out = self.run_keys(&keys, n);
        self.vim.repeating = false;
        self.vim.just_repeated = true;
        out
    }

    fn dispatch_key(&mut self, key: Key) -> Vec<EditorCommand> {
        // `q` ends a recording, and is the one key a macro must never contain —
        // replaying it would start a recording over the top of itself. Checked
        // before anything else looks at the key, and only where `q` could have
        // *started* one: in a prompt or in Insert it is just a letter.
        if key == Key::Char('q') && self.recording_here() {
            return self.stop_recording();
        }
        // Record the keys, not the commands. A replay then re-runs the
        // *decisions* — the second `dw` deletes whatever word the cursor is on
        // now, which is the whole reason anyone records a macro.
        //
        // Nothing is recorded during a replay: `@a` typed while recording must
        // go in as `@a` and not as its expansion, or the macro grows by its own
        // length every time it runs.
        if self.vim.depth == 0 {
            if let Some((_, keys)) = self.vim.recording.as_mut() {
                keys.push(key);
            }
        }

        // Ace labels are up: this keystroke picks a window and nothing else.
        if let Some(labels) = self.ace.take() {
            let picked = match key {
                Key::Char(c) => labels.iter().find(|(l, _)| *l == c).map(|(_, id)| *id),
                _ => None,
            };
            return match picked {
                Some(id) => vec![EditorCommand::FocusWindow(id)],
                // Anything else cancels, rather than falling through and doing
                // something surprising with a key you aimed at a label.
                None => vec![EditorCommand::Message(String::new())],
            };
        }
        // avy: the image has labels up and asked for this keystroke. `take`, so
        // the grab is spent whatever the key turns out to be — a key that names
        // no label is a *cancel*, and the image has to be told about it or it is
        // left holding a screenful of overlays nothing will remove. Ace's rule
        // ("anything else cancels") one layer up, where the labels live.
        //
        // Nothing is resolved here. The key is spelled the way `key-bindings`
        // spells one and handed straight over; see `EditorCommand::GrabKey` for
        // why core deliberately keeps no label table of its own.
        if let Some(f) = self.grab_key.take() {
            return vec![EditorCommand::CallLisp(format!(
                "({f} {})",
                crate::query::lisp_string(&key.token())
            ))];
        }
        if self.prompt.is_some() {
            return self.prompt_key(key);
        }
        // Under a prompt, which may be asking for one of its values, and over
        // everything else: while it is up the keyboard is the transient's.
        if self.transients.open.is_some() {
            return self.transient_key(key);
        }
        // A page's filter, while the keyboard is in it. What it has no use for, like
        // `M-x`, is still the editor's.
        if self.mode == Mode::Normal && self.pending.keys.is_empty() && self.typing_in_scene() {
            if let Some(out) = self.scene_key(key) {
                return out;
            }
        }
        if self.mode == Mode::Dashboard {
            return self.dashboard_key(key);
        }
        if self.mode == Mode::Insert {
            return self.insert_key(key);
        }
        if self.mode == Mode::Terminal {
            return self.terminal_key(key);
        }
        // A prefix held in a session that was then left by other means (the
        // mouse, a hook) must not be typed into whichever one is entered next.
        self.term_held.clear();
        self.normal_key(key)
    }

    // --- Terminal --------------------------------------------------------

    /// In a terminal the shell owns the keyboard, so this is the one mode whose
    /// keymap is consulted *instead of* the Evil grammar rather than before it:
    /// `j` has to type a `j`, and `d` has to type a `d`.
    ///
    /// Three ways an editor binding still fires. The buffer's own modes are
    /// asked first, which is the precedence `normal_key` already gives them:
    /// `"terminal"` is every session there will ever be, `ai-mode` is *this*
    /// one, and the narrower map wins. Then the Terminal keymap, so anything at
    /// all can still be reclaimed by binding it in `"terminal"`. Failing both,
    /// keys a terminal has no use for — the ones carrying Command, plus the two
    /// modified Enters — fall through to the *Normal* keymap, which is what
    /// keeps `M-x`, `C-M-j`, `M-o` and the window splits alive inside a shell.
    ///
    /// Ctrl is deliberately not in that last set. `C-c`, `C-a`, `C-d`, `C-r` and
    /// `C-w` are the shell's, and a `C-c` that stopped here would mean never
    /// being able to interrupt a running program.
    ///
    /// A sequence is honoured only from the session's own maps — its modes and
    /// `"terminal"` — never from Normal. A prefix *waits*, and waiting costs
    /// nothing in a file buffer but the whole keystroke here: with
    /// `(define-key "ai-mode" "C-c d" "dired")` a lone `C-c` is held back from
    /// a program running right now until the next key says whether it was the
    /// start of `C-c d`, and only then released, both keys in order. That is a
    /// price worth paying only where a config asked for it by name, which is
    /// why the `C-c t` every config binds "everywhere" does not reach in here.
    /// A sequence has to start with a modified key: a letter held back would
    /// make typing lag, for a binding that was meant for the frozen view.
    fn terminal_key(&mut self, key: Key) -> Vec<EditorCommand> {
        let mut held = std::mem::take(&mut self.term_held);
        held.push(key);
        let token = held.iter().map(|k| k.token()).collect::<Vec<_>>().join(" ");
        if let Some(action) = self
            .mode_binding(&token)
            .or_else(|| self.keymap_lookup(&token))
        {
            return self.run_action(&action);
        }
        if !matches!(held[0], Key::Char(_))
            && (self.mode_prefix(&token) || self.keymap_prefix(&token))
        {
            self.term_held = held;
            return vec![];
        }
        if held.len() > 1 {
            return held.into_iter().map(EditorCommand::TermKey).collect();
        }
        if key.is_editor_key() {
            if let Some(action) = self.keymap.get(&(Mode::Normal, token)).cloned() {
                return self.run_action(&action);
            }
        }
        vec![EditorCommand::TermKey(key)]
    }

    /// A binding from the buffer's minor modes, then its major mode.
    ///
    /// Minor modes are checked first, and most recently enabled first, which is
    /// the Emacs precedence: a minor mode is something you switched on *for*
    /// this buffer, so it should be able to override the major mode's idea of a
    /// key.
    pub(crate) fn mode_binding(&self, seq: &str) -> Option<String> {
        self.buffer
            .minor_modes
            .iter()
            .rev()
            .chain(std::iter::once(&self.buffer.major_mode))
            .find_map(|m| self.mode_keymap.get(&(m.clone(), seq.to_string())).cloned())
    }

    /// The half of [`mode_binding`](Self::mode_binding) that is the minor modes', which
    /// is the half Insert asks.
    pub(crate) fn minor_binding(&self, seq: &str) -> Option<String> {
        let modes = self.buffer.minor_modes.iter().rev();
        modes.filter_map(|m| self.mode_keymap.get(&(m.clone(), seq.to_string()))).next().cloned()
    }

    /// Whether a minor mode's binding is waiting on more keys after `seq`.
    pub(crate) fn minor_prefix(&self, seq: &str) -> bool {
        let with_space = format!("{seq} ");
        self.mode_keymap.keys().any(|(m, k)| k.starts_with(&with_space) && self.buffer.minor_modes.contains(m))
    }

    /// The keymaps a lookup tries, nearest first.
    ///
    /// One entry for an editing mode. Two for dired, magit and the dashboard,
    /// which *layer over* Normal: their own binding wins, and anything they do
    /// not claim falls through, so `M-x` and the leader key work in a listing
    /// exactly as they do in a file.
    pub(crate) fn keymaps(&self) -> impl Iterator<Item = Mode> {
        std::iter::once(self.mode).chain(self.mode.layers_over_normal().then_some(Mode::Normal))
    }

    pub(crate) fn keymap_lookup(&self, seq: &str) -> Option<String> {
        self.keymaps()
            .find_map(|m| self.keymap.get(&(m, seq.to_string())).cloned())
    }

    /// True when some binding in reach is still waiting on more keys — so a
    /// leader sequence typed in dired waits for the rest of itself rather than
    /// giving up after `SPC`.
    pub(crate) fn keymap_prefix(&self, seq: &str) -> bool {
        let with_space = format!("{seq} ");
        self.keymaps().any(|mode| {
            self.keymap
                .keys()
                .any(|(m, k)| *m == mode && k.starts_with(&with_space))
        })
    }

    /// True when some mode binding is still waiting on more keys.
    pub(crate) fn mode_prefix(&self, seq: &str) -> bool {
        let with_space = format!("{seq} ");
        self.mode_keymap.keys().any(|(m, k)| {
            k.starts_with(&with_space)
                && (*m == self.buffer.major_mode || self.buffer.minor_modes.contains(m))
        })
    }

    // --- dashboard -------------------------------------------------------

    /// Do what a row of the dashboard is for: Enter on it, or a click.
    pub fn dashboard_pick(&mut self, row: usize) -> Vec<EditorCommand> {
        let action = self.dashboard.entries().get(row).map(|i| i.action.clone());
        let Some(action) = action else { return vec![] };
        self.dashboard.selected = row;
        self.run_action(&action)
    }

    fn dashboard_key(&mut self, key: Key) -> Vec<EditorCommand> {
        // Mid-sequence a key belongs to the sequence: the `f` of `SPC f f` is not
        // the "Find file" item, nor the `l` of `C-w l` the one that opens a row.
        if !self.pending.keys.is_empty() {
            return self.normal_key(key);
        }
        // The game in the theme's picture has the plain keys while it is on. The
        // ones with a modifier stay the editor's, as in a terminal, so `M-x` and
        // `C-w` work in the middle of a fight; Escape is the way out of it.
        if self.dashboard.playing() {
            match key {
                Key::Esc => {
                    self.dashboard.stop_playing();
                    self.status.clear();
                    return vec![];
                }
                Key::Char(_) | Key::Enter | Key::Tab | Key::Backspace | Key::Left | Key::Right | Key::Up
                | Key::Down | Key::ShiftLeft | Key::ShiftRight | Key::ShiftUp | Key::ShiftDown => {
                    self.dashboard.press(key);
                    return vec![];
                }
                _ => {}
            }
        }
        // Single-key bindings work here too, so `(define-key "dashboard" ...)`
        // means something. Item hotkeys below win only if nothing is bound.
        if let Some(cmd) = self.keymap.get(&(Mode::Dashboard, key.token())) {
            let action = cmd.clone();
            return self.run_action(&action);
        }
        let n = self.dashboard.len();
        match key {
            Key::Char('j') | Key::Down | Key::Tab if n > 0 => {
                self.dashboard.selected = (self.dashboard.selected + 1) % n;
                vec![]
            }
            Key::Char('k') | Key::Up if n > 0 => {
                self.dashboard.selected = (self.dashboard.selected + n - 1) % n;
                vec![]
            }
            Key::Enter | Key::Char('l') => self.dashboard_pick(self.dashboard.selected),
            // An item hotkey.
            Key::Char(c) if self.dashboard.entries().iter().any(|i| i.key == c) => {
                let action = self
                    .dashboard
                    .entries()
                    .iter()
                    .find(|i| i.key == c)
                    .map(|i| i.action.clone());
                action.map(|a| self.run_action(&a)).unwrap_or_default()
            }
            Key::Esc => vec![EditorCommand::SetMode(Mode::Normal)],
            // `i` puts a coin in. Below the items and the bindings, so a config
            // that already uses the letter keeps it (and has `play-theme`).
            Key::Char('i') if self.dashboard.art.as_ref().is_some_and(|a| a.play_ms.is_some()) => {
                vec![EditorCommand::PlayTheme { on: true, frame: String::new() }]
            }
            // Everything the dashboard does not claim is an ordinary Normal
            // key. Without this the startup screen was a dead end: no `M-x`, no
            // `M-o`, no `M-RET` to split it, because a `Char` arm swallowed
            // every letter and every other key answered with nothing.
            key => self.normal_key(key),
        }
    }
}
