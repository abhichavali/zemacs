//! What an org file is made of, read once from top to bottom: its settings,
//! drawers, blocks, figures, tables, headings, numbered equations, and everything
//! in it that something else may refer to.
//!
//! [`org`](crate::org) answers what a *line* is. This answers what a document is,
//! and it is what lets an editor draw one: that these three keyword lines and the
//! link under them are one figure with a caption, that it is Figure 2, and that
//! `\eqref{eq:7}` forty pages on is equation (12). Lisp decides what any of it
//! looks like (`runtime/modes/org-document.lisp`).
//!
//! In Rust because every number in a document depends on everything before it, so
//! the whole of it is read again whenever its structure changes. An 85 KB paper
//! takes under a millisecond.
//!
//! Offsets are characters, as everywhere, and a range of lines stops before the
//! newline of the last of them.
//!
//! ponytail: what a document is numbered as is LaTeX's `article` with one counter
//! for each kind of theorem. A class that numbers its equations within sections, or
//! a `\newtheorem` that shares a counter, comes out numbered otherwise in the PDF
//! than on the screen. Reading `\numberwithin` and `\newtheorem` out of the
//! `#+latex_header:` lines is the way there.

use crate::org::{is_opaque_block, latex_fragments, LatexFragment};

/// A line of the document, as offsets of its first character and of its newline.
type Lines = (usize, usize);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// `#+key: value`, but for the ones that belong to what follows them.
    Setting { at: Lines, key: String, value: String },
    /// A run of `# ...` lines.
    Comment { at: Lines },
    /// `:PROPERTIES:` to `:END:`, and the other drawers.
    Drawer { at: Lines, name: String },
    Heading { at: Lines, level: usize, number: Option<String> },
    Block(Block),
    Figure { at: Lines, link: Lines, path: String, width: Option<String>, about: About },
    Table { at: Lines, about: About },
    /// A display equation with a number, and what the counter was before it.
    Equation { at: Lines, counter: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The `#+begin_` line, and the `#+end_` line if there is one.
    pub head: Lines,
    pub tail: Option<Lines>,
    /// Lower case: `abstract`, `src`.
    pub name: String,
    /// What follows it on the line.
    pub args: String,
    /// Whether its lines are text to be read as they are and not as org.
    pub opaque: bool,
    /// Whether the text starts by saying what it is, `*Theorem 3.* Let`, and so
    /// needs no label over it.
    pub titled: bool,
    pub about: About,
}

/// The `#+caption:`, `#+name:` and `#+attr_...:` lines in front of something.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// The first caption line, and where the caption's own text starts on it.
    pub caption: Option<(Lines, usize)>,
    /// Every other one of them.
    pub rest: Vec<Lines>,
    pub number: Option<String>,
}

/// Something that can be referred to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    /// As a link would say it: `fig-1`, `#sec-2`, `eq:7`, `fn:1`, `*A heading`.
    pub name: String,
    /// `figure`, `table`, `equation`, `section`, `target`, `footnote`, or the name
    /// of the block.
    pub kind: String,
    /// What a reference to it shows. Nothing for a target, which has only its text.
    pub number: Option<String>,
    pub at: usize,
    /// How it starts, for whoever asks what it is.
    pub text: String,
}

/// A place in the text that names something else, or is a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    pub at: (usize, usize),
    /// `eqref`, `ref`, `cref`, `cite`, `citet` (the authors as a part of the
    /// sentence), `footnote`, `link` for an org link with no words of its own, and
    /// `target` for the `<<name>>` that the others name.
    pub kind: &'static str,
    /// What it names; for a citation the keys, with commas between them.
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    pub items: Vec<Item>,
    pub labels: Vec<Label>,
    pub mentions: Vec<Mention>,
}

/// Blocks a paper numbers. `example` is not one of them: org's own means text that
/// is to be left alone.
const NUMBERED: &[&str] = &[
    "theorem", "lemma", "proposition", "corollary", "definition", "assumption", "remark", "claim", "conjecture",
    "axiom", "algorithm", "exercise", "problem", "hypothesis", "observation", "fact",
];

/// Keyword lines that say something about what is under them.
fn is_about(key: &str) -> bool {
    matches!(key, "caption" | "name" | "tblname" | "label" | "results" | "header" | "plot")
        || key.starts_with("attr_")
}

struct Line {
    start: usize,
    text: Vec<char>,
    /// The first character that is no blank, or the length.
    indent: usize,
}

impl Line {
    fn at(&self) -> Lines {
        (self.start, self.start + self.text.len())
    }

    fn body(&self) -> &[char] {
        &self.text[self.indent..]
    }

    fn string(&self) -> String {
        self.text.iter().collect()
    }

