//! Operators: applying `d`, `c`, `y`, `>`/`<`, the case operators and `gq` to
//! a motion, a selection or a block; text objects; `J`; `C-a`/`C-x`.

use super::*;
use super::motion::{class_at, sentences};

impl Editor {
    /// Either move the cursor (no operator) or apply the operator to the span.
    pub(super) fn resolve(&mut self, op: Option<Op>, m: Motion) -> Vec<EditorCommand> {
        let Some(op) = op else {
            return vec![EditorCommand::MoveTo(m.target)];
        };
        let cur = self.buffer.cursor;
        // Indentation is a property of a line, so `>` takes whole ones whatever
        // the motion said: `>w` and `>j` both shift lines, which is the only
        // reading either could have. Re-wrapping is the same argument.
        let span = match op {
            Op::Shift(_) | Op::Format(_) | Op::Comment => Span::Linewise,
            _ => m.span,
        };
        let m = Motion { span, ..m };
        let (start, end) = match m.span {
            Span::Exclusive => (cur.min(m.target), cur.max(m.target)),
            Span::Inclusive => (
                cur.min(m.target),
                (cur.max(m.target) + 1).min(self.buffer.len_chars()),
            ),
            Span::Linewise => {
                let a = self.buffer.line_of(cur);
                let b = self.buffer.line_of(m.target);
                let (first, last) = (a.min(b), a.max(b));
                (
                    self.buffer.line_start(first),
                    (self.buffer.line_end(last) + 1).min(self.buffer.len_chars()),
                )
            }
        };
        let linewise = m.span == Span::Linewise;
        self.operate(op, start, end, linewise)
    }

    pub(super) fn op_selection(&mut self, op: Op) -> Vec<EditorCommand> {
        if self.mode == Mode::VisualBlock {
            return self.op_block(op);
        }
        let Some((start, end)) = self.selection() else {
            return vec![];
        };
        let linewise = self.mode == Mode::VisualLine;
        let mut cmds = vec![EditorCommand::SetMode(Mode::Normal)];
        cmds.extend(self.operate(op, start, end, linewise));
        cmds
    }

    /// A block operator is several disjoint edits, so the ranges are deleted
    /// **bottom-up**: every command is computed against the pre-edit buffer,
    /// and removing a later range cannot move an earlier one.
    fn op_block(&mut self, op: Op) -> Vec<EditorCommand> {
        let ranges = self.ranges_at(self.mode, self.visual_anchor, self.buffer.cursor);
        if ranges.is_empty() {
            return vec![EditorCommand::SetMode(Mode::Normal)];
        }
        let text = ranges
            .iter()
            .map(|&(s, e)| self.buffer.slice_string(s, e))
            .collect::<Vec<_>>()
            .join("\n");
        let top = ranges[0].0;
        if let Some(name) = self.vim.pending.take().filter(|_| !self.extra()) {
            self.vim.write(name, text.clone(), false);
        }

        let mut cmds = vec![EditorCommand::SetMode(Mode::Normal)];
        // The register holds the block's text; `linewise` is false because
        // pasting a block back as whole lines is not what was copied.
        cmds.push(EditorCommand::SetRegister {
            text,
            linewise: false,
        });
        if op != Op::Yank {
            cmds.push(EditorCommand::Checkpoint);
            for &(s, e) in ranges.iter().rev() {
                cmds.push(EditorCommand::DeleteRange(s, e));
            }
        }
        cmds.push(EditorCommand::MoveTo(top));
        if op == Op::Change {
            cmds.push(EditorCommand::SetMode(Mode::Insert));
        }
        cmds
    }

