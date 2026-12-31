//! The prompt line (minibuffer): its keys, history, accepting and cancelling,
//! live previews, and opening each kind of prompt.

use super::*;
use super::ex::expand_tilde;

impl Editor {
    // --- prompt line -----------------------------------------------------

    pub(super) fn prompt_key(&mut self, key: Key) -> Vec<EditorCommand> {
        // ⌘⏎ answers a prompt of Lisp's with `*prompt-meta*` true, for a caller
        // that has two things to do with the answer.
        if key == Key::MetaEnter {
            let lisp = matches!(self.prompt.as_ref().map(|p| p.kind), Some(PromptKind::Lisp { .. }));
            let mut cmds = if lisp { self.prompt_key(Key::Enter) } else { vec![] };
            for cmd in &mut cmds {
                if let EditorCommand::CallLisp(src) = cmd {
                    *src = format!("(let ((*prompt-meta* t)) {src})");
                }
            }
            return cmds;
        }
        // Read before the prompt is borrowed, and only for the one key that
        // wants it: a `String` clone per keystroke would be a copy of the
        // clipboard on every letter typed into a prompt.
        let paste = matches!(key, Key::Ctrl('y') | Key::Meta('v')).then(|| self.register.replace('\n', " "));
        // Before the borrow below, because walking the history reads a field of
        // the editor the prompt does not own. `M-p`/`M-n` rather than the arrows
        // for the reason Emacs uses them: up and down already move the
        // selection, and a completing prompt needs both gestures at once.
        //
        // A prompt with no list to move through has nothing for up and down to
        // do, so there they walk the history too, as a shell's do.
        let listing = self.prompt.as_ref().is_some_and(|p| p.completes());
        match key {
            Key::Meta('p') => return self.walk_history(1),
            Key::Meta('n') => return self.walk_history(-1),
            Key::Up if !listing => return self.walk_history(1),
            Key::Down if !listing => return self.walk_history(-1),
            _ => {}
        }
        let Some(p) = self.prompt.as_mut() else {
            return vec![];
        };
        match key {
            Key::Esc | Key::Ctrl('g') => return self.cancel_prompt(),
            Key::Backspace => {
                if p.text.is_empty() {
                    return self.cancel_prompt();
                }
                let at = p.cursor();
                if at > 0 {
                    p.delete_to_cursor(at - 1);
                }
            }
            // `M-<bs>`, the one thing a path prompt needs that a plain backspace
            // cannot do: separators first, then the word itself, so `~/src/doc`
            // goes to `~/src/` and then to `~/` rather than a character a press.
            // Empty cancels, exactly as `<bs>` does — a delete key at an empty
            // prompt means "I did not want this prompt".
            Key::MetaBackspace => {
                if p.text.is_empty() {
                    return self.cancel_prompt();
                }
                p.delete_to_cursor(p.word_from_cursor(-1));
            }
            Key::Char(c) => p.insert(c.encode_utf8(&mut [0; 4])),
            // Moving within what you typed: the arrows, Emacs' `C-b`/`C-f` and
            // `C-a`/`C-e` (there are no Home and End keys to read), and `⌥←`/`⌥→`
            // by word. The cursor moves; the candidates do not change.
            Key::Left | Key::Ctrl('b') => p.move_to(p.cursor().saturating_sub(1)),
            Key::Right | Key::Ctrl('f') => p.move_to(p.cursor() + 1),
            Key::Ctrl('a') => p.move_to(0),
            Key::Ctrl('e') => p.back = 0,
            Key::MetaLeft => p.move_to(p.word_from_cursor(-1)),
            Key::MetaRight => p.move_to(p.word_from_cursor(1)),
            // Paste. The unnamed register *is* the system clipboard here (see
            // `Editor::register`), so this is `C-v` as well without knowing it —
            // which is the point: a URL to clone, a path to open, a pattern to
            // search for all arrive from somewhere else, and retyping one was
            // the only way to get it into a prompt.
            //
            // A prompt is one line, so a linewise register's newlines are
            // dropped rather than truncating at the first: pasting three yanked
            // lines into `:` should give you all three words, not the first one
            // and a silent loss.
            //
            // `M-v` is ⌘V, and it was missing: `C-y` alone meant the one paste
            // key every other Mac text field answers to did nothing here, which
            // reads as "you cannot paste into a prompt" — and the first thing
            // anyone needs to paste into one is an API key.
            Key::Ctrl('y') | Key::Meta('v') => p.insert(paste.unwrap_or_default().trim_end()),
            // `C-j`/`C-k` alongside `C-n`/`C-p`: both spellings are muscle
            // memory depending on which completion UI you came from.
            Key::Ctrl('n') | Key::Ctrl('j') | Key::Down | Key::ShiftDown => p.next(),
            Key::Ctrl('p') | Key::Ctrl('k') | Key::Up | Key::ShiftUp => p.prev(),
            Key::Tab => p.complete(),
            Key::Enter => return self.accept_prompt(),
            _ => return vec![],
        }
        self.preview()
    }