    /// `(key, value, where the value starts)` of a `#+key: value` line, the key in
    /// lower case and without any `[...]` it has.
    fn keyword(&self) -> Option<(String, String, usize)> {
        let body = self.body();
        if body.len() < 3 || body[0] != '#' || body[1] != '+' {
            return None;
        }
        let end = body.iter().position(|c| *c == ':')?;
        let key: String = body[2..end].iter().collect::<String>().to_ascii_lowercase();
        let key = key.split('[').next().unwrap_or_default().to_string();
        if key.is_empty() || key.contains(char::is_whitespace) {
            return None;
        }
        let from = end + 1 + body[end + 1..].iter().take_while(|c| c.is_whitespace()).count();
        let value: String = body[from..].iter().collect::<String>().trim_end().to_string();
        Some((key, value, self.start + self.indent + from))
    }

    /// The name and the rest of a `#+begin_name rest` or `#+end_name` line.
    fn fence(&self, word: &str) -> Option<(String, String)> {
        let body: String = self.body().iter().collect();
        let rest = body.strip_prefix("#+")?;
        let head = rest.get(..word.len())?;
        if !head.eq_ignore_ascii_case(word) {
            return None;
        }
        let rest = &rest[word.len()..];
        let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        (!name.is_empty()).then(|| (name.to_ascii_lowercase(), args.trim().to_string()))
    }

    fn stars(&self) -> Option<usize> {
        let n = self.text.iter().take_while(|c| **c == '*').count();
        (n > 0 && self.text.get(n) == Some(&' ')).then_some(n)
    }
}

/// `[[file:x.png]]` alone on its line, as the path.
fn picture(line: &Line) -> Option<String> {
    let body: String = line.body().iter().collect();
    let target = body.trim_end().strip_prefix("[[")?.strip_suffix("]]")?;
    if target.contains("]") || target.contains("[") {
        return None;
    }
    let path = target.strip_prefix("file:").unwrap_or(target);
    let dot = path.rfind('.')?;
    let known = ["png", "svg", "svgz", "jpg", "jpeg"];
    known.contains(&path[dot + 1..].to_ascii_lowercase().as_str()).then(|| path.to_string())
}

/// The number the text gives itself, when it starts by naming its kind: `1.2` for
/// `*Theorem 1.2* (Fermat)`, and an empty one for `*Proof.*`.
fn own_title(kind: &str, text: &str) -> Option<String> {
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || "*/_".contains(c));
    let head = text.get(..kind.len())?;
    let rest = &text[kind.len()..];
    if !head.eq_ignore_ascii_case(kind) || rest.starts_with(char::is_alphabetic) {
        return None;
    }
    let number: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
    let number = number.trim_end_matches('.');
    Some(if number.starts_with(|c: char| c.is_ascii_digit()) { number.into() } else { String::new() })
}

fn short(text: &str) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match one.char_indices().nth(240) {
        Some((i, _)) => format!("{}…", &one[..i]),
        None => one,
    }
}

pub fn org_document(text: &str) -> Document {
    let mut lines = Vec::new();
    let mut start = 0;
    for raw in text.split('\n') {
        let text: Vec<char> = raw.trim_end_matches('\r').chars().collect();
        let indent = text.iter().position(|c| !c.is_whitespace()).unwrap_or(text.len());
        let len = raw.chars().count();
        lines.push(Line { start, text, indent });
        start += len + 1;
    }
    let mut r = Reader { lines, doc: Document::default(), numbered: false, sections: Vec::new(), counts: Vec::new() };
    r.numbered = r.lines.iter().filter_map(Line::keyword).any(|(key, value, _)| {
        (key == "options" && value.split_whitespace().any(|o| o.strip_prefix("num:").is_some_and(|v| v != "nil")))
            || (key == "startup" && value.split_whitespace().any(|o| o == "num"))
    });
    r.read();
    let fragments = latex_fragments(text);
    r.equations(&fragments);
    r.mentions(&fragments);
    r.doc
}

struct Reader {
    lines: Vec<Line>,
    doc: Document,
    /// Whether the headings have numbers, which is the document's to ask for.
    numbered: bool,
    sections: Vec<usize>,
    /// How many of each kind there have been.
    counts: Vec<(String, usize)>,
}

impl Reader {
    fn count(&mut self, kind: &str) -> usize {
        if let Some((_, n)) = self.counts.iter_mut().find(|(k, _)| k == kind) {
            *n += 1;
            return *n;
        }
        self.counts.push((kind.to_string(), 1));
        1
    }

