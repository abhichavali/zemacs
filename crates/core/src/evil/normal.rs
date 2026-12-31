//! Normal and Visual mode: counts, a pending operator, text-object and
//! literal prefixes, and `builtin` — the table of every key sequence the
//! grammar answers itself when no keymap claims it.

use super::*;
use super::motion::class;

impl Editor {
    // --- Normal / Visual --------------------------------------------------

    pub(super) fn normal_key(&mut self, key: Key) -> Vec<EditorCommand> {
        // 1. Literal-argument keys consume the next keystroke whole.
        if let Some(find) = self.pending.find.take() {
            let n = self.pending.count();
            let op = self.pending.op.take();
            self.pending.clear();
            let Key::Char(target) = key else {
                return vec![];
            };
            // Remembered before it is resolved, so `;` repeats a find that
            // found nothing this time and might next time.
            self.vim.last_find = Some((find, target));
            return match self.find_char(find, target, n) {
                Some(m) => self.resolve(op, m),
                None => vec![EditorCommand::Message(format!("not found: {target}"))],
            };
        }
        if self.pending.replace {
            let visual = self.mode.is_visual();
            self.pending.clear();
            let Key::Char(c) = key else { return vec![] };
            // Over a selection, `r` replaces every character in it — keeping
            // the newlines, because replacing those would fuse the lines the
            // selection spans into one.
            if visual {
                let Some((start, end)) = self.selection() else {
                    return vec![EditorCommand::SetMode(Mode::Normal)];
                };
                let out: String = self
                    .buffer
                    .slice_string(start, end)
                    .chars()
                    .map(|ch| if ch == '\n' { '\n' } else { c })
                    .collect();
                return vec![
                    EditorCommand::SetMode(Mode::Normal),
                    EditorCommand::Checkpoint,
                    EditorCommand::DeleteRange(start, end),
                    EditorCommand::MoveTo(start),
                    EditorCommand::InsertText(out),
                    EditorCommand::MoveTo(start),
                ];
            }
            let at = self.buffer.cursor;
            let (line, _) = self.buffer.cursor_line_col();
            // Nothing under the cursor on a blank line or an empty buffer —
            // vim does nothing, and deleting here would eat the newline and
            // pull the following line up.
            if at >= self.buffer.line_end(line) {
                return vec![];
            }
            return vec![
                EditorCommand::Checkpoint,
                EditorCommand::DeleteRange(at, at + 1),
                EditorCommand::InsertChar(c),
                EditorCommand::MoveTo(at),
            ];
        }
        if let Some(kind) = self.pending.object.take() {
            let n = self.pending.count();
            let op = self.pending.op.take();
            self.pending.clear();
            let Key::Char(obj) = key else { return vec![] };
            let Some((start, end, linewise)) = self.text_object(kind, obj, n) else {
                return vec![];
            };
            // With an operator, apply it. Without one — which means visual mode,
            // since `iw` alone in Normal mode is `i` — the object *becomes* the
            // selection, which is how `vi(` then `d` works.
            return match op {
                Some(op) => self.operate(op, start, end, linewise),
                None => {
                    self.visual_anchor = Some(start);
                    vec![EditorCommand::MoveTo(end.saturating_sub(1).max(start))]
                }
            };
        }
        if let Some(kind) = self.pending.literal.take() {
            return self.literal_key(kind, key);
        }

        // 2. Esc always unwinds, and so does `C-g` — unless a keymap has
        // claimed it and there is nothing half-typed to unwind. The shipped
        // config binds `C-g` to `search-project`, and with this test missing
        // that binding was dead in every Normal-mode buffer: the grammar
        // answered the key before step 4 could look it up.
        let idle = self.pending.keys.is_empty()
            && self.pending.op.is_none()
            && self.pending.count.is_none()
            && !self.mode.is_visual();
        let claimed = key == Key::Ctrl('g')
            && idle
            && (self.mode_binding("C-g").is_some() || self.keymap_lookup("C-g").is_some());
        if key == Key::Esc || (key == Key::Ctrl('g') && !claimed) {
            let was_visual = matches!(self.mode, Mode::Visual | Mode::VisualLine);
            self.pending.clear();
            // A register named for a verb that never came must not attach
            // itself to whatever you do next.
            self.vim.pending = None;
            // ...and the echo area is unwound too, which is `C-g` in Emacs and
            // is what makes a report *dismissable*: `:!` answers in the status
            // line now, and a line that only leaves when something else
            // happens to write there is a line you learn to ignore.
            let mut cmds = vec![EditorCommand::Message(String::new())];
            if was_visual {
                cmds.push(EditorCommand::SetMode(Mode::Normal));
            }
            // The search's hits last of all: an Esc that had something else to
            // unwind leaves them up.
            self.hits_hidden |= idle;
            return cmds;
        }

        // 3. Counts, before any key lands in the sequence. A digit that a keymap
        // has claimed is its command when it comes first, which is how `2` in
        // magit shows two levels: there `12j` is out of reach, `52j` is not, and
        // with a selection up digits count as they do anywhere else.
        if let Key::Char(c @ '0'..='9') = key {
            let digit = c.to_string();
            let bound = idle && (self.mode_binding(&digit).is_some() || self.keymap_lookup(&digit).is_some());
            if !bound && (c != '0' || self.pending.count.is_some()) {
                let d = c.to_digit(10).unwrap() as usize;
                // Capped, not wrapping: holding a digit at key-repeat rate
                // overflows a usize in well under a second, and dev builds
                // have overflow checks on.
                let count = self.pending.count.unwrap_or(0).saturating_mul(10) + d;
                self.pending.count = Some(count.min(1_000_000));
                return vec![];
            }
        }

        // 4. User keymap wins over the built-in grammar.
        self.pending.keys.push(key.token());
        let seq = self.pending.keys.join(" ");
        // A binding made for this buffer's major or minor modes wins over the
        // same key bound globally — `(define-key "org-mode" "<tab>" ...)` only
        // applies in org buffers.
        if let Some(cmd) = self.mode_binding(&seq) {
            self.pending.clear();
            self.transients.typed = seq;
            return self.run_action(&cmd);
        }
        // A mode-local *prefix* outranks a global exact binding, for exactly the
        // reason a mode-local binding does: `C-c` is bound everywhere to
        // `eval-dwim`, and a Lisp buffer wants the whole `C-c C-e` family under
        // it. Without this the global binding fires first and the sequence can
        // never be typed at all.
        let mode_prefix = self.mode_prefix(&seq);
        if !mode_prefix {
            if let Some(cmd) = self.keymap_lookup(&seq) {
                // Same namespace as a dashboard action: a built-in verb if it names
                // one, otherwise a Lisp call. Without this, binding a key to
                // `find-file` would reach the Lisp primitive of that name, which
                // wants a path argument and has no way to prompt for one.
                let action = cmd.clone();
                self.pending.clear();
                self.transients.typed = seq;
                return self.run_action(&action);
            }
        }
        if mode_prefix || self.keymap_prefix(&seq) {
            // A longer binding may still match — and this is the one moment
            // Lisp cannot see for itself, so which-key is told about it. The
            // `fboundp` guard means a config that never loaded which-key gets
            // silence rather than an undefined-function report per prefix key.
            // `which-key-pressed` and not `which-key`: the call lands later, and
            // by then `gg` may be done; it draws only if `seq` is still pending.
            return vec![EditorCommand::CallLisp(format!(
                "(when (fboundp 'which-key-pressed) (which-key-pressed {seq:?}))"
            ))];
        }

        let cmds = self.builtin(&seq, key);
        // `builtin` returns None only to ask for more keys.
        match cmds {
            Some(cmds) => {
                self.pending.clear();
                self.without_insert(cmds)
            }
            None => vec![],
        }
    }

