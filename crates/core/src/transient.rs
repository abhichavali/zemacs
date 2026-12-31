//! Transients: a command that is a menu of its own arguments.
//!
//! `P` in magit does not push. It opens a panel that lists the switches a push
//! can take, the places it can go and the key for each; `-f` turns "force with
//! lease" on and the panel stays, `p` pushes with whatever is on by then. That
//! is Emacs' `transient`, and this is the part of it that has to be here: what
//! is open, what is switched on, and which key does what.
//!
//! **What a transient contains is Lisp's** (`define-transient` in
//! `runtime/modes/transient.lisp`), and arrives as data. The keys are answered
//! in core and not there for one reason: people type `P - f p` as fast as they
//! type a word. Asked of the image, each of those would be a round trip, and a
//! key pressed during it would land in the buffer underneath — `p` is "previous
//! section" there and `x` is "discard". Here the second key is read by the panel
//! the first one opened, always.
//!
//! What a key *fires* is a name, run the way a binding's is
//! ([`Editor::run_action`]). The arguments go with it, bound around the call
//! rather than left somewhere for the command to pick up: the command runs on
//! the Lisp thread, and by then the next panel may already be open.
//!
//! A key the panel does not know is looked up in the keymap as the continuation
//! of the key that opened it: with `c` a transient, a config's own
//! `(define-key "magit" "c x" "my-commit")` still runs, and is listed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::{Editor, EditorCommand, Key};

/// Between the fields of one record of a definition, between records, and
/// between the choices in one field. Control characters, because every printable
/// one is something a label may say.
const FIELD: char = '\u{1f}';
const RECORD: char = '\u{1e}';
const CHOICE: char = '\u{1d}';

/// One menu, as Lisp declared it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transient {
    pub name: String,
    pub title: String,
    /// A Lisp function told that the panel has opened, to fill in the labels
    /// only git can answer: where a push would go.
    pub on_open: String,
    /// What is switched on when nobody has saved anything else.
    pub value: Vec<String>,
    /// Start from the arguments of the page it is opened on instead: a panel
    /// that changes what is on screen begins with what is on screen.
    pub from_page: bool,
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub when: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The keys that reach it, as `define-key` spells a sequence: `- f`, `c`.
    pub key: String,
    pub label: String,
    pub when: String,
    pub does: Does,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    /// `--force`: on or off.
    Switch(String),
    /// `--author=` and then a value, asked for with the Lisp reader named here.
    Value { arg: String, reader: String, choices: Vec<String> },
    /// Run this command. `stay` keeps the panel up afterwards: a setting changed
    /// from it, whose new value the panel then shows.
    Run { command: String, stay: bool },
}

/// The panel that is up.
#[derive(Clone, Debug, Default)]
pub struct Open {
    pub def: Arc<Transient>,
    pub args: Vec<String>,
    /// The keys typed so far of a sequence: `-`, waiting for `f`.
    pub pending: Vec<String>,
    /// The sequence that opened it, which is what a config's own keys continue.
    pub from: String,
    /// Labels Lisp has filled in since, by key. An empty one hides its row.
    pub labels: HashMap<String, String>,
}

/// Everything about transients the editor holds.
#[derive(Debug, Default)]
pub struct Transients {
    defs: HashMap<String, Arc<Transient>>,
    /// Arguments kept for the session (`C-x s`), or read back from the file
    /// `C-x C-s` writes. Lisp owns the file.
    kept: HashMap<String, Vec<String>>,
    pub open: Option<Open>,
    /// What is true of the repository in front of you — `rebase`, `merge` — for
    /// the rows that say `:when`.
    pub context: HashSet<String>,
    /// The binding being run, for [`Open::from`].
    pub(crate) typed: String,
}

/// A change to them, from Lisp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransientEdit {
    /// A definition, in the format [`parse`] reads.
    Define(String),
    /// Switch an argument on in the open panel, or an option to this value.
    Set(String),
    /// `KEY\x1fLABEL`.
    Label(String),
    /// `NAME\x1fARG\x1fARG…`: the arguments to start from.
    Keep(String),
    /// The words that are true now, separated by spaces.
    Context(String),
    Close,
}

/// A row of the panel as it stands, for the renderer and for `screen`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub label: String,
    /// The argument, and its value when it is an option that has one.
    pub arg: String,
    pub on: bool,
    /// Whether the keys typed so far can still reach it.
    pub reachable: bool,
}

/// The panel, laid out as groups: a title and its rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Panel {
    pub title: String,
    pub groups: Vec<(String, Vec<Row>)>,
}