    fn label(&mut self, name: &str, kind: &str, number: Option<String>, at: usize, text: &str) {
        let label = Label { name: name.into(), kind: kind.into(), number, at, text: short(text) };
        self.doc.labels.push(label);
    }

    fn read(&mut self) {
        let mut i = 0;
        // The `about` lines waiting for something to be about, by line number.
        let mut about: Vec<usize> = Vec::new();
        while i < self.lines.len() {
            if let Some((name, args)) = self.lines[i].fence("begin_") {
                i = self.block(i, name, args, std::mem::take(&mut about));
                continue;
            }
            if let Some((key, value, _)) = self.lines[i].keyword() {
                match is_about(&key) {
                    true => about.push(i),
                    false => {
                        self.settle(&mut about);
                        let at = self.lines[i].at();
                        self.doc.items.push(Item::Setting { at, key, value });
                    }
                }
                i += 1;
                continue;
            }
            let line = &self.lines[i];
            let next = match line.body().first() {
                Some('|') => self.table(i, std::mem::take(&mut about)),
                Some('#') if line.body().get(1).is_none_or(|c| c.is_whitespace()) => {
                    let is = |l: &Line| l.body().first() == Some(&'#') && l.body().get(1).is_none_or(|c| c.is_whitespace());
                    let n = self.lines[i..].iter().take_while(|l| is(l)).count();
                    let at = (line.start, self.lines[i + n - 1].at().1);
                    self.doc.items.push(Item::Comment { at });
                    i + n
                }
                Some(':') => self.drawer(i).unwrap_or(i + 1),
                Some('*') if line.stars().is_some() => self.heading(i),
                Some('[') if picture(line).is_some() => self.figure(i, std::mem::take(&mut about)),
                Some('\\') if !about.is_empty() => {
                    // An equation with a name in front of it. Its number is not
                    // known until they are counted.
                    let names: Vec<(String, usize)> = self.names(&about);
                    let at = line.start;
                    let text = line.string();
                    for (name, _) in names {
                        self.label(&name, "equation", None, at, &text);
                    }
                    self.settle(&mut about);
                    i + 1
                }
                _ => i + 1,
            };
            self.settle(&mut about);
            i = next;
        }
        self.settle(&mut about);
    }

    /// Lines that turned out to be about nothing that is drawn differently for it
    /// are settings like the others.
    fn settle(&mut self, about: &mut Vec<usize>) {
        for i in about.drain(..) {
            if let Some((key, value, _)) = self.lines[i].keyword() {
                let at = self.lines[i].at();
                self.doc.items.push(Item::Setting { at, key, value });
            }
        }
    }

    fn names(&self, about: &[usize]) -> Vec<(String, usize)> {
        about
            .iter()
            .filter_map(|&i| self.lines[i].keyword())
            .filter(|(key, value, _)| matches!(key.as_str(), "name" | "tblname" | "label") && !value.is_empty())
            .map(|(_, value, at)| (value, at))
            .collect()
    }

    /// What those lines say, and the caption's text.
    fn about(&self, about: &[usize]) -> (About, String) {
        let mut out = About::default();
        let mut caption = String::new();
        for &i in about {
            let Some((key, value, from)) = self.lines[i].keyword() else { continue };
            match key == "caption" && out.caption.is_none() {
                true => {
                    out.caption = Some((self.lines[i].at(), from));
                    caption = value;
                }
                false => out.rest.push(self.lines[i].at()),
            }
        }
        (out, caption)
    }

    fn block(&mut self, i: usize, name: String, args: String, about: Vec<usize>) -> usize {
        let end = (i + 1..self.lines.len()).find(|&j| self.lines[j].fence("end_").is_some_and(|(n, _)| n == name));
        let names = self.names(&about);
        let (mut said, caption) = self.about(&about);
        let last = end.unwrap_or(self.lines.len());
        let body: String =
            self.lines[i + 1..last].iter().map(Line::string).collect::<Vec<_>>().join("\n");
        let own = own_title(&name, &body);
        if NUMBERED.contains(&name.as_str()) {
            let count = self.count(&name).to_string();
            said.number = Some(own.clone().filter(|n| !n.is_empty()).unwrap_or(count));
        } else if caption.is_empty() || name != "src" {
        } else {
            said.number = Some(self.count("listing").to_string());
        }
        let at = self.lines[i].start;
        let kind = if name == "src" { "listing" } else { &name }.to_string();
        let text = if caption.is_empty() { &body } else { &caption };
        for (label, _) in names {
            self.label(&label, &kind, said.number.clone(), at, text);
        }
        let opaque = is_opaque_block(&name);
        self.doc.items.push(Item::Block(Block {
            head: self.lines[i].at(),
            tail: end.map(|j| self.lines[j].at()),
            name,
            args,
            opaque,
            titled: own.is_some(),
            about: said,
        }));
        // What is in a block is a document too, unless it is code. An unterminated
        // one is only its first line, or half a word typed at the top of a file
        // would swallow the rest of it.
        match end {
            Some(j) if opaque => j + 1,
            _ => i + 1,
        }
    }