    /// Move the prompt's highlight to `row` of its matches, as the arrows would:
    /// the wheel, and the click that is about to accept it.
    pub fn point_at_candidate(&mut self, row: usize) -> Vec<EditorCommand> {
        let Some(p) = self.prompt.as_mut() else { return vec![] };
        if row == p.selected || p.matches.is_empty() {
            return vec![];
        }
        p.select(row);
        self.preview()
    }

    /// The keys of a sequence typed so far, spelled as a keymap spells them.
    pub fn typed_keys(&self) -> String {
        self.pending.keys.join(" ")
    }

    /// File an accepted answer under its prompt's kind, for `M-p` to find.
    ///
    /// A repeat moves to the front rather than being appended, which is what
    /// keeps the ring useful: the half-dozen commands anyone actually runs
    /// would otherwise push everything else out within a session, and `M-p M-p`
    /// would walk through the same name three times.
    fn remember_answer(&mut self, p: &crate::minibuffer::Prompt) {
        let entry = p.submitted();
        if entry.is_empty() {
            return;
        }
        self.prompt_history
            .retain(|(k, e)| *k != p.kind || *e != entry);
        self.prompt_history.push((p.kind, entry));
        if self.prompt_history.len() > crate::HISTORY_LIMIT {
            self.prompt_history.remove(0);
        }
    }

    /// The answers given to prompts of `kind`, newest first.
    fn history_for(&self, kind: PromptKind) -> Vec<&str> {
        self.prompt_history
            .iter()
            .rev()
            .filter(|(k, _)| *k == kind)
            .map(|(_, e)| e.as_str())
            .collect()
    }

    /// `M-p`/`M-n`: walk this kind's history, `by` entries back or forward.
    ///
    /// Position `0` is what you had typed, kept in `stash`, so walking forward
    /// off the end gives back the filter you were narrowing with instead of
    /// stranding you on the oldest thing you ever ran.
    fn walk_history(&mut self, by: isize) -> Vec<EditorCommand> {
        let Some(kind) = self.prompt.as_ref().map(|p| p.kind) else {
            return vec![];
        };
        let past: Vec<String> = self.history_for(kind).iter().map(|s| s.to_string()).collect();
        let Some(p) = self.prompt.as_mut() else {
            return vec![];
        };
        if past.is_empty() {
            return vec![];
        }
        if p.history == 0 {
            p.stash = p.text.clone();
        }
        let want = (p.history as isize + by).clamp(0, past.len() as isize) as usize;
        if want == p.history {
            return vec![];
        }
        p.history = want;
        let entry = match want {
            0 => p.stash.clone(),
            n => past[n - 1].clone(),
        };
        p.recall(entry);
        self.preview()
    }