/// Read a definition. Records are `t` (the transient), then `g` (a group) each
/// followed by its rows: `s` a switch, `o` an option, `c` a command.
pub fn parse(text: &str) -> Option<Transient> {
    let mut out = Transient::default();
    for record in text.split(RECORD).filter(|r| !r.is_empty()) {
        let f: Vec<&str> = record.split(FIELD).collect();
        let at = |i: usize| f.get(i).copied().unwrap_or("").to_string();
        let list = |s: String| -> Vec<String> {
            s.split(CHOICE).filter(|c| !c.is_empty()).map(str::to_string).collect()
        };
        let does = match f[0] {
            "t" => {
                (out.name, out.title, out.on_open) = (at(1), at(2), at(3));
                out.value = list(at(4));
                out.from_page = at(5) == "page";
                continue;
            }
            "g" => {
                out.groups.push(Group { title: at(1), when: at(2), items: Vec::new() });
                continue;
            }
            "s" => Does::Switch(at(4)),
            "o" => Does::Value { arg: at(4), reader: at(5), choices: list(at(6)) },
            "c" => Does::Run { command: at(4), stay: at(5) == "stay" },
            _ => return None,
        };
        let item = Item { key: at(1), label: at(2), when: at(3), does };
        out.groups.last_mut()?.items.push(item);
    }
    (!out.name.is_empty()).then_some(out)
}

/// Whether a `:when` holds: every word of it is true, `!word` meaning not.
fn holds(when: &str, context: &HashSet<String>) -> bool {
    when.split_whitespace().all(|w| match w.strip_prefix('!') {
        Some(w) => !context.contains(w),
        None => context.contains(w),
    })
}

/// The value an option has among `args`: what follows it in the one that starts
/// with it. A switch that happens to begin the same way is not a value, so an
/// option that ends in `=` only matches whole.
fn value_of<'a>(args: &'a [String], arg: &str) -> Option<&'a str> {
    args.iter().find_map(|a| a.strip_prefix(arg)).filter(|v| !v.is_empty())
}

/// `(list "NAME" "ARG" …)`.
fn lisp_list(name: &str, args: &[String]) -> String {
    let q = crate::query::lisp_string;
    let words: Vec<String> = std::iter::once(q(name)).chain(args.iter().map(|a| q(a))).collect();
    format!("(list {})", words.join(" "))
}

/// `cmds`, with every call into Lisp told which transient it came from.
fn with_args(cmds: Vec<EditorCommand>, name: &str, args: &[String]) -> Vec<EditorCommand> {
    cmds.into_iter()
        .map(|c| match c {
            EditorCommand::CallLisp(src) => EditorCommand::CallLisp(format!(
                "(let ((zemacs::*transient-fired* {})) {src})",
                lisp_list(name, args)
            )),
            other => other,
        })
        .collect()
}

impl Transients {
    pub fn is(&self, name: &str) -> bool {
        self.defs.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.defs.keys().map(String::as_str)
    }

    /// The arguments `name` starts with: the ones kept, or its own default.
    pub fn args_of(&self, name: &str) -> Vec<String> {
        match (self.kept.get(name), self.defs.get(name)) {
            (Some(kept), _) => kept.clone(),
            (None, Some(def)) => def.value.clone(),
            _ => Vec::new(),
        }
    }

    /// Carry out what Lisp asked.
    pub(crate) fn edit(&mut self, edit: TransientEdit) {
        match edit {
            TransientEdit::Define(text) => {
                if let Some(def) = parse(&text) {
                    self.defs.insert(def.name.clone(), Arc::new(def));
                }
            }
            TransientEdit::Set(arg) => {
                let Some(open) = self.open.as_mut() else { return };
                // An option replaces the value it had; `arg` names it whole, so
                // the row it belongs to is the one whose prefix it starts with.
                let of = open.def.groups.iter().flat_map(|g| &g.items).find_map(|i| match &i.does {
                    Does::Value { arg: a, .. } if arg.starts_with(a.as_str()) => Some(a.clone()),
                    _ => None,
                });
                if let Some(prefix) = of {
                    open.args.retain(|a| !a.starts_with(&prefix));
                    if arg.len() == prefix.len() {
                        return;
                    }
                }
                if !open.args.contains(&arg) {
                    open.args.push(arg);
                }
            }
            TransientEdit::Label(text) => {
                if let (Some(open), Some((key, label))) = (self.open.as_mut(), text.split_once(FIELD)) {
                    open.labels.insert(key.to_string(), label.to_string());
                }
            }
            TransientEdit::Keep(text) => {
                let mut words = text.split(FIELD).map(str::to_string);
                if let Some(name) = words.next() {
                    self.kept.insert(name, words.filter(|w| !w.is_empty()).collect());
                }
            }
            TransientEdit::Context(words) => {
                self.context = words.split_whitespace().map(str::to_string).collect();
            }
            TransientEdit::Close => self.open = None,
        }
    }

