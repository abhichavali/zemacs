//! Motions: where a key moves point, and how an operator would cover the way
//! there. Vertical steps that hold the column and step over folds and wrapped
//! lines, `f`/`t`, scrolling, and the word, sentence, paragraph and section
//! scanners the motions and text objects share.

use super::*;

impl Editor {
    // --- motions ---------------------------------------------------------

    /// The column a vertical run is aiming for: the one it started from, not
    /// wherever a short line clamped it to along the way.
    fn held_col(&self, col: usize) -> usize {
        self.desired_col.unwrap_or(col)
    }

    /// One buffer line down (`down`) or up from `line`, stepping *over* every
    /// line a fold is hiding.
    ///
    /// This is the whole of folding as far as the command loop is concerned. The
    /// renderer does not draw a hidden line, so `j` must not land on one either
    /// — a cursor on a row that is not drawn is a cursor nobody can see, and the
    /// next keystroke would edit text nobody can see. One predicate,
    /// [`Buffer::fold_over`](crate::Buffer::fold_over), answers for both sides.
    ///
    /// Answers `line` itself when there is no visible line that way: the end of
    /// the document, and equally a fold that runs to it. `j` on the last line
    /// already stays put, so a fold reaching the end behaves the same.
    pub(crate) fn step_line(&self, line: usize, down: bool) -> usize {
        let buf = &self.buffer;
        let mut l = line;
        loop {
            l = match (down, l) {
                (true, l) if l < buf.last_line() => l + 1,
                (false, l) if l > 0 => l - 1,
                _ => return line,
            };
            if buf.fold_over(l).is_none() {
                return l;
            }
        }
    }

    /// The line `o` opens *after*.
    ///
    /// Normally the cursor's own line. On a closed fold it is the last line the
    /// fold hides, because that is where "below this" is on the screen: `o` used
    /// to take `line_end` of the headline, which is the one line of a fold you
    /// can see, and so pushed the new line *into* the fold — invisible, and
    /// inside a subtree you had deliberately collapsed.
    ///
    /// Asked of [`Self::step_line`] rather than of the overlay list, so it is
    /// the same predicate `j` moves by: the line before the next *visible* one
    /// is the last hidden one, whether one fold or three nested ones are hiding
    /// it. A fold running to the end of the document has no visible line below
    /// it, which `step_line` reports by standing still — then the answer is the
    /// last line there is.
    ///
    /// `O` needs no equivalent. A fold's first line stays drawn and the cursor
    /// can only ever be on a drawn line, so "above the cursor's line" is already
    /// above the fold.
    ///
    /// Lines that are *hidden* rather than folded are not under this one unless
    /// they say so: `o` on the last line of an abstract is still in the abstract,
    /// whose end is the hidden line after it. See [`Hide`](crate::overlay::Hide).
    pub(super) fn open_below_line(&self, line: usize) -> usize {
        let hidden = |l: usize| l < self.buffer.len_lines() && self.buffer.line_hidden(l);
        if hidden(line + 1) {
            let with = |&l: &usize| hidden(l) && self.buffer.hidden_with_above(l);
            return (line + 1..).take_while(with).last().unwrap_or(line);
        }
        match self.step_line(line, true) {
            l if l == line => self.buffer.last_line(),
            l => l - 1,
        }
    }

    /// `j` and `k`, by **visual** line when the window wraps — the config's
    /// `evil-next-visual-line` — and by buffer line otherwise.
    ///
    /// Which one is in force is decided by the window, not by the key: with
    /// truncation on, or before anything has drawn, every buffer line is exactly
    /// one row and the two answers are identical.
    ///
    /// ponytail: an operator still gets the buffer-line target, so `dj` deletes
    /// two whole lines even on a wrapped one — which is what vim does and what
    /// every test here asserts. Emacs' `evil-next-visual-line` is an *exclusive*
    /// motion and would instead delete to the same column one row down; adopting
    /// that means changing this `Span` as well as this target, and it changes
    /// what `dj` means, which is a much louder change than the cursor moving.
    fn vertical(&self, down: bool, n: usize) -> Motion {
        let buf = &self.buffer;
        let (line, col) = buf.cursor_line_col();
        let target = match self.pending.op.is_none() && self.visual_lines() {
            true => self.visual_target(down, n, self.held_col(self.cursor_vcol())),
            false => {
                let mut l = line;
                for _ in 0..n {
                    l = self.step_row(l, down);
                }
                // A message somebody writes is a text, whatever it is drawn as.
                match buf.is_sheet() && buf.read_only() != crate::ReadOnly::No {
                    true => self.along(line, l),
                    false => buf.line_start(l) + self.held_col(col).min(buf.line_len(l)),
                }
            }
        };
        Motion {
            target,
            span: Span::Linewise,
        }
    }

