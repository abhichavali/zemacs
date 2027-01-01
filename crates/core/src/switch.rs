//! Which buffer is on screen, and in which window: the list of open buffers and
//! every way to a different one — switching, opening a file, creating, killing,
//! a generated listing — and the two halves of moving between windows, parking
//! the live buffer and its position on one (`sync_window`) and taking up the
//! next one's (`adopt_window`). The windows themselves are `frame.rs`.

use super::*;

impl Editor {
    /// Put a generated buffer on screen with `text`, creating it if this is the
    /// first time and reusing it afterwards — one `*magit*`, not one per
    /// refresh. The mode follows the kind, so the magit keymap comes with it.
    ///
    /// The cursor line is preserved across a refresh where it still exists,
    /// which is what stops the cursor jumping to the top every time you stage
    /// something.
    pub fn show_special(&mut self, kind: BufferKind, text: &str) {
        self.show_named(kind, None, text);
    }

    // --- term-agent: generated buffers that come in more than one -------------

    /// [`Editor::show_special`], addressed by *name* as well as by kind.
    ///
    /// One `*magit*` is the right answer for a rendered view of one repository.
    /// It is the wrong answer for a terminal: a shell, a `claude` session and an
    /// `opencode` session are three live children, and folding them onto one
    /// buffer is what made the second one replace the first. So the match is on
    /// `(kind, given_name)` — `None` keeps the old behaviour exactly, which is
    /// why every existing caller is untouched, and `Some(name)` gives one buffer
    /// per session that `buffer-list` and the switcher find like any other.
    ///
    /// Answers the buffer's id, because the caller running a process needs a
    /// handle to route keystrokes and screen refreshes by.
    pub fn show_named(&mut self, kind: BufferKind, name: Option<&str>, text: &str) -> BufferId {
        let wanted = |b: &Buffer| {
            b.kind == kind && (name.is_none() || b.given_name.as_deref() == name)
        };
        let live = wanted(&self.buffer);
        let line = if live {
            self.buffer.cursor_line_col().0
        } else {
            0
        };
        if !live {
            match self.others.iter().position(wanted) {
                Some(i) => self.switch_buffer(i + 1),
                None => {
                    self.sync_window();
                    self.stack_buffer();
                    // A new, empty buffer starts at the top. `switch_buffer` in
                    // the arm above restores the incoming buffer's own scroll;
                    // this arm had no incoming buffer and so kept the *outgoing*
                    // one's, which is how a terminal opened from line 400 of a
                    // file got a window scrolled 400 lines into a blank grid.
                    // `create_buffer` has always said this; this is the same
                    // line.
                    self.view.show_from(0);
                }
            }
        }
        // Set on every call, not only on creation: `name()` reads it, and a
        // session buffer that lost its name would answer `*terminal*` like all
        // the others and stop being tellable apart in the switcher.
        if let Some(name) = name {
            self.buffer.given_name = Some(name.to_string());
        }
        self.buffer.kind = kind;
        // Regenerated text, so every marker into the old listing names a line
        // that may not even be there any more. Overlays go the same way: dired
        // and magit put their faces back on every refresh anyway — see
        // [`Buffer::adopt`], which is where the rest of that list lives.
        self.adopt_text(text);
        self.buffer.move_to_line_col(line, 0);
        self.mode = kind.mode();
        self.revision += 1;
        // The scroll goes back onto the window too, and not only the buffer and
        // the cursor: the sync at the top of this function parked the *outgoing*
        // buffer's scroll there, and the window is what the renderer draws every
        // pane from.
        self.sync_window();
        self.buffer.id
    }

    // --- end of the term-agent block ------------------------------------------

    /// Show `text` in a read-only buffer called `name`, making it the first time:
    /// something to read that is in no file, as an old version of one is.
    pub fn show_text(&mut self, name: &str, text: &str, language: Option<String>) -> BufferId {
        self.create_buffer(name.to_string());
        self.adopt_text(text);
        self.buffer.read_only = true;
        self.buffer.language = language;
        self.buffer.modified = false;
        self.revision += 1;
        self.sync_window();
        self.buffer.id
    }

    /// The focused frame.
    pub fn frame(&self) -> &frame::Frame {
        &self.frames[self.focus_frame.min(self.frames.len() - 1)]
    }

    pub fn frame_mut(&mut self) -> &mut frame::Frame {
        let i = self.focus_frame.min(self.frames.len() - 1);
        &mut self.frames[i]
    }