    /// The rows of the open transient that apply here, with their keys.
    fn live(&self) -> Vec<(&Group, Vec<&Item>)> {
        let Some(open) = &self.open else { return Vec::new() };
        open.def
            .groups
            .iter()
            .filter(|g| holds(&g.when, &self.context))
            .map(|g| {
                let shown = |i: &&Item| {
                    holds(&i.when, &self.context)
                        && open.labels.get(&i.key).is_none_or(|l| !l.is_empty())
                };
                (g, g.items.iter().filter(shown).collect::<Vec<_>>())
            })
            .filter(|(_, items)| !items.is_empty())
            .collect()
    }
}

impl Editor {
    /// Put transient `name` up. `false` when there is none.
    pub(crate) fn open_transient(&mut self, name: &str) -> Vec<EditorCommand> {
        let Some(def) = self.transients.defs.get(name).cloned() else {
            return vec![];
        };
        let hook = match def.on_open.as_str() {
            "" => vec![],
            f => vec![EditorCommand::CallLisp(format!("({f})"))],
        };
        let page = self.buffer.sections.as_ref().filter(|_| def.from_page).map(|s| s.args.clone());
        self.transients.open = Some(Open {
            args: page.unwrap_or_else(|| self.transients.args_of(name)),
            from: std::mem::take(&mut self.transients.typed),
            def,
            ..Default::default()
        });
        self.which_key.clear();
        self.status.clear();
        hook
    }

    /// A key while a transient is up.
    pub(crate) fn transient_key(&mut self, key: Key) -> Vec<EditorCommand> {
        let Some(mut open) = self.transients.open.take() else {
            return vec![];
        };
        // Both leave, whatever is half typed: a panel nobody asked for has to go
        // away on the key everybody presses first.
        if matches!(key, Key::Esc | Key::Ctrl('g')) {
            return vec![];
        }
        open.pending.push(key.token());
        let typed = open.pending.join(" ");
        self.transients.open = Some(open);

        let found = self.transients.live().into_iter().flat_map(|(_, i)| i).find(|i| i.key == typed).cloned();
        if let Some(item) = found {
            return self.transient_item(&item);
        }
        let more = format!("{typed} ");
        let open = self.transients.open.as_mut().expect("put back above");
        let name = open.def.name.clone();
        match typed.as_str() {
            // Emacs' own two: for this session, and for good.
            "C-x" => return vec![],
            "C-x s" | "C-x C-s" => {
                open.pending.clear();
                let args = open.args.clone();
                let call = format!(
                    "(zemacs::%transient-keep {} {})",
                    lisp_list(&name, &args),
                    if typed == "C-x s" { "nil" } else { "t" }
                );
                self.transients.kept.insert(name, args);
                return vec![EditorCommand::CallLisp(call)];
            }
            _ => {}
        }
        if self.transients.live().iter().flat_map(|(_, i)| i).any(|i| i.key.starts_with(&more)) {
            return vec![];
        }
        // A key of the config's own, under the one that opened this.
        let open = self.transients.open.take().expect("put back above");
        let whole = format!("{} {typed}", open.from);
        if !open.from.is_empty() {
            if let Some(action) = self.mode_binding(&whole).or_else(|| self.keymap_lookup(&whole)) {
                let cmds = self.run_action(&action);
                return with_args(cmds, &name, &open.args);
            }
            if self.mode_prefix(&whole) || self.keymap_prefix(&whole) {
                self.transients.open = Some(open);
                return vec![];
            }
        }
        if typed == "q" {
            return vec![];
        }
        // Not a way out: a mistyped key in the middle of `P - f p` must not be
        // followed by a `p` that means something else.
        let title = open.def.title.clone();
        self.transients.open = Some(Open { pending: Vec::new(), ..open });
        vec![EditorCommand::Status(format!("{typed} is not in {title}"))]
    }