    /// Every motion in the grammar, as the table it is: a key sequence in, a
    /// destination and the span an operator would cover, out.
    ///
    /// The arms answer `(target, span)` rather than building a [`Motion`] each,
    /// because a motion *is* that pair and twenty repetitions of the struct
    /// literal hid which arms differ in more than their arithmetic. Two do, and
    /// now say so by returning early: `j` and `k` hand the whole decision to
    /// [`Editor::vertical`], which is the one motion whose *unit* — buffer line
    /// or visual row — depends on the window rather than on the key.
    pub(super) fn motion(&self, seq: &str, n: usize) -> Option<Motion> {
        let buf = &self.buffer;
        let (line, col) = buf.cursor_line_col();
        let cur = buf.cursor;
        let (target, span) = match seq {
            // The `S-` spellings alongside the bare ones for `insert_key`'s
            // reason: shift is how a binding is *written*, and an arrow pressed
            // with it held still has to move. Reached only when nothing bound
            // the key, since the keymap is consulted before this table.
            "h" | "<left>" | "S-<left>" => {
                (buf.line_start(line) + col.saturating_sub(n), Span::Exclusive)
            }
            "l" | "<right>" | "S-<right>" | "SPC" => {
                ((cur + n).min(buf.line_end(line)), Span::Exclusive)
            }
            // Vertical motions hold the column. Targeting the line start would
            // send `j` to column 0, which is wrong for the cursor and invisible
            // to an operator (a linewise span only reads the *line*).
            "j" | "<down>" | "S-<down>" => return Some(self.vertical(true, n)),
            "k" | "<up>" | "S-<up>" => return Some(self.vertical(false, n)),
            // Home is `0` and not `^`: beginning of line, which is what Home
            // means in every other text field on the machine. Being motions
            // rather than special cases, both compose with an operator and with
            // a selection for free — `d<end>` is `d$`.
            "0" | "<home>" => (buf.line_start(line), Span::Exclusive),
            "^" => (buf.first_non_blank(line), Span::Exclusive),
            "$" | "<end>" => (
                buf.line_end((line + n - 1).min(buf.last_line())),
                Span::Inclusive,
            ),
            // `w`/`W`, and the one deliberate irregularity in vim's grammar
            // that everybody relies on without noticing: with an operator
            // pending, a `w` that would carry the range onto the next line
            // stops at the end of this one instead. `dw` on the last word of a
            // line deletes the word, not the line break and the indent of
            // whatever followed.
            //
            // Measured from where the *last* step started, so a count that
            // legitimately crosses lines still does — only the final hop is
            // clamped, which is the one that ran out of words.
            "w" | "W" => {
                let big = seq == "W";
                let (mut prev, mut pos) = (cur, cur);
                for _ in 0..n {
                    prev = pos;
                    pos = word_forward(buf, pos, big);
                }
                let mut target = pos;
                if self.pending.op.is_some() {
                    let eol = buf.line_end(buf.line_of(prev));
                    target = target.min(eol.max(cur));
                }
                (target, Span::Exclusive)
            }
            "b" | "B" => (
                (0..n).fold(cur, |p, _| word_backward(buf, p, seq == "B")),
                Span::Exclusive,
            ),
            "e" | "E" => (
                (0..n).fold(cur, |p, _| word_end(buf, p, seq == "E")),
                Span::Inclusive,
            ),
            // Backward to the end of the previous word. `g e` used to mean "the
            // end of the buffer", which is `G`'s job and is not what any vim
            // user pressing `ge` is asking for.
            "g e" | "g E" => (
                (0..n).fold(cur, |p, _| word_end_backward(buf, p, seq == "g E")),
                Span::Inclusive,
            ),
            // Linewise line motions. `_` is "this line", so `d_` is `dd` and
            // `3_` reaches two lines down — the off-by-one is vim's, not a slip.
            "_" => (
                buf.first_non_blank((line + n - 1).min(buf.last_line())),
                Span::Linewise,
            ),
            "+" | "<ret>" => (
                buf.first_non_blank((line + n).min(buf.last_line())),
                Span::Linewise,
            ),
            "-" => (buf.first_non_blank(line.saturating_sub(n)), Span::Linewise),
            // `|` — go to a column, counting from 1.
            "|" => (
                (buf.line_start(line) + n.saturating_sub(1)).min(buf.line_end(line)),
                Span::Exclusive,
            ),
            // The window's top, middle and bottom line. The only motions that
            // ask what is *drawn* rather than what is in the buffer, which is
            // why they read `scroll` and `viewport_lines`.
            "H" | "M" | "L" => {
                let h = self.view.viewport_lines.max(1);
                let mut top = self.view.scroll.min(buf.last_line());
                let mut bottom = (self.view.scroll + h - 1).min(buf.last_line());
                // A sheet's first and last lines are seldom all there.
                if self.rows_in_line() > 1 && bottom > top + 2 {
                    top += usize::from(self.view.scroll_row > 0);
                    bottom -= usize::from(bottom < buf.last_line());
                }
                let target = match seq {
                    "H" => (top + n - 1).min(bottom),
                    "L" => bottom.saturating_sub(n - 1).max(top),
                    _ => top + (bottom - top) / 2,
                };
                (buf.first_non_blank(target), Span::Linewise)
            }
            // `%` — the other end of the bracket at or just before point.
            // Inclusive, so `d%` takes the pair and everything between it,
            // which is the whole reason anyone uses it with an operator.
            "%" => (buf.matching_bracket(cur)?, Span::Inclusive),
            // `j`/`k` by *visual* row, explicitly, whatever the window is
            // doing — vim's `gj`/`gk`.
            "g j" | "g k" => (
                self.visual_target(seq == "g j", n, self.held_col(self.cursor_vcol())),
                Span::Exclusive,
            ),
            "{" => (buf.line_start(paragraph(buf, line, false)), Span::Linewise),
            "}" => (buf.line_start(paragraph(buf, line, true)), Span::Linewise),
            // `(` and `)` — a sentence at a time. Exclusive, so `d)` takes the
            // sentence and leaves the one after it alone.
            "(" | ")" => {
                let forward = seq == ")";
                let mut at = cur;
                for _ in 0..n {
                    at = sentence_step(buf, at, forward);
                }
                (at, Span::Exclusive)
            }
            // `[[` and `]]` — the next line that starts a top-level form. vim
            // says "a `{` in column 1", which in a file of Lisp is any opener
            // and in Rust is `fn`'s brace: the rule that covers both is a line
            // beginning with something that is not whitespace and is not a
            // closer of what came before.
            "[ [" | "] ]" => {
                let forward = seq == "] ]";
                let mut l = line;
                for _ in 0..n {
                    l = section(buf, l, forward);
                }
                (buf.line_start(l), Span::Exclusive)
            }
            // `n` and `N` are motions, which is what makes `d/foo` spelled
            // `dn` and `cgn`'s cheaper cousin work at all. The direction is the
            // one the search was *started* in, so `?foo` then `n` keeps going
            // backwards.
            //
            // A pattern that does not match answers `None`, and the arm in
            // `builtin` picks the key up and reports why — which is the one
            // thing a motion has no way to say.
            "n" | "N" if !self.last_search.is_empty() => {
                let forward = (seq == "n") != self.search_backward;
                let from = match forward {
                    true => cur + 1,
                    false => cur,
                };
                (
                    self.search_pos(&self.last_search, from, forward)?,
                    Span::Exclusive,
                )
            }
            // A count on `G` is the line to go to rather than a repetition, and
            // its absence is the last line — which is why this reads `count`
            // itself instead of the `n` every other arm takes.
            "G" => {
                let last = buf.last_line();
                let target = match self.pending.count {
                    Some(c) => (c - 1).min(last),
                    None => last,
                };
                (self.start_of(target), Span::Linewise)
            }
            "g g" => (
                self.start_of(self.pending.count.unwrap_or(1).saturating_sub(1)),
                Span::Linewise,
            ),
            _ => return None,
        };
        Some(Motion { target, span })
    }

