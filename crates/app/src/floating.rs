//! The mouse on the floating surfaces: what a click, a wheel notch or the bare
//! pointer means on the palette, which-key, a transient, the completion at the
//! cursor and the notice.
//!
//! The renderer says what is there ([`Renderer::spot_at`]), from the frame that is on
//! screen. What it means is what the keyboard would have done: a click on a candidate
//! is the arrows to it and `RET`, one on a key is that key. So nothing here can do
//! anything a hand on the keyboard could not, and none of it is a second copy of what
//! a prompt or a keymap does.

use zemacs_render::Spot;

use super::*;

impl App {
    /// What of a floating surface is under the pointer in frame `i`. They are the
    /// editor's and drawn on the focused frame only.
    pub(crate) fn spot(&self, editor: &Editor, i: usize, x: i32, y: i32) -> Option<Spot> {
        (i == editor.focus_frame).then(|| self.renderers[i].spot_at(x, y).cloned()).flatten()
    }

    /// The bare pointer has come to `(x, y)` in frame `i`. True when that is on a
    /// floating surface, over which the page is out of reach: no link, no divider and
    /// no mark in the gutter is under the pointer there.
    pub(crate) fn rest_on_spot(&mut self, editor: &mut Editor, i: usize, x: i32, y: i32) -> bool {
        self.renderers[i].point_at(Some((x, y)));
        self.menu_under(editor, i, x, y);
        let Some(spot) = self.spot(editor, i, x, y) else { return false };
        if let Some(cursors) = &mut self.cursors {
            cursors.hover(match spot {
                Spot::Panel(_) => SystemCursor::Arrow,
                _ => SystemCursor::Hand,
            });
        }
        // Nor is anything of the frame's own lit, where the pointer was a moment ago.
        let frame = &mut editor.frames[i];
        (frame.hover, frame.hover_divider, frame.hover_tab) = (None, None, None);
        editor.tooltip = None;
        true
    }

    /// A row of the right-click menu lights up under the pointer, which is the only
    /// thing that makes it read as something to press.
    pub(crate) fn menu_under(&mut self, editor: &mut Editor, i: usize, x: i32, y: i32) {
        if editor.context_menu.is_some() {
            let row = self.renderers[i].context_menu_row(editor, x, y);
            if let Some(menu) = editor.context_menu.as_mut() {
                menu.hover = row;
            }
        }
    }

    /// The left button went down on `spot`.
    pub(crate) fn press_spot(&mut self, editor: &mut Editor, spot: Spot, batch: &mut Batch) {
        // Keys typed in the same breath have not been answered yet, and may change
        // what is under the pointer. A click on a thing that has moved is a miss.
        if !batch.keys.is_empty() {
            return;
        }
        let cmds = match spot {
            Spot::Panel(_) => vec![],
            Spot::Candidate(row) => {
                batch.keys.push(Key::Enter);
                editor.point_at_candidate(row)
            }
            Spot::Completion(row) => editor.pick_completion(row),
            Spot::Keys(keys) => {
                // A transient's rows are spelled whole, and the front of this one may
                // have been typed already.
                let typed = editor.transients.open.as_ref().map_or(0, |t| t.pending.len());
                batch.keys.extend(keys.split(' ').skip(typed).filter_map(Key::from_token));
                vec![]
            }
            Spot::NextPage => {
                editor.which_key_page += 1;
                vec![]
            }
            Spot::CloseNotice => vec![EditorCommand::Notice(None)],
        };
        for cmd in cmds {
            self.dispatch(editor, cmd);
        }
    }

    /// The wheel turned `rows` over `spot`. False when what is there has no list, and
    /// the notch goes to the page as it would have.
    pub(crate) fn wheel_spot(&mut self, editor: &mut Editor, spot: &Spot, rows: i32) -> bool {
        let cmds = match spot {
            Spot::Candidate(_) | Spot::Panel("palette") => {
                let Some(p) = editor.prompt.as_ref() else { return false };
                let last = p.matches.len().saturating_sub(1) as i64;
                let to = (p.selected as i64 + i64::from(rows)).clamp(0, last);
                editor.point_at_candidate(to as usize)
            }
            Spot::Completion(_) | Spot::Panel("completion") => {
                let step = if rows > 0 { "lsp-complete-next" } else { "lsp-complete-previous" };
                (0..rows.abs().min(5)).flat_map(|_| editor.run_action(step)).collect()
            }
            _ => return false,
        };
        for cmd in cmds {
            self.dispatch(editor, cmd);
        }
        true
    }
}