    /// Enter: what the prompt was asking for decides what happens.
    fn accept_prompt(&mut self) -> Vec<EditorCommand> {
        let Some(p) = self.prompt.take() else {
            return vec![];
        };
        self.remember_answer(&p);
        match p.kind {
            PromptKind::Ex => {
                // `":` holds it, and only the line you *typed* — a `:g` that
                // runs `:d` a hundred times must not leave `d` there.
                self.vim.last_ex = p.text.clone();
                self.ex_command(&p.text)
            }
            PromptKind::Search => {
                // An empty pattern reuses the last one, as vim does: a stray
                // `/` RET must not throw away what `n` was following.
                let origin = p.origin.unwrap_or(self.buffer.cursor);
                if !p.text.is_empty() {
                    self.last_search = p.text;
                }
                self.hits_hidden = false;
                // From the origin, not from the cursor — the incremental
                // preview has already moved the cursor onto the match, and
                // searching from *there* would land on the one after it.
                //
                // `?` searches backwards, which it used to only *repeat*: the
                // jump itself went forwards, so the first hit of a `?` was the
                // one in front of you.
                let (from, forward) = match self.search_backward {
                    true => (origin, false),
                    false => (origin + 1, true),
                };
                let Some(op) = self.vim.search_op.take() else {
                    return self.search_from(from, forward);
                };
                // `d/foo`. The preview has been dragging the cursor around, so
                // the operator is measured from where the search *began* — put
                // point back there before anything reads it.
                self.apply(EditorCommand::MoveTo(origin));
                let pat = self.last_search.clone();
                match self.search_pos(&pat, from, forward) {
                    Some(at) => self.resolve(
                        Some(op),
                        Motion {
                            target: at,
                            span: Span::Exclusive,
                        },
                    ),
                    None => vec![EditorCommand::Message(format!("pattern not found: {pat}"))],
                }
            }
            PromptKind::Command => {
                // `submitted` and not `value`: the image pads a docstring and a
                // key onto the row — see `%annotated-command` in
                // `runtime/modes/which-key.lisp` — and only the first word is
                // the command. That is what lets the annotation be plain
                // readable text rather than a Lisp block comment smuggled onto
                // the line to keep the whole candidate callable, and it puts an
                // annotated `project-find-file` back in front of the `project-`
                // arm in `run_action` instead of past it.
                let name = p.submitted();
                if name.is_empty() {
                    vec![]
                } else {
                    // Through `run_action`, the same path a keybinding takes:
                    // a built-in verb if it names one, otherwise a Lisp call.
                    // Sending `(name)` straight to the image would mean `M-x
                    // new-frame` looked up a Lisp function that does not exist.
                    self.run_action(&name)
                }
            }
            PromptKind::File => {
                let path = p.value();
                if path.is_empty() {
                    vec![]
                } else {
                    vec![EditorCommand::OpenFile(PathBuf::from(expand_tilde(&path)))]
                }
            }
            PromptKind::Buffer => {
                self.restore_buffer_order(&p);
                self.candidate_target(&p)
            }
            PromptKind::Line => self.candidate_target(&p),
            // A project file, or a project root — which opens as a directory,
            // and a directory is dired. One prompt, both gestures.
            PromptKind::ProjectFile => match p.current() {
                Some(path) => vec![EditorCommand::OpenFile(path.into())],
                None => vec![],
            },
            // `path:line:text`, ripgrep's own format. Opening the file is the
            // app's job, and so is the jump — core cannot know how long the
            // file will be until it has been read.
            PromptKind::Grep => match p.current() {
                Some(hit) => vec![EditorCommand::OpenAt(hit.to_string())],
                None => vec![],
            },
            // lisp-api: the one kind whose destination is not fixed here. The
            // answer goes back to the image as a call, which is the *only* way
            // core can reach Lisp — and it is a continuation rather than a
            // return value because the Lisp thread must never sit waiting on the
            // user. See `docs/threading.org`.
            //
            // `value()`, so a highlighted candidate wins over the raw text and a
            // `completing-read` with nothing matching still answers what was
            // typed — Emacs' `require-match nil`, which is the useful default.
            PromptKind::Lisp { id, .. } => vec![EditorCommand::CallLisp(format!(
                "(%prompt-reply {id} {})",
                crate::query::lisp_string(&p.value())
            ))],
            // Anything that is not `yes` is no. Emacs' `yes-or-no-p` rejects
            // and re-asks instead, which is the one behaviour worth *not*
            // copying: the answer to a question guarding a discarded rebase
            // should never be one keystroke away from being retyped.
            PromptKind::Confirm => match self.pending_confirm.take() {
                Some(cmd) if p.text.trim().eq_ignore_ascii_case("yes") => vec![*cmd],
                Some(_) => vec![EditorCommand::Message("cancelled".into())],
                // Nothing parked: the prompt outlived its command, which can
                // only happen if something else cleared the slot. Doing nothing
                // is the safe half of that.
                None => vec![],
            },
        }
    }

    /// lisp-api: drop the prompt without an answer — Escape, `C-g`, or
    /// backspacing past the start of an empty one.
    ///
    /// A previewing prompt has been dragging the cursor around, so it goes back
    /// where it started rather than being left wherever the last candidate was.
    /// A *Lisp* prompt has to be told as well: its continuation is parked in a
    /// table in the image, and a cancel that said nothing would leave the
    /// closure there forever and the caller waiting for a call that never comes.
    /// `NIL` is the answer, which is what `(when answer ...)` in a handler reads
    /// as "the user backed out".
    fn cancel_prompt(&mut self) -> Vec<EditorCommand> {
        let Some(p) = self.prompt.take() else {
            return vec![];
        };
        // Escape on a confirmation is "no". Dropped here rather than left for
        // the next `confirm` to overwrite, because a parked command that
        // outlives its question is a discarded rebase waiting for an unrelated
        // Enter. The `d` of an abandoned `d/` goes for the same reason.
        self.pending_confirm = None;
        self.vim.search_op = None;
        // Back to the buffer you were in *before* the cursor, because the
        // cursor offset means nothing until the right document is live again.
        // Now rather than as a command, so the order can be put back after it.
        if let Some(id) = p.origin_buffer {
            self.switch_buffer_id(id);
            self.restore_buffer_order(&p);
        }
        let mut out: Vec<EditorCommand> = p.origin.map(EditorCommand::MoveTo).into_iter().collect();
        if let PromptKind::Lisp { id, .. } = p.kind {
            out.push(EditorCommand::CallLisp(format!("(%prompt-reply {id} nil)")));
        }
        out
    }