    /// Where `gg` and `G` put the cursor on line `line`.
    fn start_of(&self, line: usize) -> usize {
        match self.buffer.is_sheet() {
            true => self.buffer.row_start(self.landing(self.buffer.cursor_line_col().0, line.min(self.buffer.last_line()))),
            false => self.buffer.first_non_blank(line),
        }
    }

    /// The word under the cursor, for `*` and `#`.
    ///
    /// vim's rule when point is not on a word character: take the next one on
    /// the line. `*` pressed in the indentation searches for the first word of
    /// the line, which is nearly always what was meant.
    pub(super) fn word_at_point(&self) -> Option<String> {
        let buf = &self.buffer;
        let line = buf.line_of(buf.cursor);
        let eol = buf.line_end(line);
        let mut i = buf.cursor;
        while i < eol && class_at(buf, i, false) != Some(1) {
            i += 1;
        }
        if class_at(buf, i, false) != Some(1) {
            return None;
        }
        let mut start = i;
        while start > 0 && class_at(buf, start - 1, false) == Some(1) {
            start -= 1;
        }
        let mut end = i;
        while end < buf.len_chars() && class_at(buf, end, false) == Some(1) {
            end += 1;
        }
        Some(buf.slice_string(start, end))
    }

    pub(super) fn find_char(&self, kind: char, target: char, n: usize) -> Option<Motion> {
        let buf = &self.buffer;
        let (line, _) = buf.cursor_line_col();
        let (lo, hi) = (buf.line_start(line), buf.line_end(line));
        let forward = kind == 'f' || kind == 't';
        let mut pos = buf.cursor;
        for _ in 0..n {
            pos = if forward {
                (pos + 1..hi).find(|&i| buf.char_at(i) == Some(target))?
            } else {
                (lo..pos).rev().find(|&i| buf.char_at(i) == Some(target))?
            };
        }
        let target_pos = match kind {
            't' => pos.saturating_sub(1),
            'T' => pos + 1,
            _ => pos,
        };
        Some(Motion {
            target: target_pos,
            span: if forward {
                Span::Inclusive
            } else {
                Span::Exclusive
            },
        })
    }

