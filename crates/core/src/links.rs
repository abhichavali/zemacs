//! The links in a line of text: what the renderer underlines, ⌘-click opens and
//! `g x` follows. One finder for the three, so that what looks like a link is
//! exactly what opens.
//!
//! In Rust because it runs over every visible line of every frame. What opening
//! one means is Lisp's (`browse-url` in `runtime/library.lisp`). A terminal's
//! rows are not a buffer's lines and have their own finder there, `%url-at`.
//!
//! What a command printed has links of another kind: `src/a.cpp:12:5` and Python's
//! `File "a.py", line 12`, the places it complains about. They are looked for in
//! output panes only ([`Buffer::directory`]), since anywhere else a colon and a
//! number are usually something else.

use std::path::Path;

use crate::Buffer;

const SCHEMES: [&str; 5] = ["https://", "http://", "file://", "ftp://", "mailto:"];

/// A link, in characters from the start of the line. `url` is the part of
/// `start..end` that names the place, which for a markdown `[text](url)` is not
/// all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub start: usize,
    pub end: usize,
    pub url: (usize, usize),
    /// For a place in a file, whose path `url` is, the digits that say where in it.
    pub at: Option<(usize, usize)>,
}

/// The places in files a line of a program's output names.
pub fn places(line: &[char]) -> Vec<Link> {
    let mut out: Vec<Link> = Vec::new();
    let digits = |from: usize| from + line[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    // `File "a.py", line 12, in f`, as a traceback has it, spaces and all.
    let text = |s: &str, from: usize| {
        let s: Vec<char> = s.chars().collect();
        (from..(line.len() + 1).saturating_sub(s.len())).find(|&i| line[i..i + s.len()] == s[..])
    };
    if let Some(a) = text("File \"", 0).map(|i| i + 6) {
        if let Some(b) = text("\", line ", a) {
            let (n, end) = (b + 8, digits(b + 8));
            if end > n {
                return vec![Link { start: a, end: b, url: (a, b), at: Some((n, end)) }];
            }
        }
    }
    let mut from = 0;
    while let Some(colon) = (from..line.len()).find(|&i| line[i] == ':') {
        from = colon + 1;
        let row = digits(from);
        if row == from {
            continue;
        }
        let part = |c: &char| !c.is_whitespace() && !"\"'`<>()[]{}|:,;=*".contains(*c);
        let start = colon - line[..colon].iter().rev().take_while(|c| part(c)).count();
        let path: String = line[start..colon].iter().collect();
        if !names_a_file(&path) || (start > 0 && line[start - 1] == ':') {
            continue;
        }
        // The column, when there is one.
        let end = match line.get(row) {
            Some(':') if digits(row + 1) > row + 1 => digits(row + 1),
            _ => row,
        };
        out.push(Link { start, end, url: (start, colon), at: Some((colon + 1, end)) });
        from = end;
    }
    out
}

/// `a/b.py`, `Makefile`, and not `12`, `10.0.0.1`, `localhost` or `example.com`:
/// all of them are printed with a colon and a number after them.
fn names_a_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or("");
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return name.ends_with("akefile");
    };
    !stem.is_empty()
        && (1..=5).contains(&ext.len())
        && ext.starts_with(|c: char| c.is_ascii_alphabetic())
        && (path.contains('/') || !["com", "org", "net", "io", "dev", "local"].contains(&ext))
}

pub fn links(line: &[char]) -> Vec<Link> {
    let mut out = Vec::new();
    let mut from = 0;
    // From the colon back: most lines have none, and that is all they cost.
    while let Some(colon) = (from..line.len()).find(|&i| line[i] == ':') {
        from = colon + 1;
        let Some(start) = SCHEMES.iter().find_map(|s| {
            let at = colon.checked_sub(s.find(':')?)?;
            let here = line.get(at..at + s.len())?;
            let same = here.iter().zip(s.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b));
            // `xhttp:` is some other word.
            (same && (at == 0 || !line[at - 1].is_alphanumeric())).then_some(at)
        }) else {
            continue;
        };
        let mut end = start;
        let mut open = 0i32;
        while let Some(&c) = line.get(end) {
            // A bracket that closes one from outside the link ends it, so that
            // `(see https://a.b/c_(d))` keeps the inner pair.
            match c {
                '(' | '[' => open += 1,
                ')' | ']' if open == 0 => break,
                ')' | ']' => open -= 1,
                c if c.is_whitespace() || c.is_control() || "\"'<>`{}|\\^”’»".contains(c) => break,
                _ => {}
            }
            end += 1;
        }
        // The sentence's punctuation and not the link's.
        while end > start && ".,;:!?*_…".contains(line[end - 1]) {
            end -= 1;
        }
        // A scheme with nothing after it names no place.
        if !line[colon + 1..end.max(colon + 1)].iter().any(|c| c.is_alphanumeric()) {
            continue;
        }
        from = end;
        let mut link = Link { start, end, url: (start, end), at: None };
        // `[text](url)`: the text is as good a place to click.
        if start >= 2 && line[start - 1] == '(' && line[start - 2] == ']' && line.get(end) == Some(&')') {
            if let Some(b) = line[..start - 2].iter().rposition(|&c| c == '[') {
                (link.start, link.end) = (b, end + 1);
            }
        }
        out.push(link);
    }
    out
}

