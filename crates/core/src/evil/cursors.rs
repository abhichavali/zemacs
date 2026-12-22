//! Several cursors at once.
//!
//! `Buffer::cursor` is one of them, the *lead*: the view follows it, prompts
//! and Lisp see only it, and everything written against one cursor goes on
//! meaning it. The rest are [`Caret`]s on the buffer. A key is typed at each in
//! turn, top to bottom, by swapping that caret's state into the slots the
//! grammar already reads (`cursor`, `mode`, `visual_anchor`, the unnamed
//! register, `Vim`) and running the one-cursor grammar unchanged. So a motion,
//! an operator, `.` or a macro needs no second implementation: with N cursors
//! it is N ordinary keystrokes, each applied before the next is decided, and
//! `Buffer::splice` moves the cursors that are waiting the way it moves markers.
//!
//! What is one editor's rather than one cursor's stays put through the swap:
//! named registers, marks, macros and the jump list are the lead's.

use super::motion::class_at;
use super::*;

/// How many cursors there may be.
///
/// ponytail: a key costs the square of this, since every cursor's edit moves
/// all the others. At a thousand that is 8 ms for a letter typed, and 25 for a
/// motion; ten thousand is not typing any more. One pass that computes every
/// edit against the old text and splices them together is the upgrade, and
/// means giving up running the one-cursor grammar as it is.
const LIMIT: usize = 1000;

/// What `EditorCommand::Cursors` does to the set of cursors.
#[derive(Clone, Debug, PartialEq)]
pub enum Cursors {
    /// ⌘D: select the word under the cursor; then, a cursor on the next place
    /// that says the same.
    Next,
    /// The same, letting go of the place the lead is on.
    Skip,
    /// Every place that says the same.
    All,
    /// A cursor on the line under the lowest one, or over the highest.
    Below,
    Above,
    /// One on each line of the selection.
    Lines,
    /// ⌥-click: one here, or not here any more.
    Toggle(usize),
    /// Exactly these, lead first. Empty leaves one, where it is.
    Set(Vec<usize>),
    Clear,
}

/// A cursor other than the lead: what one keystroke's worth of grammar reads
/// and writes, parked until its turn.
#[derive(Clone, Default)]
pub(crate) struct Caret {
    pub(crate) at: usize,
    pub(crate) anchor: Option<usize>,
    /// Its own, though all of them agree nearly always: `cw` where there is
    /// nothing to change leaves that one cursor in Normal, and what is typed
    /// next must not be read there as commands. See [`Editor::at_each`].
    mode: Mode,
    col: Option<usize>,
    register: std::sync::Arc<str>,
    linewise: bool,
    pending: Pending,
    vim: Vim,
    /// Which of them the lead is, while it is in the list with the others.
    lead: bool,
    /// Another cursor's edit took in this one whole. See [`Editor::cover`].
    done: bool,
}

impl Caret {
    pub(crate) fn set_register(&mut self, text: &std::sync::Arc<str>, linewise: bool) {
        (self.register, self.linewise) = (text.clone(), linewise);
    }

    /// Follow an edit made somewhere else, riding along with the character it is
    /// on. The remembered selections too, or `gv` finds them where they were
    /// before the cursors above had their turn.
    pub(crate) fn adjust(&mut self, start: usize, removed: usize, inserted: usize) {
        let moved = |at: &mut usize| {
            *at = crate::marker::adjust_pos(*at, Insertion::Advance, start, removed, inserted)
        };
        moved(&mut self.at);
        self.anchor.iter_mut().for_each(moved);
        for (a, b) in self.vim.last_selection.iter_mut().chain(&mut self.vim.whole) {
            moved(a);
            moved(b);
        }
    }

    /// The stretch it covers, both ends included. A block is several stretches
    /// and shares lines with its neighbours by design, so it counts as a point.
    fn ends(&self) -> (usize, usize) {
        match self.anchor {
            Some(a) if self.mode != Mode::VisualBlock => (a.min(self.at), a.max(self.at)),
            _ => (self.at, self.at),
        }
    }
}