    /// `C-f`/`C-b` — a screenful, less the two rows of overlap vim keeps so
    /// that the line you were reading is still on the new screen.
    pub(super) fn scroll_page(&mut self, down: bool, n: usize) -> Vec<EditorCommand> {
        self.scroll_by(down, self.page_rows().saturating_sub(2 * self.rows_in_line()).max(1) * n)
    }

    pub(super) fn scroll_half(&mut self, down: bool) -> Vec<EditorCommand> {
        self.scroll_by(down, (self.page_rows() / 2).max(1))
    }

    /// Move the view and point `n` rows together, so point keeps its place on
    /// the screen. Rows of the *screen* once a frame has been drawn: in wrapped
    /// prose half a pane of buffer lines is several screenfuls.
    fn scroll_by(&mut self, down: bool, n: usize) -> Vec<EditorCommand> {
        if self.rows_known() {
            let (line, row) = (self.view.scroll, self.view.scroll_row);
            self.set_top(match down {
                true => self.rows_fwd(line, row, n),
                false => self.rows_back(line, row, n),
            });
        } else {
            self.view.scroll = match down {
                true => self.view.scroll + n,
                false => self.view.scroll.saturating_sub(n),
            };
        }
        if self.visual_lines() {
            return vec![EditorCommand::MoveTo(self.visual_target(down, n, self.cursor_vcol()))];
        }
        let (line, col) = self.buffer.cursor_line_col();
        if self.rows_in_line() > 1 {
            let to = match down {
                true => self.rows_fwd(line, 0, n).0,
                false => self.rows_back(line, 0, n).0,
            };
            return vec![EditorCommand::MoveTo(self.along(line, to))];
        }
        let target = match down {
            true => (line + n).min(self.buffer.last_line()),
            false => line.saturating_sub(n),
        };
        vec![EditorCommand::MoveTo(
            self.buffer.line_start(target) + col.min(self.buffer.line_len(target)),
        )]
    }

