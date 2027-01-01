//! [`Editor::apply`], where a command is carried out: one match, an arm for each
//! [`EditorCommand`], and the only writer of the document. One match in one file
//! on purpose — what every command owes (the refusal of a read-only buffer, the
//! redo stack, the sweep for bitmaps, the cursor back on screen) is said once,
//! around it. An arm that needs more than a few lines calls a method in the file
//! about its subject.

use super::*;
use crate::theme::clamp3;

impl Editor {
    /// The one and only document mutator.
    pub fn apply(&mut self, cmd: EditorCommand) {
        // Before the read-only refusal below and before every early return in
        // the match: a command that was *refused* still put a message on the
        // status line, and a command that did nothing at all costs one frame
        // rather than a wrong one. See [`Editor::generation`].
        self.touch();
        if let EditorCommand::Overlay(edit) = cmd {
            return self.apply_overlay(edit);
        }
        self.settle_view();
        // Generated buffers are views, not documents: *dashboard* and *magit*
        // are re-rendered from state, so an edit would be silently discarded on
        // the next refresh and `:w` would write a screenshot of a status list.
        // Refuse the edit and say so, rather than letting it look like it took.
        //
        // ...and a buffer a *mode* has frozen is refused by the same line, which
        // is the whole of `SetReadOnly` reaching the keyboard: there is one
        // place the document is mutated, so there is one place to guard.
        if self.buffer.read_only() != ReadOnly::No && cmd.mutates_document() {
            self.status = format!("{} is read-only", self.buffer.name());
            return;
        }
        // One copy, of three numbers, so that no path to the background setting has
        // to remember that a face may be mixed from it.
        self.theme.set_ground(self.settings.background);
        let (before, from) = (self.revision, self.buffer.cursor);
        // Undo/redo move the revision too, but must not wipe the stack they feed.
        let history = matches!(cmd, EditorCommand::Undo | EditorCommand::Redo);
        match cmd {
            // Once for all the cursors a key was typed at, so `u` is once too.
            EditorCommand::Checkpoint => {
                let saved = self.fan.as_mut().map(|f| std::mem::replace(&mut f.saved, true));
                if saved != Some(true) {
                    Self::checkpoint_buffer(&mut self.buffer);
                }
            }
            EditorCommand::InsertChar(c) => self.edit(|b| b.insert_char(c)),
            EditorCommand::InsertText(s) => self.edit(|b| b.insert_text(&s)),
            EditorCommand::InsertNewline => self.edit(|b| b.insert_char('\n')),
            EditorCommand::DeleteBackward => self.edit(Buffer::delete_backward),
            EditorCommand::DeleteForward => self.edit(Buffer::delete_forward),
            EditorCommand::DeleteRange(a, b) => self.edit(|buf| buf.delete_range(a, b)),
            EditorCommand::InsertAt(at, text) => self.edit(|buf| buf.insert_at(at, &text)),
            EditorCommand::Yank {
                start,
                end,
                linewise,
            } => {
                self.register = self.buffer.slice_string(start, end).into();
                self.register_linewise = linewise;
                self.register_revision += 1; // clipboard
                let n = self.register.chars().count();
                self.status = format!("yanked {n} chars");
            }
            EditorCommand::SetRegister { text, linewise } => {
                let n = text.chars().count();
                self.register = text.into();
                self.register_linewise = linewise;
                self.share_register();
                self.register_revision += 1; // clipboard
                self.status = format!("yanked {n} chars");
            }
            EditorCommand::Paste { after } => self.paste(after),
            // Arrows are the same motion `j`/`k` are, so they follow the same
            // rows: which key you reached for must not change what a wrapped
            // paragraph does.
            EditorCommand::MoveCursor(d @ (Direction::Up | Direction::Down))
                if self.visual_lines() =>
            {
                self.buffer.cursor = self.visual_target(d == Direction::Down, 1, self.cursor_vcol());
            }
            EditorCommand::MoveCursor(d) => self.buffer.move_cursor(d),
            EditorCommand::MoveTo(i) => self.buffer.cursor = i.min(self.buffer.len_chars()),
            EditorCommand::Cursors(what) => self.set_cursors(what),
            EditorCommand::ReplaceBefore { len, text } => self.replace_before(len, text),
            EditorCommand::ScrollLines(d) => self.scroll_lines(d),
            EditorCommand::ScrollPixels(d) => self.scroll_pixels(d),
            EditorCommand::ScrollTo(line, part) => self.scroll_to(line, part),
            EditorCommand::Undo => self.undo(),
            EditorCommand::Redo => self.redo(),

            EditorCommand::SetMode(m) => self.set_mode(m),
            // The buffer, and not only its mode: `g h` over a file used to leave
            // the file on screen with the dashboard's keys on it.
            EditorCommand::ShowDashboard => {
                self.switch_buffer_id(self.dashboard_buffer_id());
                self.mode = Mode::Dashboard;
                self.dashboard.selected = 0;
            }
            EditorCommand::SetModelineNote(note) => self.modeline_note = note,
            EditorCommand::Message(m) => {
                // The status line shows one message; the log keeps the rest.
                // Without it a burst — a config load, a command that reports
                // twice — is indistinguishable from its last line, and there is
                // nothing to look at afterwards. This is what `*Messages*` is.
                //
                // The empty one is how Esc and a cancelled ace *clear* the echo
                // area, which is not something that happened — so it takes the
                // status line down without leaving a blank row in the log.
                if !m.is_empty() {
                    if self.messages.len() == MESSAGE_LIMIT {
                        self.messages.remove(0);
                    }
                    self.messages.push(m.clone());
                }
                self.status = m;
            }
            EditorCommand::Status(m) => self.status = m,
            EditorCommand::Quit => self.should_quit = true,

            EditorCommand::Set { name, value } => {
                if let Err(e) = settings::set(&mut self.settings, &name, &value) {
                    self.status = e;
                }
            }
            // Not checked for existence here: core does no IO, so a path that
            // is not a font is the renderer's to refuse — and it refuses by
            // keeping the face it already has, which is the only failure mode
            // that leaves an editor you can still read.
            EditorCommand::SetFontPath(role, p) => match role {
                crate::look::FontRole::Body => self.settings.font_path = p,
                crate::look::FontRole::Prose => self.settings.prose_path = p,
                crate::look::FontRole::Ui => self.settings.ui_path = p,
            },
            EditorCommand::SetBackground(c) => self.settings.background = clamp3(c),
            EditorCommand::SetForeground(c) => {
                self.settings.foreground = clamp3(c);
                self.theme.set(HlKind::Default, c);
            }
            EditorCommand::SetSyntaxColor(name, rgb) => match HlKind::from_name(&name) {
                Some(k) => self.theme.set(k, rgb),
                None => self.status = format!("unknown syntax face: {name}"),
            },
            // The same complaint, word for word, as the colour setter's: a
            // misspelled face is one mistake, and which of the two primitives
            // happened to catch it is not the reader's problem.
            EditorCommand::SetFaceStyle(name, bold, italic) => match HlKind::from_name(&name) {
                Some(k) => self.theme.set_style(k, FaceStyle { bold, italic }),
                None => self.status = format!("unknown syntax face: {name}"),
            },
            // The pane's own background and foreground are *settings*, not
            // faces, and are deliberately left alone: a theme sets both on its
            // first two lines, and clearing them here would flash the previous
            // ground for the length of one `load'.
            EditorCommand::ResetFaces => self.theme.reset(),
            EditorCommand::SetLineNumbers(on) => self.settings.line_numbers = on,
            // Space-separated, because an opener is a token like `:` or `{` or
            // `do` and none of them contains a space. One string is what the
            // write envelope carries; splitting it here is what keeps this off
            // the list of things that needed a C primitive.
            EditorCommand::SetIndentOpeners(s) => {
                self.settings.indent_openers =
                    s.split_whitespace().map(str::to_string).collect();
            }
            // Not clamped at the low end past zero, which is the "off" value:
            // a measure of one or two columns is silly rather than dangerous,
            // and the renderer never lets the inset exceed the pane anyway.
            // Both, and the pair is the whole fix for a split losing its
            // centring — see [`Buffer::text_width`]. The editor-wide value is
            // the baseline for a buffer no mode has spoken for; the stamp is
            // what makes the pane beside a terminal keep its own measure.
            EditorCommand::SetTextWidth(n) => {
                let n = n.min(1000);
                self.settings.text_width = n;
                self.buffer.text_width = Some(n);
            }
            EditorCommand::SetLineOverflow(name) => match LineOverflow::from_name(&name) {
                Some(o) => {
                    self.settings.line_overflow = o;
                    self.buffer.line_overflow = Some(o);
                }
                None => self.status = format!("unknown line overflow: {name}"),
            },
            EditorCommand::ClearCommands => self.commands.clear(),
            EditorCommand::RegisterCommand(name) => {
                if !self.commands.contains(&name) {
                    self.commands.push(name);
                }
            }
            EditorCommand::SwitchBuffer(i) => self.switch_buffer(i),
            EditorCommand::SwitchBufferId(id) => self.switch_buffer_id(id),
            EditorCommand::SetMajorMode(name) => {
                // A film is its mode's. Here and not in `video-mode-exit-hook',
                // which runs in whichever buffer is live by the time it does.
                if self.buffer.major_mode != name {
                    self.buffer.video = None;
                    // What it said on the modeline was true of its pages.
                    self.buffer.facts.clear();
                    self.buffer.mode_process.clear();
                }
                self.buffer.major_mode = name.clone();
                self.buffer.line_numbers = Some(self.gutter_for_mode(&name));
                self.pending_hooks.push(format!("{name}-hook"));
                // For a file put in another mode. A page that a command has just made
                // is in the one it is for, and saying so is over what it has to say.
                if self.buffer.path.is_some() {
                    self.status = format!("major mode: {name}");
                }
            }
            // Set the policy, then re-decide for every buffer that already
            // exists — a config reload must not leave the buffers you opened
            // before it obeying the old list.
            EditorCommand::SetNoGutterModes(modes) => {
                self.no_gutter_modes = modes
                    .split_whitespace()
                    .map(|s| s.to_ascii_lowercase())
                    .collect();
                let decide = |m: &str| !self.no_gutter_modes.iter().any(|x| x == m);
                self.buffer.line_numbers = Some(decide(&self.buffer.major_mode));
                for b in &mut self.others {
                    b.line_numbers = Some(!self.no_gutter_modes.iter().any(|x| *x == b.major_mode));
                }
            }
            EditorCommand::SetMinorMode(name, on) => {
                self.buffer.minor_modes.retain(|m| *m != name);
                if on {
                    self.buffer.minor_modes.push(name.clone());
                }
                self.pending_hooks
                    .push(format!("{name}-{}-hook", if on { "on" } else { "off" }));
            }
            EditorCommand::ZoomWindow(by) => {
                let w = self.frame_mut().current_window_mut();
                w.zoom = match by {
                    0 => 100,
                    by => frame::zoom_step(w.zoom, by),
                };
                let at = w.zoom;
                self.status = format!("window zoom {at}%");
            }
            EditorCommand::SplitWindow(dir) => {
                self.sync_window();
                self.status = match self.frame().can_split(dir) {
                    true => format!("split window {}", self.frame_mut().split(dir)),
                    false => "no room for another pane there".into(),
                };
            }
            EditorCommand::OpenFloat => {
                self.sync_window();
                self.frame_mut().open_float();
            }
            EditorCommand::ToggleFloat => {
                self.sync_window();
                let frame = self.frame_mut();
                let id = frame.current;
                match frame.is_floating(id) {
                    true => frame.put_back(id),
                    false => frame.float(id),
                }
            }
            EditorCommand::Tabs(edit) => self.apply_tabs(edit),
            EditorCommand::Arrange(op) => {
                self.sync_window();
                let was = self.frame().current;
                // Cleared by one that worked: a refusal left up beside the move
                // that followed it reads as that move's.
                self.status = self.frame_mut().arrange(op).err().unwrap_or_default().into();
                if self.frame().current != was {
                    self.adopt_window();
                }
            }
            EditorCommand::CloseWindow => {
                self.sync_window();
                if self.frames[self.focus_frame].close_current() {
                    self.adopt_window();
                } else {
                    self.status = "cannot close the last window".into();
                }
            }
            EditorCommand::FocusNextWindow => {
                self.sync_window();
                self.frames[self.focus_frame].focus_next();
                self.adopt_window();
            }
            EditorCommand::FocusWindow(id) => {
                if self.frames[self.focus_frame].window(id).is_some()
                    && self.frames[self.focus_frame].current != id
                {
                    self.sync_window();
                    self.frames[self.focus_frame].focus(id);
                    self.adopt_window();
                }
            }
            EditorCommand::NewFrame => {
                self.sync_window();
                let dashboard = self.dashboard_buffer_id();
                self.frames.push(frame::Frame::new(dashboard));
                self.focus_frame = self.frames.len() - 1;
                self.adopt_window();
            }
            EditorCommand::FocusFrame(i) => {
                if i < self.frames.len() && i != self.focus_frame {
                    self.sync_window();
                    self.focus_frame = i;
                    self.adopt_window();
                }
            }
            EditorCommand::CloseFrame => {
                if self.frames.len() > 1 {
                    self.frames.remove(self.focus_frame);
                    self.focus_frame = self.focus_frame.min(self.frames.len() - 1);
                    self.adopt_window();
                } else {
                    self.should_quit = true;
                }
            }

            EditorCommand::SetDashboardBanner(b) => self.dashboard.banner = b,
            EditorCommand::SetDashboardLogo(id) => self.dashboard.logo = id,
            EditorCommand::SetThemeCharacter { tagline, art } => {
                self.dashboard.set_character(tagline, art)
            }
            EditorCommand::AddThemeFrames { text, first, count } => {
                self.dashboard.take_frames(&text, first, count)
            }
            EditorCommand::PlayTheme { on: true, frame } if frame.is_empty() => {
                // What is not on screen cannot be played, and would have the
                // keyboard all the same.
                self.status = match self.settings.theme_animation && self.dashboard.play() {
                    true => String::new(),
                    false => "this theme has no game to play: try the theme `arcade`".into(),
                }
            }
            EditorCommand::PlayTheme { frame, .. } => self.dashboard.take_turn(&frame),
            // Both of these can strand `selected` past the end of the list —
            // init.lisp rewrites the items several hundred ms after startup,
            // by which time you may already have moved the selection down.
            // A stranded index highlights nothing and activates nothing.
            EditorCommand::ClearDashboardItems => {
                self.dashboard.items.clear();
                self.dashboard.clamp_selection();
            }
            EditorCommand::AddDashboardItem {
                key,
                label,
                action,
                hint,
            } => {
                self.dashboard.items.push(dashboard::Item {
                    key,
                    label,
                    action,
                    hint,
                });
                self.dashboard.clamp_selection();
            }

            EditorCommand::BindKey {
                mode,
                keys,
                command,
            } => {
                let keys = normalize_keys(&keys);
                // A transient reads the keys after its own, and hands the ones
                // it has no row for back to this table. So it hides nothing
                // bound under it, and what is bound under it does not hide it.
                let menu = self.transients.is(&command);
                match Mode::from_name(&mode) {
                    Some(m) => {
                        // Insert is the one map where a whole key stays whole:
                        // a sequence hung off it would make the key *wait*
                        // rather than fire, and `C-c` evaluates while you type
                        // precisely because `(define-key "insert" "C-c" ...)`
                        // says so — while `define-key-everywhere "C-c d"`
                        // lands in this map too, later, meaning nothing here.
                        let menus = &self.transients;
                        if !menu {
                            displace(&mut self.keymap, &m, &keys, m != Mode::Insert, menus);
                        }
                        self.keymap.insert((m, keys), command);
                    }
                    // Not an editing mode, so it names a major or minor mode.
                    // Unknown names are *not* an error: a binding may be made
                    // before the mode it belongs to is ever entered.
                    None => {
                        if !menu {
                            displace(&mut self.mode_keymap, &mode, &keys, true, &self.transients);
                        }
                        self.mode_keymap.insert((mode, keys), command);
                    }
                }
            }
            EditorCommand::Overlay(_) => unreachable!("answered above"),

            // --- lisp-api ----------------------------------------------------
            EditorCommand::CreateBuffer(name) => self.create_buffer(name),
            EditorCommand::RenameBuffer(name) => self.rename_buffer(name),
            EditorCommand::KillBuffer(index) => self.kill_buffer(index),
            EditorCommand::SetLanguage(lang) => {
                self.buffer.language = lang;
                // The app re-highlights off the revision counter, so a language
                // that changed with the text untouched would not be seen until
                // the next keystroke.
                self.buffer.highlights.clear();
                self.revision += 1;
            }
            // The revision is deliberately *not* bumped: nothing about the text
            // changed, and moving it would throw away the highlight spans the
            // syntax thread has already computed for a buffer that is about to
            // be typeset rather than edited.
            EditorCommand::SetReadOnly(on) => self.buffer.read_only = on,
            EditorCommand::SetCodec(codec) => self.buffer.codec = codec,
            EditorCommand::SetModeProcess { buffer, text } => {
                let id = buffer.unwrap_or(self.buffer.id);
                if let Some(b) = self.buffer_by_id_mut(id) {
                    b.mode_process = text;
                }
            }
            EditorCommand::LoadText { buffer, text } => {
                if self.revert_buffer(buffer, &text) {
                    if let Some(b) = self.buffer_by_id_mut(buffer) {
                        b.undo.clear();
                        b.redo.clear();
                        b.modified = false;
                    }
                } else {
                    self.status = format!("no buffer {buffer} to load into");
                }
            }
            // The revision is left alone for the same reason `SetReadOnly`
            // leaves it alone, and it matters more here: a buffer showing a
            // scene is being typeset rather than edited, and bumping the
            // counter would throw away the highlight spans the syntax thread
            // computed for text that has not changed — the very spans a mode
            // built the scene's runs out of. What has to notice a new scene is
            // the *renderer*, and it notices through its frame digest.
            EditorCommand::SetScene(scene) => {
                // The sizes are filled in *before* the scene is installed, so
                // nothing downstream — layout, hit testing, paint — ever sees a
                // figure of no size and has to decide what to do about it.
                let scene = scene.map(|s| self.with_image_sizes(s));
                self.buffer.set_scene(scene, true);
            }
            EditorCommand::SetSceneIn { buffer, scene, top } => {
                let scene = scene.map(|s| self.with_image_sizes(s));
                // A buffer killed while its page was on the way has nobody to
                // tell.
                if let Some(buffer) = self.buffer_by_id_mut(buffer) {
                    buffer.set_scene(scene, !top);
                }
            }
            EditorCommand::BackdropPaint(paint) => {
                use crate::look::Backdrop;
                self.settings.look.backdrop = if paint.is_some() { Backdrop::Paint } else { Backdrop::Plain };
                self.backdrop_paint = paint;
            }
            EditorCommand::Video(on, edit) => self.edit_video(on, edit),
            EditorCommand::SceneScroll(y) => {
                if let Some(scene) = self.buffer.scene.as_mut() {
                    scene.scroll = y.max(0);
                }
            }
            EditorCommand::SceneEdit(edit) => self.edit_scene(edit),
            EditorCommand::SceneTable(id, rows) => {
                // A page that is up has them too: one may go up with the little that is
                // known at once and be given the rest when that has been read.
                let buffers = std::iter::once(&mut self.buffer).chain(self.others.iter_mut());
                buffers.filter_map(|b| b.scene.as_mut()).for_each(|s| s.set_rows(id, &rows));
                self.tables.insert(id, rows);
            }
            EditorCommand::ReadFromMinibuffer {
                id,
                label,
                completing,
                previewing,
            } => {
                let kind = PromptKind::Lisp {
                    id,
                    completing,
                    previewing,
                };
                let mut prompt = Prompt::new(kind, &label, Vec::new());
                // Still nothing for *core* to restore on Escape, even when this
                // one previews: what a Lisp preview disturbed is not a cursor
                // and not a buffer, and the callback puts it back on the NIL.
                prompt.origin = None;
                self.prompt = Some(prompt);
            }
            EditorCommand::PromptItem(text) => {
                if let Some(p) = self.prompt.as_mut() {
                    if matches!(p.kind, PromptKind::Lisp { .. }) {
                        p.push_item(text);
                    }
                }
            }
            // Gated the same way and for the same reason. A trailing newline is
            // how `~{~a~^~%~}` prints an empty list and how a text file ends, so
            // the empty tail it leaves is dropped rather than offered as a
            // candidate with no name.
            EditorCommand::PromptItems(text) => {
                if let Some(p) = self.prompt.as_mut() {
                    if matches!(p.kind, PromptKind::Lisp { .. }) {
                        p.extend_items(text.lines().map(str::to_string));
                    }
                }
            }
            // Not gated: seeding is asked for *by* the code that opened the
            // prompt, one command earlier in the same batch, and the prompt it
            // means may be any kind — `project-open` seeds the app's file
            // picker, which is the case the verb exists for.
            EditorCommand::SetPromptText(text) => {
                if let Some(p) = self.prompt.as_mut() {
                    p.text = text;
                    p.refilter();
                }
            }
            EditorCommand::SetPromptLabel(label) => {
                if let Some(p) = self.prompt.as_mut() {
                    p.label = label;
                }
            }
            EditorCommand::WhichKey(row) => match row {
                Some(r) => self.which_key.push(r),
                None => {
                    self.which_key.clear();
                    self.which_key_page = 0;
                }
            },
            EditorCommand::FileKind { names, kind } => {
                names.iter().for_each(|n| self.file_kinds.set(n, kind.clone()));
            }
            EditorCommand::Transient(edit) => self.transients.edit(edit),
            EditorCommand::Notice(n) => self.notice = n,
            // Only reachable with no app under core, and so no socket to open.
            EditorCommand::Server(_) => self.status = "no server here".into(),
            EditorCommand::ControlReply { .. } => {}
            EditorCommand::Modeline(seg) => match seg {
                Some((right, spec)) => self.modeline.push(right, spec),
                None => self.modeline.clear(),
            },
            // A buffer killed meanwhile has nothing to say and nobody to tell.
            EditorCommand::Fact { buffer, key, fact } => {
                if let Some(buf) = self.buffer_by_id_mut(buffer) {
                    modeline::keep_fact(&mut buf.facts, key, fact);
                }
            }
            // avy. A plain assignment and not a push: there is one next
            // keystroke, so a second `GrabKey` before the first is spent is a
            // change of mind rather than a queue.
            EditorCommand::GrabKey(f) => self.grab_key = f,
            EditorCommand::Completion(edit) => match edit {
                CompletionEdit::Show(None) => self.completion = None,
                CompletionEdit::Show(Some((at, selected))) => {
                    // Kept only if the anchor is the same one: see
                    // [`CompletionEdit::Show`]. Clamped to the document because
                    // the number came out of the image, and an anchor past the
                    // end would be a range `accept` could not replace.
                    let at = at.min(self.buffer.len_chars());
                    let mut c = self
                        .completion
                        .take()
                        .filter(|c| c.at == at)
                        .unwrap_or_default();
                    c.at = at;
                    c.selected = selected.min(c.rows.len().saturating_sub(1));
                    self.completion = Some(c);
                }
                CompletionEdit::Row(row) => {
                    if let Some(c) = self.completion.as_mut() {
                        match row {
                            Some(r) => c.rows.push(r),
                            None => {
                                c.rows.clear();
                                c.selected = 0;
                            }
                        }
                    }
                }
                CompletionEdit::Doc(line) => {
                    if let Some(c) = self.completion.as_mut() {
                        match line {
                            Some(l) => c.doc.push(l),
                            None => c.doc.clear(),
                        }
                        // Stale the moment the text changes, and re-derived by
                        // the app from `doc` — see [`Completion::doc_spans`].
                        c.doc_spans = None;
                    }
                }
            },
            // --- end of the lisp-api block ------------------------------------

            // The app intercepts these; reaching `apply` means nothing is listening.
            EditorCommand::CallLisp(name) => {
                self.status = format!("no Lisp runtime to call {name}")
            }
            EditorCommand::Git(verb) => self.status = format!("no git backend for {verb}"),
            EditorCommand::Dired(verb) => {
                self.status = format!("no filesystem backend for {verb}")
            }
            EditorCommand::Term(verb) => self.status = format!("no terminal backend for {verb}"),
            EditorCommand::Project(verb) => {
                self.status = format!("no project backend for {verb}")
            }
            // Silent, unlike its neighbours: a prompt with no candidates is a
            // prompt you can still type an answer into, which is what a
            // headless core should do with one. Saying "no backend" would put
            // an error over a picker that is working.
            EditorCommand::PromptSource(_) => {}
            EditorCommand::ListFonts => self.status = "no font backend".into(),
            // Headless, there is no pasteboard to read. Same shape as the line
            // above: core answers the request by saying it cannot, rather than
            // leaving the caller waiting for a reply that never comes.
            EditorCommand::ClipboardImage => self.status = "no clipboard here".into(),
            EditorCommand::Restart => self.status = "cannot restart: no app".into(),
            // Only reachable with no app under core — a keystroke aimed at a
            // shell that is not there is nothing, not an error worth reporting
            // on every key.
            EditorCommand::TermKey(_) => {}
            EditorCommand::OpenFile(p) => self.status = format!("cannot open {}", p.display()),
            EditorCommand::OpenAt(hit) => self.status = format!("cannot open {hit}"),
            EditorCommand::SaveFile(_) | EditorCommand::SaveText { .. } => {
                self.status = "cannot save: no file backend".into()
            }
            EditorCommand::RevertBuffer => {
                self.status = "cannot revert: no file backend".into()
            }
            EditorCommand::Confirmed(_) => {
                self.status = "cannot confirm: no file backend".into()
            }
        }
        if self.revision != before && !history {
            self.buffer.redo.clear();
        }
        // An ordinary edit drops overlays too: select the text under a LaTeX
        // preview, delete it, and the overlay that named the bitmap collapses
        // inside `splice` with nobody above it any the wiser. Asked once here,
        // for every command rather than the editing ones, because taking a
        // `bool` is free and remembering which arms edit is exactly the mistake
        // that left this hole. See [`Editor::prune_images`].
        if self.buffer.overlays.take_dropped() {
            self.prune_images();
        }
        let astray = self.by_program && self.cursor_in_markup();
        match astray {
            true => _ = self.unsettled.get_or_insert(from),
            false => self.step_out_of_markup(from),
        }
        self.clamp_cursor();
        // The view follows the lead, who may not be the one whose turn it is. Nor
        // does it follow a program to a line that is not drawn.
        if self.fan.is_none() && !astray {
            self.ensure_cursor_visible();
        }
    }
}