    fn transient_item(&mut self, item: &Item) -> Vec<EditorCommand> {
        let Some(mut open) = self.transients.open.take() else { return vec![] };
        open.pending.clear();
        let name = open.def.name.clone();
        match &item.does {
            Does::Switch(arg) => {
                match open.args.iter().position(|a| a == arg) {
                    Some(i) => drop(open.args.remove(i)),
                    None => open.args.push(arg.clone()),
                }
                self.transients.open = Some(open);
                vec![]
            }
            Does::Value { arg, reader, choices } => {
                // Pressed again, an option is taken off, as in Emacs.
                let had = value_of(&open.args, arg).is_some();
                if had {
                    open.args.retain(|a| !a.starts_with(arg.as_str()));
                }
                self.transients.open = Some(open);
                if had {
                    return vec![];
                }
                let q = crate::query::lisp_string;
                let choices: Vec<String> = choices.iter().map(|c| q(c)).collect();
                vec![EditorCommand::CallLisp(format!(
                    "(zemacs::%transient-read {} {} {} (list {}))",
                    q(arg),
                    q(&item.label),
                    q(reader),
                    choices.join(" ")
                ))]
            }
            Does::Run { command, stay } => {
                let args = open.args.clone();
                // A panel opened from a panel is under its own key, wherever that
                // was pressed: `? c x` finds what a config put on `c x`.
                self.transients.typed = if self.transients.is(command) { item.key.clone() } else { open.from.clone() };
                let hook = open.def.on_open.clone();
                if *stay {
                    self.transients.open = Some(open);
                }
                let out = self.run_action(command);
                let mut out = with_args(out, &name, &args);
                if *stay && !hook.is_empty() {
                    out.push(EditorCommand::CallLisp(format!("({hook})")));
                }
                out
            }
        }
    }

    /// The open transient as a picture of itself, or `None`.
    pub fn transient_panel(&self) -> Option<Panel> {
        let open = self.transients.open.as_ref()?;
        let typed = open.pending.join(" ");
        let reachable = |key: &str| typed.is_empty() || key.starts_with(&format!("{typed} "));
        let mut groups: Vec<(String, Vec<Row>)> = self
            .transients
            .live()
            .into_iter()
            .map(|(g, items)| {
                let rows: Vec<Row> = items
                    .into_iter()
                    // A row with no words answers its key and says nothing: a
                    // second spelling of a row that is there already.
                    .filter(|i| !i.label.is_empty())
                    .map(|i| {
                        let (arg, on) = match &i.does {
                            Does::Switch(a) => (a.clone(), open.args.contains(a)),
                            Does::Value { arg, .. } => match value_of(&open.args, arg) {
                                Some(v) => (format!("{arg}{v}"), true),
                                None => (arg.clone(), false),
                            },
                            Does::Run { .. } => (String::new(), false),
                        };
                        Row {
                            reachable: reachable(&i.key),
                            label: open.labels.get(&i.key).unwrap_or(&i.label).clone(),
                            key: i.key.clone(),
                            arg,
                            on,
                        }
                    })
                    .collect();
                (g.title.clone(), rows)
            })
            .filter(|(_, rows): &(String, Vec<Row>)| !rows.is_empty())
            .collect();
        let mine = self.transient_bindings(open);
        if !mine.is_empty() {
            let rows = mine
                .into_iter()
                .map(|(key, label)| Row { reachable: reachable(&key), key, label, arg: String::new(), on: false })
                .collect();
            groups.push(("Bound here".into(), rows));
        }
        Some(Panel { title: open.def.title.clone(), groups })
    }

