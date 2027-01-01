//! The tabs of a frame: which buffers have one, in what order, and what each is
//! called.
//!
//! The buffer list is not that list. It has the page a command left behind in it
//! and the scratch buffer nobody asked for, and it is in the order things were
//! visited, so a row of tabs read off it would change places under the hand. What
//! is kept is [`Frame::tabs`], which only ever grows at its end, and this says what
//! goes on it.
//!
//! What a mode's pages are called is Lisp's to say: a row of [`Types`] each, sent
//! once by `runtime/modes/tabs.lisp`. So is which icon a file has, which is dired's
//! table ([`crate::FileKinds`]). Reading them is here, because it is done in every
//! frame.

use std::collections::HashMap;
use std::sync::Arc;

use crate::frame::Frame;
use crate::{Buffer, BufferId, BufferKind, Editor, EditorCommand, ReadOnly};

/// A tab, or the name at the top of a window that floats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub buffer: BufferId,
    pub label: String,
    /// What tells it from another of the same name: as much of its path as that
    /// takes, the repository a page of magit's is about. Empty when nothing has to.
    pub detail: String,
    pub icon: Option<Arc<str>>,
    /// Closing it would lose something.
    pub unsaved: bool,
}

/// What Lisp has said about names.
#[derive(Default)]
pub struct Types {
    /// By major mode, or by the name of one buffer.
    modes: HashMap<String, Type>,
}

struct Type {
    label: String,
    icon: Option<Arc<str>>,
    /// Its buffers have a tab while a window shows them, and not after.
    passing: bool,
}

/// What can be done to the tabs of the focused frame.
#[derive(Clone, Debug, PartialEq)]
pub enum TabEdit {
    /// What a buffer in a major mode, or of a certain name, is called, and its icon.
    /// An empty label keeps the buffer's own name.
    Mode { mode: String, label: String, icon: Option<Arc<str>>, passing: bool },
    /// Go to this one: to the window that shows it, else show it in this one.
    Select(BufferId),
    /// Go to the one so many to the right, round the end.
    Step(isize),
    /// Move the current one so many places to the right.
    Move(isize),
    /// Put one where another is.
    Place(BufferId, usize),
    /// Kill the buffer of one. Unsaved work is asked about first, unless it has been.
    Close { buffer: BufferId, asked: bool },
}

impl Types {
    fn mode(&self, b: &Buffer) -> Option<&Type> {
        let named = b.given_name.as_ref().and_then(|name| self.modes.get(name));
        named.or_else(|| self.modes.get(&b.major_mode))
    }
}

impl Buffer {
    /// Whether closing this would lose something that was typed. Not `modified`,
    /// which is also said of a page that Lisp has written into. A file's typing is
    /// there to lose also when a mode has frozen it since.
    pub fn unsaved(&self) -> bool {
        self.modified
            && self.kind == BufferKind::Text
            && (self.path.is_some() || (self.given_name.is_none() && self.read_only() == ReadOnly::No))
    }
}

/// `*help: Magit*<2>` as what it is about: `help`, `Magit` and `2`.
fn parts(name: &str) -> (&str, &str, &str) {
    let (name, nth) = match name.strip_suffix('>').and_then(|n| n.rsplit_once('<')) {
        Some((n, nth)) if !nth.is_empty() && nth.bytes().all(|b| b.is_ascii_digit()) => (n, nth),
        _ => (name, ""),
    };
    let name = name.trim_matches('*');
    let (head, about) = name.split_once(": ").unwrap_or((name, ""));
    (head, about, nth)
}

/// `claude-setup` as a person would write it: `Claude setup`.
fn spoken(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    let mut c = words.chars();
    c.next().map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
}

impl Editor {
    /// Whether `b` keeps a tab when no window shows it; `None`, not even then.
    fn tab_stays(&self, b: &Buffer) -> Option<bool> {
        match b.kind {
            // Where you are when you are nowhere.
            BufferKind::Dashboard => None,
            // A file is, whatever mode it is being read in.
            BufferKind::Text if b.path.is_some() => Some(true),
            _ if self.tab_types.mode(b).is_some_and(|t| t.passing) => Some(false),
            // A buffer somebody typed into, or one a mode has made itself a home in.
            BufferKind::Text => Some(b.given_name.is_none() || self.tab_types.mode(b).is_some()),
            BufferKind::Scratch => Some(false),
            _ => Some(true),
        }
    }