    pub(super) fn operate(&mut self, op: Op, start: usize, end: usize, linewise: bool) -> Vec<EditorCommand> {
        // `cc` on a caption is for its text, and `d0` for what is in front of the
        // cursor on the screen. A line taken whole goes with its markup.
        let start = match self.buffer.intangible_at(start) {
            Some((_, after)) if !linewise || op == Op::Change => after,
            _ => start,
        };
        // And what is drawn as one thing goes as one.
        let start = self.buffer.atom_at(start).map_or(start, |a| a.0);
        let end = match end > start {
            true => self.buffer.atom_at(end - 1).map_or(end, |a| end.max(a.1)),
            false => end,
        };
        if start >= end {
            return vec![];
        }
        // `"ayy`. Done here rather than through a command because the unnamed
        // register is written by the `Yank` below *as well* — vim fills `""` on
        // every yank and delete whatever register you named, so this is an
        // extra copy and not a redirection.
        //
        // `"_` is the exception and the reason `black` exists: the black hole
        // swallows the text and leaves *every* register alone, the unnamed one
        // included, which is the whole point of reaching for it.
        let named = self.vim.pending.take();
        let black = named == Some('_');
        let text = self.buffer.slice_string(start, end);
        if op != Op::Yank {
            self.cover(start, end);
        }
        if let Some(name) = named.filter(|c| !special_register(*c) && !self.extra()) {
            self.vim.write(name, text.clone(), linewise);
        }
        if !black && !self.extra() {
            self.vim.record(op != Op::Yank, &text, linewise);
            self.set_mark_at('[', start);
            self.set_mark_at(']', end.saturating_sub(1).max(start));
            if op != Op::Yank {
                self.set_mark_at('.', start);
            }
        }
        // Neither `>` nor `gu` nor `gq` touches a register, so the mark is
        // still worth setting for them and the yank is not.
        let yank = match black || matches!(op, Op::Shift(_) | Op::Case(_) | Op::Format(_) | Op::Comment) {
            true => Vec::new(),
            false => vec![EditorCommand::Yank {
                start,
                end,
                linewise,
            }],
        };
        match op {
            Op::Yank => {
                let mut cmds = yank;
                cmds.push(EditorCommand::MoveTo(start));
                cmds
            }
            Op::Delete => {
                // A linewise range takes its own terminating newline with it.
                // The last line of a buffer that ends *without* one has none, so
                // that case takes the newline in front instead — otherwise `dd`
                // there leaves the blank line it was supposed to remove.
                //
                // The test is the range's last character and not `end ==
                // len_chars`, which is what it used to be and which is wrong for
                // every file that ends in a newline: `dd` on the last line of
                // "a\nb\n" ate the final newline too and left "a", where vim
                // leaves "a\n".
                let ends_with_newline =
                    end > start && self.buffer.char_at(end - 1) == Some('\n');
                let from = if linewise && !ends_with_newline && start > 0 {
                    start - 1
                } else {
                    start
                };
                let mut cmds = vec![EditorCommand::Checkpoint];
                cmds.extend(yank);
                cmds.extend([
                    EditorCommand::DeleteRange(from, end),
                    EditorCommand::MoveTo(self.after_linewise_delete(linewise, from, start, end)),
                ]);
                cmds
            }
            Op::Change => {
                // `cc`/`cj` keep the line, clearing its contents: all but its newline,
                // which the last line of a buffer may not have.
                let newline = end > start && self.buffer.char_at(end - 1) == Some('\n');
                let (start, end) = if linewise {
                    (start, end - usize::from(newline))
                } else {
                    (start, end)
                };
                let mut cmds = vec![
                    EditorCommand::Checkpoint,
                    EditorCommand::SetMode(Mode::Insert),
                ];
                if !black {
                    cmds.push(EditorCommand::Yank {
                        start,
                        end,
                        linewise,
                    });
                }
                cmds.extend([
                    EditorCommand::DeleteRange(start, end),
                    EditorCommand::MoveTo(start),
                ]);
                cmds
            }
            // Neither of these touches the register: vim does not clobber `""`
            // with what you indented or lowercased, and reaching for `p` after
            // a `>>` expecting the last yank is exactly why.
            Op::Case(kind) => {
                let text = self.buffer.slice_string(start, end);
                let out: String = match kind {
                    Case::Lower => text.to_lowercase(),
                    Case::Upper => text.to_uppercase(),
                    Case::Toggle => text.chars().flat_map(flip_case).collect(),
                };
                if out == text {
                    return vec![EditorCommand::MoveTo(start)];
                }
                vec![
                    EditorCommand::Checkpoint,
                    EditorCommand::DeleteRange(start, end),
                    EditorCommand::MoveTo(start),
                    EditorCommand::InsertText(out),
                    EditorCommand::MoveTo(start),
                ]
            }
            Op::Shift(right) => self.shift_lines(right, start, end),
            Op::Format(keep) => self.format_lines(start, end, keep),
            Op::Comment => self.comment_lines(start, end),
        }
    }