    /// Put the buffer list back the way the switcher found it. The preview
    /// *visits* every buffer the highlight passes over, and each visit is a
    /// switch that moved it to the front — so scrolling down the list and
    /// back out again reshuffled the most-recently-used order it was showing.
    fn restore_buffer_order(&mut self, p: &Prompt) {
        let order = p.origin_buffer.into_iter().chain(p.ids.iter().copied());
        let rank = |id| order.clone().position(|x| x == id).unwrap_or(usize::MAX);
        self.others.sort_by_key(|b| rank(b.id));
    }

    /// Move the cursor to the highlighted line while the prompt is still open —
    /// consult's preview, so narrowing shows you where you would land.
    fn preview(&mut self) -> Vec<EditorCommand> {
        let Some(p) = self.prompt.as_ref() else {
            return vec![];
        };
        if !p.kind.previews() {
            return vec![];
        }
        // Incremental search: there is no candidate list to highlight, so what
        // the cursor follows is the match itself, recomputed on every
        // keystroke. Falling back to the origin rather than staying put is
        // deliberate — a pattern that has stopped matching should look like it
        // has, and typing one more character then un-typing it must be a
        // round trip.
        if p.kind == PromptKind::Search {
            let origin = p.origin.unwrap_or(self.buffer.cursor);
            let pat = p.text.clone();
            let (from, forward) = match self.search_backward {
                true => (origin, false),
                false => (origin + 1, true),
            };
            let at = (!pat.is_empty())
                .then(|| self.search_pos(&pat, from, forward))
                .flatten();
            return vec![EditorCommand::MoveTo(at.unwrap_or(origin))];
        }
        self.candidate_target(p)
    }

    /// Where the highlighted candidate takes you: the buffer it names, or the
    /// line it is.
    ///
    /// One function because `preview` and `accept_prompt` have to agree about
    /// it — the whole promise of a preview is that Enter lands where you are
    /// already looking, and two copies of "which candidate is that, and what
    /// does it mean" is two chances for them not to.
    fn candidate_target(&self, p: &Prompt) -> Vec<EditorCommand> {
        let Some(&i) = p.matches.get(p.selected) else {
            return vec![];
        };
        match p.kind {
            // By id and never by index: switching *reorders* the editor's list,
            // so the position this candidate had when the prompt opened stopped
            // being true the first time the preview moved. Nothing else in the
            // prompt changes — the candidate list is not rebuilt, so the names
            // stay where they are underneath.
            PromptKind::Buffer => match p.ids.get(i) {
                Some(&id) => vec![EditorCommand::SwitchBufferId(id)],
                None => vec![],
            },
            // The image asked to be told, so tell it — the *text* of the
            // candidate, which is the only thing Lisp gave core in the first
            // place. What previewing one means is decided there.
            //
            // Deliberately not `p.text`: the preview follows the highlight,
            // not what has been typed, which is what makes holding `C-n` walk
            // a theme list the way it walks the buffer list.
            PromptKind::Lisp { id, .. } => match p.items.get(i) {
                Some(item) => vec![EditorCommand::CallLisp(format!(
                    "(%prompt-preview {id} {})",
                    crate::query::lisp_string(item)
                ))],
                None => vec![],
            },
            // Items are one per line, in order, so the item index *is* the line
            // number — no parsing back out of the rendered text.
            _ => vec![EditorCommand::MoveTo(self.buffer.first_non_blank(i))],
        }
    }

    /// Ask a yes-or-no question, and run `on_yes` if the answer is `yes`.
    ///
    /// The caller is whoever is about to do something that can lose work, and it
    /// parks the *already-guarded* form of its own action — see
    /// [`EditorCommand::Confirmed`] for why that is a wrapper rather than a flag.
    ///
    /// Not part of [`Editor::open_prompt`]: that builds a prompt from its kind
    /// alone, and this one needs both a question and a command that only the
    /// caller knows.
    pub fn confirm(&mut self, question: &str, on_yes: EditorCommand) {
        self.pending_confirm = Some(Box::new(on_yes));
        self.prompt = Some(Prompt::new(
            PromptKind::Confirm,
            &format!("{question} (yes or no) "),
            Vec::new(),
        ));
    }