    fn figure(&mut self, i: usize, about: Vec<usize>) -> usize {
        let names = self.names(&about);
        let (mut said, caption) = self.about(&about);
        let width = about.iter().filter_map(|&k| self.lines[k].keyword()).find_map(|(key, value, _)| {
            let mut words = value.split_whitespace().skip_while(|w| *w != ":width");
            words.next();
            key.starts_with("attr_").then(|| words.next().map(String::from)).flatten()
        });
        if said.caption.is_some() {
            said.number = Some(self.count("figure").to_string());
        }
        let link = self.lines[i].at();
        let path = picture(&self.lines[i]).expect("a figure is a picture");
        let first = about.first().map_or(link.0, |&k| self.lines[k].start);
        for (name, _) in names {
            let text = if caption.is_empty() { &path } else { &caption };
            self.label(&name, "figure", said.number.clone(), first, &text.clone());
        }
        self.doc.items.push(Item::Figure { at: (first, link.1), link, path, width, about: said });
        i + 1
    }

    fn table(&mut self, i: usize, about: Vec<usize>) -> usize {
        let n = self.lines[i..].iter().take_while(|l| l.body().first() == Some(&'|')).count();
        let names = self.names(&about);
        let (mut said, caption) = self.about(&about);
        if said.caption.is_some() {
            said.number = Some(self.count("table").to_string());
        }
        let first = about.first().map_or(self.lines[i].start, |&k| self.lines[k].start);
        for (name, _) in names {
            self.label(&name, "table", said.number.clone(), first, &caption);
        }
        let at = (self.lines[i].start, self.lines[i + n - 1].at().1);
        self.doc.items.push(Item::Table { at, about: said });
        i + n
    }