    /// `C-e`/`C-y` — the *view* moves a line; point comes along only when the
    /// view would otherwise leave it behind.
    pub(super) fn scroll_line(&mut self, down: bool, n: usize) -> Vec<EditorCommand> {
        // One view, and only the lead has to stay inside it.
        if self.extra() {
            return vec![];
        }
        if self.rows_known() {
            let n = (n * self.rows_in_line()) as i64;
            self.scroll_rows(if down { n } else { -n });
            return vec![];
        }
        let h = self.view.viewport_lines.max(1);
        self.view.scroll = match down {
            true => (self.view.scroll + n).min(self.buffer.last_line()),
            false => self.view.scroll.saturating_sub(n),
        };
        let (line, col) = self.buffer.cursor_line_col();
        let target = line.clamp(self.view.scroll, (self.view.scroll + h - 1).min(self.buffer.last_line()));
        if target == line {
            return vec![];
        }
        vec![EditorCommand::MoveTo(
            self.buffer.line_start(target) + col.min(self.buffer.line_len(target)),
        )]
    }
}

// --- word motions --------------------------------------------------------

/// `-` counts as a word char: this editor is mostly used on Lisp.
pub(super) fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' || c == '-' {
        1
    } else {
        2
    }
}

/// The class of the character at `i`, for a `w`-word or a `W`-WORD.
///
/// vim's two vocabularies, and the whole difference between them: a WORD is
/// delimited by whitespace and nothing else, so `foo.bar(baz)` is one WORD and
/// five words. One function with a flag rather than two sets of three motions,
/// because the *only* thing that changes is whether punctuation is its own
/// class or part of the run.
pub(super) fn class_at(buf: &crate::Buffer, i: usize, big: bool) -> Option<u8> {
    let c = buf.char_at(i)?;
    Some(match (big, class(c)) {
        (_, 0) => 0,
        (true, _) => 1,
        (false, k) => k,
    })
}

pub(super) fn word_forward(buf: &crate::Buffer, pos: usize, big: bool) -> usize {
    let n = buf.len_chars();
    let mut i = pos;
    let start_class = class_at(buf, i, big).unwrap_or(0);
    if start_class != 0 {
        while i < n && class_at(buf, i, big) == Some(start_class) {
            i += 1;
        }
    }
    while i < n && class_at(buf, i, big) == Some(0) {
        i += 1;
    }
    i.min(n)
}

pub(super) fn word_backward(buf: &crate::Buffer, pos: usize, big: bool) -> usize {
    let mut i = pos;
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && class_at(buf, i, big) == Some(0) {
        i -= 1;
    }
    let c = class_at(buf, i, big).unwrap_or(0);
    while i > 0 && class_at(buf, i - 1, big) == Some(c) {
        i -= 1;
    }
    i
}

fn word_end(buf: &crate::Buffer, pos: usize, big: bool) -> usize {
    let n = buf.len_chars();
    let mut i = pos + 1;
    while i < n && class_at(buf, i, big) == Some(0) {
        i += 1;
    }
    let c = class_at(buf, i, big).unwrap_or(0);
    while i + 1 < n && class_at(buf, i + 1, big) == Some(c) {
        i += 1;
    }
    i.min(n.saturating_sub(1))
}

/// `ge` — backwards to the last character of the previous word.
///
/// The mirror of [`word_end`] rather than [`word_backward`]: `b` lands on a
/// word's *first* character and this lands on the previous word's *last* one,
/// which is why neither can be written in terms of the other.
fn word_end_backward(buf: &crate::Buffer, pos: usize, big: bool) -> usize {
    if pos == 0 {
        return 0;
    }
    let mut i = pos - 1;
    // Off the end of whatever word point was inside.
    let here = class_at(buf, pos, big).unwrap_or(0);
    if here != 0 {
        while i > 0 && class_at(buf, i, big) == Some(here) {
            i -= 1;
        }
    }
    while i > 0 && class_at(buf, i, big) == Some(0) {
        i -= 1;
    }
    i
}

