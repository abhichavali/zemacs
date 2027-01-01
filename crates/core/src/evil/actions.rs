//! Named verbs: `BUILTIN_COMMANDS`, which `M-x` offers, and `run_action`,
//! which answers them for key bindings, `M-x` and dashboard items alike.

use super::*;
use super::ex::expand_tilde;

/// Verbs the editor resolves itself, offered by `M-x` alongside whatever the
/// Lisp image publishes. Keep in step with the match in [`Editor::run_action`].
pub const BUILTIN_COMMANDS: &[&str] = &[
    "find-file",
    "switch-buffer",
    "execute-command",
    "scratch",
    "config",
    "eval-dwim",
    "eval-buffer",
    "eval-region",
    "eval-last-sexp",
    "split-window-right",
    "split-window-below",
    "other-window",
    "delete-window",
    "float-window",
    "zoom-in",
    "zoom-out",
    "zoom-reset",
    "new-frame",
    "delete-frame",
    // The half of magit that is about the page in front of you. What a command
    // runs git for — a commit, a push, a branch — is Lisp, in
    // `runtime/modes/magit-commands.lisp`, and is not listed here for the reason
    // `project-forget` gives below.
    "magit-status",
    "magit-refresh",
    "magit-toggle",
    "magit-cycle",
    "magit-cycle-all",
    "magit-next",
    "magit-previous",
    "magit-next-sibling",
    "magit-previous-sibling",
    "magit-up",
    "magit-visit",
    "magit-visit-worktree",
    "magit-quit",
    "magit-back",
    "magit-forward",
    "magit-stage",
    "magit-unstage",
    "magit-stage-all",
    "magit-unstage-all",
    "magit-discard",
    "magit-reverse",
    "magit-apply",
    "magit-commit-finish",
    "magit-commit-cancel",
    "magit-rebase-finish",
    "magit-rebase-cancel",
    "magit-message-older",
    "magit-message-newer",
    "magit-blame-parent",
    "magit-kill",
    "dired",
    "dired-up",
    "dired-enter",
    "dired-mark",
    "dired-unmark",
    "dired-toggle-marks",
    "dired-flag-delete",
    "dired-execute",
    "dired-delete",
    "dired-unmark-all",
    "dired-copy-filename",
    "dired-copy-path",
    "dired-toggle-open",
    "dired-rename",
    "dired-copy",
    "dired-mkdir",
    "dired-create-file",
    "dired-toggle-hidden",
    "dired-refresh",
    "ace-window",
    "search-line",
    "search-project",
    // `project-forget` is the last project verb core owns, and it is not really
    // one: it drops the app's file-list cache, which is the only thing under
    // `project-` that a config has no reason to bend. Every other name —
    // `root`, `dired`, `compile`, `test`, `find-file`, `find-dir`, `switch`,
    // `open`, `make`, `clone` — is a `defun` in `runtime/plugins/project.lisp`,
    // and a name core owns can never reach the image, so their *absence from
    // this list* is what makes them reachable. `M-x` still offers all of them —
    // `refresh-commands` publishes every zero-argument function in the ZEMACS
    // package — so the only thing that changed is which side answers.
    "project-forget",
    "cursors-next",
    "cursors-all",
    "cursors-skip",
    "cursors-below",
    "cursors-above",
    "cursors-lines",
    "cursors-clear",
    "comment-line",
    "open-link",
    "terminal",
    "terminal-normal",
    "terminal-close",
    "quit",
];

impl Editor {
    /// Send source to the Lisp image, refusing to send nothing.
    fn eval_text(&self, src: String) -> Vec<EditorCommand> {
        if src.trim().is_empty() {
            vec![EditorCommand::Message("nothing to evaluate".into())]
        } else {
            vec![EditorCommand::CallLisp(src)]
        }
    }

