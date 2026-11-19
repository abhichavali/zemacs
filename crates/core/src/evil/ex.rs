//! Ex lines (`:`): addresses and ranges, `:s`, `:g`/`:v`, `:m`/`:t`,
//! `:normal`, and the command table in `ex_command`.

use super::*;
use super::search::vim_replacement;

impl Editor {
    /// `:[range]s/pat/rep/[flags]` — `None` when the line is not a substitute.
    ///
    /// The whole substitution is one `Checkpoint`, one `DeleteRange` and one
    /// `InsertText` over the affected lines: the shape `rs_replace_region`
    /// uses, and the reason `u` reverses a `:%s` in one press instead of once
    /// per match. Building the new text first and splicing it in once is also
    /// the only version that is *correct* — every command in a returned batch
    /// is computed against the pre-edit buffer, so a loop of per-match deletes
    /// would aim every one of them at stale offsets.
    fn substitute(&mut self, rest: &str, lines: (usize, usize)) -> Option<Vec<EditorCommand>> {
        let mut head = rest.chars();
        if head.next() != Some('s') {
            return None;
        }
        // Vim takes any non-alphanumeric as the delimiter, which is what makes
        // `:s#a/b#c#` writable. Requiring one is also what keeps `:set` and
        // `:split` out of here.
        let delim = head
            .next()
            .filter(|c| !c.is_alphanumeric() && !c.is_whitespace())?;
        let parts = split_delim(&rest[1 + delim.len_utf8()..], delim);

        let mut global = false;
        let mut fold = false;
        for f in parts.get(2).map_or("", |s| s.as_str()).chars() {
            match f {
                'g' => global = true,
                'i' => fold = true,
                // ponytail: `c` (confirm) and `n` (count only) both want a
                // prompt whose answer comes *back*, which core has no shape
                // for. Refused rather than ignored — a silently dropped `c`
                // is a whole-buffer replace nobody agreed to.
                other => {
                    return Some(vec![EditorCommand::Message(format!(
                        "unsupported :s flag: {other}"
                    ))])
                }
            }
        }

        // An empty pattern means the last search, as in vim — `/foo` then
        // `:s//bar/` is the idiom, and it is free.
        let pat = match parts.first().map_or("", |s| s.as_str()) {
            "" => self.last_search.clone(),
            p => p.to_string(),
        };
        if pat.is_empty() {
            return Some(vec![EditorCommand::Message("no previous search".into())]);
        }
        let Some(re) = compile(&pat, fold) else {
            return Some(vec![EditorCommand::Message(format!("bad pattern: {pat}"))]);
        };
        self.last_search = pat.clone();
        let rep = vim_replacement(parts.get(1).map_or("", |s| s.as_str()));

        let (first, last) = lines;
        let (start, end) = (self.buffer.line_start(first), self.buffer.line_end(last));
        let region = self.buffer.slice_string(start, end);

        // Line by line, because `:s` is a line-oriented command: without `g` it
        // is the *first* match on each line, and `^`/`$` anchor to the line and
        // not to the region.
        let mut count = 0usize;
        let mut changed = None;
        let mut out: Vec<String> = Vec::new();
        for text in region.split('\n') {
            let hits = re.find_iter(text).count();
            if hits == 0 {
                out.push(text.to_string());
                continue;
            }
            count += if global { hits } else { 1 };
            changed = Some(out.len());
            let new = match global {
                true => re.replace_all(text, rep.as_str()),
                false => re.replace(text, rep.as_str()),
            };
            out.push(new.into_owned());
        }
        let Some(changed) = changed else {
            return Some(vec![EditorCommand::Message(format!(
                "pattern not found: {pat}"
            ))]);
        };
        // vim leaves the cursor on the last line it touched, which for `:%s` is
        // the difference between "it worked" and being thrown to the top of the
        // file. Counted in the *new* text, since that is what will be there.
        let at = start + out[..changed].iter().map(|l| l.chars().count() + 1).sum::<usize>();

        let mut cmds = Vec::new();
        if self.mode.is_visual() {
            cmds.push(EditorCommand::SetMode(Mode::Normal));
        }
        cmds.extend([
            EditorCommand::Checkpoint,
            EditorCommand::DeleteRange(start, end),
            // `DeleteRange` leaves the cursor at `start` — except on an empty
            // range, which it refuses outright. Say it, rather than relying on
            // it, or `:s/^/# /` on a blank line inserts wherever point was.
            EditorCommand::MoveTo(start),
            EditorCommand::InsertText(out.join("\n")),
            EditorCommand::MoveTo(at),
            EditorCommand::Message(match count {
                1 => "1 substitution".to_string(),
                n => format!("{n} substitutions"),
            }),
        ]);
        Some(cmds)
    }