    /// Open one of the completing prompts.
    pub fn open_prompt(&mut self, kind: PromptKind) {
        // The same key is opening it for the lead.
        if self.extra() {
            return;
        }
        let (label, items) = match kind {
            PromptKind::Command => {
                // Built-in verbs are commands too — `M-x new-frame` should work
                // without anyone having defined it in Lisp. They come first
                // because core resolves them first.
                let mut items: Vec<String> =
                    BUILTIN_COMMANDS.iter().map(|s| s.to_string()).collect();
                let extra: Vec<String> = self
                    .commands
                    .iter()
                    .filter(|c| !items.contains(c))
                    .cloned()
                    .collect();
                items.extend(extra);
                ("M-x ", items)
            }
            PromptKind::Buffer => ("Buffer: ", self.buffer_candidates()),
            // The app fills these in as the path is typed; core does no IO.
            PromptKind::File => ("Find file: ", Vec::new()),
            // Likewise, but from ripgrep rather than from a directory read.
            PromptKind::Grep => ("Search project: ", Vec::new()),
            PromptKind::ProjectFile => ("Project file: ", Vec::new()),
            PromptKind::Ex => (":", Vec::new()),
            PromptKind::Search => ("/", Vec::new()),
            // One item per line, in order, so `matches[selected]` is the line
            // number itself. The number is in the text purely to read.
            PromptKind::Line => {
                let n = self.buffer.last_line() + 1;
                let width = n.to_string().len();
                let items = (0..n)
                    .map(|l| {
                        let text = self
                            .buffer
                            .slice_string(self.buffer.line_start(l), self.buffer.line_end(l));
                        format!("{:>width$}  {}", l + 1, text.trim_end())
                    })
                    .collect();
                ("Line: ", items)
            }
            // lisp-api: not opened here. Its label comes from Lisp and its
            // candidates arrive afterwards, so it is a command
            // (`ReadFromMinibuffer`) rather than a kind this function can build.
            // Reaching this arm means `(open-prompt "...")` was handed a kind
            // only `read-string` can make, which the shim refuses by name.
            PromptKind::Lisp { .. } => ("", Vec::new()),
            // Likewise: its label is the question, and there is no question
            // without the command it guards. `Editor::confirm` is the door.
            PromptKind::Confirm => ("", Vec::new()),
        };
        let mut prompt = Prompt::new(kind, label, items);
        prompt.origin = kind.previews().then_some(self.buffer.cursor);
        // What has been chosen here before, newest first. It is what `M-p`
        // walks *and* an input to the ranking — see `Prompt::recent` — so it is
        // handed over on the way in rather than looked up per keystroke.
        //
        // Not for the switcher. Its list arrives already most-recently-used —
        // that is what `others` *is* — and a buffer reached through
        // `find-file`, `:e` or a pane's focus never passes through this prompt,
        // so ranking by what the prompt was answered with before put a buffer
        // picked here last week above the one you left a second ago.
        if kind != PromptKind::Buffer {
            prompt.recent = self
                .history_for(kind)
                .into_iter()
                .map(str::to_string)
                .collect();
        }
        // The switcher previews by *showing* the highlighted buffer, so it needs
        // stable handles for the candidates and one for the way back. Captured
        // here, with the list, because this is the only moment the two are known
        // to correspond — switching reorders them.
        if kind == PromptKind::Buffer {
            prompt.ids = self.buffer_ids();
            prompt.origin_buffer = Some(self.buffer.id);
            // The live buffer goes to the back. It is the one already on screen,
            // so offering it first makes the switcher's default answer "stay
            // here" — a keystroke that does nothing. Emacs' `C-x b` has always
            // defaulted to the *other* buffer, and the rest of the list is
            // already most-recently-used, so rotating by one puts the buffer you
            // came from under the cursor and leaves the order otherwise intact.
            //
            // Both lists, together, or the ids stop naming the rows.
            if !prompt.items.is_empty() {
                prompt.items.rotate_left(1);
                prompt.ids.rotate_left(1);
            }
        }
        // The width of the number and the two spaces after it, matching the
        // `format!` above. Told to the prompt rather than re-derived from a
        // row, so the one place that decides the layout is the one that wrote
        // it — see `Prompt::prefix`. Before the filter, which skips it.
        if kind == PromptKind::Line {
            prompt.prefix = self.buffer.len_lines().to_string().len() + 2;
        }
        prompt.refilter();
        self.prompt = Some(prompt);
    }
}