/// Emacs' rule for a binding that conflicts with one already in the same map:
/// the later definition wins, whole. Binding `c` whole where `c c` exists
/// removes the family, because the whole key is what was asked for. Binding
/// `c c` where `c` is bound whole removes `c` when `prefix_too` — the lookup
/// resolves an exact binding before it asks whether the sequence is a prefix,
/// so `c c` could otherwise never be typed, and a config that copied
/// `(define-key "magit" "c" "magit-commit")` from an old `init.lisp` had every
/// `c <letter>` the runtime later bound silently dead. Same map only: across
/// maps a mode-local prefix outranks a global exact binding, and that rule
/// lives in the lookup.
fn displace<K: Eq + std::hash::Hash>(
    map: &mut HashMap<(K, String), String>,
    owner: &K,
    keys: &str,
    prefix_too: bool,
    menus: &Transients,
) {
    let under = format!("{keys} ");
    map.retain(|(m, bound), command| {
        m != owner
            || menus.is(command)
            || !(bound.starts_with(&under)
                || (prefix_too && keys.starts_with(&format!("{bound} "))))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{feed, fresh};

    #[test]
    fn a_status_is_shown_but_not_logged() {
        let mut ed = fresh("");
        let logged = ed.messages.len();
        ed.apply(EditorCommand::Status("12 tokens".into()));
        assert_eq!(ed.status, "12 tokens");
        assert_eq!(ed.messages.len(), logged);
    }

    #[test]
    fn insert_mode_types_text() {
        let mut ed = fresh("");
        feed(&mut ed, &[Key::Char('i'), Key::Char('h'), Key::Char('i')]);
        assert_eq!(ed.mode, Mode::Insert);
        assert_eq!(ed.buffer.text.to_string(), "hi");
    }
}