    /// An inclusive line range as the char range an operator wants — the whole
    /// of the last line, its newline included, exactly as `dd` takes it.
    fn line_bounds(&self, (first, last): (usize, usize)) -> (usize, usize) {
        (
            self.buffer.line_start(first),
            (self.buffer.line_end(last) + 1).min(self.buffer.len_chars()),
        )
    }

    /// `:m` and `:t` — move or copy the range to just after `dest`.
    ///
    /// One `InsertText` and at most one `DeleteRange`, and the delete goes
    /// *first* when it is above the destination: every command in a batch is
    /// measured against the pre-edit buffer, so the two orders are not the same
    /// batch and only one of them lands the text where it was asked for.
    fn ex_move(&mut self, lines: (usize, usize), dest: &str, cut: bool) -> Vec<EditorCommand> {
        let Some((to, _)) = self.ex_addr(dest.trim()) else {
            return vec![EditorCommand::Message(format!("bad address: {dest}"))];
        };
        // `:m0` is "to the very top", which is the one address that is *before*
        // a line rather than after it.
        let above = dest.trim() == "0";
        let (start, end) = self.line_bounds(lines);
        if cut && (lines.0..=lines.1).contains(&to) {
            return vec![EditorCommand::Message("cannot move a range into itself".into())];
        }
        let text = self.buffer.slice_string(start, end);
        let at = match above {
            true => 0,
            false => self.line_bounds((to, to)).1,
        };
        let mut cmds = vec![EditorCommand::Checkpoint];
        // Below the range: delete first, and the destination slides up by what
        // the delete removed. Above it: insert first, for the mirror reason.
        if cut && at > start {
            cmds.push(EditorCommand::DeleteRange(start, end));
            cmds.push(EditorCommand::MoveTo(at - (end - start)));
            cmds.push(EditorCommand::InsertText(text));
            cmds.push(EditorCommand::MoveTo(at - (end - start)));
        } else {
            cmds.push(EditorCommand::MoveTo(at));
            cmds.push(EditorCommand::InsertText(text.clone()));
            if cut {
                cmds.push(EditorCommand::DeleteRange(
                    start + text.chars().count(),
                    end + text.chars().count(),
                ));
            }
            cmds.push(EditorCommand::MoveTo(at));
        }
        cmds
    }

    /// `count` lines starting at the cursor's, as an inclusive line range.
    fn line_range(&self, count: usize) -> (usize, usize) {
        let (line, _) = self.buffer.cursor_line_col();
        let last = self.buffer.last_line();
        (line, (line + count.max(1) - 1).min(last))
    }

    /// The inclusive line range of the visual selection, if there is one.
    fn selection_lines(&self) -> Option<(usize, usize)> {
        let (a, b) = self.selection()?;
        Some((self.buffer.line_of(a), self.buffer.line_of(b.saturating_sub(1))))
    }