    /// Every open buffer, **live one first**.
    ///
    /// That order is not an implementation detail: it is what `(buffer-list)`
    /// and `(buffer-info)` promise, what the switcher's indices are into — index
    /// 0 is the current buffer — and why `switch-to-buffer` can find one by
    /// name. Half a dozen readers used to spell the chain out for themselves;
    /// an invariant this many things depend on is worth exactly one statement.
    ///
    /// `pub` rather than `pub(crate)` because the app wanted the same walk and,
    /// being unable to reach this one, wrote it again — which is how its
    /// `autosave_all` came to visit the live buffer by hand while the revert
    /// sweep used an iterator. The live-first order is a promise made to Lisp;
    /// it should not be re-derived by anyone.
    pub fn buffers(&self) -> impl Iterator<Item = &Buffer> {
        std::iter::once(&self.buffer).chain(self.others.iter())
    }

    pub(crate) fn dashboard_buffer_id(&self) -> BufferId {
        self.buffers()
            .find(|b| b.kind == BufferKind::Dashboard)
            .map(|b| b.id)
            .unwrap_or(0)
    }

    /// Whether any window of any frame is showing the dashboard, as opposed to
    /// a page a config has put over it.
    pub fn dashboard_visible(&self) -> bool {
        // The live buffer first: its window may still name the one before it
        // until `sync_focused_window` has run.
        let shows = |b: &Buffer| b.kind == BufferKind::Dashboard && b.scene.is_none();
        shows(&self.buffer)
            || self
                .frames
                .iter()
                .flat_map(|f| &f.windows)
                .any(|w| self.buffer_by_id(w.buffer).is_some_and(shows))
    }

    /// Whether a key typed now goes to the game in the theme's picture. Not while
    /// a prompt is open over it, nor from another buffer.
    pub fn playing(&self) -> bool {
        self.mode == Mode::Dashboard && self.prompt.is_none() && self.dashboard.playing()
    }

    /// Any buffer by handle — the renderer needs this to draw the *inactive*
    /// windows, whose buffers are not `self.buffer`.
    pub fn buffer_by_id(&self, id: BufferId) -> Option<&Buffer> {
        self.buffers().find(|b| b.id == id)
    }

    /// The same buffer, to write to — what auto-revert and auto-save reach for,
    /// since both act on a buffer that is not the one being typed into.
    ///
    /// Spelled out rather than built on a `buffers_mut`, because that iterator
    /// has exactly this one caller and an iterator with one caller is a worse
    /// abstraction than the chain it hides.
    pub fn buffer_by_id_mut(&mut self, id: BufferId) -> Option<&mut Buffer> {
        std::iter::once(&mut self.buffer)
            .chain(self.others.iter_mut())
            .find(|b| b.id == id)
    }

    /// Park the live cursor and scroll onto the focused window so every window
    /// can be read the same way.
    ///
    /// The focused window's position lives in `buffer.cursor`/`self.scroll`
    /// while it is being edited; the others keep theirs in their own `Window`.
    /// The renderer would otherwise need to special-case the focused pane, so
    /// the app calls this once per frame before drawing.
    pub fn sync_focused_window(&mut self) {
        self.settle_view();
        self.sync_window();
    }

    /// Park the live buffer, cursor and scroll on the focused window. Must run
    /// before anything changes which window is focused — and again after
    /// anything changes which *buffer* is live, since the window is what the
    /// renderer draws every pane from and one still naming the buffer that left
    /// would swap it straight back in on the next focus change.
    pub(crate) fn sync_window(&mut self) {
        let (view, cursor, id) = (self.view, self.buffer.cursor, self.buffer.id);
        let w = self.frame_mut().current_window_mut();
        (w.view, w.cursor, w.buffer) = (view, cursor, id);
    }

    /// Park the live buffer on the stack and make a fresh, empty one live.
    ///
    /// The first half of every route to "a different document is on screen" —
    /// `load`, `create_buffer`, `show_named` — which had three copies of it and
    /// were the three places a forgotten `saved_scroll` or a reused
    /// `next_buffer_id` would show up as one buffer wearing another's identity.
    ///
    /// *Whether* to stack stays with the caller, because that is where the three
    /// genuinely differ: `load` and `create_buffer` reuse a pristine buffer
    /// rather than leaving an untitled husk in the switcher, and a generated
    /// buffer always gets its own.
    pub(crate) fn stack_buffer(&mut self) {
        self.buffer.carets.clear();
        self.buffer.saved_scroll = self.view.scroll;
        let mut fresh = Buffer::from_str("");
        fresh.id = self.next_buffer_id;
        self.next_buffer_id += 1;
        let previous = std::mem::replace(&mut self.buffer, fresh);
        self.others.insert(0, previous);
    }