    /// The keys a config has bound under the one that opened this panel, less
    /// the ones the panel answers itself.
    fn transient_bindings(&self, open: &Open) -> Vec<(String, String)> {
        if open.from.is_empty() {
            return Vec::new();
        }
        let under = format!("{} ", open.from);
        let own: Vec<&str> = open.def.groups.iter().flat_map(|g| &g.items).map(|i| i.key.as_str()).collect();
        let modes = |m: &String| *m == self.buffer.major_mode || self.buffer.minor_modes.contains(m);
        let states: Vec<_> = self.keymaps().collect();
        let mut out: Vec<(String, String)> = self
            .mode_keymap
            .iter()
            .filter(|((m, _), _)| modes(m))
            .map(|((_, k), c)| (k, c))
            .chain(self.keymap.iter().filter(|((m, _), _)| states.contains(m)).map(|((_, k), c)| (k, c)))
            .filter_map(|(k, c)| Some((k.strip_prefix(&under)?.to_string(), c.clone())))
            .filter(|(k, _)| !own.contains(&k.as_str()))
            .collect();
        out.sort();
        out.dedup_by(|a, b| a.0 == b.0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{feed, fresh};

    fn push() -> String {
        [
            "t\u{1f}demo-push\u{1f}Push\u{1f}\u{1f}--tags",
            "g\u{1f}Arguments\u{1f}",
            "s\u{1f}- f\u{1f}Force with lease\u{1f}\u{1f}--force-with-lease",
            "s\u{1f}- t\u{1f}Tags\u{1f}\u{1f}--tags",
            "o\u{1f}= a\u{1f}Author\u{1f}\u{1f}--author=\u{1f}author\u{1f}",
            "g\u{1f}Push\u{1f}",
            "c\u{1f}p\u{1f}push remote\u{1f}\u{1f}demo-run",
            "c\u{1f}a\u{1f}abort\u{1f}rebase\u{1f}demo-abort",
        ]
        .join("\u{1e}")
    }

    fn open() -> Editor {
        let mut ed = fresh("text");
        ed.apply(EditorCommand::Transient(TransientEdit::Define(push())));
        ed.apply(EditorCommand::BindKey { mode: "normal".into(), keys: "P".into(), command: "demo-push".into() });
        feed(&mut ed, &[Key::Char('P')]);
        assert!(ed.transients.open.is_some());
        ed
    }

    fn fired(cmds: Vec<EditorCommand>) -> String {
        match cmds.first() {
            Some(EditorCommand::CallLisp(f)) => f.clone(),
            other => panic!("nothing ran: {other:?}"),
        }
    }

    #[test]
    fn a_switch_is_toggled_and_the_panel_stays_until_a_command_runs() {
        let mut ed = open();
        feed(&mut ed, &[Key::Char('-')]);
        let panel = ed.transient_panel().unwrap();
        assert!(!panel.groups[1].1[0].reachable, "`p` cannot follow `-`");
        feed(&mut ed, &[Key::Char('f'), Key::Char('-'), Key::Char('t')]);
        assert_eq!(
            fired(ed.handle_key(Key::Char('p'))),
            "(let ((zemacs::*transient-fired* (list \"demo-push\" \"--force-with-lease\"))) (demo-run))"
        );
        assert!(ed.transients.open.is_none());
    }

    #[test]
    fn an_option_is_asked_for_and_pressed_again_is_taken_off() {
        let mut ed = open();
        feed(&mut ed, &[Key::Char('=')]);
        assert!(fired(ed.handle_key(Key::Char('a'))).starts_with("(zemacs::%transient-read \"--author=\""));
        ed.apply(EditorCommand::Transient(TransientEdit::Set("--author=Ada".into())));
        let row = ed.transient_panel().unwrap().groups[0].1[2].clone();
        assert_eq!((row.arg.as_str(), row.on), ("--author=Ada", true));
        feed(&mut ed, &[Key::Char('='), Key::Char('a')]);
        assert_eq!(ed.transients.open.as_ref().unwrap().args, ["--tags"]);
    }

    #[test]
    fn a_row_shows_only_where_it_applies() {
        let mut ed = open();
        let rows = |ed: &Editor| ed.transient_panel().unwrap().groups[1].1.len();
        assert_eq!(rows(&ed), 1);
        ed.apply(EditorCommand::Transient(TransientEdit::Context("rebase remote".into())));
        assert_eq!(rows(&ed), 2);
    }

    #[test]
    fn a_config_binding_under_the_opening_key_still_runs_and_is_listed() {
        let mut ed = fresh("text");
        ed.apply(EditorCommand::Transient(TransientEdit::Define(push())));
        // Either way round: the family before the whole key, and after it.
        for (keys, command) in [("P x", "mine-one"), ("P", "demo-push"), ("P y", "mine-two")] {
            ed.apply(EditorCommand::BindKey { mode: "normal".into(), keys: keys.into(), command: command.into() });
        }
        feed(&mut ed, &[Key::Char('P')]);
        let bound = ed.transient_panel().unwrap().groups.last().unwrap().clone();
        assert_eq!(bound.1.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["x", "y"]);
        assert!(fired(ed.handle_key(Key::Char('y'))).ends_with("(mine-two))"));
    }

    #[test]
    fn a_wrong_key_keeps_the_panel_and_esc_leaves_it() {
        let mut ed = open();
        ed.handle_key(Key::Char('z'));
        assert!(ed.transients.open.is_some(), "the next key would have landed in the buffer");
        ed.handle_key(Key::Esc);
        assert!(ed.transients.open.is_none());
        assert_eq!(ed.buffer.text.to_string(), "text");
    }

    #[test]
    fn arguments_are_kept_for_the_next_time() {
        let mut ed = open();
        feed(&mut ed, &[Key::Char('-'), Key::Char('f'), Key::Ctrl('x'), Key::Char('s'), Key::Esc, Key::Char('P')]);
        assert_eq!(ed.transients.open.as_ref().unwrap().args, ["--tags", "--force-with-lease"]);
    }
}