    /// Bring the tabs of every frame up to date with what is open: each new buffer
    /// after the ones that were there, on the frame that shows it, and one that no
    /// frame has shown on the frame in front.
    pub fn sync_tabs(&mut self) {
        let open: Vec<(BufferId, bool)> =
            self.buffers().filter_map(|b| Some((b.id, self.tab_stays(b)?))).collect();
        let shown = |f: &Frame, id| f.windows.iter().any(|w| w.buffer == id);
        let mut new: Vec<Vec<BufferId>> = Vec::new();
        for f in &mut self.frames {
            let was = std::mem::take(&mut f.tabs);
            let kept = |id: &BufferId| open.iter().any(|&(b, stays)| b == *id && (stays || shown(f, b)));
            f.tabs = was.into_iter().filter(kept).collect();
            new.push(
                open.iter().map(|&(id, _)| id).filter(|&id| shown(f, id) && !f.tabs.contains(&id)).collect(),
            );
        }
        let has = |id| self.frames.iter().any(|f| f.tabs.contains(&id)) || new.iter().flatten().any(|&n| n == id);
        let left: Vec<BufferId> =
            open.iter().filter(|&&(id, stays)| stays && !has(id)).map(|&(id, _)| id).collect();
        if let Some(front) = new.get_mut(self.focus_frame) {
            front.extend(left);
        }
        for (f, mut ids) in self.frames.iter_mut().zip(new) {
            // Ids are given out in order, so this is the order they were opened in,
            // and not the one a window came to be on last.
            ids.sort_unstable();
            f.tabs.append(&mut ids);
        }
    }

    /// What `b` is called where there is room for a word or two, and its icon.
    pub fn tab(&self, b: &Buffer) -> Tab {
        let own = b.name();
        let of = self.tab_types.mode(b);
        let (label, mut detail);
        let mut icon = of.and_then(|t| t.icon.clone());
        // A buffer that is a file is called by it, whatever else it has been named.
        match (b.kind, b.path.as_deref()) {
            (BufferKind::Text, Some(path)) => {
                label = path.file_name().map_or_else(|| own.clone(), |n| n.to_string_lossy().into_owned());
                detail = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                icon = self.file_kinds.of(&label).map(|k| k.icon.clone()).or(icon);
            }
            (BufferKind::Dired, _) => {
                let dir = own.trim_end_matches('/');
                (detail, label) = match dir.rsplit_once('/') {
                    Some((up, name)) if !name.is_empty() => (up.to_string(), name.to_string()),
                    _ => (String::new(), own.clone()),
                };
            }
            _ => {
                let (head, about, nth) = parts(&own);
                let named = of.map_or("", |t| t.label.as_str());
                // `*terminal HOST*` is HOST's, and a page of help is its subject.
                let host = head.strip_prefix("terminal ").unwrap_or("");
                label = match (named, about) {
                    _ if !host.is_empty() => host.to_string(),
                    ("", "") if b.given_name.is_none() && !own.starts_with('*') => own.clone(),
                    ("", "") => spoken(head),
                    ("", about) => about.to_string(),
                    (named, _) => named.to_string(),
                };
                detail = if nth.is_empty() { about.to_string() } else { nth.to_string() };
                if detail == label {
                    detail.clear();
                }
            }
        }
        Tab { buffer: b.id, label, detail, icon, unsaved: b.unsaved() }
    }

    /// Whether `b` is something Lisp made out of plain text and a mode of its own, and
    /// has named: the debugger's two.
    pub(crate) fn is_panel(&self, b: &Buffer) -> bool {
        matches!(b.major_mode.as_str(), "text-mode" | "fundamental-mode")
            && b.given_name.as_ref().is_some_and(|name| self.tab_types.modes.contains_key(name))
    }