    /// Tell Lisp that a *different buffer* is now on screen.
    ///
    /// The one report the boundary was missing. Core has always said "this
    /// buffer entered mode X" and never "you are looking at a different
    /// buffer", and the settings a mode claims — wrapping, the text measure,
    /// the tab stop — are **global in the editor**, one of each, so Lisp
    /// resolves them from the last mode it saw *entered*. Without this line,
    /// opening one `.rs` file costs every org and prose buffer its wrapping and
    /// its 80-column measure for the rest of the session, because nothing ever
    /// tells the image that the org buffer came back.
    ///
    /// Queued rather than called, like every other hook: core does not call
    /// Lisp. The name is dispatched through `pending_hooks` behind the same
    /// `fboundp` guard, so an image that never loaded `runtime/modes/modes.lisp`
    /// pays nothing.
    ///
    /// **`buffer-switch-hook` owns re-resolving a mode's claims for a switch;
    /// `%enter-major-mode` owns them for an entry.** The two never fire for the
    /// same event — every route that swaps the live buffer comes through here
    /// and queues no mode hook (`load` and `create_buffer` return the moment
    /// they find the buffer already open), and every route that changes a
    /// buffer's mode queues `X-hook` and swaps nothing. Where a caller does both
    /// — a terminal buffer being shown and given `terminal-mode` in one frame —
    /// the two agree, because each reads the mode from the buffer rather than
    /// remembering one.
    fn announce_buffer_switch(&mut self) {
        self.pending_hooks.push("buffer-switch-hook".into());
    }

    /// Make the focused window's buffer and position the live ones. The
    /// inverse of [`Editor::sync_window`].
    pub(crate) fn adopt_window(&mut self) {
        // Several cursors are the focused window's, and focus is leaving it.
        self.buffer.carets.clear();
        let w = self.frame().current_window().clone();
        if w.buffer != self.buffer.id {
            if let Some(i) = self.others.iter().position(|b| b.id == w.buffer) {
                let incoming = self.others.remove(i);
                let outgoing = std::mem::replace(&mut self.buffer, incoming);
                self.others.insert(0, outgoing);
                // Focus moving between two panes changes the buffer on screen
                // exactly as the switcher does, and one pane on an org file
                // beside another on a `.rs` is the shape that made this bug
                // impossible to miss.
                self.announce_buffer_switch();
            }
        }
        self.buffer.cursor = w.cursor.min(self.buffer.len_chars());
        self.view = w.view;
        // Deliberately *not* clearing highlights: this is a buffer swap, not
        // an edit, and the incoming buffer's spans still describe its own
        // unchanged text. Clearing here is what made a split lose its colours
        // the moment focus moved between panes.  The revision bump below still
        // invalidates any parse that was in flight for the outgoing buffer.
        self.revision += 1;
        self.mode = self.buffer.kind.mode();
    }

    /// The ids behind [`Editor::buffer_names`], in the same order.
    ///
    /// The switcher needs these because [`Editor::switch_buffer`] takes an index
    /// and *reorders the list as it goes* — so an index is only good until the
    /// next switch, which is exactly one keystroke when the switcher previews.
    pub fn buffer_ids(&self) -> Vec<BufferId> {
        self.buffers().map(|b| b.id).collect()
    }

    /// Switch to the buffer with `id`, wherever it has drifted to. A no-op when
    /// it is already live, which is what keeps a preview from churning the
    /// most-recently-used order on every arrow key.
    pub fn switch_buffer_id(&mut self, id: BufferId) {
        if self.buffer.id == id {
            return;
        }
        if let Some(i) = self.others.iter().position(|b| b.id == id) {
            self.switch_buffer(i + 1);
        }
    }

    /// Open buffer names, active first — the candidate list for the switcher.
    pub fn buffer_names(&self) -> Vec<String> {
        self.buffers()
            .map(|b| {
                let mark = if b.modified { " [+]" } else { "" };
                format!("{}{mark}", b.name())
            })
            .collect()
    }

    /// The path of the live buffer, or of the buffer you came here from — the
    /// nearest file to whatever is on screen.
    ///
    /// For a question about *where you are* asked from a generated buffer: the
    /// status buffer has no path, and the repository it should show is the one
    /// holding the file `magit-status` was pressed in, which is the most
    /// recently left buffer. `others` is most-recently-used, so its first path
    /// is that answer. `None` when no buffer has a file behind it, and the
    /// caller falls back to the working directory as it always did.
    pub fn nearest_path(&self) -> Option<PathBuf> {
        self.buffer
            .path
            .clone()
            .or_else(|| self.others.iter().find_map(|b| b.path.clone()))
    }