    /// A named command: a few built-in verbs, anything else is a Lisp call.
    /// Shared by dashboard items and key bindings, so the two name the same
    /// things.
    ///
    /// Mode-neutral by design — a key bound in Visual mode must not silently
    /// drop you into Normal. The dashboard leaves itself via the commands that
    /// load a buffer (`config`, `open:`) or via `scratch`.
    ///
    /// lisp-api: `pub`, so the image can *call* a name it can already *bind*.
    /// It answers a batch rather than one command — and some of that batch may
    /// need the app layer — which is why the Lisp side of it lives in `rs_do`
    /// beside `paste` rather than being an arm of `command_for`.
    pub fn run_action(&mut self, action: &str) -> Vec<EditorCommand> {
        match action {
            "quit" => vec![EditorCommand::Quit],
            "scratch" => vec![EditorCommand::SetMode(Mode::Normal)],
            // `g x`: the link under the cursor, or else the next one on its line.
            "open-link" => {
                let (line, col) = self.buffer.cursor_line_col();
                let base = self.buffer.line_start(line);
                let next = self.buffer.links_on(line).into_iter().find(|l| l.end > col);
                match next.and_then(|l| self.buffer.link_at(base + l.start)) {
                    Some(url) => vec![EditorCommand::CallLisp(format!(
                        "(browse-url {})",
                        crate::query::lisp_string(&url)
                    ))],
                    None => vec![EditorCommand::Message("no link here".into())],
                }
            }
            // ⌘/, which steps down a line so that holding it does several.
            "comment-line" => match self.selection() {
                Some(_) if self.mode.is_visual() => self.op_selection(Op::Comment),
                _ => {
                    let at = self.buffer.cursor;
                    let mut cmds = self.comment_lines(at, at);
                    cmds.push(EditorCommand::MoveCursor(Direction::Down));
                    cmds
                }
            },
            "find-file" => {
                self.open_prompt(PromptKind::File);
                vec![]
            }
            // `M-x`: run any Lisp function by name, with completion.
            "execute-command" | "M-x" => {
                self.open_prompt(PromptKind::Command);
                vec![]
            }
            "switch-buffer" => {
                self.open_prompt(PromptKind::Buffer);
                vec![]
            }
            // Named after the result, not the divider: "horizontal split" means
            // opposite things in vim and Emacs, "right"/"below" means one thing.
            "split-window-right" => vec![EditorCommand::SplitWindow(frame::Split::Columns)],
            "split-window-below" => vec![EditorCommand::SplitWindow(frame::Split::Rows)],
            "delete-window" => vec![EditorCommand::CloseWindow],
            "float-window" => vec![EditorCommand::ToggleFloat],
            // Magnify this pane and no other. Built-in verbs rather than Lisp,
            // because the thing being changed is a `Window` and core owns those
            // — the Lisp side has no handle on one to name.
            "zoom-in" => vec![EditorCommand::ZoomWindow(1)],
            "zoom-out" => vec![EditorCommand::ZoomWindow(-1)],
            "zoom-reset" => vec![EditorCommand::ZoomWindow(0)],
            "other-window" => vec![EditorCommand::FocusNextWindow],
            "cursors-next" => self.cursors_cmd(Cursors::Next),
            "cursors-all" => self.cursors_cmd(Cursors::All),
            "cursors-skip" => self.cursors_cmd(Cursors::Skip),
            "cursors-below" => self.cursors_cmd(Cursors::Below),
            "cursors-above" => self.cursors_cmd(Cursors::Above),
            "cursors-lines" => self.cursors_cmd(Cursors::Lines),
            "cursors-clear" => self.cursors_cmd(Cursors::Clear),
            // Lisp evaluation. `CallLisp` carries *source*, not a function
            // name, so core can hand the image any slice of the live buffer —
            // no round trip through disk, and nothing to save first.
            "eval-buffer" => self.eval_text(self.buffer.text.to_string()),
            "eval-region" => match self.selection() {
                Some((a, b)) => {
                    let src = self.buffer.slice_string(a, b);
                    let mut cmds = vec![EditorCommand::SetMode(Mode::Normal)];
                    cmds.extend(self.eval_text(src));
                    cmds
                }
                None => vec![EditorCommand::Message("no selection".into())],
            },
            "eval-last-sexp" => match self.buffer.last_top_level_form(self.buffer.cursor + 1) {
                Some((a, b)) => self.eval_text(self.buffer.slice_string(a, b)),
                None => vec![EditorCommand::Message("no complete form before point".into())],
            },
            // What `C-c` is bound to: the selection if there is one, else the
            // form under point, else the whole buffer.
            "eval-dwim" => {
                // In a commit message, `C-c` means "finish the commit" — the
                // buffer decides, so one binding covers both without taking
                // C-c away from everywhere else.
                if self.buffer.kind == crate::BufferKind::CommitMessage {
                    self.run_action("magit-commit-finish")
                } else if self.buffer.kind == crate::BufferKind::RebaseTodo {
                    self.run_action("magit-rebase-finish")
                } else if self.mode.is_visual() {
                    self.run_action("eval-region")
                } else if self.buffer.last_top_level_form(self.buffer.cursor + 1).is_some() {
                    self.run_action("eval-last-sexp")
                } else {
                    self.run_action("eval-buffer")
                }
            }
            // A command that is a menu of its own arguments.
            other if self.transients.is(other) => self.open_transient(other),
            // Magit and dired. Core knows the verbs and nothing else; the app
            // runs git and touches the filesystem. Only their own, for the reason
            // given at `project-` below: most of magit's commands are Lisp.
            other if other.starts_with("magit-") && BUILTIN_COMMANDS.contains(&other) => {
                vec![EditorCommand::Git(other["magit-".len()..].to_string())]
            }
            other if other.starts_with("dired-") && BUILTIN_COMMANDS.contains(&other) => {
                vec![EditorCommand::Dired(other["dired-".len()..].to_string())]
            }
            "dired" => vec![EditorCommand::Dired("open".into())],
            // `terminal-normal` and `terminal-insert` go to the app like every
            // other verb: stepping out of the shell means loading the scrollback
            // into the buffer, and core has no scrollback to load.
            // Only the verbs the app's project backend actually answers to,
            // which is exactly what `BUILTIN_COMMANDS` lists. A bare prefix
            // test swallowed every *Lisp* command spelled `project-…` —
            // `project-make`, `project-clone` — turning a working function
            // into "unknown project verb: make". Anything not core's own
            // falls through to the image below, where it was defined.
            other if other.starts_with("project-") && BUILTIN_COMMANDS.contains(&other) => {
                vec![EditorCommand::Project(other["project-".len()..].to_string())]
            }
            // What moves about a page. Not offered by `M-x`, being keys and no more.
            other if other.starts_with("scene-") && self.scene_action(other) => vec![],
            other if other.starts_with("terminal-") => {
                vec![EditorCommand::Term(other["terminal-".len()..].to_string())]
            }
            "terminal" | "term" | "shell" => vec![EditorCommand::Term("open".into())],
            // `consult-line`: pick a line by fuzzy match, with live preview.
            "search-line" | "consult-line" | "goto-line" => {
                self.open_prompt(PromptKind::Line);
                vec![]
            }
            // `consult-ripgrep`: the same gesture across the whole project.
            // Candidates arrive from a subprocess, which the app runs.
            "search-project" | "consult-ripgrep" | "ripgrep" | "grep" => {
                self.open_prompt(PromptKind::Grep);
                vec![]
            }
            // `ace-window`: with two windows there is nothing to choose, so it
            // just switches — which is what ace-window itself does.
            "ace-window" => {
                if self.frame().windows.len() <= 2 {
                    vec![EditorCommand::FocusNextWindow]
                } else {
                    self.ace = Some(self.frame().ace_labels());
                    vec![EditorCommand::Message("window: press a label".into())]
                }
            }
            // `M-x org-mode` sets the major mode, the way Emacs does. Anything
            // ending in `-mode` that is not a Lisp command means this.
            other if other.ends_with("-mode") && !self.commands.iter().any(|c| c == other) => {
                vec![EditorCommand::SetMajorMode(other.to_string())]
            }
            "new-frame" => vec![EditorCommand::NewFrame],
            "delete-frame" => vec![EditorCommand::CloseFrame],
            "config" => vec![EditorCommand::OpenFile(PathBuf::from("@init"))],
            other if other.starts_with("open:") => vec![EditorCommand::OpenFile(PathBuf::from(
                expand_tilde(&other[5..]),
            ))],
            other => vec![EditorCommand::CallLisp(format!("({other})"))],
        }
    }
}
