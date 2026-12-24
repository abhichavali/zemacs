//! The links in a line of text: what the renderer underlines, ⌘-click opens and
//! `g x` follows. One finder for the three, so that what looks like a link is
//! exactly what opens.
//!
//! In Rust because it runs over every visible line of every frame. What opening
//! one means is Lisp's (`browse-url` in `runtime/library.lisp`). A terminal's
//! rows are not a buffer's lines and have their own finder there, `%url-at`.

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
        let mut link = Link { start, end, url: (start, end) };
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
        match text.len_chars() <= 4000 && text.chars().any(|c| c == ':') {
            true => links(&text.chars().collect::<Vec<_>>()),
            false => Vec::new(),
        }
    }

    /// The URL of the link `at` is in.
    pub fn link_at(&self, at: usize) -> Option<String> {
        let at = at.min(self.len_chars());
        let line = self.line_of(at);
        let base = self.line_start(line);
        let l = self.links_on(line).into_iter().find(|l| (l.start..l.end).contains(&(at - base)))?;
        Some(self.slice_string(base + l.url.0, base + l.url.1))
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
    fn the_text_of_a_markdown_link_is_part_of_it() {
        assert_eq!(found("- [the docs](https://a.b) now"), [("[the docs](https://a.b)".into(), "https://a.b".into())]);
    }
}
