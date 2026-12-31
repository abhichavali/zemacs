//! What Enter, Tab and Backspace do in a list, a table and a caption while typing
//! prose: the `continue-lists` setting, which org claims.
//!
//! In Rust for the reason `code.rs` is: the next letter is on its way, and a Lisp
//! command that wrote the bullet would write it after that letter. Enter in an item
//! starts the next one, numbered on, with an empty box if this one has a box; in an
//! item with nothing in it, it ends the list, as on an empty last line it ends a block. Tab and backtab move an item a level in
//! and out. What an item looks like is [`Item::of`] and nothing else here knows.

use super::*;

/// The front of a list item: `  12. [X] `.
struct Item {
    /// Columns of blanks before the marker.
    indent: usize,
    /// `-`, `+`, `*`, or the number.
    marker: Marker,
    boxed: bool,
    /// Characters in front of the text.
    front: usize,
    /// Whether there is any text.
    empty: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Marker {
    Bullet(char),
    Number(usize, char),
}

impl Marker {
    fn text(self) -> String {
        match self {
            Marker::Bullet(c) => c.to_string(),
            Marker::Number(n, end) => format!("{n}{end}"),
        }
    }
}

impl Item {
    fn of(line: &str) -> Option<Item> {
        let rest = line.trim_start_matches(' ');
        let indent = line.len() - rest.len();
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (marker, width) = match rest.chars().next()? {
            // A star at the margin is a heading.
            c @ ('-' | '+') => (Marker::Bullet(c), 1),
            '*' if indent > 0 => (Marker::Bullet('*'), 1),
            // Not a year at the start of a sentence.
            _ if (1..=3).contains(&digits) => match rest[digits..].chars().next()? {
                end @ ('.' | ')') => (Marker::Number(rest[..digits].parse().ok()?, end), digits + 1),
                _ => return None,
            },
            _ => return None,
        };
        let after = &rest[width..];
        if !after.is_empty() && !after.starts_with(' ') {
            return None;
        }
        let text = after.trim_start_matches(' ');
        let boxed = ["[ ]", "[X]", "[x]", "[-]"].iter().any(|b| text == *b || text.starts_with(&format!("{b} ")));
        let words = if boxed { text[3..].trim_start_matches(' ') } else { text };
        Some(Item {
            indent,
            marker,
            boxed,
            front: line.chars().count() - words.chars().count(),
            empty: words.trim().is_empty() && !after.is_empty(),
        })
    }

    /// The front of an item like this one, with `marker`.
    fn like(&self, indent: usize, marker: Marker) -> String {
        format!("{}{} {}", " ".repeat(indent), marker.text(), if self.boxed { "[ ] " } else { "" })
    }

    /// Columns to the text of an item, which is where one inside it starts.
    fn step(&self) -> usize {
        self.marker.text().len() + 1
    }
}

impl Editor {
    fn item_on(&self, line: usize) -> Option<Item> {
        Item::of(&self.buffer.slice_string(self.buffer.line_start(line), self.buffer.line_end(line)))
    }

    /// The item before `line` at `indent` in the same list, or `None` when `line`
    /// would be the first there.
    fn item_before(&self, line: usize, indent: usize) -> Option<Item> {
        for l in (0..line).rev() {
            let text = self.buffer.slice_string(self.buffer.line_start(l), self.buffer.line_end(l));
            let blanks = text.len() - text.trim_start_matches(' ').len();
            match Item::of(&text) {
                Some(item) if item.indent == indent => return Some(item),
                _ if text.is_empty() || blanks > indent => {}
                _ => return None,
            }
        }
        None
    }

    /// The marker an item on `line` has at `indent`: one more than the last there, or
    /// the first of its kind.
    fn marker_at(&self, line: usize, indent: usize, own: Marker) -> Marker {
        match (self.item_before(line, indent).map(|i| i.marker), own) {
            (Some(Marker::Number(n, end)), _) => Marker::Number(n + 1, end),
            (Some(bullet), _) => bullet,
            (None, Marker::Number(_, end)) => Marker::Number(1, end),
            (None, bullet) => bullet,
        }
    }