/// Every sentence of the paragraph around `pos`, as (start, end, next) —
/// where `end` stops after the sentence's last character and `next` is where
/// the following one begins. `is` is the first pair, `as` the second, and `(`
/// and `)` walk the starts.
///
/// A paragraph at a time rather than the whole buffer: a sentence is found by
/// scanning *forwards* to a `.`, `!` or `?` followed by whitespace, so "which
/// sentence am I in" has no answer that does not start somewhere known, and a
/// blank line is the nearest such place.
pub(super) fn sentences(buf: &crate::Buffer, pos: usize) -> Vec<(usize, usize, usize)> {
    let line = buf.line_of(pos);
    let head = paragraph(buf, line, false);
    let first = match buf.line_len(head) == 0 && head < line {
        true => head + 1,
        false => head,
    };
    let stop = buf.line_end(paragraph(buf, line, true));
    let space = |i: usize| matches!(buf.char_at(i), Some(' ' | '\t' | '\n'));
    let mut out = Vec::new();
    let mut i = buf.line_start(first);
    while i < stop {
        // The end of this sentence: a terminator, then any closing quotes and
        // brackets that belong to it, then whitespace.
        let mut end = stop;
        let mut j = i;
        while j < stop {
            if matches!(buf.char_at(j), Some('.' | '!' | '?')) {
                let mut k = j + 1;
                while matches!(buf.char_at(k), Some(')' | ']' | '"' | '\'')) {
                    k += 1;
                }
                if k >= stop || space(k) {
                    end = k;
                    break;
                }
            }
            j += 1;
        }
        let mut next = end;
        while next < stop && space(next) {
            next += 1;
        }
        out.push((i, end, next));
        if next == i {
            break;
        }
        i = next;
    }
    out
}

/// `(` and `)` — the start of the previous or next sentence.
fn sentence_step(buf: &crate::Buffer, pos: usize, forward: bool) -> usize {
    let here = sentences(buf, pos);
    match forward {
        true => here
            .iter()
            .map(|&(s, _, _)| s)
            .find(|&s| s > pos)
            // Off the end of this paragraph: the first sentence of the next.
            .unwrap_or_else(|| {
                let after = buf.line_start(paragraph(buf, buf.line_of(pos), true));
                sentences(buf, after).first().map_or(after, |&(s, _, _)| s)
            }),
        false => here
            .iter()
            .map(|&(s, _, _)| s)
            .rev()
            .find(|&s| s < pos)
            .unwrap_or_else(|| buf.line_start(paragraph(buf, buf.line_of(pos), false))),
    }
}

/// `[[` and `]]` — the next line that begins a top-level form.
///
/// "Begins in column 1 with something that is not a closer", which covers both
/// vim's rule (a `{` on its own at the left margin) and the shape this editor
/// is mostly pointed at (a `(defun` at the left margin).
fn section(buf: &crate::Buffer, line: usize, forward: bool) -> usize {
    let opens = |l: usize| {
        let start = buf.line_start(l);
        buf.line_len(l) > 0
            && !buf
                .char_at(start)
                .is_some_and(|c| c.is_whitespace() || matches!(c, ')' | '}' | ']'))
    };
    match forward {
        true => ((line + 1)..=buf.last_line())
            .find(|&l| opens(l))
            .unwrap_or(buf.last_line()),
        false => (0..line).rev().find(|&l| opens(l)).unwrap_or(0),
    }
}

/// Next/previous blank line — `{` and `}`.
fn paragraph(buf: &crate::Buffer, line: usize, forward: bool) -> usize {
    let last = buf.last_line();
    let blank = |l: usize| buf.line_len(l) == 0;
    if forward {
        ((line + 1)..=last).find(|&l| blank(l)).unwrap_or(last)
    } else {
        (0..line).rev().find(|&l| blank(l)).unwrap_or(0)
    }
}
