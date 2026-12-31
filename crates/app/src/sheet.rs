//! The mouse on a page whose lines are things and not text: a list of commits, the
//! files of a repository. A click is on the thing, a click on one of its buttons
//! presses that, and two are `RET`.
//!
//! What is a button, and what it runs, is said by whoever drew the page
//! (`crates/core/src/page.rs`), so this is the same for all of them. Where they are
//! on the screen is the renderer's: [`zemacs_render::Renderer::page_hit`].

use zemacs_core::{Editor, EditorCommand, Key, Mode};

use super::App;

impl App {
    /// The pointer has moved: the row under it lights up. Whether it is over
    /// something to press, which is what a hand says.
    pub(crate) fn over_sheet(&mut self, editor: &Editor, i: usize, x: i32, y: i32) -> bool {
        self.renderers[i].set_pointer(Some((x, y)));
        self.renderers[i].page_hit(editor, i, x, y).is_some_and(|hit| hit.click.is_some())
    }

    /// Nobody is pointing any more: a key was pressed, or the pointer has gone from
    /// the window.
    pub(crate) fn forget_pointer(&mut self) {
        for r in &mut self.renderers {
            r.set_pointer(None);
        }
    }

    /// A press at a pixel of frame `i`, whose window under it has the keyboard by
    /// now. `false` leaves it to be a place in the text like any other.
    pub(crate) fn click_sheet(&mut self, editor: &mut Editor, i: usize, (x, y): (i32, i32), clicks: u8) -> bool {
        let Some(hit) = self.renderers[i].page_hit(editor, i, x, y) else { return false };
        let look = editor.buffer.row_look(hit.line).unwrap_or_default();
        let thing = editor.buffer.row_key(hit.line) != 0;
        if let Some(what) = hit.click {
            // A button of the page is about where the cursor is, or about what is
            // selected. One on a row is about the row.
            if thing && editor.buffer.cursor_line_col().0 != hit.line {
                self.dispatch(editor, EditorCommand::SetMode(Mode::Normal));
                self.dispatch(editor, EditorCommand::MoveTo(hit.at));
            }
            for cmd in match what.starts_with('(') {
                true => vec![EditorCommand::CallLisp(what.to_string())],
                false => editor.run_action(&what),
            } {
                self.dispatch(editor, cmd);
            }
            return true;
        }
        // Two on a line of code are a word of it, as anywhere.
        if clicks == 2 && thing && !look.wrap {
            for cmd in editor.handle_key(Key::Enter) {
                self.dispatch(editor, cmd);
            }
            return true;
        }
        look.skip
    }
}