    /// Number the items at `indent` from `line` on `n`, `n + 1`..., as commands that
    /// leave everything before `line` where it is: from the last one up.
    fn number_from(&self, line: usize, indent: usize, mut n: usize) -> Vec<EditorCommand> {
        let mut out = Vec::new();
        for l in line..self.buffer.len_lines() {
            let start = self.buffer.line_start(l);
            let text = self.buffer.slice_string(start, self.buffer.line_end(l));
            let blanks = text.len() - text.trim_start_matches(' ').len();
            match Item::of(&text) {
                Some(Item { indent: i, marker: Marker::Number(was, _), .. }) if i == indent => {
                    if was != n {
                        let at = start + indent;
                        out.push(EditorCommand::InsertAt(at, n.to_string()));
                        out.push(EditorCommand::DeleteRange(at, at + was.to_string().len()));
                    }
                    n += 1;
                }
                _ if blanks > indent && blanks < text.len() => {}
                _ => break,
            }
        }
        out.reverse();
        out
    }

    /// The last line of what the caption on `line`, which says `text`, is the caption
    /// of: a figure, a table or a block. `None` when it is no caption, or of nothing.
    fn captioned_until(&self, line: usize, text: &str) -> Option<usize> {
        let front = |l: usize| -> String {
            let (from, to) = (self.buffer.line_start(l), self.buffer.line_end(l));
            self.buffer.slice_string(from, to).trim_start().to_ascii_lowercase()
        };
        if !text.trim_start().to_ascii_lowercase().starts_with("#+caption") {
            return None;
        }
        let end = self.buffer.last_line();
        // Its name and its size are between the two.
        let first = (line + 1..=end).find(|&l| !front(l).starts_with("#+") || front(l).starts_with("#+begin_"))?;
        let it = front(first);
        if let Some(name) = it.strip_prefix("#+begin_") {
            let close = format!("#+end_{}", name.split_whitespace().next().unwrap_or(""));
            return (first + 1..=end).find(|&l| front(l).trim_end() == close);
        }
        match it.chars().next()? {
            '|' => (first..=end).take_while(|&l| front(l).starts_with('|')).last(),
            '[' => Some(first),
            _ => None,
        }
    }