    /// The switcher's rows: each name, padded to a column, then the mode the
    /// modeline would name for that buffer.
    ///
    /// Separate from [`Editor::buffer_names`] rather than folded into it,
    /// because that list is what Lisp's `buffer-list` answers with — a name
    /// there has to still be a name you can hand back to `switch-to-buffer`.
    /// Here nothing reads the string back: accepting goes by
    /// [`Prompt::ids`](crate::Prompt::ids), so the row is free to be legible.
    pub fn buffer_candidates(&self) -> Vec<String> {
        let names = self.buffer_names();
        let width = names.iter().map(|n| n.chars().count()).max().unwrap_or(0);
        self.buffers()
            .zip(&names)
            .map(|(b, name)| {
                let pad = width - name.chars().count();
                format!("{name}{:pad$}  {}", "", modeline::major_mode_label(b))
            })
            .collect()
    }

    /// Switch to the buffer at `index` in [`Editor::buffer_names`]. Index 0 is
    /// the current buffer, so switching to it is a no-op.
    pub fn switch_buffer(&mut self, index: usize) {
        if index == 0 || index > self.others.len() {
            return;
        }
        self.sync_window();
        self.buffer.carets.clear();
        self.buffer.saved_scroll = self.view.scroll;
        let mut incoming = self.others.remove(index - 1);
        std::mem::swap(&mut self.buffer, &mut incoming);
        self.others.insert(0, incoming);
        self.view.show_from(self.buffer.saved_scroll);
        // Deliberately *not* clearing highlights: this is a buffer swap, not
        // an edit, and the incoming buffer's spans still describe its own
        // unchanged text. Clearing here is what made a split lose its colours
        // the moment focus moved between panes.  The revision bump below still
        // invalidates any parse that was in flight for the outgoing buffer.
        self.revision += 1;
        self.status = format!("switched to {}", self.buffer.name());
        self.mode = self.buffer.kind.mode();
        // The window now shows this buffer — otherwise the next focus change
        // would swap the old one straight back in.
        self.sync_window();
        // The chokepoint: `switch_buffer_id`, `create_buffer`, `show_named` and
        // `load` on an already-open file all reach a different document through
        // here, so this is the one place the report has to be made.
        self.announce_buffer_switch();
    }

    // --- lisp-api: buffers with no file behind them --------------------------
    //
    // `show_special` above makes a *generated* buffer — read-only, one per kind,
    // re-rendered from state. These two make and unmake ordinary ones, which is
    // what a Lisp author needs and what `*scratch*` already is.

    /// See [`EditorCommand::RenameBuffer`](crate::EditorCommand::RenameBuffer).
    pub fn rename_buffer(&mut self, name: String) {
        if name.is_empty() || self.buffer.name() == name {
            return;
        }
        if self.buffer.path.is_some() || self.buffer.kind != BufferKind::Text {
            self.status = format!("{} has the name of what it shows", self.buffer.name());
        } else if self.others.iter().any(|b| b.name() == name) {
            self.status = format!("there is a buffer {name} already");
        } else {
            self.buffer.given_name = Some(name);
        }
    }

    /// Show a buffer called `name`, making it if it is not open yet.
    ///
    /// Idempotent by *name*, which is the contract every caller wants: a
    /// `messages-buffer` command run twice shows one buffer and rewrites it,
    /// rather than stacking a second one nobody can tell from the first. It is
    /// also the contract `switch-to-buffer` and `with-current-buffer` already
    /// match on, so a created buffer is reachable by every route the others are.
    pub fn create_buffer(&mut self, name: String) {
        if self.buffer.name() == name {
            return;
        }
        if let Some(i) = self.others.iter().position(|b| b.name() == name) {
            self.switch_buffer(i + 1);
            return;
        }
        // Stack the outgoing buffer unless it is a throwaway — the same rule
        // `load` follows, so opening a scratchpad from an empty editor does not
        // leave an untitled husk in the switcher.
        self.sync_window();
        if !self.buffer.is_pristine() {
            self.stack_buffer();
        }
        self.buffer.given_name = Some(name);
        self.buffer.kind = BufferKind::Text;
        self.buffer.path = None;
        self.adopt_text("");
        // A scene is about a document too, and this path *reuses* the live
        // buffer when it was pristine — so a page left over from the buffer
        // that was here would be drawn over a scratchpad that has nothing to do
        // with it, and would keep the read-only claim that came with it.
        self.buffer.set_scene(None, false);
        self.buffer.video = None;
        // No hook: `fundamental-mode-hook` firing on every scratchpad would be a
        // surprise, and Lisp that wants one calls `set-major-mode` itself — it
        // is one line, and it is the line that says which mode it meant.
        self.buffer.major_mode = FUNDAMENTAL.into();
        self.buffer.minor_modes.clear();
        self.view.show_from(0);
        self.revision += 1;
        self.mode = Mode::Normal;
        self.sync_window();
    }