/// A command being carried out at every cursor.
#[derive(Default)]
pub(crate) struct Fan {
    /// The turn being taken is not the lead's.
    extra: bool,
    /// The document has been saved for undo, so nobody else need: all the
    /// cursors' edits are one step.
    pub(crate) saved: bool,
}

/// The commands that belong to whichever cursor asked. Everything else — a Lisp
/// call, a prompt's answer, undo, a window split — happens once, for the lead.
pub(super) fn per_cursor(cmd: &EditorCommand) -> bool {
    use EditorCommand::*;
    matches!(
        cmd,
        Checkpoint
            | InsertChar(_)
            | InsertText(_)
            | InsertNewline
            | InsertAt(..)
            | DeleteBackward
            | DeleteForward
            | DeleteRange(..)
            | Yank { .. }
            | SetRegister { .. }
            | Paste { .. }
            | MoveCursor(_)
            | MoveTo(_)
            | SetMode(_)
    )
}

impl Editor {
    /// Every cursor's offset, the lead's first.
    pub fn cursors(&self) -> Vec<usize> {
        std::iter::once(self.buffer.cursor)
            .chain(self.other_cursors())
            .collect()
    }

    /// Every cursor's offset but the lead's.
    pub fn other_cursors(&self) -> impl Iterator<Item = usize> + '_ {
        self.buffer.carets.iter().map(|c| c.at)
    }

    /// True during the turn of a cursor that is not the lead, which leaves
    /// alone whatever there is only one of.
    pub(super) fn extra(&self) -> bool {
        self.fan.as_ref().is_some_and(|f| f.extra)
    }

    /// Whether `key` is typed at every cursor rather than at one.
    ///
    /// Lets the others go where the answer can never be yes again: a terminal
    /// or a dashboard, and `<esc>` with nothing left for it to cancel.
    pub(super) fn fans_out(&mut self, key: Key) -> bool {
        if self.buffer.carets.is_empty() || self.fan.is_some() {
            return false;
        }
        if self.prompt.is_some() || self.ace.is_some() || self.grab_key.is_some() {
            return false;
        }
        // These answer the completion popup, and there is one popup. Typed at
        // the others they would be a tab and a newline.
        if matches!(key, Key::Tab | Key::BackTab | Key::Enter)
            && self.completion().is_some_and(|c| !c.accepting)
        {
            return false;
        }
        let editing = matches!(self.mode, Mode::Normal | Mode::Insert) || self.mode.is_visual();
        let idle = self.mode == Mode::Normal
            && self.pending.hint().is_empty()
            && self.vim.pending.is_none();
        if !editing || (key == Key::Esc && idle) {
            self.buffer.carets.clear();
        }
        !self.buffer.carets.is_empty()
    }

    /// Take a turn at every cursor, applying what each decided before the next
    /// decides anything, and answer with what is left for the app to do.
    ///
    /// A cursor whose mode is not the lead's sits the key out, and joins in
    /// again when the lead is back in Normal.
    pub(super) fn at_each(
        &mut self,
        mut turn: impl FnMut(&mut Self) -> Vec<EditorCommand>,
    ) -> Vec<EditorCommand> {
        let mode = self.mode;
        self.gather();
        let lead = self.lead();
        let mut others: Vec<usize> = self.other_cursors().collect();
        let before = (others.remove(lead), others);
        self.fan = Some(Fan::default());
        let mut rest = Vec::new();
        for i in 0..self.buffer.carets.len() {
            let c = &mut self.buffer.carets[i];
            if c.done || c.mode != mode {
                continue;
            }
            let extra = !std::mem::take(&mut c.lead);
            if let Some(f) = self.fan.as_mut() {
                f.extra = extra;
            }
            // What a key does to the view, the echo area and the search is the
            // lead's doing.
            let shared = extra.then(|| {
                (
                    (self.scroll, self.scroll_row, self.scroll_px),
                    self.status.clone(),
                    (self.last_search.clone(), self.search_backward),
                )
            });
            self.trade(i);
            let (mine, once): (Vec<_>, Vec<_>) = turn(self).into_iter().partition(per_cursor);
            for cmd in mine {
                self.apply(cmd);
            }
            self.trade(i);
            // Asked again: it is the lead now if it took the lead in.
            let extra = self.extra();
            let c = &mut self.buffer.carets[i];
            (c.lead, c.done) = (!extra, false);
            match shared {
                Some((view, status, search)) if extra => {
                    (self.scroll, self.scroll_row, self.scroll_px) = view;
                    self.status = status;
                    (self.last_search, self.search_backward) = search;
                }
                _ => rest = once,
            }
        }
        if self.fan.take().is_some_and(|f| f.saved) {
            if let Some(s) = self.buffer.undo.last_mut() {
                (s.cursor, s.carets) = before;
            }
        }
        self.release();
        // These two move point, or act on lines rather than at it.
        if self
            .prompt
            .as_ref()
            .is_some_and(|p| matches!(p.kind, PromptKind::Ex | PromptKind::Search | PromptKind::Line))
        {
            self.buffer.carets.clear();
        }
        rest
    }

    /// An operator is about to change `[start, end)`: a cursor whose own
    /// stretch is inside is spoken for, and does not get another turn.
    ///
    /// Without this `dd` with two cursors on one line deletes that line and
    /// then the one that moved up under the second cursor. When it is the lead
    /// that is taken in, whoever took it is the lead from here on.
    ///
    /// ponytail: a cursor *above* has had its turn by now, so `db` or `d0` at
    /// two places in one word deletes from each rather than their union.
    pub(super) fn cover(&mut self, start: usize, end: usize) {
        for c in &mut self.buffer.carets {
            let (a, b) = c.ends();
            if start <= a && b < end {
                c.done = true;
                if std::mem::take(&mut c.lead) {
                    if let Some(f) = self.fan.as_mut() {
                        f.extra = false;
                    }
                }
            }
        }
    }

    /// Swap caret `i` with the live slots.
    fn trade(&mut self, i: usize) {
        use std::mem::swap;
        let c = &mut self.buffer.carets[i];
        swap(&mut self.buffer.cursor, &mut c.at);
        swap(&mut self.visual_anchor, &mut c.anchor);
        swap(&mut self.mode, &mut c.mode);
        swap(&mut self.desired_col, &mut c.col);
        swap(&mut self.register, &mut c.register);
        swap(&mut self.register_linewise, &mut c.linewise);
        swap(&mut self.pending, &mut c.pending);
        swap(&mut self.vim, &mut c.vim);
        // Back again: one of each, however many cursors. It is also what keeps
        // a `Caret` cheap to clone — the big tables are never in one.
        swap(&mut self.vim.registers, &mut c.vim.registers);
        swap(&mut self.vim.macros, &mut c.vim.macros);
        swap(&mut self.vim.marks, &mut c.vim.marks);
        swap(&mut self.vim.jumps, &mut c.vim.jumps);
        swap(&mut self.vim.jump_at, &mut c.vim.jump_at);
        swap(&mut self.vim.re_cache, &mut c.vim.re_cache);
    }

    fn lead(&self) -> usize {
        self.buffer.carets.iter().position(|c| c.lead).unwrap_or(0)
    }

    /// Put the lead in the list with the others, in order.
    ///
    /// Whatever has happened since they were last together — a hook, a Lisp
    /// command, a click — happened to the lead alone, so this is also where the
    /// others fall in with it.
    fn gather(&mut self) {
        self.buffer.carets.insert(0, Caret::default());
        self.trade(0);
        let normal = self.buffer.carets[0].mode == Mode::Normal;
        let idle = self.buffer.carets[0].pending.hint().is_empty();
        for c in &mut self.buffer.carets {
            c.lead = false;
            if normal {
                (c.mode, c.anchor) = (Mode::Normal, None);
            }
            if idle {
                c.pending.clear();
            }
        }
        self.buffer.carets[0].lead = true;
        self.settle();
    }

    /// Take the lead out of the list again and make it the live one.
    fn release(&mut self) {
        self.settle();
        let mut i = self.lead();
        // An operator with nothing to work on leaves its cursor in Normal. If
        // that was the lead, someone who *is* inserting has to take over, or
        // the text typed next is read as commands.
        if self.buffer.carets[i].mode == Mode::Normal {
            let typing = self.buffer.carets.iter().position(|c| c.mode == Mode::Insert);
            i = typing.unwrap_or(i);
        }
        self.trade(i);
        self.buffer.carets.remove(i);
        self.ensure_cursor_visible();
    }

    /// Put the gathered cursors in order, and make one of any that ran into
    /// each other — two selections that meet become one selection.
    fn settle(&mut self) {
        // Someone else's edit can leave a cursor past the end of its line, or
        // on one a fold has just hidden.
        for i in 0..self.buffer.carets.len() {
            self.trade(i);
            self.clamp_cursor();
            self.trade(i);
        }
        let mut all = std::mem::take(&mut self.buffer.carets);
        all.retain(|c| !c.done);
        all.sort_by_key(Caret::ends);
        let mut kept: Vec<Caret> = Vec::with_capacity(all.len());
        for mut c in all {
            let Some(last) = kept.last_mut() else {
                kept.push(c);
                continue;
            };
            let ((lo, hi), (a, b)) = (last.ends(), c.ends());
            let meet = match c.mode == Mode::VisualLine {
                true => self.buffer.line_of(a) <= self.buffer.line_of(hi),
                false => a <= hi,
            };
            if !meet {
                kept.push(c);
                continue;
            }
            if c.lead {
                std::mem::swap(last, &mut c);
            }
            if let (Some(anchor), true) = (last.anchor.as_mut(), last.mode != Mode::VisualBlock) {
                let hi = hi.max(b);
                (*anchor, last.at) = match *anchor <= last.at {
                    true => (lo, hi),
                    false => (hi, lo),
                };
            }
        }
        self.buffer.carets = kept;
    }

    // --- choosing where they are ------------------------------------------

    /// What a key bound to one of these answers with.
    ///
    /// Choosing cursors is not a change, so `.` is not told about the key: it
    /// repeats what was then done at each of them.
    pub(super) fn cursors_cmd(&mut self, what: Cursors) -> Vec<EditorCommand> {
        self.vim.just_repeated = true;
        vec![EditorCommand::Cursors(what)]
    }

    /// `EditorCommand::Cursors`.
    pub(crate) fn set_cursors(&mut self, what: Cursors) {
        if !(matches!(self.mode, Mode::Normal | Mode::Insert) || self.mode.is_visual()) {
            self.status = "one cursor is all there is here".into();
            return;
        }
        let done = match what {
            Cursors::Next | Cursors::Skip | Cursors::All => self.by_text(what),
            Cursors::Below => self.by_line(true),
            Cursors::Above => self.by_line(false),
            Cursors::Lines => self.each_line(),
            Cursors::Toggle(at) => {
                self.toggle(at);
                Ok(())
            }
            Cursors::Set(at) => self.place(&at),
            Cursors::Clear => self.place(&[]),
        };
        self.status = match (done, self.buffer.carets.len() + 1) {
            (Err(why), _) => why.into(),
            (_, 1) => "1 cursor".into(),
            (_, n) => format!("{n} cursors"),
        };
    }

    /// Cursors at exactly these offsets, the first of them the lead.
    fn place(&mut self, at: &[usize]) -> Result<(), &'static str> {
        if at.len() > LIMIT {
            return Err("too many places for a cursor on each");
        }
        self.buffer.carets.clear();
        let Some((&lead, rest)) = at.split_first() else {
            return Ok(());
        };
        let end = self.buffer.len_chars();
        self.buffer.cursor = lead.min(end);
        if self.mode.is_visual() {
            self.visual_anchor = Some(self.buffer.cursor);
        }
        self.gather();
        let one = Caret { lead: false, ..self.buffer.carets[0].clone() };
        self.buffer.carets.extend(rest.iter().map(|&at| {
            let at = at.min(end);
            Caret { at, anchor: one.anchor.map(|_| at), ..one.clone() }
        }));
        self.release();
        Ok(())
    }

    fn toggle(&mut self, at: usize) {
        self.gather();
        let all = &mut self.buffer.carets;
        match all.iter().position(|c| c.at == at) {
            // The last one stays: there is always somewhere typing goes.
            Some(_) if all.len() == 1 => {}
            Some(i) => {
                let gone = all.remove(i);
                let next = i.min(all.len() - 1);
                all[next].lead |= gone.lead;
            }
            None if all.len() < LIMIT => {
                let lead = all.iter().position(|c| c.lead).unwrap_or(0);
                let new = all[lead].clone();
                all[lead].lead = false;
                all.push(Caret { at, anchor: new.anchor.map(|_| at), ..new });
            }
            None => {}
        }
        self.release();
    }

    /// ⌘D and its two relatives.
    ///
    /// Started from a bare word it finds that word and not the middle of a
    /// longer one; started from a selection it finds the text. Which of the two
    /// it was is remembered as the range the word had, so moving the selection
    /// by hand is enough to make it text again.
    fn by_text(&mut self, what: Cursors) -> Result<(), &'static str> {
        match self.mode {
            Mode::VisualBlock => return Err("not from a block selection"),
            Mode::Insert => return Err("not while inserting"),
            _ => {}
        }
        if !self.mode.is_visual() {
            if self.word_range(self.buffer.cursor).is_none() {
                return Err("no word here");
            }
            self.gather();
            for i in 0..self.buffer.carets.len() {
                let Some((start, end)) = self.word_range(self.buffer.carets[i].at) else {
                    continue;
                };
                let c = &mut self.buffer.carets[i];
                (c.mode, c.anchor, c.at) = (Mode::Visual, Some(start), end - 1);
                c.vim.whole = Some((start, end));
                // So that `.` after `⌘D ⌘D c new <esc>` is `ciw new`, which is
                // what was done, rather than another cursor.
                c.vim.candidate = "viw".chars().map(Key::Char).collect();
                c.vim.dirty = false;
            }
            self.release();
            if what != Cursors::All {
                return Ok(());
            }
        }
        let Some((start, end)) = self.selection() else {
            return Err("nothing selected");
        };
        let hits = self.same_text(start, end, self.vim.whole == Some((start, end)));
        let taken = self.selection_ranges();
        let free = |h: usize| !taken.iter().any(|&(a, b)| h < b && a < h + (end - start));
        let wanted: Vec<usize> = match what {
            Cursors::All => hits.into_iter().filter(|&h| free(h)).collect(),
            // The nearest one down the page, then round the end of it.
            _ => hits
                .into_iter()
                .filter(|&h| free(h))
                .min_by_key(|&h| (h < start, h))
                .into_iter()
                .collect(),
        };
        if wanted.is_empty() {
            return Err("no more places like it");
        }
        if self.buffer.carets.len() + 1 + wanted.len() > LIMIT {
            return Err("too many places for a cursor on each");
        }
        self.gather();
        let lead = self.lead();
        let new: Vec<Caret> = wanted
            .into_iter()
            .map(|h| {
                let mut c = self.buffer.carets[lead].clone();
                c.at = h + (c.at - start);
                c.anchor = c.anchor.map(|a| h + (a - start));
                c.vim.whole = c.vim.whole.map(|_| (h, h + (end - start)));
                // The newest leads, so the view goes to what was just added;
                // with all of them added at once nothing should move.
                c.lead = what != Cursors::All;
                c
            })
            .collect();
        match what {
            Cursors::Next => self.buffer.carets[lead].lead = false,
            Cursors::Skip => drop(self.buffer.carets.remove(lead)),
            _ => {}
        }
        self.buffer.carets.extend(new);
        self.release();
        Ok(())
    }

    /// Where the text of `[start, end)` occurs, that place included, in order.
    fn same_text(&self, start: usize, end: usize, whole: bool) -> Vec<usize> {
        let buf = &self.buffer;
        let needle = buf.slice_string(start, end);
        let word = |i: usize| class_at(buf, i, false) == Some(1);
        buf.text
            .to_string()
            .match_indices(&needle)
            .map(|(byte, _)| buf.text.byte_to_char(byte))
            .filter(|&h| match self.mode {
                Mode::VisualLine => h == buf.line_start(buf.line_of(h)),
                _ => !whole || !(h > 0 && word(h - 1) || word(h + (end - start))),
            })
            .collect()
    }

    /// The word around `at`, by the rule `*` has for what a word is.
    fn word_range(&self, at: usize) -> Option<(usize, usize)> {
        let word = |i: usize| class_at(&self.buffer, i, false) == Some(1);
        if !word(at) {
            return None;
        }
        let start = (0..at).rev().take_while(|&i| word(i)).last().unwrap_or(at);
        let end = (at..).take_while(|&i| word(i)).last().unwrap_or(at);
        Some((start, end + 1))
    }

    /// Another cursor under the lowest, or over the highest.
    fn by_line(&mut self, down: bool) -> Result<(), &'static str> {
        if self.buffer.carets.len() + 1 >= LIMIT {
            return Err("too many places for a cursor on each");
        }
        self.gather();
        let buf = &self.buffer;
        let col = |at: usize| at - buf.line_start(buf.line_of(at));
        let edge = match down {
            true => buf.carets.len() - 1,
            false => 0,
        };
        let from = &buf.carets[edge];
        let line = buf.line_of(from.at);
        let to = self.step_line(line, down);
        // The widest column any of them has, so a short line on the way down
        // does not pull in every cursor after it.
        let want = buf.carets.iter().map(|c| col(c.at)).max().unwrap_or(0);
        let on = |want: usize| buf.line_start(to) + want.min(buf.line_len(to));
        // A selection within the line is made again on the next; one that spans
        // lines has no "same place" there, and starts over as one character.
        let anchor = from.anchor.map(|a| match buf.line_of(a) == line {
            true => on(col(a).min(buf.line_len(to).saturating_sub(1))),
            false => on(want),
        });
        let new = Caret { at: on(want), anchor, lead: true, ..from.clone() };
        if to != line {
            for c in &mut self.buffer.carets {
                c.lead = false;
            }
            self.buffer.carets.push(new);
        }
        self.release();
        match to == line {
            true => Err("no line there"),
            false => Ok(()),
        }
    }

    /// Trade the selection for a cursor on each of its lines, in Normal mode:
    /// `I` and `A` then put them at the two ends.
    fn each_line(&mut self) -> Result<(), &'static str> {
        if !self.mode.is_visual() {
            return Err("select the lines first");
        }
        let buf = &self.buffer;
        let mut at: Vec<usize> = Vec::new();
        for (start, end) in self.selection_ranges() {
            if self.mode == Mode::VisualBlock {
                at.push(start);
                continue;
            }
            let lines = buf.line_of(start)..=buf.line_of(end.saturating_sub(1).max(start));
            at.extend(
                lines
                    .filter(|&l| crate::fold_hiding(buf.overlays(), buf.line_start(l)).is_none())
                    .map(|l| buf.first_non_blank(l)),
            );
        }
        // The lead is the one on the line the cursor is on, so nothing scrolls.
        let here = buf.line_of(buf.cursor);
        if let Some(i) = at.iter().position(|&p| buf.line_of(p) == here) {
            at.swap(0, i);
        }
        if at.len() > LIMIT {
            return Err("too many places for a cursor on each");
        }
        self.set_mode(Mode::Normal);
        // Selecting was not the start of a change, now that it is over.
        self.vim.candidate.clear();
        self.place(&at)
    }

    /// `EditorCommand::ReplaceBefore`: at every cursor with the same `len`
    /// characters in front of it as the lead has.
    pub(crate) fn replace_before(&mut self, len: usize, text: String) {
        let before = |ed: &Self| {
            let at = ed.buffer.cursor;
            Some((at.checked_sub(len)?, at))
        };
        let Some((a, b)) = before(self) else { return };
        let typed = self.buffer.slice_string(a, b);
        self.at_each(|ed| match before(ed) {
            Some((a, b)) if ed.buffer.slice_string(a, b) == typed => vec![
                EditorCommand::Checkpoint,
                EditorCommand::DeleteRange(a, b),
                EditorCommand::InsertText(text.clone()),
            ],
            _ => vec![],
        });
    }
}
