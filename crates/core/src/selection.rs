//! The selection and the unnamed register: a change of mode, which is what
//! drops the anchor and takes it up; what Visual mode covers; and the text the
//! last yank or delete left, which `p` puts back.

use super::*;
use crate::buffer::line_col_of;

impl Editor {
    pub(crate) fn set_mode(&mut self, m: Mode) {
        // Normal means "no state on top", and in a dired, magit or dashboard
        // buffer that is the buffer's own keymap — which layers over Normal
        // anyway. Every way out of Visual or Insert asks for Normal, so a drag,
        // a `v`, or an Esc in dired used to leave it a plain text buffer.
        let home = self.buffer.kind.mode();
        let m = if m == Mode::Normal && home.layers_over_normal() { home } else { m };
        match m {
            // Switching *between* visual modes keeps the anchor, so `v` then
            // `C-v` reshapes the same selection rather than restarting it.
            m if m.is_visual() && !self.mode.is_visual() => {
                self.visual_anchor = Some(self.buffer.cursor);
            }
            // Leaving visual: keep what was selected, so `gv` can put it back.
            // Remembered on the way out rather than as it is dragged, because
            // "the last selection" means the one you finished with.
            Mode::Normal | Mode::Insert | Mode::Dashboard => {
                if self.mode.is_visual() {
                    self.vim.last_selection = self.selection();
                }
                self.visual_anchor = None;
            }
            _ => {}
        }
        if m == Mode::Normal && self.mode == Mode::Insert {
            // vim pulls the cursor back one on leaving insert
            let (_, col) = self.buffer.cursor_line_col();
            if col > 0 {
                self.buffer.cursor -= 1;
            }
        }
        self.mode = m;
        self.pending.clear();
        self.desired_col = None;
    }

    /// Every char range the selection covers — one per line in block mode, and
    /// a single range otherwise.
    ///
    /// This, not [`Editor::selection`], is what the renderer draws and what a
    /// block operator works on: a rectangle is genuinely several disjoint runs
    /// of text, and flattening it to its bounding span would select the middle
    /// of every line it spans.
    ///
    /// With several cursors, every one's, in order.
    pub fn selection_ranges(&self) -> Vec<(usize, usize)> {
        let mut all = self.ranges_at(self.mode, self.visual_anchor, self.buffer.cursor);
        for c in &self.buffer.carets {
            all.extend(self.ranges_at(self.mode, c.anchor, c.at));
        }
        all.sort_unstable();
        all
    }

    /// The same for one cursor and its anchor.
    pub(crate) fn ranges_at(
        &self,
        mode: Mode,
        anchor: Option<usize>,
        cursor: usize,
    ) -> Vec<(usize, usize)> {
        let (Some((start, end)), Some(anchor)) = (self.selection_at(mode, anchor, cursor), anchor)
        else {
            return Vec::new();
        };
        if mode != Mode::VisualBlock {
            return vec![(start, end)];
        }
        let buf = &self.buffer;
        let n = buf.len_chars();
        let (al, ac) = line_col_of(buf, anchor.min(n));
        let (cl, cc) = line_col_of(buf, cursor.min(n));
        let (first, last) = (al.min(cl), al.max(cl));
        let (left, right) = (ac.min(cc), ac.max(cc));

        (first..=last)
            .filter_map(|line| {
                let len = buf.line_len(line);
                // A line shorter than the block's left edge contributes
                // nothing — vim skips it rather than selecting its newline.
                if left >= len {
                    return None;
                }
                let s = buf.line_start(line) + left;
                let e = buf.line_start(line) + (right + 1).min(len);
                (s < e).then_some((s, e))
            })
            .collect()
    }

    /// The inclusive char range covered by the visual selection, if any.
    /// In block mode this is the *bounding* span; see [`Editor::selection_ranges`].
    pub fn selection(&self) -> Option<(usize, usize)> {
        self.selection_at(self.mode, self.visual_anchor, self.buffer.cursor)
    }

    fn selection_at(
        &self,
        mode: Mode,
        anchor: Option<usize>,
        cursor: usize,
    ) -> Option<(usize, usize)> {
        let anchor = anchor?;
        if !mode.is_visual() {
            return None;
        }
        let (a, b) = (anchor.min(cursor), anchor.max(cursor));
        if mode == Mode::VisualLine {
            let first = self.buffer.line_of(a);
            let last = self.buffer.line_of(b);
            let end = (self.buffer.line_end(last) + 1).min(self.buffer.len_chars());
            Some((self.buffer.line_start(first), end))
        } else {
            Some((a, (b + 1).min(self.buffer.len_chars())))
        }
    }