    fn drawer(&mut self, i: usize) -> Option<usize> {
        let body = self.lines[i].string();
        let name = body.trim().strip_prefix(':')?.strip_suffix(':')?.to_string();
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            return None;
        }
        // Not past the next heading: a drawer that is missing its end hides nothing.
        let end = (i + 1..self.lines.len())
            .take_while(|&j| self.lines[j].stars().is_none())
            .find(|&j| self.lines[j].string().trim().eq_ignore_ascii_case(":end:"))?;
        for j in i + 1..end {
            let line = self.lines[j].string();
            let Some((key, value)) = line.trim().strip_prefix(':').and_then(|l| l.split_once(':')) else { continue };
            let value = value.trim();
            let prefix = match key.to_ascii_lowercase().as_str() {
                "custom_id" => "#",
                "id" => "id:",
                _ => continue,
            };
            // The heading this is the drawer of, which is the last one read.
            let heading = self.doc.labels.iter().rev().find(|l| l.kind == "section").cloned();
            if let Some(h) = heading.filter(|_| !value.is_empty()) {
                self.label(&format!("{prefix}{value}"), "section", h.number, h.at, &h.text);
            }
        }
        let at = (self.lines[i].start, self.lines[end].at().1);
        self.doc.items.push(Item::Drawer { at, name });
        Some(end + 1)
    }

    fn heading(&mut self, i: usize) -> usize {
        let line = &self.lines[i];
        let level = line.stars().expect("a heading has stars");
        let title: String = line.text[level + 1..].iter().collect();
        let title = title.trim().to_string();
        let at = line.at();
        // Not part of what is printed, so not counted either.
        let aside = title.starts_with("COMMENT ") || title.ends_with(":noexport:");
        let plain = self.lines[i + 1..]
            .iter()
            .take_while(|l| l.body().first() == Some(&':'))
            .any(|l| l.string().trim().to_ascii_lowercase().starts_with(":unnumbered:"));
        let number = (self.numbered && !aside && !plain).then(|| {
            self.sections.resize(level, 0);
            self.sections[level - 1] += 1;
            self.sections.iter().map(usize::to_string).collect::<Vec<_>>().join(".")
        });
        let words = words_of(&title);
        self.label(&format!("*{words}"), "section", number.clone(), at.0, words);
        self.doc.items.push(Item::Heading { at, level, number });
        i + 1
    }

    /// Number the display equations, in the order they come.
    fn equations(&mut self, fragments: &[LatexFragment]) {
        let mut counter = 0;
        for f in fragments.iter().filter(|f| f.display) {
            let rows = numbered_rows(&f.source);
            let mut n = counter;
            let mut first = None;
            for row in &rows {
                let number = match &row.tag {
                    Some(tag) => tag.clone(),
                    None if row.counted => {
                        n += 1;
                        n.to_string()
                    }
                    None => continue,
                };
                first = first.or(Some(number.clone()));
                for name in &row.labels {
                    self.label(name, "equation", Some(number.clone()), f.start, &f.source);
                }
            }
            // One that has its name on a line in front of it.
            for label in self.doc.labels.iter_mut().filter(|l| l.at <= f.start && f.start < l.at + 8) {
                if label.kind == "equation" && label.number.is_none() {
                    (label.number, label.text) = (first.clone(), short(&f.source));
                }
            }
            if !rows.is_empty() {
                self.doc.items.push(Item::Equation { at: (f.start, f.end), counter });
            }
            counter = n;
        }
        self.doc.items.sort_by_key(|item| item.start());
    }

    /// Everything that names something, and the things only a mention makes: a
    /// `<<name>>`, and a footnote where it is defined.
    fn mentions(&mut self, fragments: &[LatexFragment]) {
        let mut skip: Vec<Lines> = self
            .doc
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Block(b) if b.opaque => Some((b.head.0, b.tail.map_or(b.head.1, |t| t.1))),
                Item::Setting { at, .. } | Item::Comment { at } | Item::Drawer { at, .. } => Some(*at),
                _ => None,
            })
            .chain(fragments.iter().map(|f| (f.start, f.end)))
            .collect();
        skip.sort_unstable();
        let mut skip = skip.into_iter().peekable();
        let mut found = Vec::new();
        for line in &self.lines {
            let mut i = 0;
            while i < line.text.len() {
                let at = line.start + i;
                while skip.peek().is_some_and(|s| s.1 <= at) {
                    skip.next();
                }
                if let Some(s) = skip.peek().filter(|s| s.0 <= at) {
                    i = (s.1 - line.start).max(i + 1);
                    continue;
                }
                match mention(&line.text, i) {
                    Some((end, kind, name)) => {
                        let rest: String = line.text[end..].iter().collect();
                        let defines = kind == "footnote" && i == 0;
                        found.push((Mention { at: (at, line.start + end), kind, name }, defines, rest));
                        i = end;
                    }
                    None => i += 1,
                }
            }
        }
        // A footnote's name is its number when it is one, and the others are
        // numbered as they come up in the text.
        let mut notes: Vec<String> = Vec::new();
        for (m, defines, rest) in found {
            if m.kind == "footnote" {
                let known = notes.iter().position(|n| *n == m.name);
                let place = known.unwrap_or(notes.len());
                if known.is_none() {
                    notes.push(m.name.clone());
                }
                let own = !m.name.is_empty() && m.name.chars().all(|c| c.is_ascii_digit());
                let number = if own { m.name.clone() } else { (place + 1).to_string() };
                if defines {
                    self.label(&format!("fn:{}", m.name), "footnote", Some(number), m.at.0, &rest);
                }
            } else if m.kind == "target" {
                self.label(&m.name, "target", None, m.at.0, &rest);
            }
            self.doc.mentions.push(m);
        }
    }
}