    /// What `b`'s major mode is called where there is room for a word: what its pages
    /// are, when Lisp has said, and else the mode without its last word. A panel in
    /// plain text is what its tab says, which "Text" is no news about.
    pub(crate) fn mode_label(&self, b: &Buffer) -> String {
        let of = if self.is_panel(b) { self.tab_types.mode(b) } else { self.tab_types.modes.get(&b.major_mode) };
        match of {
            Some(t) if !t.label.is_empty() => t.label.clone(),
            _ => spoken(b.major_mode.strip_suffix("-mode").unwrap_or(&b.major_mode)),
        }
    }

    /// The tabs of a frame, in order. Two of one name each carry what tells them
    /// apart, and the rest nothing more than their name.
    pub fn tabs(&self, frame: &Frame) -> Vec<Tab> {
        let mut tabs: Vec<Tab> =
            frame.tabs.iter().filter_map(|&id| self.buffer_by_id(id)).map(|b| self.tab(b)).collect();
        let whole: Vec<(String, String)> = tabs.iter().map(|t| (t.label.clone(), t.detail.clone())).collect();
        for (i, tab) in tabs.iter_mut().enumerate() {
            let twins: Vec<&str> = whole
                .iter()
                .enumerate()
                .filter(|&(j, (label, _))| j != i && *label == tab.label)
                .map(|(_, (_, detail))| detail.as_str())
                .collect();
            tab.detail = match twins.is_empty() {
                true => String::new(),
                false => apart(&tab.detail, &twins),
            };
        }
        tabs
    }

    pub(crate) fn apply_tabs(&mut self, edit: TabEdit) {
        match edit {
            TabEdit::Mode { mode, label, icon, passing } => {
                self.tab_types.modes.insert(mode, Type { label, icon, passing });
            }
            TabEdit::Select(id) => self.go_to_buffer(id),
            TabEdit::Step(n) => {
                self.sync_tabs();
                let tabs = &self.frame().tabs;
                if tabs.is_empty() {
                    self.status = "no tabs".into();
                    return;
                }
                let last = tabs.len() as isize;
                let to = match tabs.iter().position(|&id| id == self.buffer.id) {
                    Some(at) => at as isize + n,
                    // From a buffer with no tab, the first of them or the last.
                    None => if n > 0 { n - 1 } else { n },
                };
                self.go_to_buffer(tabs[to.rem_euclid(last) as usize]);
            }
            TabEdit::Move(n) => {
                self.sync_tabs();
                let id = self.buffer.id;
                if let Some(at) = self.frame().tabs.iter().position(|&t| t == id) {
                    self.place_tab(id, (at as isize + n).max(0) as usize);
                }
            }
            TabEdit::Place(id, at) => self.place_tab(id, at),
            TabEdit::Close { buffer, asked } => {
                let id = if buffer == 0 { self.buffer.id } else { buffer };
                let Some(b) = self.buffer_by_id(id) else { return };
                if b.unsaved() && !asked {
                    let question = format!("{} is not saved. Close it and lose the changes?", self.tab(b).label);
                    let yes = EditorCommand::Tabs(TabEdit::Close { buffer: id, asked: true });
                    return self.confirm(&question, yes);
                }
                let index = self.buffers().position(|b| b.id == id);
                self.kill_buffer(index.unwrap_or(0));
            }
        }
    }

    fn place_tab(&mut self, id: BufferId, at: usize) {
        let tabs = &mut self.frame_mut().tabs;
        if let Some(from) = tabs.iter().position(|&t| t == id) {
            tabs.remove(from);
            tabs.insert(at.min(tabs.len()), id);
        }
    }

    /// Show a buffer where it already is, when that is in sight. Going to a tab must
    /// not put a second copy of a panel in the middle of the panels.
    fn go_to_buffer(&mut self, id: BufferId) {
        if id == self.buffer.id {
            return;
        }
        let there = self.frame().windows.iter().find(|w| w.buffer == id).map(|w| w.id);
        match there {
            Some(window) => self.apply(EditorCommand::FocusWindow(window)),
            None => self.switch_buffer_id(id),
        }
    }
}