impl Buffer {
    /// The links on `line`, cheaply when there are none.
    pub fn links_on(&self, line: usize) -> Vec<Link> {
        let start = self.line_start(line);
        let text = self.text.slice(start..start + self.line_len(line));
        // ponytail: not looked for in a line nobody could read, so that a
        // minified file is not scanned whole on every frame.
        if text.len_chars() > 4000 || !text.chars().any(|c| c == ':' || c == '"') {
            return Vec::new();
        }
        let text: Vec<char> = text.chars().collect();
        let mut out = links(&text);
        if self.directory.is_some() {
            out.extend(places(&text));
        }
        out
    }

    /// Every place its lines name, as `(line, link)` in what [`Buffer::link_at`]
    /// answers, down the buffer.
    pub fn places(&self) -> Vec<(usize, String)> {
        let of = |line| self.links_on(line).into_iter().map(move |l| (line, l));
        (0..self.len_lines())
            .flat_map(of)
            .filter(|(_, l)| l.at.is_some())
            .map(|(line, l)| (line, self.address(self.line_start(line), l)))
            .collect()
    }

    fn address(&self, base: usize, l: Link) -> String {
        let text = |(a, b): (usize, usize)| self.slice_string(base + a, base + b);
        match (l.at, &self.directory) {
            (Some(at), Some(dir)) => {
                format!("{}:{}", dir.join(Path::new(&text(l.url))).display(), text(at))
            }
            _ => text(l.url),
        }
    }

    /// The URL of the link `at` is in, or `/path/of/file:LINE:COL` for a place.
    pub fn link_at(&self, at: usize) -> Option<String> {
        let at = at.min(self.len_chars());
        let line = self.line_of(at);
        let base = self.line_start(line);
        let l = self.links_on(line).into_iter().find(|l| (l.start..l.end).contains(&(at - base)))?;
        Some(self.address(base, l))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(s: &str) -> Vec<(String, String)> {
        let line: Vec<char> = s.chars().collect();
        let text = |a: usize, b: usize| line[a..b].iter().collect::<String>();
        links(&line).iter().map(|l| (text(l.start, l.end), text(l.url.0, l.url.1))).collect()
    }

    fn urls(s: &str) -> Vec<String> {
        found(s).into_iter().map(|f| f.1).collect()
    }

    #[test]
    fn a_link_ends_where_the_eye_says_it_does() {
        assert_eq!(urls("see https://a.b/c?d=1#e, and http://x.y."), ["https://a.b/c?d=1#e", "http://x.y"]);
        assert_eq!(urls("(https://en.wikipedia.org/wiki/Rust_(film))"), ["https://en.wikipedia.org/wiki/Rust_(film)"]);
        assert_eq!(urls("x = 'https://a.b/c';"), ["https://a.b/c"]);
        assert_eq!(urls("é <mailto:me@a.b> file:///tmp/x"), ["mailto:me@a.b", "file:///tmp/x"]);
        assert_eq!(urls("[[https://a.b][a]]"), ["https://a.b"]);
        assert_eq!(urls("a::b xhttp://a.b http:// https: TODO: x"), Vec::<String>::new());
    }

    #[test]
    fn what_a_program_prints_names_places() {
        let found = |s: &str| {
            let mut ed = crate::Editor::new();
            ed.load(s, None, None);
            ed.buffer.directory = Some("/p".into());
            ed.buffer.places().into_iter().map(|p| p.1).collect::<Vec<_>>()
        };
        assert_eq!(found("src/a.cpp:12:5: error: expected ';'"), ["/p/src/a.cpp:12:5"]);
        assert_eq!(found("In file included from /usr/b.h:3:"), ["/usr/b.h:3"]);
        assert_eq!(found("  File \"/a b/c.py\", line 27, in f"), ["/a b/c.py:27"]);
        assert_eq!(found("  File \"<string>\", line x"), Vec::<String>::new());
        assert_eq!(found("tests/t.py:9: AssertionError"), ["/p/tests/t.py:9"]);
        assert_eq!(found("   --> crates/x/src/lib.rs:4:1"), ["/p/crates/x/src/lib.rs:4:1"]);
        assert_eq!(found("at f (/x/y.js:1:2)\nMakefile:3: *** x"), ["/x/y.js:1:2", "/p/Makefile:3"]);
        assert_eq!(found("12:30:05 on 127.0.0.1:80, localhost:1, a.com:2, a::b:3, https://a.b/c.d:4 v1.2:3"), Vec::<String>::new());
    }

    #[test]
    fn the_text_of_a_markdown_link_is_part_of_it() {
        assert_eq!(found("- [the docs](https://a.b) now"), [("[the docs](https://a.b)".into(), "https://a.b".into())]);
    }
}