    // --- the unnamed register --------------------------------------------
    //
    // clipboard: `select-enable-clipboard t` is set in the config, which in
    // Emacs means the kill ring *is* the system clipboard. Core cannot talk to
    // the window system, so it exposes the register and the app layer does the
    // mirroring — the same division as reading a file.

    /// vim's `""` — what `p` pastes, and what every yank and delete fills.
    pub fn register(&self) -> (&str, bool) {
        (&self.register, self.register_linewise)
    }

    /// Bumped on every write, so a mirror can poll with an integer compare
    /// rather than by diffing a possibly large string once a frame.
    pub fn register_revision(&self) -> u64 {
        self.register_revision
    }

    /// Fill the register *without* the "yanked N chars" status `SetRegister`
    /// sets: text arriving from the system clipboard was not yanked here, and
    /// claiming it was would wipe whatever the last real command reported.
    pub fn adopt_register(&mut self, text: String, linewise: bool) {
        self.register = text.into();
        self.register_linewise = linewise;
        self.register_revision += 1;
        self.share_register();
    }

    /// A register filled from outside — the clipboard, Lisp — is what *every*
    /// cursor pastes. One filled by a key is that cursor's own.
    pub(crate) fn share_register(&mut self) {
        if self.fan.is_none() {
            for c in &mut self.buffer.carets {
                c.set_register(&self.register, self.register_linewise);
            }
        }
    }

    pub(crate) fn paste(&mut self, after: bool) {
        if self.register.is_empty() {
            return;
        }
        let text = self.register.clone();
        if self.register_linewise {
            let (line, _) = self.buffer.cursor_line_col();
            let body = text.strip_suffix('\n').unwrap_or(&text).to_string();
            let line_end = self.buffer.line_end(line);
            let at = match (after, line_end < self.buffer.len_chars()) {
                // Pasting after the last line of a file with no trailing
                // newline: there is no newline to paste past, so open one.
                (true, false) => {
                    self.buffer.cursor = line_end;
                    self.buffer.insert_text(&format!("\n{body}"));
                    line_end + 1
                }
                (true, true) => {
                    self.buffer.cursor = line_end + 1;
                    self.buffer.insert_text(&format!("{body}\n"));
                    line_end + 1
                }
                (false, _) => {
                    let start = self.buffer.line_start(line);
                    self.buffer.cursor = start;
                    self.buffer.insert_text(&format!("{body}\n"));
                    start
                }
            };
            self.buffer.cursor = at;
        } else {
            if after && self.buffer.cursor < self.buffer.len_chars() {
                self.buffer.cursor += 1;
            }
            self.buffer.insert_text(&text);
            if self.buffer.cursor > 0 {
                self.buffer.cursor -= 1;
            }
        }
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{feed, fresh, marked};

    /// The command sequence a mouse drag emits, without a mouse.
    ///
    /// The pointer arithmetic lives in the renderer and the event plumbing in
    /// the app, but what those two agree to send is this — press, then Visual,
    /// then a `MoveTo` per motion — and it is the part that has to keep meaning
    /// "a selection anchored where the press landed".
    #[test]
    fn a_drag_is_a_visual_selection_anchored_at_the_press() {
        let (mut ed, _) = marked("alpha beta gamma", 0);
        ed.apply(EditorCommand::MoveTo(6)); // the press, on `b`
        ed.apply(EditorCommand::SetMode(Mode::Visual));
        ed.apply(EditorCommand::MoveTo(9)); // dragged three characters right
        // Inclusive of the character under the cursor, as vim's visual is —
        // so `beta` is four characters and the range ends at 10.
        assert_eq!(ed.selection(), Some((6, 10)));
        // Every motion after the first moves only the far end: the anchor is
        // set once, on entering Visual, and `v` then `C-v` keeping it is the
        // same rule.
        ed.apply(EditorCommand::MoveTo(2)); // dragged back past the start
        assert_eq!(ed.selection(), Some((2, 7)));

        // A fresh press collapses it, which is what stops the next click from
        // dragging the far end of the selection you just made.
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        ed.apply(EditorCommand::MoveTo(11));
        assert_eq!(ed.selection(), None);
    }

    #[test]
    fn selection_is_inclusive_of_cursor_char() {
        let mut ed = fresh("abcdef");
        feed(&mut ed, &[Key::Char('v'), Key::Char('l')]);
        assert_eq!(ed.selection(), Some((0, 2)));
    }
}