    /// `gq`/`gw` — re-wrap the lines `[start, end)` touches to the fill column.
    ///
    /// One replacement rather than a line at a time, for [`Editor::substitute`]'s
    /// reason: every command in the batch is measured against the pre-edit
    /// buffer, so a per-line rewrite would aim every command after the first at
    /// offsets that had already moved.
    ///
    /// Paragraphs are what get wrapped, not the range: a blank line inside the
    /// range separates two of them, and each keeps the indent of its own first
    /// line. A comment is a paragraph of its own words, and its marker goes on
    /// every line it is wrapped to.
    fn format_lines(&self, start: usize, end: usize, keep: bool) -> Vec<EditorCommand> {
        let buf = &self.buffer;
        let width = match self.settings.text_width {
            0 => self.settings.fill_column,
            w => w,
        };
        let first = buf.line_of(start);
        let last = buf.line_of(end.saturating_sub(1));
        let (from, to) = (buf.line_start(first), buf.line_end(last));
        let leader = code::comment_leader(buf.language.as_deref());
        // A line as what it is wrapped under, whether that is a comment's, and
        // its words.
        let parts = |l: &str| {
            let body = l.trim_start();
            let mark = leader.filter(|m| body.starts_with(m));
            let words = mark.map_or(body, |m| {
                let rest = body.trim_start_matches(&m[..1]);
                rest.strip_prefix('!').unwrap_or(rest)
            });
            let words = words.trim_start();
            (l[..l.len() - words.len()].to_string(), mark.is_some(), words.trim_end().to_string())
        };
        let mut out: Vec<String> = Vec::new();
        let mut para: Option<(String, bool, String)> = None;
        let flush = |para: &mut Option<(String, bool, String)>, out: &mut Vec<String>| {
            if let Some((prefix, _, words)) = para.take() {
                out.extend(code::fill(&words, &prefix, width));
            }
        };
        for l in buf.slice_string(from, to).split('\n') {
            let (prefix, comment, words) = parts(l);
            if words.is_empty() {
                flush(&mut para, &mut out);
                out.push(l.trim_end().to_string());
                continue;
            }
            if para.as_ref().is_some_and(|p| p.1 != comment) {
                flush(&mut para, &mut out);
            }
            match &mut para {
                Some(p) => p.2 = format!("{} {words}", p.2),
                None => para = Some((prefix, comment, words)),
            }
        }
        flush(&mut para, &mut out);
        while out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        let text = out.join("\n");
        if text == buf.slice_string(from, to) {
            return vec![];
        }
        // `gq` leaves point on the last line it wrapped, `gw` where it was.
        let at = match keep {
            true => self.buffer.cursor.min(from + text.chars().count()),
            false => from + text.chars().count() - out.last().map_or(0, |l| l.chars().count()),
        };
        vec![
            EditorCommand::Checkpoint,
            EditorCommand::DeleteRange(from, to),
            EditorCommand::MoveTo(from),
            EditorCommand::InsertText(text),
            EditorCommand::MoveTo(at),
        ]
    }

    /// `>` and `<` over the lines `[start, end)` touches.
    ///
    /// Written bottom-up for the reason [`Editor::op_block`] is: every command
    /// in the batch is computed against the buffer as it stands *now*, so
    /// re-indenting a later line first leaves every earlier line's offsets
    /// exactly where they were measured.
    ///
    /// ponytail: leading tabs are counted as one column each and rewritten as
    /// spaces, because the indent this inserts is spaces — `set-tab-width`
    /// wide, matching what `<tab>` types in Insert. A file indented with tabs
    /// therefore converts the lines you shift. The upgrade is a
    /// `indent-with-tabs` setting read here and by `insert_key`, on the day
    /// someone is editing a Makefile.
    fn shift_lines(&mut self, right: bool, start: usize, end: usize) -> Vec<EditorCommand> {
        let buf = &self.buffer;
        let width = self.settings.tab_width.max(1);
        let first = buf.line_of(start);
        let last = buf.line_of(end.saturating_sub(1));
        let mut cmds = vec![EditorCommand::Checkpoint];
        let mut landing = buf.line_start(first);
        for line in (first..=last).rev() {
            let ls = buf.line_start(line);
            let text = buf.slice_string(ls, buf.line_end(line));
            // A blank line is left alone, as vim leaves it: indenting nothing
            // produces a line of trailing whitespace and no visible change.
            if text.trim().is_empty() {
                continue;
            }
            let lead = text.chars().take_while(|c| *c == ' ' || *c == '\t').count();
            let want = match right {
                true => lead + width,
                false => lead.saturating_sub(width),
            };
            if line == first {
                landing = ls + want;
            }
            if want == lead {
                continue;
            }
            cmds.push(EditorCommand::DeleteRange(ls, ls + lead));
            cmds.push(EditorCommand::MoveTo(ls));
            cmds.push(EditorCommand::InsertText(" ".repeat(want)));
        }
        if cmds.len() == 1 {
            return vec![];
        }
        // The first non-blank of the first line, which is where vim leaves it —
        // and it is known exactly, because nothing before that line moved.
        cmds.push(EditorCommand::MoveTo(landing));
        cmds
    }