    /// One ex address — `.`, `$`, a number, `'a`, and `+n`/`-n` off any of
    /// them. Answers the line and what is left of the string.
    ///
    /// ponytail: no `/pat/` address. It is the one form that needs the search
    /// engine rather than arithmetic, and `:g` covers what people reach for it
    /// to do.
    fn ex_addr<'a>(&self, s: &'a str) -> Option<(usize, &'a str)> {
        let here = self.buffer.line_of(self.buffer.cursor);
        let (mut line, mut rest) = match s.chars().next()? {
            '.' => (here, &s[1..]),
            '$' => (self.buffer.last_line(), &s[1..]),
            '\'' => {
                let name = s[1..].chars().next()?;
                let at = self.mark_at(name)?;
                (self.buffer.line_of(at), &s[1 + name.len_utf8()..])
            }
            c if c.is_ascii_digit() => {
                let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                // Ex counts from 1 and everything here counts from 0. `:0` is
                // vim's "before the first line", which as a *line* is the first.
                let n: usize = s[..digits].parse().ok()?;
                (n.saturating_sub(1), &s[digits..])
            }
            // A bare `+3` or `-2` is measured from the current line.
            '+' | '-' => (here, s),
            _ => return None,
        };
        while let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
            let tail = &rest[1..];
            let digits = tail.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let by: usize = tail[..digits].parse().unwrap_or(1);
            line = match sign {
                '+' => line + by,
                _ => line.saturating_sub(by),
            };
            rest = &tail[digits..];
        }
        Some((line.min(self.buffer.last_line()), rest))
    }

    /// `[range]` in front of an ex command, as an inclusive pair of lines and
    /// the rest of the line. `None` means there was no range at all, which is
    /// not the same as an empty one: `:d` deletes the current line and `:%d`
    /// the buffer, and only the second of those is a range.
    fn ex_range<'a>(&self, s: &'a str) -> (Option<(usize, usize)>, &'a str) {
        if let Some(rest) = s.strip_prefix('%') {
            return (Some((0, self.buffer.last_line())), rest);
        }
        // `'<,'>`, which `:` in visual mode types for you. Answered from the
        // selection rather than through `ex_addr` twice, because the marks are
        // set on the way *out* of visual mode and this is read on the way in.
        if let Some(rest) = s.strip_prefix("'<,'>") {
            return (self.selection_lines().or(self.vim.last_selection.map(|(a, b)| {
                (
                    self.buffer.line_of(a),
                    self.buffer.line_of(b.saturating_sub(1)),
                )
            })), rest);
        }
        let Some((first, rest)) = self.ex_addr(s) else {
            return (None, s);
        };
        match rest.strip_prefix(',') {
            Some(tail) => match self.ex_addr(tail) {
                Some((last, rest)) => (Some((first.min(last), first.max(last))), rest),
                None => (Some((first, first)), tail),
            },
            None => (Some((first, first)), rest),
        }
    }

    /// `:[range]g/pat/cmd` — run `cmd` on every line the pattern matches, and
    /// `:v` on every one it does not.
    ///
    /// Bottom-up, and applying as it goes: `cmd` is nearly always `d`, so every
    /// line after the one just handled has moved. Working backwards means no
    /// line has moved by the time its turn comes, and it is the same argument
    /// [`Editor::op_block`] makes about a rectangle.
    ///
    /// This is the second place in the file that applies rather than returning
    /// — see [`Editor::run_keys`] for the first, and for why that is allowed:
    /// `apply` is still the only writer, with the loop driven from here.
    fn ex_global(
        &mut self,
        (first, last): (usize, usize),
        rest: &str,
        invert: bool,
    ) -> Vec<EditorCommand> {
        let mut head = rest.chars();
        let Some(delim) = head.next().filter(|c| !c.is_alphanumeric() && !c.is_whitespace()) else {
            return vec![EditorCommand::Message("usage: :g/pattern/command".into())];
        };
        let parts = split_delim(&rest[delim.len_utf8()..], delim);
        let pat = match parts.first().map_or("", |s| s.as_str()) {
            "" => self.last_search.clone(),
            p => p.to_string(),
        };
        let Some(re) = compile(&pat, false) else {
            return vec![EditorCommand::Message(format!("bad pattern: {pat}"))];
        };
        self.last_search = pat.clone();
        // Everything after the pattern is the command, delimiters and all:
        // `:g/x/s/a/b/` has three more of them and they belong to the `:s`.
        let cmd = match parts[1..].join(&delim.to_string()) {
            c if c.trim().is_empty() => "d".to_string(),
            c => c,
        };
        let hits: Vec<usize> = (first..=last)
            .filter(|&l| {
                let text = self
                    .buffer
                    .slice_string(self.buffer.line_start(l), self.buffer.line_end(l));
                re.is_match(&text) != invert
            })
            .collect();
        if hits.is_empty() {
            return vec![EditorCommand::Message(format!("pattern not found: {pat}"))];
        }
        let n = hits.len();
        let mut out = Vec::new();
        for line in hits.into_iter().rev() {
            self.apply(EditorCommand::MoveTo(self.buffer.first_non_blank(line)));
            for c in self.ex_command(&cmd) {
                match c.needs_app() {
                    true => out.push(c),
                    false => self.apply(c),
                }
            }
        }
        out.push(EditorCommand::Message(format!("{n} lines")));
        out
    }

    /// `:[range]normal {keys}` — the keys, on every line of the range.
    ///
    /// The Esc on the end is vim's: `:normal` leaves no half-typed command
    /// behind, so `:normal A;` closes its own insert session.
    fn ex_normal(&mut self, range: Option<(usize, usize)>, keys: &str) -> Vec<EditorCommand> {
        let mut typed: Vec<Key> = keys.chars().map(Key::Char).collect();
        typed.push(Key::Esc);
        let Some((first, last)) = range else {
            return self.run_keys(&typed, 1);
        };
        let mut out = Vec::new();
        for line in (first..=last).rev() {
            if line > self.buffer.last_line() {
                continue;
            }
            self.apply(EditorCommand::MoveTo(self.buffer.line_start(line)));
            out.extend(self.run_keys(&typed, 1));
        }
        out
    }

    pub(super) fn ex_command(&mut self, line: &str) -> Vec<EditorCommand> {
        let line = line.trim();
        // `:!cmd` — vim's shell escape, and like `:s` it has to be read before
        // the split below, since `:!wc -l` is one command line and not a verb
        // with an argument.
        //
        // Handed to the app because core owns no processes. What happens there
        // is `Term::shell`: run through `$SHELL -c` — so a pipe, an alias and a
        // redirect all mean what they say — and *reported* in the echo area
        // rather than opened. `:!` is a thing you want done; the shell is still
        // there for the commands you want to sit in front of.
        //
        // ponytail: no filter form. `:%!sort` in vim replaces the range with the
        // command's output, which needs the range fed in as stdin and the result
        // read back — a synchronous spawn plus a new `EditorCommand`, where this
        // is one line. Worth building the first time someone reaches for it.
        if let Some(cmd) = line.strip_prefix('!') {
            let cmd = cmd.trim();
            return match cmd.is_empty() {
                true => vec![EditorCommand::Message("usage: :!<command>".into())],
                false => vec![EditorCommand::Term(format!("shell:{cmd}"))],
            };
        }
        // The range comes off the front of every command that takes one, and
        // `None` — no range typed at all — is not the same as the current line:
        // `:d` deletes this line and `:%d` the buffer, but only `:normal` with
        // a range runs more than once.
        let (range, rest) = self.ex_range(line);
        let rest = rest.trim_start();
        let lines = range.unwrap_or_else(|| self.line_range(1));
        // Substitute before the split below: `s/a/b/g` has no whitespace in it,
        // so the generic parse would take the whole line for a command name.
        if let Some(cmds) = self.substitute(rest, lines) {
            return cmds;
        }
        // The command name is its leading letters and nothing else: ex does not
        // want a space in front of an argument, so `:m0`, `:b2` and `:q!` are
        // one token each and splitting on whitespace read all three as a verb
        // nobody has heard of.
        let name = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let (cmd, tail) = rest.split_at(name);
        let bang = tail.starts_with('!');
        let arg = tail.trim_start_matches('!').trim();
        // `:g` and `:v` take the pattern with no space in front of it, so they
        // are read before the split and default to the whole buffer rather than
        // to the current line — `:g/x/d` on one line is nobody's intention.
        let whole = range.unwrap_or((0, self.buffer.last_line()));
        if let Some(pat) = global_arg(rest, "global", 'g') {
            return self.ex_global(whole, pat, false);
        }
        if let Some(pat) = global_arg(rest, "vglobal", 'v') {
            return self.ex_global(whole, pat, true);
        }
        match cmd {
            // A bare range is "go to that line", which is how `:42` works.
            "" if range.is_some() => {
                self.push_jump();
                vec![EditorCommand::MoveTo(self.buffer.first_non_blank(lines.1))]
            }
            "" => vec![],
            // The line-oriented verbs, which are the operators under another
            // name: `:d` is `dd` over a range you can name without going there.
            "d" | "delete" | "y" | "yank" => {
                let (start, end) = self.line_bounds(lines);
                let op = match cmd.starts_with('d') {
                    true => Op::Delete,
                    false => Op::Yank,
                };
                let mut cmds = match self.mode.is_visual() {
                    true => vec![EditorCommand::SetMode(Mode::Normal)],
                    false => vec![],
                };
                cmds.extend(self.operate(op, start, end, true));
                cmds
            }
            // `:m` moves the range and `:t`/`:co` copies it, both to *after*
            // the address given — and `:m0` is "to the top", which is why the
            // destination is read as an address rather than as a line number.
            "m" | "move" | "t" | "co" | "copy" => self.ex_move(lines, arg, cmd.starts_with('m')),
            "normal" | "norm" => self.ex_normal(range, arg),
            // vim's `:noh`: stop highlighting, which here is "forget the
            // pattern", since the highlight is drawn from `last_search`.
            "noh" | "nohl" | "nohlsearch" => {
                self.last_search.clear();
                vec![EditorCommand::Message(String::new())]
            }
            // ponytail: no `:only`, and no `:new`/`:vnew`. The first wants
            // "close every window but this one" and the second "a split
            // showing an empty buffer", and core has a command for neither —
            // `CloseWindow` closes the *focused* one, so `:only` spelled with
            // it would close exactly the window you meant to keep.
            "sp" | "split" => vec![EditorCommand::SplitWindow(frame::Split::Rows)],
            "vs" | "vsp" | "vsplit" => vec![EditorCommand::SplitWindow(frame::Split::Columns)],
            "clo" | "close" => vec![EditorCommand::CloseWindow],
            "b" | "bu" | "buf" | "buffer" if arg.is_empty() => {
                self.open_prompt(PromptKind::Buffer);
                vec![]
            }
            // By name, and by index when the name is a number — which is what
            // `:b2` means and what makes the switcher's list addressable.
            "b" | "bu" | "buf" | "buffer" => match arg.parse::<usize>() {
                Ok(i) => vec![EditorCommand::SwitchBuffer(i)],
                Err(_) => match self.buffer_names().iter().position(|n| n.contains(arg)) {
                    Some(i) => vec![EditorCommand::SwitchBuffer(i)],
                    None => vec![EditorCommand::Message(format!("no such buffer: {arg}"))],
                },
            },
            "bn" | "bnext" => vec![EditorCommand::SwitchBuffer(1)],
            "bp" | "bprev" | "bprevious" | "bN" => {
                vec![EditorCommand::SwitchBuffer(self.buffer_names().len().saturating_sub(1))]
            }
            "bd" | "bdelete" => vec![EditorCommand::KillBuffer(0)],
            // vim's `:q` closes the *window*, and reaches the application only
            // when there is nothing smaller left to close. That is the ordering
            // worth having: closing a split is something you do constantly and
            // quitting is something you do once, so the common gesture must not
            // be the destructive one.
            //
            // Decided here rather than by chaining commands, because every
            // command in a returned batch is computed against the *pre-edit*
            // state — a `CloseWindow` followed by a conditional quit would ask
            // its question of the world before the close happened.
            //
            // `:q!` and `:quit` stay unconditional: `!` is vim's "I mean it",
            // and typing the whole word is not something a hand does by
            // accident.
            "q" if !bang && self.frame().windows.len() > 1 => vec![EditorCommand::CloseWindow],
            "q" if !bang && self.frames.len() > 1 => vec![EditorCommand::CloseFrame],
            "q" | "quit" => vec![EditorCommand::Quit],
            "w" => vec![EditorCommand::SaveFile(
                (!arg.is_empty()).then(|| PathBuf::from(arg)),
            )],
            "wq" | "x" => vec![
                EditorCommand::SaveFile((!arg.is_empty()).then(|| PathBuf::from(arg))),
                EditorCommand::Quit,
            ],
            "e" | "edit" => {
                if arg.is_empty() {
                    vec![EditorCommand::Message("usage: :e <path>".into())]
                } else {
                    vec![EditorCommand::OpenFile(PathBuf::from(expand_tilde(arg)))]
                }
            }
            "dashboard" => vec![EditorCommand::ShowDashboard],
            "lisp" | "eval" => {
                if arg.is_empty() {
                    vec![EditorCommand::Message("usage: :lisp <form>".into())]
                } else {
                    vec![EditorCommand::CallLisp(arg.to_string())]
                }
            }
            other => vec![EditorCommand::Message(format!("unknown command: :{other}"))],
        }
    }
}