    /// Kill the buffer at `index` in [`Editor::buffer_names`]; 0 is the live one.
    ///
    /// The last buffer is refused, as in Emacs: something has to be on screen.
    /// Every window still showing the dead buffer — in *any* frame, not only the
    /// focused one — is moved onto the live buffer, because a `Window.buffer`
    /// naming nothing is a pane the renderer cannot draw.
    pub fn kill_buffer(&mut self, index: usize) {
        if self.others.is_empty() {
            self.status = "cannot kill the last buffer".into();
            return;
        }
        if index > self.others.len() {
            self.status = "no such buffer".into();
            return;
        }
        // A float was opened for what it shows, so it goes with it. A pane has
        // to show something else instead.
        let doomed = if index == 0 { self.buffer.id } else { self.others[index - 1].id };
        self.sync_window();
        let mut closed = false;
        for frame in &mut self.frames {
            let showing = |f: &frame::Float| {
                frame.windows.iter().any(|w| w.id == f.window && w.buffer == doomed)
            };
            let gone: Vec<_> = frame.floats.iter().filter(|f| showing(f)).map(|f| f.window).collect();
            for id in gone {
                closed |= frame.close(id);
            }
        }
        if closed {
            self.adopt_window();
        }
        let index = self.buffers().position(|b| b.id == doomed).unwrap_or(index);
        let gone = if index == 0 {
            // Killing the live one: the most recently visited other takes its
            // place — unless another pane is already showing it. That buffer is
            // usually first, since `M-o` into this pane is what put it there,
            // and taking it left both panes on one buffer and `M-o` apparently
            // doing nothing. Emacs' `other-buffer` skips visible ones for this.
            let frame = self.frame();
            let elsewhere: Vec<BufferId> = frame
                .windows
                .iter()
                .filter(|w| w.id != frame.current)
                .map(|w| w.buffer)
                .collect();
            let i = self.others.iter().position(|b| !elsewhere.contains(&b.id)).unwrap_or(0);
            let incoming = self.others.remove(i);
            let outgoing = std::mem::replace(&mut self.buffer, incoming);
            self.view.show_from(self.buffer.saved_scroll);
            self.mode = self.buffer.kind.mode();
            // Without it the buffer that took over kept the dead one's settings:
            // an org file's wrapping on the Rust file behind it.
            self.announce_buffer_switch();
            outgoing
        } else {
            self.others.remove(index - 1)
        };
        // Every other pane that was showing it gets the same rule: the most
        // recent buffer not already on screen in its frame, the live one only
        // when there is nothing else to show.
        let live = (self.buffer.id, self.buffer.cursor, self.view.scroll);
        let focused = self.focus_frame;
        for (f, frame) in self.frames.iter_mut().enumerate() {
            for i in 0..frame.windows.len() {
                if frame.windows[i].buffer != gone.id {
                    continue;
                }
                let shown: Vec<BufferId> = frame.windows.iter().map(|w| w.buffer).collect();
                let pick = if f == focused && frame.windows[i].id == frame.current {
                    live
                } else {
                    std::iter::once(live)
                        .chain(self.others.iter().map(|b| (b.id, b.cursor, b.saved_scroll)))
                        .find(|(id, ..)| !shown.contains(id))
                        .unwrap_or(live)
                };
                let w = &mut frame.windows[i];
                (w.buffer, w.cursor) = (pick.0, pick.1);
                w.view.show_from(pick.2);
            }
        }
        self.revision += 1;
        self.status = format!("killed {}", gone.name());
    }

    // --- end of the lisp-api block -------------------------------------------