    /// The prose half of an Insert-mode key, or `None` for the plain one.
    pub(super) fn prose_key(&mut self, key: Key) -> Option<Vec<EditorCommand>> {
        if !self.settings.continue_lists
            || !matches!(key, Key::Enter | Key::ShiftEnter | Key::Tab | Key::BackTab | Key::Backspace)
        {
            return None;
        }
        let (line, col) = self.buffer.cursor_line_col();
        let (start, end) = (self.buffer.line_start(line), self.buffer.line_end(line));
        let at = self.buffer.cursor;
        let text = self.buffer.slice_string(start, end);
        // A row of a table. Its columns are Lisp's, and moving along them is slow
        // enough by hand that nothing is typed in the same breath.
        if text.trim_start().starts_with('|') && col > 0 {
            return match key {
                Key::Enter | Key::ShiftEnter => Some(self.run_action("org-table-next-row")),
                Key::Tab => Some(self.run_action("org-table-next-field")),
                Key::BackTab => Some(self.run_action("org-table-previous-field")),
                _ => None,
            };
        }
        // A caption belongs to what is under it: a new line goes after all of that,
        // wherever in the caption the cursor is, and a blank one before it, without
        // which a picture is a word of what follows.
        if matches!(key, Key::Enter | Key::ShiftEnter) {
            if let Some(last) = self.captioned_until(line, &text) {
                let after = self.buffer.line_end(last);
                return Some(vec![EditorCommand::InsertAt(after, "\n\n".into()), EditorCommand::MoveTo(after + 2)]);
            }
        }
        // The last line of a block, with nothing on it: the end of the block, as it is
        // the end of a list. The line that says so is not drawn, so there is no going
        // under it. Not in code, where a blank line is a line.
        if key == Key::Enter && text.is_empty() && line < self.buffer.last_line() && self.buffer.line_hidden(line + 1) {
            let close = self.buffer.slice_string(end + 1, self.buffer.line_end(line + 1)).trim().to_ascii_lowercase();
            let code = ["src", "example", "export"].iter().any(|n| close == format!("#+end_{n}"));
            if close.starts_with("#+end_") && !code {
                let after = self.buffer.line_end(line + 1);
                return Some(vec![
                    EditorCommand::InsertAt(after, "\n\n".into()),
                    EditorCommand::DeleteRange(start, end + 1),
                    EditorCommand::MoveTo(after + 1),
                ]);
            }
        }
        let item = Item::of(&text)?;
        match key {
            Key::Enter if item.empty => Some(match item.indent {
                0 => vec![EditorCommand::DeleteRange(start, end), EditorCommand::MoveTo(start)],
                _ => self.move_item(line, &item, false),
            }),
            Key::Enter if col >= item.front => {
                let next = match item.marker {
                    Marker::Number(n, end) => Marker::Number(n + 1, end),
                    bullet => bullet,
                };
                let mut out = match next {
                    Marker::Number(n, _) => self.number_from(line + 1, item.indent, n + 1),
                    _ => Vec::new(),
                };
                // The blanks the line is broken at are not carried over to the next.
                let blanks = text.chars().skip(col).take_while(|c| *c == ' ').count();
                out.push(EditorCommand::DeleteRange(at, at + blanks));
                out.push(EditorCommand::MoveTo(at));
                out.push(EditorCommand::InsertText(format!("\n{}", item.like(item.indent, next))));
                Some(out)
            }
            // A new line of the same item.
            Key::ShiftEnter if col >= item.front => {
                Some(vec![EditorCommand::InsertText(format!("\n{}", " ".repeat(item.indent + item.step())))])
            }
            Key::Tab if col >= item.front => Some(self.move_item(line, &item, true)),
            Key::BackTab if item.indent > 0 => Some(self.move_item(line, &item, false)),
            // Against the bullet, there is no letter to take: the bullet goes.
            Key::Backspace if col == item.front && col > 0 => Some(vec![
                EditorCommand::DeleteRange(start, at),
                EditorCommand::MoveTo(start),
            ]),
            _ => None,
        }
    }

    /// What `o` starts a line under `line` with, when that is an item.
    pub(super) fn item_below(&self, line: usize) -> Option<String> {
        let item = self.item_on(line).filter(|i| self.settings.continue_lists && !i.empty)?;
        let next = match item.marker {
            Marker::Number(n, end) => Marker::Number(n + 1, end),
            bullet => bullet,
        };
        Some(item.like(item.indent, next))
    }

    /// The item on `line` a level in, under the one before it, or a level out. The
    /// cursor stays on the letter it was on.
    ///
    /// ponytail: the item alone. Items inside it stay where they are, as does the
    /// numbering of the ones it was among; `>` over a selection moves a whole branch.
    fn move_item(&self, line: usize, item: &Item, deeper: bool) -> Vec<EditorCommand> {
        let start = self.buffer.line_start(line);
        let indent = match deeper {
            true => match self.item_before(line, item.indent) {
                Some(above) => item.indent + above.step(),
                // The first of its list has nothing to be inside of.
                None => return Vec::new(),
            },
            // Under the nearest item that is further out.
            false => (0..line)
                .rev()
                .map_while(|l| self.item_on(l))
                .find(|i| i.indent < item.indent)
                .map_or(0, |i| i.indent),
        };
        let marker = self.marker_at(line, indent, item.marker);
        let front = format!("{}{}", " ".repeat(indent), marker.text());
        let old = item.indent + item.marker.text().len();
        let into = (self.buffer.cursor - start).saturating_sub(old);
        vec![
            EditorCommand::InsertAt(start, front.clone()),
            EditorCommand::DeleteRange(start + front.len(), start + front.len() + old),
            EditorCommand::MoveTo(start + front.len() + into),
        ]
    }
}