/// As few of the last directories of `path` as end none of `others`.
fn apart(path: &str, others: &[&str]) -> String {
    let dirs: Vec<&str> = path.split('/').filter(|d| !d.is_empty()).collect();
    for n in 1..dirs.len() {
        let tail = dirs[dirs.len() - n..].join("/");
        let taken = |o: &&str| {
            let o: Vec<&str> = o.split('/').filter(|d| !d.is_empty()).collect();
            o[o.len().saturating_sub(n)..].join("/") == tail
        };
        if !others.iter().any(|o| taken(&o)) {
            return tail;
        }
    }
    path.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(ed: &mut Editor, path: &str) -> BufferId {
        ed.load("text\n", Some(path.into()), None);
        ed.sync_tabs();
        ed.buffer.id
    }

    fn named(ed: &mut Editor, kind: BufferKind, name: &str, mode: &str) -> String {
        let id = ed.show_named(kind, Some(name), "");
        ed.buffer.major_mode = mode.into();
        let t = ed.tab(ed.buffer_by_id(id).unwrap());
        format!("{}|{}", t.label, t.detail)
    }

    fn mode(ed: &mut Editor, mode: &str, label: &str, passing: bool) {
        ed.apply(EditorCommand::Tabs(TabEdit::Mode {
            mode: mode.into(),
            label: label.into(),
            icon: Some(format!("{mode}.svg").into()),
            passing,
        }));
    }

    #[test]
    fn a_panel_in_plain_text_is_what_its_tab_says_and_a_file_of_it_is_text() {
        let mut ed = Editor::new();
        mode(&mut ed, "*debug*", "Debugger", true);
        named(&mut ed, BufferKind::Text, "*debug*", "text-mode");
        assert_eq!(ed.mode_label(&ed.buffer), "Debugger");
        ed.buffer.major_mode = "lisp-mode".into();
        assert_eq!(ed.mode_label(&ed.buffer), "Lisp");
        open(&mut ed, "/x/notes.txt");
        ed.buffer.major_mode = "text-mode".into();
        assert_eq!(ed.mode_label(&ed.buffer), "Text");
    }

    #[test]
    fn a_tab_stays_where_it_is_whatever_is_visited() {
        let mut ed = Editor::new();
        let [a, b, c] = ["/x/a.rs", "/x/b.rs", "/x/c.rs"].map(|p| open(&mut ed, p));
        assert_eq!(ed.frame().tabs, [a, b, c]);
        ed.apply(EditorCommand::Tabs(TabEdit::Select(a)));
        ed.sync_tabs();
        assert_eq!((ed.buffer.id, ed.frame().tabs.clone()), (a, vec![a, b, c]));
        for (step, at) in [(-1, c), (1, a), (2, c)] {
            ed.apply(EditorCommand::Tabs(TabEdit::Step(step)));
            assert_eq!(ed.buffer.id, at);
        }
        ed.apply(EditorCommand::Tabs(TabEdit::Move(-1)));
        assert_eq!(ed.frame().tabs, [a, c, b]);
        ed.apply(EditorCommand::Tabs(TabEdit::Place(a, 9)));
        ed.sync_tabs();
        assert_eq!(ed.frame().tabs, [c, b, a]);
    }

    #[test]
    fn a_tab_whose_buffer_is_in_sight_is_gone_to_and_not_shown_twice() {
        let mut ed = Editor::new();
        let a = open(&mut ed, "/x/a.rs");
        let left = ed.frame().current;
        ed.apply(EditorCommand::SplitWindow(crate::frame::Split::Columns));
        open(&mut ed, "/x/b.rs");
        ed.apply(EditorCommand::Tabs(TabEdit::Select(a)));
        assert_eq!((ed.buffer.id, ed.frame().current), (a, left));
    }

    #[test]
    fn the_start_screen_has_no_tab_and_a_passing_page_has_one_while_it_is_shown() {
        let mut ed = Editor::new();
        ed.sync_tabs();
        assert!(ed.frame().tabs.is_empty(), "{:?}", ed.buffer.name());
        let a = open(&mut ed, "/x/a.rs");
        mode(&mut ed, "magit-log-mode", "Log", true);
        for (kind, name, major, stays) in [
            (BufferKind::Magit, "magit-log: zemacs", "magit-log-mode", false),
            (BufferKind::Text, "*Messages*", "fundamental-mode", false),
            (BufferKind::Magit, "magit: zemacs", "magit-status-mode", true),
        ] {
            let id = ed.show_named(kind, Some(name), "");
            ed.buffer.major_mode = major.into();
            ed.sync_tabs();
            assert_eq!(ed.frame().tabs.last(), Some(&id), "{name}");
            ed.apply(EditorCommand::Tabs(TabEdit::Select(a)));
            ed.sync_tabs();
            assert_eq!(ed.frame().tabs.contains(&id), stays, "{name}");
        }
    }

    #[test]
    fn a_page_is_called_what_a_person_would_call_it() {
        let mut ed = Editor::new();
        mode(&mut ed, "leetcode-page-mode", "LeetCode", false);
        mode(&mut ed, "magit-status-mode", "Magit", false);
        mode(&mut ed, "help-mode", "", false);
        use BufferKind::*;
        for (kind, name, major, want) in [
            (Text, "*leetcode*", "leetcode-page-mode", "LeetCode|"),
            (Magit, "magit: zemacs", "magit-status-mode", "Magit|zemacs"),
            (Magit, "magit: /a/long/zemacs", "magit-status-mode", "Magit|/a/long/zemacs"),
            (Text, "*help: The debugger*", "help-mode", "The debugger|"),
            (Dired, "/Users/me/Code/zemacs/", "dired-mode", "zemacs|/Users/me/Code"),
            (Dired, "/", "dired-mode", "/|"),
            (Terminal, "*terminal*", "terminal-mode", "Terminal|"),
            (Terminal, "*terminal*<2>", "terminal-mode", "Terminal|2"),
            (Terminal, "*terminal build-box*", "terminal-mode", "build-box|"),
            (Text, "*claude-setup*", "fundamental-mode", "Claude setup|"),
        ] {
            assert_eq!(named(&mut ed, kind, name, major), want, "{name}");
        }
    }

    #[test]
    fn two_files_of_one_name_say_as_much_of_their_directories_as_it_takes() {
        let mut ed = Editor::new();
        for p in ["/z/core/src/lib.rs", "/z/render/src/lib.rs", "/z/render/src/kit.rs"] {
            open(&mut ed, p);
        }
        let details: Vec<String> = ed.tabs(ed.frame()).into_iter().map(|t| t.detail).collect();
        assert_eq!(details, ["core/src", "render/src", ""]);
        assert_eq!(apart("/a/x", &["/b/y"]), "x");
        assert_eq!(apart("/x", &["/a/x"]), "/x");
    }

    #[test]
    fn closing_a_tab_asks_first_when_something_would_be_lost() {
        let mut ed = Editor::new();
        let (a, b) = (open(&mut ed, "/x/a.rs"), open(&mut ed, "/x/b.rs"));
        let close = |ed: &mut Editor, id| ed.apply(EditorCommand::Tabs(TabEdit::Close { buffer: id, asked: false }));
        ed.apply(EditorCommand::InsertText("typed".into()));
        close(&mut ed, b);
        assert!(ed.buffer_by_id(b).is_some());
        assert!(ed.prompt.as_ref().is_some_and(|p| p.label.starts_with("b.rs is not saved.")));
        for key in "yes".chars().map(crate::Key::Char).chain([crate::Key::Enter]) {
            for cmd in ed.handle_key(key) {
                ed.apply(cmd);
            }
        }
        assert!(ed.buffer_by_id(b).is_none());
        // Frozen since it was typed in, which is how org shows a page.
        ed.apply(EditorCommand::InsertText("typed".into()));
        ed.buffer.read_only = true;
        close(&mut ed, a);
        assert!(ed.buffer_by_id(a).is_some() && ed.prompt.is_some(), "what was typed is there to lose");
        ed.handle_key(crate::Key::Esc);
        ed.buffer.modified = false;
        // The live one, by the number a command has for it.
        assert_eq!(ed.buffer.id, a);
        close(&mut ed, 0);
        ed.sync_tabs();
        assert!(ed.buffer_by_id(a).is_none() && ed.frame().tabs.is_empty());
    }
}
