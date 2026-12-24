//! Typing code: what Enter, a bracket, a quote, `:` and Backspace do in a
//! language this file can read — Python and the C family — and the comment
//! verbs (`gc`, `⌘/`), which only need to know how a language spells a comment.
//!
//! The rest of the editor's auto-indent is a suffix test (`Buffer::indent_after`)
//! and stays that for every other language. An IDE's Enter asks more: am I in a
//! string, in a comment, inside which bracket, and where did this statement
//! begin. All four come from one forward scan of the text up to the cursor
//! ([`Code::scan`]). Forwards from the top of the file, because nothing less can
//! tell a triple-quoted string from the code after it.
//!
//! Everything here is a pure function from the text and an offset to an
//! [`Edit`], with the keys at the bottom. In Rust and synchronous for the reason
//! `insert_key` gives: a Lisp Enter lands after whatever you typed next.
//!
//! ponytail: the scan and the copy of the text it runs on are linear in the
//! file, on Enter, a bracket, a quote and `:` alone — 1 to 3 ms at 400 KB. A
//! generated file of many megabytes would feel it; the upgrade is to start from
//! the last top-level line, cached per buffer. A letter past the fill column
//! asks too, and remembers the answer ([`Within`]), so that a long line pays
//! once and not at every letter.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lang {
    Python,
    /// C and C++.
    C,
}

impl Lang {
    pub(super) fn of(language: Option<&str>) -> Option<Lang> {
        match language? {
            "python" => Some(Lang::Python),
            "c" | "cpp" => Some(Lang::C),
            _ => None,
        }
    }
}

/// How `language` starts a comment that runs to the end of the line.
pub(super) fn comment_leader(language: Option<&str>) -> Option<&'static str> {
    match language? {
        "python" | "toml" => Some("#"),
        "c" | "cpp" | "rust" | "javascript" => Some("//"),
        "lisp" => Some(";;"),
        "org" => Some("#"),
        _ => None,
    }
}

/// Replace `[from, to)` with `text` and leave the cursor at `cursor`, an offset
/// into the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Edit {
    from: usize,
    to: usize,
    text: String,
    cursor: usize,
}

impl Edit {
    fn new(from: usize, to: usize, text: impl Into<String>) -> Edit {
        let text = text.into();
        let cursor = from + text.chars().count();
        Edit { from, to, text, cursor }
    }

    fn commands(self) -> Vec<EditorCommand> {
        let mut out = Vec::new();
        if self.from < self.to {
            out.push(EditorCommand::DeleteRange(self.from, self.to));
        }
        if !self.text.is_empty() {
            out.push(EditorCommand::MoveTo(self.from));
            out.push(EditorCommand::InsertText(self.text));
        }
        out.push(EditorCommand::MoveTo(self.cursor));
        out
    }
}

/// A string literal: `start` is its prefix (`f`, `rb`, `u8`), `open` the first
/// character after the opening quotes, `close` the closing quotes, `end` past
/// them. An unterminated one ends at its line and has `close == end`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Str {
    start: usize,
    open: usize,
    close: usize,
    end: usize,
    quote: char,
    /// Triple-quoted, or a C++ raw string: a newline in it is text.
    multiline: bool,
    /// Where the run of adjacent literals it belongs to begins.
    group: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    Blank,
    Newline,
    Word,
    Str(Str),
    Comment,
    Block,
    /// A preprocessor line, continuations included.
    Directive,
    Punct(char),
}

/// What the scanned-to offset is inside of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum In {
    Code,
    /// From this offset to the end of the line.
    Comment(usize),
    /// A `/* */` that began here.
    Block(usize),
    Str(Str),
    Directive,
}

/// What the beginning of a line is inside of. With the line itself that says
/// what any place on it is inside of, and it takes reading the file down to the
/// line to find out, so a buffer remembers it for the line being typed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Within {
    /// Nothing, and whether a statement could start here.
    Code { fresh: bool },
    Block,
    /// A docstring between three of these.
    Doc(char),
    Data(char),
    /// A preprocessor line, or a raw string.
    Other,
}

/// Text for people, which may be broken between any two words.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Prose {
    Comment,
    Block,
    /// A Python docstring. Any other triple-quoted string is data.
    Doc,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Open {
    ch: char,
    pos: usize,
    /// Where the statement holding it began.
    stmt: usize,
}

#[derive(Clone, Debug)]
struct Scan {
    open: Vec<Open>,
    inside: In,
    /// The statement the offset is in — or, when `fresh`, the one that ended.
    stmt: usize,
    /// Between statements: nothing but blanks and comments since the last ended.
    fresh: bool,
}

/// One place a line may be broken. Lowest `rank` first, then the furthest right.
#[derive(Clone, Copy, Debug)]
struct Break {
    at: usize,
    rank: (usize, usize),
}

/// How [`Code::split`] goes about a long line, in the order they are tried.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Plan {
    /// At commas and operators, aligned under what the bracket opened with.
    Align,
    /// Straight after a bracket first, everything in it on the next line.
    Hang,
    /// Inside the string that runs over.
    Strings,
}

pub(super) struct Code {
    c: Vec<char>,
    lang: Lang,
    tab: usize,
    fill: usize,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\r'
}

fn closer(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        _ => '}',
    }
}

const OPERATORS: &str = "+-*/%&|^<>=!@";

/// Whether a comment saying this is an instruction, a table or commented-out
/// code: something read off the one line it is on, which no line break may go
/// through.
fn for_a_tool(words: &str) -> bool {
    const FIRST: &[&str] = &[
        "noqa", "type:", "pylint:", "pyright:", "mypy:", "ruff:", "fmt:", "isort:", "pragma",
        "nosec", "NOLINT", "clang-format", "IWYU", "SPDX-", "!", "-*-", "%%", "|",
        "vim:", "coding:", "coding=", "cython:", "cspell:", "yapf:", "ty:",
        "basedpyright:",
    ];
    FIRST.iter().any(|p| words.starts_with(p))
        || ["NOLINT", "noqa"].iter().any(|p| words.contains(p))
        // `# x = 1  # why`, `# ## A heading`
        || words.split_whitespace().any(|w| w.chars().all(|c| c == '#') || w == "//")
}

/// How much further in than `words` the line they run over onto goes, so that
/// a list item stays one.
fn hang(words: &str, tab: usize) -> usize {
    let mark = words.split(' ').next().unwrap_or("");
    let number = mark.trim_end_matches(['.', ')']);
    let numbered = number.len() + 1 == mark.len() && number.parse::<u16>().is_ok();
    match mark {
        "-" | "*" | "+" => 2,
        _ if numbered => mark.len() + 1,
        // `:param x:`, whose text Sphinx wants indented under it.
        _ if mark.len() > 1 && mark.starts_with(':') => tab,
        _ => 0,
    }
}

impl Code {
    pub(super) fn new(c: Vec<char>, lang: Lang, tab: usize, fill: usize) -> Code {
        Code { c, lang, tab: tab.max(1), fill }
    }

    fn with(&self, c: Vec<char>) -> Code {
        Code::new(c, self.lang, self.tab, self.fill)
    }

    // --- the text ---------------------------------------------------------

    fn at(&self, i: usize) -> Option<char> {
        self.c.get(i).copied()
    }