    /// A text object: `iw`, `a(`, `i"`. `(start, end, linewise)`.
    ///
    /// The half of the vim grammar that is not `operator motion` — a range
    /// named by what it *is* rather than by where the cursor would get to — and
    /// the reason `ciw` works from anywhere in a word instead of needing `bce`.
    ///
    /// `i` is the inside, `a` is the inside plus its delimiters: `di(` leaves
    /// the parentheses and `da(` takes them. For a word, `a` takes the trailing
    /// whitespace instead, which is what makes `daw` join two words properly.
    ///
    pub(super) fn text_object(&self, kind: char, obj: char, n: usize) -> Option<(usize, usize, bool)> {
        let buf = &self.buffer;
        let cur = buf.cursor.min(buf.len_chars().saturating_sub(1));
        let inside = kind == 'i';
        match obj {
            // A word, from wherever in it point is. `n` extends over following
            // words, which is what `d3aw` means.
            'w' | 'W' => {
                let big = obj == 'W';
                let here = class_at(buf, cur, big)?;
                let mut start = cur;
                while start > 0 && class_at(buf, start - 1, big) == Some(here) {
                    start -= 1;
                }
                let mut end = cur;
                let advance = |e: &mut usize| {
                    let c = class_at(buf, *e, big);
                    while *e < buf.len_chars() && class_at(buf, *e, big) == c {
                        *e += 1;
                    }
                };
                advance(&mut end);
                for _ in 1..n {
                    advance(&mut end);
                }
                if !inside {
                    // `aw` takes the whitespace after the word — and, when
                    // there is none because the word ended the line, the
                    // whitespace before it instead. vim's rule, and the one
                    // that makes `daw` on the last word of a line tidy.
                    let was = end;
                    while end < buf.len_chars() && class_at(buf, end, big) == Some(0) {
                        // Never across the line break: `daw` is not `dj`.
                        if buf.char_at(end) == Some('\n') {
                            break;
                        }
                        end += 1;
                    }
                    if end == was {
                        while start > 0 && class_at(buf, start - 1, big) == Some(0) {
                            if buf.char_at(start - 1) == Some('\n') {
                                break;
                            }
                            start -= 1;
                        }
                    }
                }
                Some((start, end, false))
            }
            // A paragraph: the run of non-blank lines around point, or the run
            // of blank ones if that is where point is. Linewise, like `dap`.
            'p' => {
                let line = buf.line_of(cur);
                let blank = |l: usize| buf.line_len(l) == 0;
                let here = blank(line);
                let mut first = line;
                while first > 0 && blank(first - 1) == here {
                    first -= 1;
                }
                let mut last = line;
                while last < buf.last_line() && blank(last + 1) == here {
                    last += 1;
                }
                if !inside {
                    // `ap` reaches on through the blank lines that follow.
                    while last < buf.last_line() && blank(last + 1) != here {
                        last += 1;
                    }
                }
                Some((
                    buf.line_start(first),
                    (buf.line_end(last) + 1).min(buf.len_chars()),
                    true,
                ))
            }
            // A bracketed run. `matching_bracket` does the nesting; all this
            // has to do is find the opener that encloses point when point is
            // not already on one.
            '(' | ')' | 'b' | '[' | ']' | '{' | '}' | 'B' | '<' | '>' => {
                let (open, close) = match obj {
                    '(' | ')' | 'b' => ('(', ')'),
                    '[' | ']' => ('[', ']'),
                    '<' | '>' => ('<', '>'),
                    _ => ('{', '}'),
                };
                let (a, b) = self.enclosing(open, close, cur)?;
                match inside {
                    true if a + 1 >= b => None, // `i()` over an empty pair
                    true => Some((a + 1, b, false)),
                    false => Some((a, b + 1, false)),
                }
            }
            // A quoted run. Not `matching_bracket`'s problem: the two ends are
            // the same character, so there is no nesting to count and the pair
            // is found by scanning the line from its start — which is also what
            // makes `ci"` work with point on either quote or anywhere between.
            '"' | '\'' | '`' => {
                let (a, b) = self.quoted(obj, cur)?;
                match inside {
                    true if a + 1 >= b => None,
                    true => Some((a + 1, b, false)),
                    false => Some((a, b + 1, false)),
                }
            }
            // A sentence. `is` is the sentence, `as` takes the space after it
            // — the same distinction `iw`/`aw` draws, and it is what makes
            // `das` close the gap instead of leaving two spaces behind.
            's' => {
                let all = sentences(buf, cur);
                let i = all.iter().rposition(|&(s, _, _)| s <= cur)?;
                let (start, ..) = all[i];
                let last = all.get(i + n - 1).copied().unwrap_or(*all.last()?);
                Some((start, if inside { last.1 } else { last.2 }, false))
            }
            // A tag, and the reason it is a scanner rather than a bracket
            // match: `<br/>` closes itself, an attribute may hold a `>` inside
            // quotes, and `</div>` pairs with the *matching* `<div>` and not
            // with the nearest one.
            't' => {
                let (os, oe, cs, ce) = self.tag(cur)?;
                match inside {
                    true if oe >= cs => None,
                    true => Some((oe, cs, false)),
                    false => Some((os, ce, false)),
                }
            }
            _ => None,
        }
    }