    /// Drop a request to enter Insert in a buffer that refuses edits.
    ///
    /// The grammar now runs in dired, magit and the dashboard, which is what
    /// makes their motions and operators work — but `i` there would park you in
    /// a mode where every keystroke is refused by `apply`, with the modeline
    /// claiming INSERT. The text is re-rendered from state and an edit could
    /// never survive anyway, so the honest answer is to say so and stay put.
    ///
    /// A buffer a mode has *frozen* is the same refusal for a different reason,
    /// and says so differently: `*magit*` is not a file, while a frozen `.org`
    /// very much is — it is being rendered instead of edited, which is
    /// something you can turn off, so the message names that rather than
    /// denying the file exists.
    fn without_insert(&mut self, cmds: Vec<EditorCommand>) -> Vec<EditorCommand> {
        let why = self.buffer.read_only();
        if why == crate::ReadOnly::No
            || !cmds
                .iter()
                .any(|c| matches!(c, EditorCommand::SetMode(Mode::Insert)))
        {
            return cmds;
        }
        let name = self.buffer.name();
        vec![EditorCommand::Message(match why {
            crate::ReadOnly::Claimed => format!("{name} is read-only"),
            _ => format!("{name} is not a file"),
        })]
    }

    /// The built-in grammar. `None` means "incomplete, wait for more keys".
    fn builtin(&mut self, seq: &str, key: Key) -> Option<Vec<EditorCommand>> {
        let n = self.pending.count();
        let op = self.pending.op;
        // Every visual mode, block included — an explicit list here silently
        // turned `d` in block mode into a pending operator instead.
        let visual = self.mode.is_visual();

        // A run of `j`/`k` remembers the column it started from; anything else
        // is a new horizontal position and forgets it.
        //
        // The *unit* follows the motion: a visual run holds a cell column,
        // because "the same place on the row below" is a grid position once one
        // buffer line can be several rows. One field rather than two, since any
        // key that is not `j`/`k` clears it — a run cannot straddle the two, and
        // the only way to change which unit is in force is to resize the window
        // mid-run, which costs one keystroke of drift.
        let col_now = match self.visual_lines() {
            true => self.cursor_vcol(),
            false => self.buffer.cursor_line_col().1,
        };
        if matches!(seq, "j" | "k" | "<down>" | "<up>" | "S-<down>" | "S-<up>") {
            self.desired_col.get_or_insert(col_now);
        } else {
            self.desired_col = None;
        }

        // `⌘⌫` kills a word backwards wherever you are, so it does the same
        // thing in Normal mode as in Insert rather than being dead in half the
        // editor. Before the motions, which have no claim on it.
        if seq == "M-<bs>" {
            self.pending.clear();
            return Some(self.delete_word_backward());
        }

        // `cw` is `ce`, and `cW` is `cE`. vim's one deliberate irregularity in
        // the operator grammar, and the reason it is there: changing a word
        // should not swallow the space after it, or every `cw` is followed by
        // typing the space back in. Only on a non-blank — on whitespace `cw`
        // really is `dw`, because then the "word" is the run of spaces.
        let seq = match (op, seq) {
            (Some(Op::Change), "w" | "W")
                if self.buffer.char_at(self.buffer.cursor).map(class) != Some(0) =>
            {
                if seq == "w" {
                    "e"
                } else {
                    "E"
                }
            }
            _ => seq,
        };

        // Motions first: they compose with a pending operator.
        if let Some(m) = self.motion(seq, n) {
            // A *jump* files where you were, so `C-o` can bring you back and
            // `` `` `` can bounce off it. vim's list — the motions that leave
            // the neighbourhood — and not every motion: a list of every `j` you
            // pressed is a list nobody can walk.
            if op.is_none() && JUMPS.contains(&seq) {
                self.push_jump();
            }
            self.hits_hidden &= !matches!(seq, "n" | "N");
            return Some(self.resolve(op, m));
        }

        // Prefixes that need another key.
        if matches!(seq, "g" | "Z" | "z" | "[" | "]" | "C-w") {
            return None;
        }
        if matches!(seq, "f" | "F" | "t" | "T") {
            // Clear only the key sequence: `count` and `op` have to survive the
            // literal target key so `d2fx` still works.
            self.pending.find = seq.chars().next();
            self.pending.keys.clear();
            return None;
        }
        // The other keys whose argument is the next keystroke rather than a
        // motion: a register, a mark, a macro. Same rule as `f` and for the
        // same reason — ``d`a`` and `"a2dd` both have to survive the letter in
        // the middle, so only the key sequence is cleared.
        //
        // Before the operator-abort below, which is what would otherwise eat
        // the `` ` `` of ``d`a`` as "not a motion, give up" — but *after* the
        // key that doubles a pending operator, or `gqq` starts recording a
        // macro named `q` instead of wrapping the line.
        let doubles = op.is_some_and(|o| seq.len() == 1 && seq.starts_with(o.double()));
        if !doubles && matches!(seq, "\"" | "m" | "`" | "'" | "q" | "@") {
            self.pending.literal = seq.chars().next();
            self.pending.keys.clear();
            return None;
        }

        // `i` and `a` start a text object wherever one can go: after an
        // operator (`ciw`) or in visual mode (`vi(`). Everywhere else they are
        // still the keys that enter Insert, which is why this is not simply an
        // arm in the match below — in Normal mode with nothing pending, `i` has
        // no object reading at all.
        //
        // Before the operator-abort, which would otherwise eat the `i` of `ciw`
        // as "not a motion, give up".
        if (op.is_some() || visual) && matches!(seq, "i" | "a") {
            self.pending.object = seq.chars().next();
            self.pending.keys.clear();
            return None;
        }

        // `d/foo` — a search is a motion, so the operator has to *wait* for the
        // pattern rather than being thrown away by the abort below when `/`
        // turns out not to be one. Here rather than in the match, because the
        // abort stands between the two.
        if matches!(seq, "/" | "?") {
            self.vim.search_op = op;
            if op.is_none() {
                // Filed before the prompt opens: the incremental preview drags
                // the cursor from the very next keystroke, and there is no
                // later moment that still knows where you were standing.
                self.push_jump();
            }
            self.open_prompt(PromptKind::Search);
            self.search_backward = seq == "?";
            self.pending.clear();
            return Some(vec![]);
        }

        // Doubled operator = linewise over `count` lines: dd, yy, cc.
        if let Some(op) = op {
            if seq.len() == 1 && seq.starts_with(op.double()) {
                let (line, _) = self.buffer.cursor_line_col();
                let last = (line + n - 1).min(self.buffer.last_line());
                let m = Motion {
                    target: self.buffer.line_start(last),
                    span: Span::Linewise,
                };
                return Some(self.resolve(Some(op), m));
            }
            // Any other key aborts the operator.
            self.pending.op = None;
            return Some(vec![]);
        }

        let cursor = self.buffer.cursor;
        let (line, _) = self.buffer.cursor_line_col();
        let cmds = match seq {
            // --- operators ---
            "d" | "c" | "y" | ">" | "<" | "g u" | "g U" | "g ~" | "g q" | "g w" | "g c" if !visual => {
                self.pending.op = Some(match seq {
                    "d" => Op::Delete,
                    "c" => Op::Change,
                    "y" => Op::Yank,
                    ">" => Op::Shift(true),
                    "<" => Op::Shift(false),
                    "g u" => Op::Case(Case::Lower),
                    "g U" => Op::Case(Case::Upper),
                    "g q" => Op::Format(false),
                    "g w" => Op::Format(true),
                    "g c" => Op::Comment,
                    _ => Op::Case(Case::Toggle),
                });
                self.pending.keys.clear(); // `count` survives: `2dw` == `d2w`
                return None;
            }
            // In visual mode the operator applies to the selection immediately.
            "d" | "x" | "<delete>" if visual => self.op_selection(Op::Delete),
            "c" | "s" if visual => self.op_selection(Op::Change),
            "y" if visual => self.op_selection(Op::Yank),
            ">" if visual => self.op_selection(Op::Shift(true)),
            "<" if visual => self.op_selection(Op::Shift(false)),
            // In visual mode these are single keys, not `g`-prefixed: `u`
            // lowercases the selection where in Normal mode it undoes.
            "u" | "g u" if visual => self.op_selection(Op::Case(Case::Lower)),
            "U" | "g U" if visual => self.op_selection(Op::Case(Case::Upper)),
            "~" | "g ~" if visual => self.op_selection(Op::Case(Case::Toggle)),
            "g q" | "g w" if visual => self.op_selection(Op::Format(seq == "g w")),
            "g c" if visual => self.op_selection(Op::Comment),
            "M-/" => self.run_action("comment-line"),
            // `I` and `A` over a block are the column edit everybody reaches
            // `C-v` for; over any other selection they mean what they mean in
            // Normal mode, which is where they fall through to.
            "I" | "A" if self.mode == Mode::VisualBlock => self.block_insert(seq == "A"),

            // `~` on its own: flip the character under the cursor and step over
            // it, which is the one edit vim spells without an operator at all.
            "~" => {
                let end = (cursor + n).min(self.buffer.line_end(line));
                let mut cmds = self.operate(Op::Case(Case::Toggle), cursor, end, false);
                cmds.push(EditorCommand::MoveTo(end.min(
                    self.buffer.line_end(line).saturating_sub(1).max(cursor),
                )));
                cmds
            }

            // --- entering insert ---
            // `SetMode` comes first in every one of these: in Normal mode the
            // cursor is clamped to the last character of the line, and `a`/`A`/
            // `o` all need to sit one past it.
            // The Checkpoint is what makes one insert session one undo step;
            // without it `u` skips the whole session and lands on whatever was
            // checkpointed before it.
            "i" => vec![
                EditorCommand::Checkpoint,
                EditorCommand::SetMode(Mode::Insert),
            ],
            "a" => vec![
                EditorCommand::Checkpoint,
                EditorCommand::SetMode(Mode::Insert),
                EditorCommand::MoveTo((cursor + 1).min(self.buffer.len_chars())),
            ],
            "I" => vec![
                EditorCommand::Checkpoint,
                EditorCommand::SetMode(Mode::Insert),
                EditorCommand::MoveTo(self.buffer.first_non_blank(line)),
            ],
            "A" => vec![
                EditorCommand::Checkpoint,
                EditorCommand::SetMode(Mode::Insert),
                EditorCommand::MoveTo(self.buffer.line_end(line)),
            ],
            // Swap which end of the selection the cursor is on, so a selection
            // taken in the wrong direction can be extended from the other side
            // rather than started again.
            "o" if visual => {
                let anchor = self.visual_anchor.unwrap_or(cursor);
                self.visual_anchor = Some(cursor);
                vec![EditorCommand::MoveTo(anchor)]
            }
            // Both carry the current line's indent onto the new one — vim's
            // `autoindent`, which evil leaves on and which every editor written
            // since has agreed about. Without it every `o` inside a function is
            // followed by typing back the indentation you were already at.
            //
            // The newline goes after the last line a fold is hiding rather than
            // after the cursor's own — see [`Self::open_below_line`]. The indent
            // still comes from the line you are *on*, which is the headline: it
            // is what you can see and what you are opening a line beneath.
            //
            // Inserted at a computed offset rather than by moving there and
            // typing: on a closed fold the line being opened after is a line the
            // cursor may not sit on, and `clamp_cursor` would have escaped it
            // back to the fold's head between the `MoveTo` and the newline —
            // putting the new line at the *top* of the fold, inside it, on a row
            // that is not drawn. `InsertAt` leaves point on the new line, which
            // is below the fold and therefore visible.
            "o" => {
                let at = self.buffer.line_end(self.open_below_line(line));
                let indent = match self.code() {
                    Some(code) => code.below(self.buffer.line_end(line)),
                    None if self.settings.continue_lists && self.item_below(line).is_some() => {
                        self.item_below(line).unwrap_or_default()
                    }
                    None => self.buffer.indent_after(
                        line,
                        &self.settings.indent_openers,
                        self.settings.tab_width,
                    ),
                };
                vec![
                    EditorCommand::Checkpoint,
                    EditorCommand::SetMode(Mode::Insert),
                    EditorCommand::InsertAt(at, format!("\n{indent}")),
                ]
            }
            // `O` opens *above*, so the newline goes in at the line's start and
            // point comes back to it — the blank line is now the one at
            // `line_start`, and the indent lands on it.
            "O" => vec![
                EditorCommand::Checkpoint,
                EditorCommand::SetMode(Mode::Insert),
                EditorCommand::MoveTo(self.buffer.line_start(line)),
                EditorCommand::InsertNewline,
                EditorCommand::MoveTo(self.buffer.line_start(line)),
                // This line's own indent and not `indent_after`'s: `O` opens
                // *above*, so the line it is copying from is the one it is about
                // to sit on top of, and a `{` at the end of that line opens a
                // block below it rather than above.
                EditorCommand::InsertText(self.buffer.line_indent(line)),
            ],

            // --- single-key edits ---
            // These all go through `operate` so they inherit its empty-range
            // guard: on a blank line `start == end`, and yanking that would
            // clobber the register with "" while deleting nothing.
            // `⌦` is `x`: the character under point, which is the one it is
            // pointing at in a modal editor and the one after it everywhere
            // else — the same character either way.
            "x" | "<delete>" => {
                let end = (cursor + n).min(self.buffer.line_end(line));
                self.operate(Op::Delete, cursor, end, false)
            }
            "D" => {
                let end = self.buffer.line_end(line);
                self.operate(Op::Delete, cursor, end, false)
            }
            "C" => {
                let end = self.buffer.line_end(line);
                self.operate(Op::Change, cursor, end, false)
            }
            "r" => {
                self.pending.replace = true;
                self.pending.keys.clear();
                return None;
            }
            // `s` is `cl` and `S` is `cc` — vim's two abbreviations, and the
            // reason they exist is that both are one key away from something
            // you meant to do anyway.
            "s" => {
                let end = (cursor + n).min(self.buffer.line_end(line));
                self.operate(Op::Change, cursor, end, false)
            }
            "S" => {
                let last = (line + n - 1).min(self.buffer.last_line());
                let end = (self.buffer.line_end(last) + 1).min(self.buffer.len_chars());
                self.operate(Op::Change, self.buffer.line_start(line), end, true)
            }
            // `X` deletes *backwards*, and stops at the line start rather than
            // pulling the previous line up.
            "X" => {
                let start = cursor.saturating_sub(n).max(self.buffer.line_start(line));
                self.operate(Op::Delete, start, cursor, false)
            }
            // `;` and `,` repeat the last `f`/`t`, forwards and backwards.
            // Without them `f` is a search you cannot continue, which is most
            // of what makes `f` worth typing.
            ";" | "," => {
                let Some((kind, target)) = self.vim.last_find else {
                    return Some(vec![EditorCommand::Message("no previous f/t".into())]);
                };
                // `,` is the same find with its direction turned over.
                let kind = match seq {
                    "," => match kind {
                        'f' => 'F',
                        'F' => 'f',
                        't' => 'T',
                        _ => 't',
                    },
                    _ => kind,
                };
                match self.find_char(kind, target, n) {
                    Some(m) => self.resolve(op, m),
                    None => vec![EditorCommand::Message(format!("not found: {target}"))],
                }
            }
            // `gv` — the selection you last had back again.
            "g v" => match self.vim.last_selection {
                Some((a, b)) if b <= self.buffer.len_chars() => vec![
                    // Point goes to the anchor *first*: entering visual mode
                    // anchors on wherever the cursor is, so setting the field
                    // by hand here would be overwritten a command later.
                    EditorCommand::MoveTo(a),
                    EditorCommand::SetMode(Mode::Visual),
                    EditorCommand::MoveTo(b.saturating_sub(1).max(a)),
                ],
                _ => vec![EditorCommand::Message("no previous selection".into())],
            },
            "J" => self.join_lines(n, true),
            // `gJ` joins without putting a space at the seam, which is the only
            // way to rejoin something that was wrapped mid-word.
            "g J" => self.join_lines(n, false),
            // `gi` — back where the last insert ended, still inserting. The
            // whole point of the `` `^ `` mark, and the fastest way back into a
            // line you stepped out of to look at something.
            "g i" => match self.mark_at('^') {
                Some(at) => vec![
                    EditorCommand::Checkpoint,
                    EditorCommand::SetMode(Mode::Insert),
                    EditorCommand::MoveTo(at.min(self.buffer.len_chars())),
                ],
                None => vec![EditorCommand::Message("no previous insert".into())],
            },
            // `p` with a selection up *replaces* it, which is what vim does and
            // is the whole reason for selecting before pasting. Both spellings,
            // because "before" and "after" mean nothing when the target is a
            // range rather than a point.
            //
            // Block mode is left to the ordinary paste below: replacing a
            // rectangle is several disjoint edits and a shape rule of its own,
            // and `op_block` is the only thing here that knows that shape.
            "p" | "P" if visual && self.mode != Mode::VisualBlock => {
                self.paste_over_selection(n)
            }
            "p" => self.paste_cmds(true, n),
            "P" => self.paste_cmds(false, n),
            "u" => vec![EditorCommand::Undo],
            "C-r" => vec![EditorCommand::Redo],
            // `R` — overwrite until Esc. See `Vim::replacing` for why this is a
            // flag over Insert rather than a mode of its own.
            "R" => {
                self.vim.replacing = true;
                vec![
                    EditorCommand::Checkpoint,
                    EditorCommand::SetMode(Mode::Insert),
                ]
            }
            // `C-a`/`C-x` — the number at or after point, `n` bigger or smaller.
            "C-a" => self.increment(n as i64),
            "C-x" => self.increment(-(n as i64)),
            // The jump list. `C-i` only, and deliberately not `<tab>`: the two
            // are the same byte on a terminal and are two distinct keys here,
            // and `<tab>` already means something in every listing.
            "C-o" => self.jump_walk(true, n),
            "C-i" => self.jump_walk(false, n),

            // --- modes ---
            "v" => vec![EditorCommand::SetMode(if self.mode == Mode::Visual {
                Mode::Normal
            } else {
                Mode::Visual
            })],
            "V" => vec![EditorCommand::SetMode(if self.mode == Mode::VisualLine {
                Mode::Normal
            } else {
                Mode::VisualLine
            })],
            "C-v" => vec![EditorCommand::SetMode(if self.mode == Mode::VisualBlock {
                Mode::Normal
            } else {
                Mode::VisualBlock
            })],

            // --- scrolling ---
            "C-d" => return Some(self.scroll_half(true)),
            "C-u" => return Some(self.scroll_half(false)),
            // A whole screen, less the two lines of overlap vim keeps so you
            // can see where the last one ended.
            "C-f" | "<pagedown>" => return Some(self.scroll_page(true, n)),
            "C-b" | "<pageup>" => return Some(self.scroll_page(false, n)),
            // The view moves a line and point comes along only when the view
            // would otherwise leave it behind — which is the whole difference
            // between `C-e` and `C-d`.
            "C-e" | "C-y" => return Some(self.scroll_line(seq == "C-e", n)),

            // --- prompts and meta ---
            ":" => {
                self.open_prompt(PromptKind::Ex);
                // vim types the range for you when there is a selection, and
                // that is also how anyone discovers `:'<,'>s` exists.
                if self.mode.is_visual() {
                    if let Some(p) = self.prompt.as_mut() {
                        p.text = "'<,'>".into();
                    }
                }
                vec![]
            }
            // `n` and `N` follow the direction the search was *started* in, so
            // `?foo` then `n` keeps going backwards. Without this `?` would be
            // a search you can only repeat forwards, which is not a search
            // backwards at all.
            "n" if self.search_backward => self.search_from(self.buffer.cursor, false),
            "N" if self.search_backward => self.search_from(self.buffer.cursor + 1, true),
            "n" => self.search_from(self.buffer.cursor + 1, true),
            "N" => self.search_from(self.buffer.cursor, false),
            // `*` and `#`: search for the word under the cursor. The pattern is
            // anchored on word boundaries, as vim's is — hunting `foo` must not
            // stop on every `foobar`.
            "*" | "#" => {
                let Some(word) = self.word_at_point() else {
                    return Some(vec![EditorCommand::Message("no word under cursor".into())]);
                };
                self.last_search = format!(r"\b{}\b", regex::escape(&word));
                self.search_backward = seq == "#";
                self.push_jump();
                match seq {
                    "*" => self.search_from(self.buffer.cursor + 1, true),
                    _ => self.search_from(self.buffer.cursor, false),
                }
            }
            // Put the cursor's line at the top, middle or bottom of the window.
            // The view moves and point does not, which is what separates these
            // from `H`/`M`/`L` above.
            "z z" | "z t" | "z b" if self.rows_known() => {
                self.recenter(match seq {
                    "z t" => 0,
                    "z z" => 1,
                    _ => 2,
                });
                vec![]
            }
            "z z" | "z t" | "z b" => {
                let h = self.view.viewport_lines.max(1);
                self.view.scroll = match seq {
                    "z t" => line,
                    "z b" => line.saturating_sub(h - 1),
                    _ => line.saturating_sub(h / 2),
                };
                vec![]
            }
            // `.` — do the last change again. See `last_change`.
            "." => return Some(self.repeat_change(n)),
            // Window splits, reachable in Normal and Visual as well as Insert.
            "C-<ret>" => vec![EditorCommand::SplitWindow(frame::Split::Columns)],
            "C-M-<ret>" => vec![EditorCommand::SplitWindow(frame::Split::Rows)],
            // Several cursors, see `cursors.rs`. `<esc>` goes back to one.
            "M-d" => self.run_action("cursors-next"),
            "M-D" => self.run_action("cursors-all"),
            "M-n" => self.run_action("cursors-skip"),
            "M-j" => self.run_action("cursors-below"),
            "M-k" => self.run_action("cursors-above"),
            "M-L" => self.run_action("cursors-lines"),
            // `C-w` — vim's window prefix. The whole family is here rather than
            // in the Lisp keymap because `C-w` alone used to *be* "next
            // window", and a prefix that only sometimes waits is worse than
            // either. `C-w C-w` is the old gesture, one key longer.
            // Small letters move the focus, capitals the window: see `arranged`.
            "C-w w" | "C-w C-w" => vec![EditorCommand::FocusNextWindow],
            "C-w v" | "C-w C-v" => vec![EditorCommand::SplitWindow(frame::Split::Columns)],
            "C-w s" | "C-w S" | "C-w C-s" => vec![EditorCommand::SplitWindow(frame::Split::Rows)],
            "C-w c" | "C-w q" | "C-w C-c" => vec![EditorCommand::CloseWindow],
            "C-w f" | "C-w C-f" => vec![EditorCommand::ToggleFloat],
            "C-w b" => self.run_action("float-buffer"),
            _ if seq.starts_with("C-w ") => {
                arranged(&seq[4..], n.min(1000) as i32).map(EditorCommand::Arrange).into_iter().collect()
            }
            "Z Z" => vec![EditorCommand::Quit],
            "Z Q" => vec![EditorCommand::Quit],
            "g h" => vec![EditorCommand::ShowDashboard],
            "g x" => self.run_action("open-link"),

            _ => {
                let _ = key;
                vec![]
            }
        };
        Some(cmds)
    }
}