    /// Replace the document wholesale — used by file loading in the app layer.
    pub fn load(&mut self, text: &str, path: Option<PathBuf>, language: Option<String>) {
        // Already open? Switch rather than open a second copy.
        if path.is_some() {
            if self.buffer.path == path {
                self.mode = Mode::Normal;
                return;
            }
            if let Some(i) = self.others.iter().position(|b| b.path == path) {
                self.switch_buffer(i + 1);
                return;
            }
        }
        // Stack the outgoing buffer, unless it is a throwaway.
        if !self.buffer.is_pristine() {
            self.stack_buffer();
        }
        // A new document gets a new history — and note the outgoing buffer took
        // its own undo stack with it, so one `u` here can never restore the
        // file you were looking at a moment ago. Its markers went the same way,
        // and any left are stale by the same argument. See [`Buffer::adopt`].
        self.adopt_text(text);
        self.buffer.path = path;
        self.buffer.language = language;
        // ...and the scene, for the reason `create_buffer` clears it: a
        // pristine buffer is reused rather than stacked, and the page that was
        // on it is about the document that just left.
        self.buffer.set_scene(None, false);
        self.buffer.video = None;
        self.buffer.kind = BufferKind::Text;
        // The major mode follows the file, and its hook fires so `init.lisp`
        // can react — `(defun org-mode-hook () ...)` is the whole extension
        // point, exactly as in Emacs.
        let major = major_mode_for(self.buffer.language.as_deref());
        // ...and the gutter follows the mode, here as it does in
        // `EditorCommand::SetMajorMode`. It did not, and that was a real bug
        // with a confusing shape: `set-no-gutter-modes` decides for the buffers
        // that exist *when it runs*, and `SetMajorMode` decides for a mode set by
        // hand — but a file opened from the prompt reaches its mode through this
        // function and through neither of those, so it kept whatever flag the
        // reused buffer happened to carry. The symptom was org files showing
        // line numbers the shipped config switches off, and `M-x org-mode` on the
        // same buffer then fixing it, which reads as anything but a missing line.
        //
        // Computed before the field writes because it borrows `self`.
        let gutter = self.gutter_for_mode(&major);
        self.buffer.major_mode = major.clone();
        self.buffer.mode_process.clear();
        self.buffer.line_numbers = Some(gutter);
        self.buffer.minor_modes.clear();
        self.pending_hooks.push(format!("{major}-hook"));
        self.revision += 1;
        self.view.show_from(0);
        self.mode = Mode::Normal;
        self.sync_window();
    }

    /// Whether a buffer in major mode `name` should show a gutter.
    ///
    /// The whole of the policy, and it is a *list of modes* rather than a flag
    /// per buffer because that is the shape the question actually has: nobody
    /// decides gutters buffer by buffer, they decide "not in prose". Lisp owns
    /// the list; this only applies it.
    pub fn gutter_for_mode(&self, name: &str) -> bool {
        !self.no_gutter_modes.iter().any(|m| m == name)
    }