    /// The innermost element around `pos`, as (open start, open end, close
    /// start, close end) in the half-open way every range here is written.
    ///
    /// ponytail: a scan of the whole buffer per `it`, which is one pass over a
    /// rope for a keystroke a human made. Start it at the enclosing blank line
    /// the day someone edits a one-line minified document.
    fn tag(&self, pos: usize) -> Option<(usize, usize, usize, usize)> {
        let buf = &self.buffer;
        let n = buf.len_chars();
        let mut open: Vec<(String, usize, usize)> = Vec::new();
        let mut i = 0;
        while i < n {
            if buf.char_at(i) != Some('<') {
                i += 1;
                continue;
            }
            // To the `>` that closes *this* tag, which is not the first one:
            // `<a title="a>b">` has one inside a quoted attribute.
            let (mut j, mut quote) = (i + 1, None);
            while j < n {
                match buf.char_at(j) {
                    c if c == quote => quote = None,
                    Some(c @ ('"' | '\'')) if quote.is_none() => quote = Some(c),
                    Some('>') if quote.is_none() => break,
                    _ => {}
                }
                j += 1;
            }
            if j >= n {
                break;
            }
            let body = buf.slice_string(i + 1, j);
            let closing = body.starts_with('/');
            let name: String = body
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':'))
                .collect();
            if !name.is_empty() {
                if closing {
                    if let Some(k) = open.iter().rposition(|(nm, _, _)| *nm == name) {
                        let (_, start, after) = open[k].clone();
                        open.truncate(k);
                        // The innermost enclosing pair is the *first* one to
                        // close around point, so the first hit is the answer.
                        if start <= pos && pos < j + 1 {
                            return Some((start, after, i, j + 1));
                        }
                    }
                } else if !body.ends_with('/') {
                    open.push((name, i, j + 1));
                }
            }
            i = j + 1;
        }
        None
    }

    /// The innermost `open`/`close` pair containing `pos`, as (open, close).
    fn enclosing(&self, open: char, close: char, pos: usize) -> Option<(usize, usize)> {
        let buf = &self.buffer;
        // Already on one end: the matcher answers straight away.
        if buf.char_at(pos) == Some(open) {
            return buf.matching_bracket(pos).map(|b| (pos, b));
        }
        if buf.char_at(pos) == Some(close) {
            return buf.matching_bracket(pos).map(|a| (a, pos));
        }
        // Otherwise walk back for an unclosed opener.
        let mut depth = 0i32;
        let mut i = pos;
        loop {
            match buf.char_at(i) {
                Some(c) if c == close => depth += 1,
                Some(c) if c == open && depth == 0 => {
                    return buf.matching_bracket(i).map(|b| (i, b))
                }
                Some(c) if c == open => depth -= 1,
                _ => {}
            }
            i = i.checked_sub(1)?;
        }
    }

    /// The `q`-delimited run containing `pos`, as (open, close).
    ///
    /// Counted from the start of the line, so which quotes pair with which is
    /// decided the way you read it rather than by whichever is nearest.
    fn quoted(&self, q: char, pos: usize) -> Option<(usize, usize)> {
        let buf = &self.buffer;
        let line = buf.line_of(pos);
        let (ls, le) = (buf.line_start(line), buf.line_end(line));
        let mut open: Option<usize> = None;
        let mut i = ls;
        while i < le {
            // A quote the text escaped is not a delimiter.
            let escaped = i > ls && buf.char_at(i - 1) == Some('\\');
            if buf.char_at(i) == Some(q) && !escaped {
                match open {
                    None => open = Some(i),
                    Some(a) => {
                        if (a..=i).contains(&pos) {
                            return Some((a, i));
                        }
                        open = None;
                    }
                }
            }
            i += 1;
        }
        None
    }

    /// Where the cursor lands after a delete — the *first non-blank* of the
    /// line that moved up into the gap, which is what vim does and what makes
    /// `dd` in indented code leave point on the code rather than in the margin.
    ///
    /// Worked out against the pre-edit buffer because every command in the
    /// returned batch is: `from` is a stable offset (nothing before it moved),
    /// and how many blanks follow it afterwards is read off the text that is
    /// about to slide into that position.
    fn after_linewise_delete(
        &self,
        linewise: bool,
        from: usize,
        start: usize,
        end: usize,
    ) -> usize {
        if !linewise {
            return from;
        }
        if from < start {
            // The last-line case: the range and the newline in front of it both
            // go, so point ends up on the line *before* — which did not move.
            let line = self.buffer.line_of(from);
            return self.buffer.first_non_blank(line);
        }
        // Everything else: the line beginning at `end` is about to begin at
        // `from`, so its own indent is the offset to add.
        let blanks = (end..self.buffer.len_chars())
            .map(|i| self.buffer.text.char(i))
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        from + blanks
    }

    /// `J` joins two lines, `{n}J` joins `n`.
    ///
    /// Built as one replacement rather than a loop of deletes: every command in
    /// the returned Vec is computed against the *pre-edit* buffer, so an
    /// iterative version would recompute the same offsets each time round and
    /// join only once however large the count.
    pub(super) fn join_lines(&self, n: usize, spaced: bool) -> Vec<EditorCommand> {
        let (line, _) = self.buffer.cursor_line_col();
        let last = (line + n.max(2) - 1).min(self.buffer.last_line());
        if last <= line {
            return vec![];
        }
        let start = self.buffer.line_start(line);
        let end = self.buffer.line_end(last);
        let first = self.buffer.slice_string(start, self.buffer.line_end(line));
        // `gJ` keeps the following line's indent as well as skipping the space:
        // it is the join that changes nothing but the line break, which is the
        // only reason to reach for it.
        let joined = (line + 1..=last)
            .map(|l| {
                let from = match spaced {
                    true => self.buffer.first_non_blank(l),
                    false => self.buffer.line_start(l),
                };
                self.buffer.slice_string(from, self.buffer.line_end(l))
            })
            .fold(first.clone(), |acc, rest| match spaced {
                true => format!("{acc} {rest}"),
                false => format!("{acc}{rest}"),
            });
        vec![
            EditorCommand::Checkpoint,
            EditorCommand::DeleteRange(start, end),
            EditorCommand::InsertText(joined),
            // vim leaves the cursor on the first join seam.
            EditorCommand::MoveTo(start + first.chars().count()),
        ]
    }

    /// `C-a` and `C-x` — the number at or after point, `by` bigger or smaller.
    ///
    /// vim's rule for *which* number: the one under the cursor if there is one,
    /// otherwise the next one on this line and no further. Decimal and `0x`
    /// hex, and a leading `-` is part of the number rather than a subtraction —
    /// so `C-x` on `-1` gives `-2`, which is what anyone editing a table means.
    ///
    /// ponytail: no octal, no binary and no `nrformats`. Both are a radix and a
    /// prefix test beside the hex one, on the day someone is editing a file
    /// full of `0o755`.
    pub(super) fn increment(&mut self, by: i64) -> Vec<EditorCommand> {
        let buf = &self.buffer;
        let line = buf.line_of(buf.cursor);
        let (ls, le) = (buf.line_start(line), buf.line_end(line));
        let dec = |i: usize| buf.char_at(i).is_some_and(|c| c.is_ascii_digit());
        let hexd = |i: usize| buf.char_at(i).is_some_and(|c| c.is_ascii_hexdigit());
        // A run of hex digits is only a number when `0x` introduces it: a bare
        // `abc` is a word.
        let prefixed = |i: usize| {
            i >= ls + 2
                && matches!(buf.char_at(i - 1), Some('x' | 'X'))
                && buf.char_at(i - 2) == Some('0')
        };
        // A *decimal* digit at or after point, which finds `0xff` too, through
        // its `0` — unless point is already among the letters of one, where
        // there is no decimal digit ahead to find and the run has to be picked
        // up by walking back.
        let hex_run = || {
            let mut i = buf.cursor.max(ls);
            while i > ls && hexd(i - 1) {
                i -= 1;
            }
            (buf.cursor < le && hexd(buf.cursor) && prefixed(i)).then_some(i)
        };
        let Some(seed) = (buf.cursor.max(ls)..le).find(|&i| dec(i)).or_else(hex_run) else {
            return vec![EditorCommand::Message("no number here".into())];
        };
        // Two ways this is hex: point is among the digits of one, or point is
        // on the `0` that introduces it.
        let mut left = seed;
        while left > ls && hexd(left - 1) {
            left -= 1;
        }
        let (mut start, hex) = match (
            prefixed(left),
            buf.char_at(seed) == Some('0')
                && matches!(buf.char_at(seed + 1), Some('x' | 'X'))
                && hexd(seed + 2),
        ) {
            (true, _) => (left, true),
            (false, true) => (seed + 2, true),
            (false, false) => (seed, false),
        };
        if !hex {
            while start > ls && dec(start - 1) {
                start -= 1;
            }
        }
        let mut end = start;
        while end < le && (if hex { hexd(end) } else { dec(end) }) {
            end += 1;
        }
        // A `-` in front is the number's sign and not an operator: `C-x` on
        // `-1` has to give `-2`, which is what anyone editing a table means.
        let negative = !hex && start > ls && buf.char_at(start - 1) == Some('-');
        let from = if negative { start - 1 } else { start };
        let text = buf.slice_string(start, end);
        let Ok(value) = i64::from_str_radix(&text, if hex { 16 } else { 10 }) else {
            return vec![EditorCommand::Message(format!("number too large: {text}"))];
        };
        let next = if negative { -value } else { value }.wrapping_add(by);
        // A number written with leading zeroes keeps its width, which is what
        // makes `C-a` usable on `009` and on a padded identifier.
        let width = match text.starts_with('0') && text.len() > 1 {
            true => text.len(),
            false => 0,
        };
        let out = match (hex, next < 0) {
            (true, _) => format!("{:0width$x}", next.max(0)),
            (false, true) => format!("-{:0width$}", -next),
            (false, false) => format!("{next:0width$}"),
        };
        // Written *before* the old digits are removed, and that order is not a
        // preference: in Normal mode the cursor clamps to the last character of
        // its line, so a `MoveTo` aimed at a gap the delete has just opened at
        // the end of a line lands one to the left of where it was asked for.
        let grew = out.chars().count();
        let at = from + grew;
        vec![
            EditorCommand::Checkpoint,
            EditorCommand::MoveTo(from),
            EditorCommand::InsertText(out),
            EditorCommand::DeleteRange(from + grew, end + grew),
            // vim leaves point on the number's last digit.
            EditorCommand::MoveTo(at.saturating_sub(1)),
        ]
    }
}

/// `g~`, per character. An iterator because a character's other case is not
/// always one character — German `ß` uppercases to `SS`, and dropping the
/// second one would silently eat text.
fn flip_case(c: char) -> Box<dyn Iterator<Item = char>> {
    if c.is_lowercase() {
        Box::new(c.to_uppercase())
    } else if c.is_uppercase() {
        Box::new(c.to_lowercase())
    } else {
        Box::new(std::iter::once(c))
    }
}