/// What `C-w KEY` does to where the window is, `n` being the count before it.
/// `y` `u` `b` `n` are the corners, which is where they lie on the keyboard.
fn arranged(key: &str, n: i32) -> Option<frame::Arrange> {
    use frame::Arrange::*;
    Some(match key {
        "h" | "C-h" | "<left>" => Focus((-1, 0)),
        "j" | "C-j" | "<down>" => Focus((0, 1)),
        "k" | "C-k" | "<up>" => Focus((0, -1)),
        "l" | "C-l" | "<right>" => Focus((1, 0)),
        "H" => Dock((-1, 0)),
        "J" => Dock((0, 1)),
        "K" => Dock((0, -1)),
        "L" => Dock((1, 0)),
        "Y" => Dock((-1, -1)),
        "U" => Dock((1, -1)),
        "B" => Dock((-1, 1)),
        "N" => Dock((1, 1)),
        "S-<left>" => Nudge(-n, 0),
        "S-<down>" => Nudge(0, n),
        "S-<up>" => Nudge(0, -n),
        "S-<right>" => Nudge(n, 0),
        "<" => Size(-n, 0),
        ">" => Size(n, 0),
        "-" => Size(0, -n),
        "+" => Size(0, n),
        "=" => Balance,
        "m" => Full,
        "x" | "C-x" => Swap,
        "<tab>" => NextFloat,
        _ => return None,
    })
}