/// Split on unescaped `delim`, dropping the backslash from `\<delim>` only.
///
/// Every other escape has to reach the engine intact — `\/` is a literal slash
/// in `:s/a\/b/c/`, but `\.` is still "any dot" and must not become one.
fn split_delim(s: &str, delim: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut escaped = false;
    for c in s.chars() {
        let tail = parts.last_mut().expect("never empty");
        match (escaped, c) {
            (true, c) => {
                if c != delim {
                    tail.push('\\');
                }
                tail.push(c);
                escaped = false;
            }
            (false, '\\') => escaped = true,
            (false, c) if c == delim => parts.push(String::new()),
            (false, c) => tail.push(c),
        }
    }
    if escaped {
        parts.last_mut().expect("never empty").push('\\');
    }
    parts
}

/// The pattern part of `:g` or `:v`, or `None` when the line merely begins
/// with the same letter — `:vsplit` is not a `:v`, and the delimiter is what
/// tells the two apart.
fn global_arg<'a>(rest: &'a str, long: &str, short: char) -> Option<&'a str> {
    let tail = rest
        .strip_prefix(long)
        .or_else(|| rest.strip_prefix(short))?;
    tail.starts_with(|c: char| !c.is_alphanumeric() && !c.is_whitespace())
        .then_some(tail)
}

pub(super) fn expand_tilde(p: &str) -> String {
    match p.strip_prefix("~/") {
        Some(rest) => match std::env::var_os("HOME") {
            Some(home) => format!("{}/{rest}", home.to_string_lossy()),
            None => p.to_string(),
        },
        None => p.to_string(),
    }
}