/// The mention that starts at `i`, as `(one past its end, kind, name)`.
fn mention(text: &[char], i: usize) -> Option<(usize, &'static str, String)> {
    let until = |from: usize, close: &str| -> Option<(usize, String)> {
        let close: Vec<char> = close.chars().collect();
        let end = (from..=text.len().checked_sub(close.len())?).find(|&j| text[j..].starts_with(&close))?;
        (end > from).then(|| (end + close.len(), text[from..end].iter().collect()))
    };
    let starts = |word: &str| word.chars().enumerate().all(|(k, c)| text.get(i + k) == Some(&c));
    match text[i] {
        '<' if starts("<<") && text.get(i + 2) != Some(&'<') && (i == 0 || text[i - 1] != '<') => {
            let (end, name) = until(i + 2, ">>")?;
            (!name.contains(['<', '>'])).then_some((end, "target", name))
        }
        '\\' => {
            const COMMANDS: &[(&str, &str)] = &[
                ("eqref", "eqref"),
                ("ref", "ref"),
                ("cref", "cref"),
                ("Cref", "cref"),
                ("autoref", "cref"),
                ("cite", "cite"),
                ("citep", "cite"),
                ("citet", "citet"),
                ("textcite", "citet"),
                ("parencite", "cite"),
            ];
            let word: String = text[i + 1..].iter().take_while(|c| c.is_ascii_alphabetic()).collect();
            let (_, kind) = COMMANDS.iter().find(|(name, _)| *name == word)?;
            let open = i + 1 + word.len();
            let (end, name) = (text.get(open) == Some(&'{')).then(|| until(open + 1, "}"))??;
            Some((end, *kind, name.split(',').map(str::trim).collect::<Vec<_>>().join(",")))
        }
        '[' if starts("[fn:") => {
            let (end, body) = until(i + 4, "]")?;
            // One with its text in it, `[fn:name:text]`, is a note as well.
            let name = body.split(':').next().unwrap_or_default().to_string();
            Some((end, "footnote", name))
        }
        '[' if starts("[cite") => {
            let (end, body) = until(i + 5, "]")?;
            let (style, body) = body.split_once(':')?;
            if !(style.is_empty() || style.starts_with('/')) {
                return None;
            }
            let keys: Vec<String> = body
                .split('@')
                .skip(1)
                .map(|k| k.chars().take_while(|c| !c.is_whitespace() && !";,]".contains(*c)).collect())
                .collect();
            let kind = if style.starts_with("/t") { "citet" } else { "cite" };
            (!keys.is_empty()).then(|| (end, kind, keys.join(",")))
        }
        '[' if starts("[[") && text.get(i + 2) != Some(&'[') => {
            let (end, target) = until(i + 2, "]]")?;
            // With words of its own it is drawn as those, and one that leaves the
            // file is a link and not a reference.
            let elsewhere = target.contains(['[', ']'])
                || target.starts_with(['/', '~', '.'])
                || target.split_once(':').is_some_and(|(s, _)| s != "eq" && s.chars().all(|c| c.is_ascii_alphabetic()));
            (!elsewhere).then_some((end, "link", target))
        }
        _ => None,
    }
}

/// What the keywords of a headline may be. The config has the list it cycles through
/// in Lisp; this one is of the words in anybody's, and a title that starts with one of
/// them for another reason is not in capitals.
const KEYWORDS: [&str; 14] = [
    "TODO", "DONE", "NEXT", "WAIT", "WAITING", "HOLD", "STARTED", "DOING", "CANCELLED", "CANCELED", "KILL",
    "SOMEDAY", "PROJ", "IDEA",
];

/// A headline without its keyword, its `[#A]` and its `:tags:`, which is how org
/// spells it in a link to it.
fn words_of(title: &str) -> &str {
    let mut title = title;
    if let Some((word, rest)) = title.split_once(' ') {
        if KEYWORDS.contains(&word) {
            title = rest.trim_start();
        }
    }
    if title.starts_with("[#") && title.chars().nth(3) == Some(']') {
        title = title.splitn(2, ']').nth(1).unwrap_or("").trim_start();
    }
    if let Some((rest, tags)) = title.rsplit_once(' ') {
        let inner = tags.strip_prefix(':').and_then(|t| t.strip_suffix(':'));
        if inner.is_some_and(|t| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || "_@#%:".contains(c))) {
            title = rest.trim_end();
        }
    }
    title
}

impl Item {
    /// Where it starts, the lines about it included.
    pub fn start(&self) -> usize {
        let first = |at: &Lines, about: &About| {
            let caption = about.caption.map(|(l, _)| l.0);
            about.rest.iter().map(|l| l.0).chain(caption).chain([at.0]).min().unwrap_or(at.0)
        };
        match self {
            Item::Setting { at, .. }
            | Item::Comment { at }
            | Item::Drawer { at, .. }
            | Item::Heading { at, .. }
            | Item::Equation { at, .. }
            | Item::Figure { at, .. } => at.0,
            Item::Block(b) => first(&b.head, &b.about),
            Item::Table { at, about } => first(at, about),
        }
    }
}

/// One row of a display equation: whether it takes a number, or has one of its own.
#[derive(Debug, Default, PartialEq)]
struct Row {
    counted: bool,
    tag: Option<String>,
    labels: Vec<String>,
}