    fn line_start(&self, i: usize) -> usize {
        self.c[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
    }

    fn line_end(&self, i: usize) -> usize {
        self.c[i..].iter().position(|&c| c == '\n').map_or(self.c.len(), |p| i + p)
    }

    fn text(&self, a: usize, b: usize) -> String {
        self.c[a..b.max(a)].iter().collect()
    }

    /// `i` moved back over the blanks before it, and forward over those after.
    fn back(&self, i: usize, floor: usize) -> usize {
        (floor..i).rev().find(|&k| !is_blank(self.c[k])).map_or(floor, |k| k + 1)
    }

    fn skip(&self, i: usize) -> usize {
        (i..self.c.len()).find(|&k| !is_blank(self.c[k])).unwrap_or(self.c.len())
    }

    /// The leading whitespace of the line `i` is on.
    fn indent(&self, i: usize) -> String {
        let ls = self.line_start(i);
        self.text(ls, self.skip(ls).min(self.line_end(ls)))
    }

    fn step(&self, base: &str) -> String {
        match base.ends_with('\t') {
            true => format!("{base}\t"),
            false => format!("{base}{}", " ".repeat(self.tab)),
        }
    }

    fn dedent(&self, base: &str) -> String {
        match base.strip_suffix('\t') {
            Some(less) => less.into(),
            None => base[..base.len().saturating_sub(self.tab)].into(),
        }
    }

    /// Whitespace that puts the next character under the one at `pos`.
    fn under(&self, pos: usize) -> String {
        let ls = self.line_start(pos);
        self.c[ls..pos].iter().map(|&c| if c == '\t' { '\t' } else { ' ' }).collect()
    }

    fn width(&self, a: usize, b: usize) -> usize {
        self.c[a..b].iter().map(|&c| if c == '\t' { self.tab } else { 1 }).sum()
    }

    fn word(&self, i: usize) -> String {
        self.c[i.min(self.c.len())..].iter().take_while(|&&c| is_word(c)).collect()
    }

    fn word_before(&self, i: usize) -> String {
        let start = (0..i).rev().find(|&k| !is_word(self.c[k])).map_or(0, |k| k + 1);
        self.text(start, i)
    }

    // --- reading it -------------------------------------------------------

    /// The token at `i`, and where the next begins.
    fn token(&self, i: usize) -> (Tok, usize) {
        let c = self.c[i];
        let next = self.at(i + 1);
        match (self.lang, c) {
            (_, '\n') => (Tok::Newline, i + 1),
            (_, c) if is_blank(c) => (Tok::Blank, i + 1),
            (Lang::Python, '#') => (Tok::Comment, self.line_end(i)),
            (Lang::C, '/') if next == Some('/') => (Tok::Comment, self.line_end(i)),
            (Lang::C, '/') if next == Some('*') => {
                let mut k = i + 2;
                while k < self.c.len() && !(self.c[k] == '*' && self.at(k + 1) == Some('/')) {
                    k += 1;
                }
                (Tok::Block, (k + 2).min(self.c.len()))
            }
            (Lang::C, '#') if self.back(i, self.line_start(i)) == self.line_start(i) => {
                let mut end = self.line_end(i);
                while end < self.c.len() && self.c[end - 1] == '\\' {
                    end = self.line_end(end + 1);
                }
                (Tok::Directive, end)
            }
            (_, '"' | '\'') => self.string(i, i),
            (_, c) if is_word(c) => {
                let mut k = i;
                while k < self.c.len()
                    && (is_word(self.c[k])
                        // 1'000'000
                        || (self.lang == Lang::C
                            && c.is_ascii_digit()
                            && self.c[k] == '\''
                            && self.at(k + 1).is_some_and(is_word)))
                {
                    k += 1;
                }
                match self.at(k) {
                    Some('"' | '\'') if self.string_prefix(&self.text(i, k)) => self.string(i, k),
                    _ => (Tok::Word, k),
                }
            }
            (_, c) => (Tok::Punct(c), i + 1),
        }
    }

    fn string_prefix(&self, word: &str) -> bool {
        match self.lang {
            Lang::Python => {
                word.len() <= 2 && word.chars().all(|c| "rbfutRBFUT".contains(c))
            }
            Lang::C => matches!(word, "L" | "u" | "U" | "u8" | "R" | "LR" | "uR" | "UR" | "u8R"),
        }
    }

    /// The literal whose prefix is at `start` and whose first quote is at `q`.
    fn string(&self, start: usize, q: usize) -> (Tok, usize) {
        let quote = self.c[q];
        let made = |open, close, end, multiline| {
            (Tok::Str(Str { start, open, close, end, quote, multiline, group: start }), end)
        };
        let n = self.c.len();
        if self.lang == Lang::C && q > start && self.c[q - 1] == 'R' {
            let Some(paren) = (q..n.min(q + 18)).find(|&k| self.c[k] == '(') else {
                return made(q + 1, n, n, true);
            };
            let mut end = vec![')'];
            end.extend(&self.c[q + 1..paren]);
            end.push('"');
            return match (paren..n).find(|&k| self.c[k..].starts_with(&end)) {
                Some(k) => made(paren + 1, k, k + end.len(), true),
                None => made(paren + 1, n, n, true),
            };
        }
        let triple = self.lang == Lang::Python && self.c[q..].starts_with(&[quote; 3]);
        let (len, mut k) = if triple { (3, q + 3) } else { (1, q + 1) };
        let open = k;
        while k < n {
            match self.c[k] {
                '\\' => k += 1,
                '\n' if !triple => return made(open, k, k, false),
                c if c == quote && (!triple || self.c[k..].starts_with(&[quote; 3])) => {
                    return made(open, k, k + len, triple)
                }
                _ => {}
            }
            k += 1;
        }
        made(open, n, n, triple)
    }

    /// Read `[from, to)`, which must start outside any string or comment.
    fn scan(&self, from: usize, to: usize) -> Scan {
        let mut s = Scan { open: Vec::new(), inside: In::Code, stmt: from, fresh: true };
        let mut group = None;
        let mut i = from;
        while i < to {
            let (tok, end) = self.token(i);
            let begins = !matches!(tok, Tok::Blank | Tok::Newline | Tok::Comment | Tok::Block | Tok::Directive);
            if begins && s.fresh {
                (s.stmt, s.fresh) = (i, false);
            }
            if !matches!(tok, Tok::Str(_) | Tok::Blank | Tok::Newline | Tok::Comment | Tok::Block) {
                group = None;
            }
            match tok {
                Tok::Blank | Tok::Word => {}
                Tok::Comment => {
                    let lead = if self.lang == Lang::C { 2 } else { 1 };
                    if (i + lead..=end).contains(&to) {
                        s.inside = In::Comment(i);
                    }
                }
                Tok::Block => {
                    let closed = end - i >= 4 && self.c[end - 1] == '/' && self.c[end - 2] == '*';
                    if to >= i + 2 && (to < end || !closed) {
                        s.inside = In::Block(i);
                    }
                }
                Tok::Directive => {
                    if to <= end {
                        s.inside = In::Directive;
                    }
                    s.fresh = true;
                }
                Tok::Str(mut str) => {
                    str.group = *group.get_or_insert(i);
                    if to >= str.open && (to < end || (str.close == str.end && to == end)) {
                        s.inside = In::Str(str);
                    }
                }
                Tok::Newline if self.lang == Lang::Python => {
                    // A bracket somebody has not closed yet must not swallow
                    // the rest of the file, so a line that can only start a
                    // statement starts one.
                    let head = self.skip(end);
                    if !s.open.is_empty() && self.starts_statement(head) {
                        s.open.clear();
                    }
                    let joined = i > from && self.c[i - 1] == '\\';
                    if s.open.is_empty() && !joined {
                        s.fresh = true;
                        group = None;
                    }
                }
                Tok::Newline => {}
                Tok::Punct(ch @ ('(' | '[' | '{')) => {
                    s.open.push(Open { ch, pos: i, stmt: s.stmt });
                    s.fresh = self.lang == Lang::C && ch == '{';
                }
                Tok::Punct('}') if self.lang == Lang::C => {
                    while s.open.pop().is_some_and(|o| o.ch != '{') {}
                    // Back inside a call — `f([] { ... })` — it ended nothing.
                    s.fresh = s.open.last().is_none_or(|o| o.ch == '{');
                }
                Tok::Punct(ch @ (')' | ']' | '}')) => {
                    if s.open.last().is_some_and(|o| closer(o.ch) == ch) {
                        s.open.pop();
                    }
                }
                Tok::Punct(ch @ (';' | ':')) if self.lang == Lang::C => {
                    let body = s.open.last().is_none_or(|o| o.ch == '{');
                    s.fresh = body && (ch == ';' || self.is_label(s.stmt, i));
                }
                Tok::Punct(_) => {}
            }
            i = end;
        }
        s
    }

    fn starts_statement(&self, i: usize) -> bool {
        self.at(i) == Some('@')
            || matches!(
                self.word(i).as_str(),
                "def" | "class" | "import" | "return" | "while" | "with" | "try" | "except"
                    | "finally" | "raise" | "pass" | "break" | "continue" | "global" | "nonlocal"
                    | "assert" | "del" | "elif"
            )
    }

    /// `case 1:`, `default:`, `public:` — with the `:` at `colon`, and not the
    /// first half of a `::`.
    fn is_label(&self, stmt: usize, colon: usize) -> bool {
        let twin = self.at(colon + 1) == Some(':') || self.at(colon.wrapping_sub(1)) == Some(':');
        !twin
            && matches!(
                self.word(stmt).as_str(),
                "case" | "default" | "public" | "private" | "protected"
            )
    }

    // --- indentation ------------------------------------------------------

    /// What a line opened at `at` starts with, `s` being the scan to there.
    fn indent_at(&self, s: &Scan, at: usize) -> String {
        let ls = self.line_start(at);
        let le = self.line_end(at);
        let next = Some(self.skip(at)).filter(|&k| k < le).map(|k| self.c[k]);
        if let Some(top) = s.open.last() {
            // What follows the bracket on its own line, which is what the lines
            // after it line up under. Nothing there is a hanging indent.
            let head = self.skip(top.pos + 1);
            let first = Some(head).filter(|&h| {
                h < at && h < self.line_end(top.pos) && !matches!(self.token(h).0, Tok::Comment)
            });
            let block = self.lang == Lang::C && top.ch == '{';
            if !(block && first.is_none()) {
                let closes = next == Some(closer(top.ch));
                if top.pos < ls && !closes && self.scan(top.pos + 1, ls).open.is_empty() {
                    return self.indent(ls); // it already has a line you placed
                }
                let base = self.indent(top.pos);
                return match first {
                    Some(h) => self.clear_of_body(s.stmt, self.under(h)),
                    None if closes => base,
                    // PEP 8: arguments hanging off a `def` or an `if` go one
                    // step further, or they read as the body.
                    None if self.is_header(s.stmt) => self.step(&self.step(&base)),
                    None => self.step(&base),
                };
            }
        }
        let last = self.back(at, ls);
        let ends = if last > ls { self.c[last - 1] } else { ' ' };
        match self.lang {
            Lang::Python if s.fresh => self.indent(ls),
            Lang::Python => {
                let base = self.indent(s.stmt);
                let word = self.word(s.stmt);
                match ends {
                    ':' => self.step(&base),
                    '\\' if self.line_start(s.stmt) == ls => self.step(&base),
                    '\\' => self.indent(ls),
                    _ if next.is_none()
                        && matches!(word.as_str(), "return" | "pass" | "break" | "continue" | "raise") =>
                    {
                        self.dedent(&base)
                    }
                    _ => base,
                }
            }
            Lang::C if ends == '{' => match s.open.last() {
                Some(top) => self.inside_brace(top),
                None => self.indent(ls),
            },
            Lang::C if s.fresh => match ends {
                ';' => self.indent(s.stmt),
                ':' => self.step(&self.indent(ls)),
                _ => self.indent(ls),
            },
            Lang::C => {
                let word = self.word(s.stmt);
                let headed = matches!(word.as_str(), "if" | "for" | "while" | "switch") && ends == ')'
                    || matches!(self.word_before(last).as_str(), "else" | "do");
                match self.line_start(s.stmt) == ls {
                    // `next`: what is being pushed down can only go on with it.
                    true if headed
                        || "=+-*/%&|^<?,:".contains(ends)
                        || next.is_some_and(|c| "<>.?:+-*/%&|=,".contains(c)) =>
                    {
                        self.step(&self.indent(ls))
                    }
                    _ if headed => self.step(&self.indent(s.stmt)),
                    _ => self.indent(ls),
                }
            }
        }
    }

    /// One step in from the statement whose `{` this is. A namespace is not a
    /// step: every C++ style there is leaves its contents where they were.
    fn inside_brace(&self, top: &Open) -> String {
        let base = self.indent(top.stmt);
        match self.word(top.stmt).as_str() {
            "namespace" | "extern" => base,
            _ => self.step(&base),
        }
    }

    /// `pad`, unless it would put a condition's second line exactly where the
    /// body starts, which `if (` does: PEP 8's answer to that is another step.
    fn clear_of_body(&self, stmt: usize, pad: String) -> String {
        let body = self.step(&self.indent(stmt));
        match self.is_header(stmt) && pad == body {
            true => self.step(&body),
            false => pad,
        }
    }

    fn is_header(&self, stmt: usize) -> bool {
        self.lang == Lang::Python
            && matches!(
                self.word(stmt).as_str(),
                "def" | "async" | "class" | "if" | "elif" | "while" | "for" | "with"
            )
    }

    /// The indentation `o` opens a line with below the one ending at `at`.
    pub(super) fn below(&self, at: usize) -> String {
        let s = self.scan(0, at);
        match s.inside {
            In::Code => self.indent_at(&s, at),
            In::Comment(c) => {
                let c = self.beside(c).unwrap_or(c);
                self.indent_at(&self.scan(0, c), c)
            }
            _ => self.indent(at),
        }
    }

    // --- Enter ------------------------------------------------------------

    pub(super) fn newline(&self, at: usize) -> Edit {
        // Only at the end of the line: Enter in the middle of one is already
        // you saying where it breaks.
        if self.skip(at) >= self.line_end(at) {
            let ls = self.line_start(at);
            // A comment typed beside its code ran over onto lines of its own.
            // In Python those read as the next statement's, and a formatter
            // moves them there, so once it is finished it goes above the code.
            let first = self.skip(ls);
            let beside = self.lang == Lang::Python
                && self.at(first) == Some('#')
                && self.beside(first).is_some();
            if beside || self.width(ls, self.back(at, ls)) > self.fill {
                if let Some((c, end)) = self.fit(at) {
                    let code = self.with(c);
                    let e = code.break_at(end);
                    return self.diff(&code, e);
                }
            }
        }
        self.break_at(at)
    }

    /// The one edit that turns this text into `code` with `e` made in it.
    fn diff(&self, code: &Code, e: Edit) -> Edit {
        let mut new = code.c[..e.from].to_vec();
        new.extend(e.text.chars());
        new.extend(&code.c[e.to..]);
        let old = &self.c;
        let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let room = old.len().min(new.len()) - same;
        let tail = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
        Edit {
            from: same,
            to: old.len() - tail,
            text: new[same..new.len() - tail].iter().collect(),
            cursor: e.cursor,
        }
    }

    fn break_at(&self, at: usize) -> Edit {
        let (ls, le) = (self.line_start(at), self.line_end(at));
        // Nothing before the cursor but indentation: the line moves down whole,
        // and the one left behind is empty rather than trailing whitespace.
        if self.back(at, ls) == ls {
            return Edit { from: ls, to: ls, text: "\n".into(), cursor: at + 1 };
        }
        let s = self.scan(0, at);
        match s.inside {
            In::Comment(start) => self.break_comment(at, start),
            In::Block(start) => self.break_block(at, start),
            In::Str(str) => self.break_string(&s, at, str),
            In::Directive => Edit::new(at, at, format!("\n{}", self.indent(at))),
            In::Code => {
                let (from, to) = (self.back(at, ls), self.skip(at).min(le));
                if let Some(e) = self.break_pair(&s, from, to) {
                    return e;
                }
                if to < le && self.lang == Lang::Python && s.open.is_empty() {
                    if let Some(e) = self.break_expression(&s, from, to) {
                        return e;
                    }
                }
                Edit::new(from, to, format!("\n{}", self.indent_at(&s, at)))
            }
        }
    }

    /// `{|}` opens onto three lines, with the cursor on the middle one.
    fn break_pair(&self, s: &Scan, from: usize, to: usize) -> Option<Edit> {
        let top = s.open.last().filter(|o| o.pos + 1 == from)?;
        if self.at(to) != Some(closer(top.ch)) {
            return None;
        }
        let block = self.lang == Lang::C && top.ch == '{';
        let base = self.indent(if block { top.stmt } else { top.pos });
        let inner = if block { self.inside_brace(top) } else { self.step(&base) };
        let head = self.text(top.stmt, top.pos);
        // A type's closing brace needs its semicolon and nobody remembers it.
        let semi = block
            && matches!(self.word(top.stmt).as_str(), "class" | "struct" | "enum" | "union")
            && !head.contains(['(', '='])
            && self.skip(to + 1) >= self.line_end(to);
        let text = format!("\n{inner}\n{base}{}{}", closer(top.ch), if semi { ";" } else { "" });
        let cursor = from + 1 + inner.chars().count();
        Some(Edit { from, to: to + 1, text, cursor })
    }

    /// Enter in the middle of an expression no bracket holds together: Python
    /// would read two statements, so the expression gets the parentheses PEP 8
    /// asks for in place of a backslash.
    fn break_expression(&self, s: &Scan, from: usize, to: usize) -> Option<Edit> {
        let before = self.c[from - 1];
        let joins = |w: &str| matches!(w, "and" | "or" | "in" | "is" | "if" | "else");
        let unfinished = "+-*/%&|^<>=,@".contains(before)
            || self.word_before(from) == "not"
            || joins(&self.word_before(from))
            || "+-*/%&|^<>@.".contains(self.c[to])
            || self.word(to) == "not"
            || joins(&self.word(to));
        if !unfinished {
            return None;
        }
        let end = self.code_end(s.stmt, self.line_end(to));
        let (a, b, _) = self.region(s.stmt, end)?;
        // `x =|` has nothing on the first line to hang the bracket off.
        (a < from && to < b && self.line_start(a) == self.line_start(from)).then(|| {
            let pad = self.clear_of_body(s.stmt, format!("{} ", self.under(a)));
            let head = format!("({}\n{pad}", self.text(a, from));
            let cursor = a + head.chars().count();
            Edit { from: a, to: b, text: format!("{head}{})", self.text(to, b)), cursor }
        })
    }

    fn break_comment(&self, at: usize, start: usize) -> Edit {
        let (ls, le) = (self.line_start(at), self.line_end(at));
        let (leader, body) = self.leader(start);
        let doc = matches!(leader.as_str(), "///" | "//!");
        let code = self.back(start, ls) > ls;
        let after = |c: usize| self.indent_at(&self.scan(0, c), c);
        let indent = match self.beside(start) {
            _ if code => after(start),
            // The end of a comment beside code is the end of that code.
            Some(c) if self.skip(at) >= le => after(c),
            _ => self.indent(ls),
        };
        let lead_end = start + leader.chars().count();
        if at < lead_end {
            return Edit::new(at, at, format!("\n{indent}"));
        }
        let to = self.skip(at).min(le);
        // The end of a comment ends it. Documentation goes on.
        if to == le && !doc {
            return Edit::new(self.back(at, start), to, format!("\n{indent}"));
        }
        let gap = self.text(lead_end, body.max(lead_end));
        let gap = if gap.is_empty() && doc { " ".into() } else { gap };
        Edit::new(self.back(at, lead_end), to, format!("\n{indent}{leader}{gap}"))
    }

    /// The comment marker at `start`, and where its words begin.
    fn leader(&self, start: usize) -> (String, usize) {
        let mark = if self.lang == Lang::C { '/' } else { '#' };
        let mut k = start;
        while self.at(k) == Some(mark) {
            k += 1;
        }
        if self.lang == Lang::C && self.at(k) == Some('!') {
            k += 1;
        }
        (self.text(start, k), self.skip(k).min(self.line_end(start)))
    }

    fn break_block(&self, at: usize, start: usize) -> Edit {
        let (ls, le) = (self.line_start(at), self.line_end(at));
        let (from, to) = (self.back(at, ls), self.skip(at).min(le));
        let rest = self.text(to, le);
        let ends = rest.starts_with("*/");
        if self.line_start(start) == ls {
            let pad = self.under(start);
            let after = self.text(at, self.c.len());
            let closed = match (after.find("*/"), after.find("/*")) {
                (Some(c), Some(o)) => c < o,
                (c, _) => c.is_some(),
            };
            if ends || (!closed && rest.is_empty()) {
                let head = format!("\n{pad} * ");
                let cursor = from + head.chars().count();
                let tail = if ends { "" } else { "*/" };
                return Edit { from, to, text: format!("{head}\n{pad} {tail}"), cursor };
            }
            return Edit::new(from, to, format!("\n{pad} * "));
        }
        let starred = self.at(self.skip(ls)) == Some('*');
        let mark = if starred && !ends { "* " } else { "" };
        Edit::new(from, to, format!("\n{}{mark}", self.indent(ls)))
    }

    fn break_string(&self, s: &Scan, at: usize, str: Str) -> Edit {
        let (ls, le) = (self.line_start(at), self.line_end(at));
        if str.multiline {
            let doc = self.lang == Lang::Python && str.group == s.stmt;
            let empty = self.text(str.open, at).trim().is_empty();
            if doc && empty && self.skip(at) == str.close {
                let pad = self.indent(ls);
                let cursor = str.open + 1 + pad.chars().count();
                return Edit { from: str.open, to: str.close, text: format!("\n{pad}\n{pad}"), cursor };
            }
            let to = self.skip(at).min(le);
            return match (doc, to == le) {
                (true, _) => Edit::new(self.back(at, ls), to, format!("\n{}", self.indent(ls))),
                // Someone's data: every blank in it is theirs.
                (_, true) => Edit::new(at, at, format!("\n{}", self.indent(ls))),
                (_, false) => Edit::new(at, at, "\n"),
            };
        }
        if str.close == str.end || (self.lang == Lang::C && str.quote == '\'') {
            return Edit::new(at, at, format!("\n{}", self.indent(ls)));
        }
        self.split_string(s, self.outside_field(at, str), str)
    }

    /// `at`, or the start of the `{field}` or the `\n` it is in the middle of.
    fn outside_field(&self, at: usize, str: Str) -> usize {
        let f = self.lang == Lang::Python
            && self.text(str.start, str.open).to_lowercase().contains('f');
        let (mut k, mut field) = (str.open, None);
        while k < at {
            match self.c[k] {
                '\\' if k + 1 == at => return k,
                '\\' => k += 1,
                '{' if f && field.is_none() && self.at(k + 1) == Some('{') => k += 1,
                '{' if f && field.is_none() => field = Some(k),
                '}' => field = None,
                _ => {}
            }
            k += 1;
        }
        field.unwrap_or(at)
    }

    /// Close the literal at `at` and go on with it on the next line. Adjacent
    /// literals are one string in both languages — inside brackets, in Python,
    /// so there they are put in some when there are none.
    fn split_string(&self, s: &Scan, at: usize, str: Str) -> Edit {
        let q = str.quote;
        let prefix = self.text(str.start, str.open);
        let ls = self.line_start(at);
        if self.lang == Lang::C {
            return Edit::new(at, at, format!("{q}\n{}{prefix}", self.under(str.start)));
        }
        if !s.open.is_empty() {
            return Edit::new(at, at, format!("{q}\n{}{prefix}", self.indent_at(s, at)));
        }
        if self.line_start(str.group) != ls {
            return Edit::new(at, at, format!("{q} \\\n{}{prefix}", self.indent(ls)));
        }
        // To the end of the run, or the parentheses would call a string.
        let mut end = str.end;
        while let Some((Tok::Str(more), _)) =
            Some(self.skip(end)).filter(|&k| k < self.c.len()).map(|k| self.token(k))
        {
            end = more.end;
        }
        let head = format!("({}{q}\n {}{prefix}", self.text(str.group, at), self.under(str.group));
        let cursor = str.group + head.chars().count();
        Edit { from: str.group, to: end, text: format!("{head}{})", self.text(at, end)), cursor }
    }

    // --- a comment typed past the edge --------------------------------------
    //
    // `self` is the one line being typed on, from here to `run_over`: nothing
    // off it is needed but what its beginning is inside of, and a letter must
    // not cost a copy of the file.

    /// What the line beginning at `ls` begins inside of: asked of the file, for
    /// the methods below to be told.
    fn within(&self, ls: usize) -> Within {
        let s = self.scan(0, ls);
        match s.inside {
            In::Block(_) => Within::Block,
            In::Str(str) if self.lang == Lang::Python && str.multiline => {
                match str.group == s.stmt && s.open.is_empty() {
                    true => Within::Doc(str.quote),
                    false => Within::Data(str.quote),
                }
            }
            In::Directive | In::Str(_) => Within::Other,
            In::Code | In::Comment(_) => Within::Code { fresh: s.fresh && s.open.is_empty() },
        }
    }

    /// What kind of text `at` is in, and where it began if that is on this
    /// line. `None` in code, and in a string nobody but the program reads.
    fn prose(&self, line: Within, at: usize) -> Option<(Prose, Option<usize>)> {
        // Past whatever was open when the line began, if it closes before `at`.
        let past = |close: &[char]| {
            (0..at).find(|&k| self.c[k..at].starts_with(close)).map(|k| k + close.len())
        };
        let (from, fresh) = match line {
            Within::Code { fresh } => (0, fresh),
            Within::Block => match past(&['*', '/']) {
                None => return Some((Prose::Block, None)),
                Some(k) => (k, false),
            },
            Within::Doc(q) | Within::Data(q) => match past(&[q; 3]) {
                None => return matches!(line, Within::Doc(_)).then_some((Prose::Doc, None)),
                Some(k) => (k, false),
            },
            Within::Other => return None,
        };
        let s = self.scan(from, at);
        match s.inside {
            In::Comment(c) => Some((Prose::Comment, Some(c))),
            In::Block(b) => Some((Prose::Block, Some(b))),
            In::Str(str) if self.lang == Lang::Python && str.multiline => {
                let doc = fresh && s.open.is_empty() && str.group == s.stmt;
                doc.then_some((Prose::Doc, Some(str.open)))
            }
            _ => None,
        }
    }

    /// The start of the word `ch`, typed at `at`, would take past the fill
    /// column. `None` when it takes nothing past, or nothing may be moved down.
    fn overflow(&self, at: usize, ch: char) -> Option<usize> {
        // The end of a comment comes down with the last of its words, so it has
        // to fit as well.
        let rest = self.text(at, self.c.len());
        let closed = matches!(rest.trim(), "\"\"\"" | "'''" | "*/");
        let tail = if closed { rest.trim_end().chars().count() } else { 0 };
        if self.width(0, at) + 1 + tail <= self.fill {
            return None;
        }
        let word = (0..at).rev().find(|&k| is_blank(self.c[k]))? + 1;
        // Closing it, or typing over what closes it, is not more of its text.
        let ends = [('*', ""), ('/', "*")].contains(&(ch, self.text(word, at).as_str()));
        if ends || (closed && rest.starts_with(ch)) {
            return None;
        }
        let head = self.back(word, 0);
        if self.width(0, head) > self.fill {
            // It was too long before this word was begun. Only when that is one
            // word nothing could be done about, a URL, is this the place to go
            // on below it; the rest is a line somebody else left like that.
            let last = (0..head).rev().find(|&k| is_blank(self.c[k])).map_or(0, |k| k + 1);
            if self.width(0, last) > self.fill || !(closed || rest.trim().is_empty()) {
                return None;
            }
        }
        Some(word)
    }

    /// The line broken before `word`, `inside` being what the cursor at `at` is
    /// in and `opened` where that began, if it began on this line.
    fn run_over(&self, at: usize, word: usize, inside: Prose, opened: Option<usize>) -> Option<Edit> {
        let indent = self.indent(0);
        let (lead, body) = match (inside, opened) {
            (Prose::Comment, start) => {
                let start = start?;
                let (leader, body) = self.leader(start);
                let gap = self.text(start + leader.chars().count(), body);
                // Beside its code it goes on in the column it is in.
                (format!("{}{leader}{gap}", self.under(start)), body)
            }
            (Prose::Block, Some(start)) => {
                let mark = |k: &usize| matches!(self.c[*k], '*' | '!' | '<');
                let body = (start + 1..self.c.len()).find(|k| !mark(k)).unwrap_or(start + 1);
                (format!("{} * ", self.under(start)), self.skip(body))
            }
            (Prose::Block, None) => {
                let first = self.skip(0);
                match self.at(first) == Some('*') {
                    true => {
                        let body = self.skip(first + 1);
                        (format!("{indent}{}", self.text(first, body)), body)
                    }
                    false => (indent, first),
                }
            }
            (Prose::Doc, open) => (indent, self.skip(open.unwrap_or(0))),
        };
        let words = self.text(body, self.c.len());
        let example =
            inside == Prose::Doc && [">>>", "...", ".. "].iter().any(|p| words.starts_with(p));
        if word <= body || example || for_a_tool(&words) {
            return None;
        }
        let text = format!("\n{lead}{}", " ".repeat(hang(&words, self.tab)));
        let from = self.back(word, 0);
        let cursor = from + text.chars().count() + (at - word);
        Some(Edit { from, to: word, text, cursor })
    }

    /// The comment beside code that the one at `start`, alone on its line, goes
    /// on from: in the same column, with nothing but more of it in between.
    fn beside(&self, start: usize) -> Option<usize> {
        let mut ls = self.line_start(start);
        let col = start - ls;
        if col == 0 || self.back(start, ls) > ls {
            return None;
        }
        loop {
            let end = ls.checked_sub(1)?;
            ls = self.line_start(end);
            let at = ls + col;
            if at >= end || self.token(at).0 != Tok::Comment {
                return None;
            }
            if self.back(at, ls) > ls {
                return (self.scan(0, end).inside == In::Comment(at)).then_some(at);
            }
        }
    }

    // --- a line too long --------------------------------------------------

    /// The text with the line ending at `at` made to fit, and where that line's
    /// last piece now ends. `None` when there is nothing to be done about it.
    fn fit(&self, at: usize) -> Option<(Vec<char>, usize)> {
        let ls = self.line_start(at);
        let le = self.line_end(at);
        let end = self.back(le, ls);
        let s = self.scan(0, end);
        let replace = |from: usize, new: Vec<char>| {
            let mut c = self.c[..from].to_vec();
            c.extend(new);
            let end = c.len();
            c.extend(&self.c[le..]);
            (c, end)
        };
        match s.inside {
            In::Comment(start) => {
                let first = self.beside(start).unwrap_or(start);
                let from = self.line_start(first);
                let (leader, body) = self.leader(first);
                let mut words = String::new();
                let mut line = from;
                while line < end {
                    let head = if line == from { first } else { self.skip(line) };
                    let eol = self.line_end(line);
                    words += &format!("{} ", self.text(self.leader(head).1, eol.min(end)));
                    line = eol + 1;
                }
                if for_a_tool(&words) {
                    return None;
                }
                let indent = self.indent(from);
                let lead = first + leader.chars().count();
                let prefix = format!("{indent}{leader}{}", self.text(lead, body));
                let mut lines = fill(&words, &prefix, self.fill);
                let code = self.back(first, from);
                if code > from {
                    // A comment beside its code that does not fit goes above
                    // it — unless above is the middle of the same statement.
                    if self.line_start(self.scan(0, code).stmt) != from {
                        return None;
                    }
                    lines.push(self.text(from, code));
                } else if lines.len() < 2 {
                    return None;
                }
                let (c, at) = replace(from, lines.join("\n").chars().collect());
                let moved = self.with(c);
                let long = moved.width(moved.line_start(at), at) > self.fill;
                match long && code > from {
                    true => moved.fit(at).or(Some((moved.c, at))),
                    false => Some((moved.c, at)),
                }
            }
            In::Str(str) if str.multiline => {
                let doc = self.lang == Lang::Python && str.group == s.stmt;
                let text = self.text(self.skip(ls), end);
                if !doc || text.starts_with(">>>") {
                    return None;
                }
                let lines = fill(&text, &self.indent(ls), self.fill);
                (lines.len() > 1).then(|| replace(ls, lines.join("\n").chars().collect()))
            }
            In::Code => {
                // A statement ending here left the scan `fresh`, with the
                // statement it ended still named.
                let from = self.line_start(s.stmt.min(end));
                self.split(from, ls, end).map(|new| replace(from, new))
            }
            _ => None,
        }
    }

    /// The statement `[from, end)` with its last line, which begins at `ls`,
    /// broken until it fits.
    fn split(&self, from: usize, ls: usize, end: usize) -> Option<Vec<char>> {
        let whole = self.with(self.c[from..end].to_vec());
        let mut best: Option<(usize, Vec<char>)> = None;
        for plan in [Plan::Align, Plan::Hang, Plan::Strings] {
            let new = whole.split_by(plan, ls - from);
            let over = new.widest(ls - from).saturating_sub(self.fill);
            if new.c.len() > whole.c.len() && best.as_ref().is_none_or(|(o, _)| over < *o) {
                best = Some((over, new.c));
            }
            if over == 0 {
                break;
            }
        }
        best.map(|(_, c)| c)
    }

    fn widest(&self, from: usize) -> usize {
        let mut ls = from;
        let mut most = 0;
        loop {
            let le = self.line_end(ls);
            most = most.max(self.width(ls, le));
            if le == self.c.len() {
                return most;
            }
            ls = le + 1;
        }
    }

    /// `self` is one statement. Break the lines from `ls` on, one at a time,
    /// each where Enter would have been pressed.
    fn split_by(&self, plan: Plan, mut ls: usize) -> Code {
        let mut code = self.with(self.c.clone());
        let mut first = true;
        // Every turn makes a line, so a long argument list ends this and not
        // the count.
        for _ in 0..500 {
            let le = code.line_end(ls);
            if code.width(ls, le) <= self.fill {
                if le == code.c.len() {
                    break;
                }
                ls = le + 1;
                continue;
            }
            let Some(c) = code.split_line(plan, first, ls, le) else { break };
            first = false;
            code = self.with(c);
            // The line that was too long is now two. The first fits, unless it
            // had nowhere better to break.
            ls = code.line_end(ls) + 1;
        }
        code
    }

    fn split_line(&self, plan: Plan, first: bool, ls: usize, le: usize) -> Option<Vec<char>> {
        // The last offset the first half may end at.
        let mut limit = ls;
        while limit < le && self.width(ls, limit + 1) <= self.fill {
            limit += 1;
        }
        let (breaks, hangs, long) = self.breaks(ls, le);
        let fits = |b: &&Break| self.back(b.at, ls) <= limit;
        let pick = |list: &[Break]| {
            list.iter().filter(fits).min_by_key(|b| (b.rank, usize::MAX - b.at)).copied()
        };
        if plan == Plan::Strings {
            if let Some(str) = long.filter(|str| str.open < limit && limit < str.end + 1) {
                let s = self.scan(0, str.open);
                // Python may have a `(` to add in front of it.
                let room = limit.saturating_sub(1 + usize::from(s.open.is_empty()));
                let at = (str.open + 1..room.min(str.close))
                    .rev()
                    .find(|&k| self.c[k - 1] == ' ' && self.outside_field(k, str) == k);
                if let Some(at) = at {
                    return Some(self.apply(self.split_string(&s, at, str)));
                }
            }
        }
        let hang = plan == Plan::Hang && first;
        let at = match hang {
            true => pick(&hangs),
            false => pick(&breaks).or_else(|| pick(&hangs)),
        }?
        .at;
        let s = self.scan(0, at);
        let (from, to) = (self.back(at, ls), self.skip(at).min(le));
        let e = match self.lang == Lang::Python && s.open.is_empty() {
            true => {
                let (a, b, _) = self.region(s.stmt, self.c.len())?;
                let pad = self.clear_of_body(s.stmt, format!("{} ", self.under(a)));
                let head = format!("({}\n{pad}", self.text(a, from));
                Edit::new(a, b, format!("{head}{})", self.text(to, b)))
            }
            false => Edit::new(from, to, format!("\n{}", self.indent_at(&s, at))),
        };
        // No narrower than it was is no better than it was.
        let new = self.with(self.apply(e));
        let second = new.line_end(ls) + 1;
        (new.width(second, new.line_end(second)) < self.width(ls, le)).then_some(new.c)
    }

    fn apply(&self, e: Edit) -> Vec<char> {
        let mut c = self.c[..e.from].to_vec();
        c.extend(e.text.chars());
        c.extend(&self.c[e.to..]);
        c
    }

    /// Where the line `[ls, le)` may be broken: between things, just inside a
    /// bracket, and the string that crosses the limit if one does. `self` is
    /// one statement.
    fn breaks(&self, ls: usize, le: usize) -> (Vec<Break>, Vec<Break>, Option<Str>) {
        let python = self.lang == Lang::Python;
        let region = if python { self.region(0, self.c.len()) } else { None };
        let start = self.scan(0, ls);
        let mut depth = start.open.iter().filter(|o| python || o.ch != '{').count();
        let head = self.skip(ls);
        let (mut breaks, mut hangs, mut long) = (Vec::new(), Vec::new(), None);
        let mut i = ls;
        if let In::Str(s) = start.inside {
            i = s.end; // the tail of a triple-quoted string
        }
        while i < le {
            let (tok, mut end) = self.token(i);
            // Operators and words that join two operands, and how tightly.
            let (mut rank, mut after) = (None, !python);
            match tok {
                Tok::Punct('(' | '[' | '{') => {
                    depth += 1;
                    let inner = self.skip(end);
                    if inner < le && !matches!(self.c[inner], ')' | ']' | '}') {
                        hangs.push(Break { at: end, rank: (depth, 0) });
                    }
                }
                Tok::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
                Tok::Punct(',') => (rank, after) = (Some(0), true),
                Tok::Punct(';') if depth > 0 => (rank, after) = (Some(0), true),
                Tok::Punct('?') => (rank, after) = (Some(1), false),
                Tok::Punct(':') if !python && self.c[i - 1] == ' ' && self.at(end) == Some(' ') => {
                    (rank, after) = (Some(1), false)
                }
                Tok::Punct(c) if OPERATORS.contains(c) => {
                    while self.at(end).is_some_and(|c| OPERATORS.contains(c)) {
                        end += 1;
                    }
                    // Spaces on both sides: a sign, a pointer and a keyword
                    // argument's `=` have none.
                    let spaced = i > ls
                        && is_blank(self.c[i - 1])
                        && self.at(end).is_none_or(|c| is_blank(c) || c == '\n');
                    let op = self.text(i, end);
                    if spaced {
                        rank = match op.as_str() {
                            "||" => Some(2),
                            "&&" => Some(3),
                            "==" | "!=" | "<" | ">" | "<=" | ">=" => Some(4),
                            "|" | "&" | "^" => Some(5),
                            "<<" | ">>" => {
                                after = false;
                                Some(5)
                            }
                            "+" | "-" => Some(6),
                            "*" | "/" | "//" | "%" | "@" | "**" => Some(7),
                            "=" if !python && depth == 0 => Some(20),
                            _ => None,
                        };
                    }
                }
                Tok::Word if python => {
                    rank = match self.text(i, end).as_str() {
                        "if" | "else" | "for" if depth > 0 || i > self.skip(0) => Some(1),
                        "or" => Some(2),
                        "and" => Some(3),
                        "is" => Some(4),
                        _ => None,
                    }
                }
                Tok::Str(s) => long = long.or(Some(s).filter(|s| self.width(ls, s.end.min(le)) > self.fill)),
                _ => {}
            }
            if let Some(rank) = rank {
                let at = if after { end } else { i };
                // An operator outside every bracket costs a pair of them, in
                // Python, which is worth it for the ones that join whole
                // clauses and not for a `*`.
                let tier = match (depth, python) {
                    (0, true) => match region {
                        Some((a, b, commas)) if a < at && at < b && (rank > 0 || commas) => {
                            Some(if matches!(rank, 4 | 7) { 3 } else { 1 })
                        }
                        _ => None,
                    },
                    // The `=` itself only when the arguments after it will not do.
                    (0, false) => (rank > 0).then_some(if rank == 20 { 3 } else { 1 }),
                    (d, _) => Some(2 * d),
                };
                if let Some(tier) = tier.filter(|_| at > head && self.skip(at) < le) {
                    breaks.push(Break { at, rank: (tier, rank) });
                }
            }
            i = end.max(i + 1);
        }
        (breaks, hangs, long)
    }

    /// The end of the code in `[stmt, end)`: before a comment beside it.
    fn code_end(&self, stmt: usize, end: usize) -> usize {
        let mut i = stmt;
        while i < end {
            let (tok, next) = self.token(i);
            if tok == Tok::Comment {
                return self.back(i, stmt);
            }
            i = next;
        }
        self.back(end, stmt)
    }

    /// The part of the statement `[stmt, end)` that parentheses may go round
    /// without changing what it says, and whether that part may hold a bare
    /// comma. Python only.
    fn region(&self, stmt: usize, end: usize) -> Option<(usize, usize, bool)> {
        let stmt = self.skip(stmt);
        let word = self.word(stmt);
        let after = self.skip(stmt + word.chars().count());
        let (mut depth, mut assign, mut colon, mut import, mut comma) = (0usize, None, None, None, None);
        let mut i = stmt;
        while i < end {
            let (tok, next) = self.token(i);
            match tok {
                Tok::Punct('(' | '[' | '{') => depth += 1,
                Tok::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
                Tok::Punct(',') if depth == 0 => comma = Some(i),
                Tok::Punct(':') if depth == 0 && self.at(next) != Some('=') => {
                    colon = colon.or(Some(i));
                }
                Tok::Punct('=')
                    if depth == 0
                        && self.at(next) != Some('=')
                        && !self.at(i.wrapping_sub(1)).is_some_and(|c| "=!<>:".contains(c)) =>
                {
                    assign = Some(next);
                }
                Tok::Word if depth == 0 && self.text(i, next) == "import" => import = Some(next),
                _ => {}
            }
            i = next;
        }
        let (a, b, commas) = match word.as_str() {
            "return" | "yield" => (after, end, true),
            "assert" => (after, end, false),
            "if" | "elif" | "while" => (after, colon?, false),
            "from" => (self.skip(import?), end, true),
            "import" | "for" | "async" | "with" | "def" | "class" | "raise" | "del" | "global"
            | "nonlocal" | "except" | "match" | "case" | "try" | "else" | "finally" | "lambda" => {
                return None
            }
            _ => match assign {
                Some(a) => (self.skip(a), end, true),
                None if colon.is_none() => (stmt, end, false),
                None => return None,
            },
        };
        (a < b && (commas || comma.is_none())).then_some((a, b, commas))
    }

    // --- one character ----------------------------------------------------

    /// What typing `ch` at `at` does beyond putting it there, if anything.
    pub(super) fn typed(&self, at: usize, ch: char) -> Option<Edit> {
        let next = self.at(at);
        let open_ended = next.is_none_or(|c| c.is_whitespace() || ")]},;:".contains(c));
        let over = Edit { from: at, to: at, text: String::new(), cursor: at + 1 };
        let ls = self.line_start(at);
        let alone = self.back(at, ls) == ls;
        match ch {
            '(' | '[' | '{' => {
                let s = self.scan(0, at);
                if s.inside != In::Code {
                    return None;
                }
                let pair = if open_ended { format!("{ch}{}", closer(ch)) } else { ch.to_string() };
                // Allman: the brace goes under the statement it belongs to.
                let from = match self.lang == Lang::C && ch == '{' && alone && !s.fresh && s.open.last().is_none_or(|o| o.ch == '{') {
                    true => ls,
                    false => at,
                };
                let pad = if from == ls { self.indent(s.stmt) } else { String::new() };
                let pad = if from == at { String::new() } else { pad };
                let cursor = from + pad.chars().count() + 1;
                (open_ended || from != at)
                    .then(|| Edit { from, to: at, text: format!("{pad}{pair}"), cursor })
            }
            // ponytail: always over, so closing an outer bracket the editor did
            // not write takes a second press. Knowing better means remembering
            // which closers were ours.
            ')' | ']' | '}' if next == Some(ch) => {
                matches!(self.scan(0, at).inside, In::Code).then_some(over)
            }
            '}' if self.lang == Lang::C && alone => {
                let s = self.scan(0, at);
                let top = s.open.iter().rev().find(|o| o.ch == '{')?;
                (s.inside == In::Code).then(|| Edit::new(ls, at, format!("{}}}", self.indent(top.stmt))))
            }
            '"' | '\'' => match self.scan(0, at).inside {
                In::Str(s) if s.quote == ch && s.close < s.end && at >= s.close => Some(over),
                In::Code => {
                    let twice = at >= 2 && self.c[at - 2..at] == [ch, ch];
                    if self.lang == Lang::Python && twice {
                        return Some(Edit { from: at, to: at, text: ch.to_string().repeat(4), cursor: at + 1 });
                    }
                    let word = self.word_before(at);
                    let fits = word.is_empty() || self.string_prefix(&word);
                    (open_ended && fits)
                        .then(|| Edit { from: at, to: at, text: format!("{ch}{ch}"), cursor: at + 1 })
                }
                _ => None,
            },
            ':' if self.skip(at) >= self.line_end(at) => self.outdent(at, ls),
            _ => None,
        }
    }

    /// `else:` goes back under its `if`, `case` under the `case` before it and
    /// `public:` under its class, as the colon that finishes it is typed.
    fn outdent(&self, at: usize, ls: usize) -> Option<Edit> {
        let first = self.skip(ls);
        let line = self.text(first.min(at), at);
        let word = self.word(first);
        let bare = line == word;
        let partners: &[&str] = match (self.lang, word.as_str()) {
            (Lang::Python, "else") if bare => &["if", "elif", "for", "while", "try", "except", "async"],
            (Lang::Python, "elif") => &["if", "elif"],
            (Lang::Python, "except") => &["try", "except"],
            (Lang::Python, "finally") if bare => &["try", "except", "else"],
            (_, "case" | "default") if !bare || word == "default" => &["case", "default"],
            (Lang::C, "public" | "private" | "protected") if bare => &[],
            _ => return None,
        };
        let s = self.scan(0, at);
        if s.inside != In::Code || (self.lang == Lang::Python && !s.open.is_empty()) {
            return None;
        }
        let now = self.indent(ls);
        let want = match partners.is_empty() {
            true => self.indent(s.open.last()?.stmt),
            false => {
                // Upwards, only ever outwards: a line no further out than one
                // already passed belongs to a block that has ended.
                let mut limit = now.chars().count() + 1;
                let mut k = ls;
                loop {
                    k = self.line_start(k.checked_sub(1)?);
                    let head = self.skip(k);
                    let col = head - k;
                    if head >= self.line_end(k) || col >= limit {
                        continue;
                    }
                    if partners.contains(&self.word(head).as_str()) {
                        break self.indent(k);
                    }
                    if self.lang == Lang::C && self.word(head) == "switch" {
                        return None; // its first case: wherever you put it
                    }
                    limit = col;
                }
            }
        };
        (want != now).then(|| Edit::new(ls, at, format!("{want}{line}:")))
    }

    /// Backspace: both halves of an empty pair, or back to the last tab stop.
    pub(super) fn rubout(&self, at: usize) -> Option<(usize, usize)> {
        let before = self.at(at.checked_sub(1)?)?;
        let pair = match before {
            '(' | '[' | '{' => self.at(at) == Some(closer(before)),
            '"' | '\'' if self.at(at) == Some(before) => {
                matches!(self.scan(0, at).inside, In::Str(s) if s.open == at && s.close == at)
            }
            _ => false,
        };
        if pair {
            return Some((at - 1, at + 1));
        }
        let ls = self.line_start(at);
        let spaces = self.c[ls..at].iter().all(|&c| c == ' ');
        spaces.then(|| (ls + (at - ls - 1) / self.tab * self.tab, at))
    }
}

/// `words` wrapped to `width`, every line starting with `prefix`.
pub(super) fn fill(words: &str, prefix: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    let lead = prefix.chars().count();
    for word in words.split_whitespace() {
        let long = lead + line.chars().count() + 1 + word.chars().count() > width;
        if !line.is_empty() && long {
            out.push(format!("{prefix}{}", std::mem::take(&mut line)));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(format!("{prefix}{line}"));
    }
    out
}

impl Editor {
    /// The live buffer's language, when `smart-keys` is on and this file knows
    /// it. Not while `R` overwrites or a block insert is under way: both copy
    /// what was typed, and a closing bracket was not.
    fn smart(&self) -> Option<Lang> {
        let plain = !self.settings.smart_keys || self.vim.replacing || self.vim.block.is_some();
        Lang::of(self.buffer.language.as_deref()).filter(|_| !plain)
    }

    /// The live buffer read as code.
    pub(super) fn code(&self) -> Option<Code> {
        let lang = self.smart()?;
        let c = self.buffer.text.chars().collect();
        Some(Code::new(c, lang, self.settings.tab_width, self.settings.fill_column))
    }

    /// A letter that takes a comment or a docstring past the fill column: the
    /// word it is part of goes down to a comment line of its own, with the
    /// cursor on it. `None`, for nearly every letter there is, on the length of
    /// the line alone.
    fn wrap_key(&mut self, ch: char) -> Option<Vec<EditorCommand>> {
        let lang = self.smart()?;
        let buf = &self.buffer;
        let row = buf.line_of(buf.cursor);
        let ls = buf.line_start(row);
        let at = buf.cursor - ls;
        let (tab, fill) = (self.settings.tab_width.max(1), self.settings.fill_column);
        // Nothing is wider than a tab, and `"""` may still be to come.
        if ch.is_whitespace() || (at + 1) * tab + 3 <= fill {
            return None;
        }
        let text = buf.slice_string(ls, buf.line_end(row));
        let line = Code::new(text.chars().collect(), lang, tab, fill);
        let word = line.overflow(at, ch)?;
        let within = self.buffer.line_within(ls, |above| {
            Code::new(above.chars().collect(), lang, tab, fill).within(ls)
        });
        let (inside, opened) = line.prose(within, at)?;
        let e = line.run_over(at, word, inside, opened)?;
        let e = Edit { from: ls + e.from, to: ls + e.to, cursor: ls + e.cursor, ..e };
        let mut cmds = e.commands();
        cmds.push(EditorCommand::InsertChar(ch));
        Some(cmds)
    }

    /// The smart half of an Insert-mode key, or `None` for the plain one.
    pub(super) fn code_key(&mut self, key: Key) -> Option<Vec<EditorCommand>> {
        if let Key::Char(c) = key {
            if let Some(cmds) = self.wrap_key(c) {
                return Some(cmds);
            }
        }
        let special = match key {
            Key::Char(c) => "()[]{}\"':".contains(c),
            Key::Enter | Key::ShiftEnter | Key::Backspace | Key::Tab | Key::BackTab => true,
            _ => false,
        };
        if !special {
            return None;
        }
        let code = self.code()?;
        let at = self.buffer.cursor;
        let line = self.buffer.line_of(at);
        let col = at - self.buffer.line_start(line);
        match key {
            Key::Char(c) => code.typed(at, c).map(Edit::commands),
            Key::Backspace => {
                let (from, to) = code.rubout(at)?;
                Some(vec![EditorCommand::DeleteRange(from, to), EditorCommand::MoveTo(from)])
            }
            Key::Tab => {
                let to_stop = code.tab - col % code.tab;
                Some(vec![EditorCommand::InsertText(" ".repeat(to_stop))])
            }
            Key::BackTab => {
                let ls = self.buffer.line_start(line);
                let lead = code.indent(ls);
                let cut = lead.chars().count() - code.dedent(&lead).chars().count();
                Some(vec![
                    EditorCommand::DeleteRange(ls, ls + cut),
                    EditorCommand::MoveTo(at.saturating_sub(cut).max(ls)),
                ])
            }
            _ => {
                let e = code.newline(at);
                // A line rewritten is an undo step of its own, so that `u` can
                // put it back without taking the typing with it.
                let mut cmds = match e.from + 1 < at && e.text.matches('\n').count() > 1 {
                    true => vec![EditorCommand::Checkpoint],
                    false => vec![],
                };
                cmds.extend(e.commands());
                Some(cmds)
            }
        }
    }

    /// `gc`: comment the lines `[start, end)` touches, or uncomment them when
    /// every one of them is a comment already.
    pub(super) fn comment_lines(&self, start: usize, end: usize) -> Vec<EditorCommand> {
        let buf = &self.buffer;
        let Some(leader) = comment_leader(buf.language.as_deref()) else {
            return vec![EditorCommand::Message("no comments in this language".into())];
        };
        let first = buf.line_of(start);
        let last = buf.line_of(end.saturating_sub(1).max(start));
        let lines: Vec<String> = (first..=last)
            .map(|l| buf.slice_string(buf.line_start(l), buf.line_end(l)))
            .collect();
        let full = || lines.iter().filter(|l| !l.trim().is_empty());
        let off = full().count() > 0 && full().all(|l| l.trim_start().starts_with(leader));
        // One column for all of them, so the block keeps its shape.
        let col = full().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
        let mut cmds = vec![EditorCommand::Checkpoint];
        // Bottom up, for the reason `shift_lines` gives.
        for (i, text) in lines.iter().enumerate().rev() {
            if text.trim().is_empty() && lines.len() > 1 {
                continue;
            }
            let ls = buf.line_start(first + i);
            if off {
                let at = ls + (text.chars().count() - text.trim_start().chars().count());
                let body = &text.trim_start()[leader.len()..];
                let len = leader.len() + usize::from(body.starts_with(' '));
                cmds.push(EditorCommand::DeleteRange(at, at + len));
            } else {
                cmds.push(EditorCommand::InsertAt(ls + col, format!("{leader} ")));
            }
        }
        // Back to the character it was on.
        let line = buf.line_of(buf.cursor);
        let here = lines.get(line.wrapping_sub(first)).map_or("", String::as_str);
        let shift = match off {
            _ if here.trim().is_empty() => 0,
            true => -(leader.len() as isize + isize::from(here.trim_start()[leader.len()..].starts_with(' '))),
            false => leader.len() as isize + 1,
        };
        // Everything above moved it too.
        let above: isize = lines
            .iter()
            .take(line.saturating_sub(first))
            .filter(|l| !l.trim().is_empty())
            .map(|l| match off {
                true => -(leader.len() as isize + isize::from(l.trim_start()[leader.len()..].starts_with(' '))),
                false => leader.len() as isize + 1,
            })
            .sum();
        let ls = buf.line_start(line) as isize + above;
        let at = (buf.cursor as isize + above + shift).max(ls);
        cmds.push(EditorCommand::MoveTo(at as usize));
        cmds
    }
}