    /// [`Buffer::adopt`], and then the sweep it arms.
    ///
    /// The three callers — `show_named` regenerating a listing, `create_buffer`
    /// emptying a scratchpad, `load` taking a file's text — are all *replacing a
    /// document*, which drops every overlay on it at once. Only `create_buffer`
    /// goes through [`Editor::apply`], so two of the three would never reach the
    /// drain at the end of it and a reverted page's bitmaps would sit there
    /// until something unrelated dropped an overlay somewhere else.
    ///
    /// One method rather than the same two lines three times, for the reason
    /// `apply`'s own drain gives: remembering which callers let go of an overlay
    /// is exactly the mistake that leaves this kind of hole, and a fourth caller
    /// arriving later cannot forget what it never has to remember.
    pub(crate) fn adopt_text(&mut self, text: &str) {
        self.buffer.adopt(text);
        if self.buffer.overlays.take_dropped() {
            self.prune_images();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showing_the_dashboard_from_a_file_shows_the_dashboard() {
        let mut ed = Editor::default();
        ed.apply(EditorCommand::CreateBuffer("*notes*".into()));
        assert!(!ed.dashboard_visible() && ed.mode == Mode::Normal);
        ed.apply(EditorCommand::ShowDashboard);
        assert_eq!(ed.buffer.kind, BufferKind::Dashboard);
        assert!(ed.dashboard_visible() && ed.mode == Mode::Dashboard);
        // ...and the file is still open, where it was.
        assert!(ed.buffers().any(|b| b.name() == "*notes*"));
    }

    /// Highlights belong to the buffer, not to the editor. A split showing two
    /// files draws both, and moving focus between panes must not cost either of
    /// them its colours — which is what a single editor-wide span list did.
    #[test]
    fn highlights_survive_a_buffer_switch() {
        let mut ed = Editor::new();
        ed.load("fn main() {}", None, Some("rust".into()));
        let first = ed.buffer.id;
        ed.buffer.highlights = vec![Span {
            start: 0,
            end: 2,
            kind: HlKind::Keyword,
        }];

        // Park it behind another buffer, colour that one too...
        ed.apply(EditorCommand::SwitchBuffer(1));
        assert_ne!(ed.buffer.id, first, "a different buffer is live");
        ed.buffer.highlights = vec![Span {
            start: 0,
            end: 1,
            kind: HlKind::String,
        }];
        let second = ed.buffer.id;

        // ...and the parked one still has its own.
        let parked = ed
            .others
            .iter()
            .find(|b| b.id == first)
            .expect("the first buffer is parked, not gone");
        assert_eq!(parked.highlights.len(), 1);
        assert_eq!(parked.highlights[0].kind, HlKind::Keyword);

        // Coming back keeps them, and does not inherit the other buffer's.
        let back = ed.buffer_names().iter().position(|n| n.contains("untitled"));
        let _ = back;
        ed.apply(EditorCommand::SwitchBuffer(1));
        assert_eq!(ed.buffer.id, first);
        assert_eq!(ed.buffer.highlights[0].kind, HlKind::Keyword);
        assert_ne!(ed.buffer.id, second);
    }

    /// Opening a file applies the no-gutter list, like every other route to a
    /// major mode.
    ///
    /// The bug this pins had a shape worth remembering: the list was applied
    /// when it was *set* (to the buffers that existed then) and when a mode was
    /// set *by hand*, and a file opened from the prompt goes through neither —
    /// so it inherited whatever flag the reused buffer carried. Every org file
    /// opened normally showed the numbers the shipped config switches off, and
    /// `M-x org-mode` on that same buffer then took them away, which reads as a
    /// mystery rather than as a missing line.
    ///
    /// Asserted in both directions on one editor, because "org has no gutter" is
    /// only interesting beside "rust still does" — a fix that switched the
    /// gutter off everywhere would pass half of this.
    #[test]
    fn opening_a_file_takes_the_gutter_from_its_mode() {
        let mut ed = Editor::new();
        ed.apply(EditorCommand::SetNoGutterModes("org-mode text-mode".into()));

        ed.load("fn main() {}", None, Some("rust".into()));
        assert_eq!(ed.buffer.line_numbers, Some(true), "rust keeps its gutter");

        ed.load("* Heading", None, Some("org".into()));
        assert_eq!(ed.buffer.line_numbers, Some(false), "org is on the list");

        // ...and back, so the flag tracks the mode rather than latching on the
        // first file that set it.
        ed.load("fn main() {}", None, Some("rust".into()));
        assert_eq!(ed.buffer.line_numbers, Some(true), "the flag follows the mode");
    }

    /// ...but a buffer whose *text* was replaced has no business keeping spans
    /// that described the old text.
    #[test]
    fn regenerated_text_drops_its_highlights() {
        let mut ed = Editor::new();
        ed.load("fn main() {}", None, Some("rust".into()));
        ed.buffer.highlights = vec![Span {
            start: 0,
            end: 2,
            kind: HlKind::Keyword,
        }];
        ed.load("something else entirely", None, None);
        assert!(ed.buffer.highlights.is_empty());

        ed.buffer.highlights = vec![Span {
            start: 0,
            end: 2,
            kind: HlKind::Keyword,
        }];
        ed.show_special(BufferKind::Dired, "a listing");
        assert!(ed.buffer.highlights.is_empty());
    }

    /// Help shows one topic after another in one buffer, named after each.
    #[test]
    fn a_created_buffer_can_be_renamed_but_not_to_a_name_that_is_taken() {
        let mut ed = Editor::new();
        ed.apply(EditorCommand::CreateBuffer("*one*".into()));
        ed.apply(EditorCommand::InsertText("words".into()));
        ed.apply(EditorCommand::CreateBuffer("*two*".into()));
        ed.apply(EditorCommand::RenameBuffer("*one*".into()));
        assert_eq!(ed.buffer.name(), "*two*");
        ed.apply(EditorCommand::RenameBuffer("*three*".into()));
        assert_eq!(ed.buffer.name(), "*three*");
        // It is the same buffer, and the old name is nobody's.
        ed.apply(EditorCommand::CreateBuffer("*two*".into()));
        assert_eq!(ed.buffer.text.to_string(), "");
        // A file is called what it is called.
        ed.load("text", Some("/tmp/a-file.txt".into()), None);
        ed.apply(EditorCommand::RenameBuffer("*four*".into()));
        assert_eq!(ed.buffer.name(), "a-file.txt");
    }

    /// A buffer with no file behind it, which is what `*Messages*` and every
    /// other generated-by-Lisp listing needs.
    #[test]
    fn a_created_buffer_is_named_addressable_and_idempotent() {
        let mut ed = Editor::new();
        ed.apply(EditorCommand::CreateBuffer("*notes*".into()));
        assert_eq!(ed.buffer.name(), "*notes*");
        assert!(ed.buffer.path.is_none());
        // An ordinary text buffer, not a generated one: Lisp owns it, so it has
        // to be writable.
        assert!(!ed.buffer.kind.is_generated());
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        ed.apply(EditorCommand::InsertText("hello".into()));
        assert_eq!(ed.buffer.text.to_string(), "hello");

        // Twice is once: a command that fills a buffer must not stack a second
        // copy nobody can tell from the first.
        ed.apply(EditorCommand::CreateBuffer("*notes*".into()));
        assert_eq!(ed.buffer.text.to_string(), "hello");
        assert_eq!(
            ed.buffer_names().iter().filter(|n| n.starts_with("*notes*")).count(),
            1
        );
        // ...and it is reachable by name from somewhere else, which is what
        // `switch-to-buffer` and `with-current-buffer` match on.
        ed.apply(EditorCommand::CreateBuffer("*other*".into()));
        assert_eq!(ed.buffer.name(), "*other*");
        ed.apply(EditorCommand::CreateBuffer("*notes*".into()));
        assert_eq!(ed.buffer.name(), "*notes*");

        // The language is settable, so a created buffer can be coloured — the
        // difference between this and a scratchpad written to disk first.
        ed.apply(EditorCommand::SetLanguage(Some("lisp".into())));
        assert_eq!(ed.buffer.language.as_deref(), Some("lisp"));
        ed.apply(EditorCommand::SetLanguage(None));
        assert!(ed.buffer.language.is_none());
    }

    #[test]
    fn a_buffer_uncovered_by_a_kill_starts_afresh() {
        let mut ed = Editor::new();
        ed.apply(EditorCommand::CreateBuffer("*a*".into()));
        ed.apply(EditorCommand::CreateBuffer("*b*".into()));
        ed.apply(EditorCommand::SplitWindow(frame::Split::Columns));
        for frame in &mut ed.frames {
            for w in &mut frame.windows {
                w.view.scroll_row = 3; // part-way down a wrapped line of *b*
            }
        }
        ed.view.scroll_row = 3;
        ed.pending_hooks.clear();
        ed.apply(EditorCommand::KillBuffer(0));
        assert_eq!(ed.pending_hooks, ["buffer-switch-hook"], "Lisp is told, so its mode's settings follow");
        assert!(ed.frames.iter().flat_map(|f| &f.windows).all(|w| w.view.scroll_row == 0));
        // Killing one that is not on screen changes nothing on it.
        ed.apply(EditorCommand::CreateBuffer("*c*".into()));
        ed.pending_hooks.clear();
        ed.apply(EditorCommand::KillBuffer(ed.others.len()));
        assert!(ed.pending_hooks.is_empty());
    }

    #[test]
    fn killing_a_buffer_never_leaves_a_window_pointing_at_it() {
        let mut ed = Editor::new();
        ed.apply(EditorCommand::CreateBuffer("*a*".into()));
        ed.apply(EditorCommand::SplitWindow(frame::Split::Columns));
        ed.apply(EditorCommand::CreateBuffer("*b*".into()));
        let doomed = ed.buffer.id;
        // Both panes are showing *b*: one because it is focused, and the other
        // because the split copied the buffer that was there.
        ed.apply(EditorCommand::KillBuffer(0));
        assert_ne!(ed.buffer.id, doomed);
        for frame in &ed.frames {
            for w in &frame.windows {
                assert!(ed.buffer_by_id(w.buffer).is_some());
                assert_ne!(w.buffer, doomed);
            }
        }

        // By index, too — 0 is the live one, anything else is a position in
        // `buffer-names`.
        let named: Vec<String> = ed.buffer_names();
        let at = named.iter().position(|n| n == "*a*").expect("*a* is open");
        ed.apply(EditorCommand::KillBuffer(at));
        assert!(!ed.buffer_names().iter().any(|n| n == "*a*"));

        // The last one is refused: something has to be on screen.
        while !ed.others.is_empty() {
            ed.apply(EditorCommand::KillBuffer(0));
        }
        let last = ed.buffer.id;
        ed.apply(EditorCommand::KillBuffer(0));
        assert_eq!(ed.buffer.id, last);
        assert_eq!(ed.status, "cannot kill the last buffer");
    }
}