/// The rows of a fragment that LaTeX would number. None for `\[...\]` and the
/// starred environments, unless they have a `\tag`.
fn numbered_rows(source: &str) -> Vec<Row> {
    let env = source.strip_prefix("\\begin{").and_then(|s| s.split_once('}')).map_or("", |(name, _)| name);
    let base = env.trim_end_matches('*');
    let many = ["align", "gather", "flalign", "alignat", "eqnarray"].contains(&base);
    let counts = !env.ends_with('*') && (many || ["equation", "multline"].contains(&base));
    let body = &source[source.len().min(if env.is_empty() { 0 } else { env.len() + 8 })..];
    let mut rows = vec![Row { counted: counts, ..Row::default() }];
    let (mut depth, mut at) = (0i32, 0);
    while let Some(i) = body[at..].find('\\').map(|i| at + i) {
        let rest = &body[i..];
        let argument = |word: &str| {
            let inner = rest.strip_prefix(word)?.strip_prefix('{')?;
            let mut open = 1;
            let end = inner.char_indices().find(|&(_, c)| {
                open += i32::from(c == '{') - i32::from(c == '}');
                open == 0
            })?;
            Some(inner[..end.0].to_string())
        };
        let row = rows.last_mut().expect("there is always a row");
        at = i + 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
        if rest.starts_with("\\begin{") {
            depth += 1;
        } else if rest.starts_with("\\end{") {
            depth -= 1;
        } else if rest.starts_with("\\\\") && many && depth == 0 {
            // The break after the last row is not the start of another.
            if !body[at..].trim_start().starts_with("\\end{") {
                rows.push(Row { counted: counts, ..Row::default() });
            }
        } else if rest.starts_with("\\nonumber") || rest.starts_with("\\notag") {
            row.counted = false;
        } else if let Some(tag) = argument("\\tag").or_else(|| argument("\\tag*")) {
            row.tag = Some(tag);
        } else if let Some(name) = argument("\\label") {
            row.labels.push(name);
        }
    }
    rows.retain(|r| r.counted || r.tag.is_some());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: &str = "\
#+title: A paper
#+options: num:t
#+latex_header: \\newcommand{\\RR}{\\mathbb{R}}

#+begin_abstract
Short, with $x$.
#+end_abstract
* Intro
:PROPERTIES:
:CUSTOM_ID: sec-1
:END:
See [[fig-1]] and \\eqref{eq:b}.
** Setup
\\begin{align}
a &= b \\label{eq:a} \\\\
c &= \\begin{cases} 1 \\\\ 2 \\end{cases} \\label{eq:b} \\\\
d &= e \\nonumber
\\end{align}
#+name: eq-c
\\begin{equation}
f = g \\tag{*}
\\end{equation}
#+caption: A curve.
#+name: fig-1
#+attr_latex: :width 0.5\\textwidth
[[file:curve.png]]
* Results
#+name: thm-1
#+begin_theorem
*Theorem 4* (Main). Yes.
#+end_theorem
#+begin_lemma
Also.
#+end_lemma
#+caption: Times.
| a | b |
|---+---|
| 1 | 2 |
#+begin_src python
x = '<<not-a-target>>'
#+end_src
<<ref-1>>[1] Fermat.
[fn:1] A note.
";

    fn label(doc: &Document, name: &str) -> (String, Option<String>) {
        let l = doc.labels.iter().find(|l| l.name == name).unwrap_or_else(|| panic!("no {name}: {:#?}", doc.labels));
        (l.kind.clone(), l.number.clone())
    }

    fn slice(text: &str, (a, b): Lines) -> String {
        text.chars().skip(a).take(b - a).collect()
    }

    #[test]
    fn everything_that_can_be_referred_to_has_its_number() {
        let doc = org_document(PAPER);
        let some = |kind: &str, n: &str| (kind.to_string(), Some(n.to_string()));
        assert_eq!(label(&doc, "#sec-1"), some("section", "1"));
        assert_eq!(label(&doc, "*Setup"), some("section", "1.1"));
        assert_eq!(label(&doc, "*Results"), some("section", "2"));
        // The break inside `cases` is not a row, and the last row has no number.
        assert_eq!(label(&doc, "eq:a"), some("equation", "1"));
        assert_eq!(label(&doc, "eq:b"), some("equation", "2"));
        assert_eq!(label(&doc, "eq-c"), some("equation", "*"));
        assert_eq!(label(&doc, "fig-1"), some("figure", "1"));
        // What the author wrote in the text is what the reader sees.
        assert_eq!(label(&doc, "thm-1"), some("theorem", "4"));
        assert_eq!(label(&doc, "ref-1"), ("target".into(), None));
        assert_eq!(label(&doc, "fn:1"), some("footnote", "1"));
        assert!(!doc.labels.iter().any(|l| l.name == "not-a-target"));
    }

    #[test]
    fn a_figure_is_its_caption_its_other_lines_and_its_link() {
        let doc = org_document(PAPER);
        let figure = doc.items.iter().find_map(|i| match i {
            Item::Figure { link, path, width, about, .. } => Some((link, path, width, about)),
            _ => None,
        });
        let (link, path, width, about) = figure.unwrap();
        assert_eq!((path.as_str(), width.as_deref()), ("curve.png", Some("0.5\\textwidth")));
        assert_eq!(slice(PAPER, *link), "[[file:curve.png]]");
        let (line, text) = about.caption.unwrap();
        assert_eq!(slice(PAPER, line), "#+caption: A curve.");
        assert_eq!(slice(PAPER, (text, line.1)), "A curve.");
        let rest: Vec<String> = about.rest.iter().map(|l| slice(PAPER, *l)).collect();
        assert_eq!(rest, ["#+name: fig-1", "#+attr_latex: :width 0.5\\textwidth"]);
    }

    #[test]
    fn blocks_know_their_ends_and_whether_they_say_what_they_are() {
        let doc = org_document(PAPER);
        let blocks: Vec<&Block> =
            doc.items.iter().filter_map(|i| if let Item::Block(b) = i { Some(b) } else { None }).collect();
        let names: Vec<(&str, bool, bool)> = blocks.iter().map(|b| (b.name.as_str(), b.opaque, b.titled)).collect();
        assert_eq!(names, [("abstract", false, false), ("theorem", false, true), ("lemma", false, false), ("src", true, false)]);
        assert_eq!(slice(PAPER, blocks[0].tail.unwrap()), "#+end_abstract");
        assert_eq!(blocks[2].about.number.as_deref(), Some("1"));
        assert_eq!(blocks[3].args, "python");
        // One that is not closed yet has no end, and hides nothing after it.
        let open = org_document("#+begin_quote\n* Heading\n#+title: x\n");
        assert_eq!(open.items.len(), 3, "{:#?}", open.items);
    }

    #[test]
    fn an_equation_knows_what_the_counter_was() {
        let doc = org_document(PAPER);
        let counters: Vec<usize> =
            doc.items.iter().filter_map(|i| if let Item::Equation { counter, .. } = i { Some(*counter) } else { None }).collect();
        // The tagged one shows its tag and moves nothing on.
        assert_eq!(counters, [0, 2]);
        assert!(numbered_rows("\\[ a \\]").is_empty());
        assert!(numbered_rows("\\begin{align*} a \\\\ b \\end{align*}").is_empty());
        assert_eq!(numbered_rows("\\begin{gather} a \\\\ b \\\\ \\end{gather}").len(), 2);
    }

    #[test]
    fn what_names_something_is_found_wherever_it_is_prose() {
        let text = "See [[fig-1]], [[fig-1][the figure]], \\eqref{eq:a}, \\cref{fig-1, tab-1} and [cite/t:@knuth84 p. 3; @lamport].\n\
                    [[https://x.org]] [[file:a.org]] [[eq:a]] as in [[[ref-1][1]]][fn:n].\n\
                    $\\ref{no}$\n#+begin_src c\n\\ref{no}\n#+end_src\n[fn:n] Said <<here>>.\n";
        let doc = org_document(text);
        let all: Vec<(&str, &str)> = doc.mentions.iter().map(|m| (m.kind, m.name.as_str())).collect();
        assert_eq!(
            all,
            [
                ("link", "fig-1"),
                ("eqref", "eq:a"),
                ("cref", "fig-1,tab-1"),
                ("citet", "knuth84,lamport"),
                ("link", "eq:a"),
                ("footnote", "n"),
                ("footnote", "n"),
                ("target", "here"),
            ]
        );
        assert_eq!(slice(text, doc.mentions[1].at), "\\eqref{eq:a}");
        assert_eq!(label(&doc, "fn:n"), ("footnote".into(), Some("1".into())));
    }

    /// Only a document that asks for numbers has them on its headings.
    #[test]
    fn headings_are_numbered_when_the_document_says_so() {
        let numbers = |text: &str| -> Vec<Option<String>> {
            let doc = org_document(text);
            doc.items.iter().filter_map(|i| if let Item::Heading { number, .. } = i { Some(number.clone()) } else { None }).collect()
        };
        assert_eq!(numbers("* A\n** B\n"), [None, None]);
        let with = "#+options: num:t\n* A\n** B\n* COMMENT C\n* D\n:PROPERTIES:\n:UNNUMBERED: t\n:END:\n* E\n** F\n";
        let want = [Some("1"), Some("1.1"), None, None, Some("2"), Some("2.1")];
        assert_eq!(numbers(with), want.map(|n| n.map(String::from)));
    }

    #[test]
    fn a_section_is_called_by_its_words_alone() {
        let named = |line: &str| org_document(line).labels[0].name.clone();
        assert_eq!(named("* TODO [#A] Write it :draft:v_2:"), "*Write it");
        assert_eq!(named("** The std::vector: a list"), "*The std::vector: a list");
        assert_eq!(named("* TODO"), "*TODO");
    }

    #[test]
    fn a_drawer_is_closed_or_is_no_drawer() {
        let doc = org_document("* A\n:LOGBOOK:\n* B\n:END:\n");
        assert!(!doc.items.iter().any(|i| matches!(i, Item::Drawer { .. })));
    }
}
