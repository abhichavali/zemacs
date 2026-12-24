//! Markdown, by hand, for the reasons [`crate::org`] gives: what a line is, its
//! first characters say, and only a fence carries anything over to the next.
//!
//! What org's scanner leaves out, this one has: a fenced block is coloured in
//! its own language, because the markdown this editor shows most is an answer
//! with code in it. A fence nobody has closed yet runs to the end of the text,
//! which is what a block still being written looks like.
//!
//! ponytail: no nesting (a fence in a list item is a fence, but emphasis in a
//! heading is the heading's), no tables, no setext headings, emphasis on one
//! line only. All of it re-scanned per revision, as org is.

use std::cell::RefCell;
use std::path::Path;

use zemacs_core::{HlKind, Span};

/// The language a fence's info string names: ```` ```py ````, ```` ```c++ ````.
fn language(info: &str) -> Option<String> {
    let word: String = info
        .trim()
        .chars()
        .take_while(|c| c.is_alphanumeric() || "+-_#".contains(*c))
        .flat_map(char::to_lowercase)
        .collect();
    match word.as_str() {
        "typescript" | "ts" | "tsx" => Some("javascript".into()),
        "python3" => Some("python".into()),
        "common-lisp" | "commonlisp" | "elisp" | "emacs-lisp" | "scheme" => Some("lisp".into()),
        "markdown" | "md" | "" => None,
        w if crate::languages().contains(&w) => Some(w.into()),
        // An extension, which is what everybody writes instead: `py`, `rs`, `h`.
        w => crate::language_for_path(Path::new(&format!("x.{w}"))),
    }
}

pub(crate) fn highlight(text: &str) -> Vec<Span> {
    // Its own session and not `crate::highlight`, which may be what is on the
    // stack above this and has the shared one borrowed.
    thread_local! {
        static FENCED: RefCell<crate::Session> = RefCell::new(crate::Session::new());
    }
    let mut out = Vec::new();
    // The open fence: its marker, its language, and where its code starts, as a
    // char offset and a byte one.
    let mut fence: Option<(String, Option<String>, usize, usize)> = None;
    let code = |out: &mut Vec<Span>, lang: Option<String>, body: &str, base: usize| {
        let Some(lang) = lang else { return };
        let spans = FENCED.with(|s| s.borrow_mut().highlight(None, &lang, body, None));
        out.extend(spans.into_iter().map(|s| Span { start: s.start + base, end: s.end + base, ..s }));
    };
    let (mut at, mut byte) = (0, 0);
    for raw in text.split_inclusive('\n') {
        let line: Vec<char> = raw.trim_end_matches(['\n', '\r']).chars().collect();
        let trimmed = raw.trim();
        let ticks = trimmed.chars().take_while(|&c| c == '`').count();
        let tildes = trimmed.chars().take_while(|&c| c == '~').count();
        let marker = &trimmed[..ticks.max(tildes)];
        match &fence {
            Some((open, ..)) if trimmed == marker && marker.starts_with(open.as_str()) => {
                let (_, lang, base, from) = fence.take().expect("matched above");
                code(&mut out, lang, &text[from..byte], base);
                push(&mut out, at, 0, line.len(), HlKind::Comment);
            }
            Some(_) => {}
            None if marker.len() >= 3 && !trimmed[marker.len()..].contains('`') => {
                push(&mut out, at, 0, line.len(), HlKind::Comment);
                let next = (at + raw.chars().count(), byte + raw.len());
                fence = Some((marker.into(), language(&trimmed[marker.len()..]), next.0, next.1));
            }
            None => prose(&line, at, &mut out),
        }
        at += raw.chars().count();
        byte += raw.len();
    }
    if let Some((_, lang, base, from)) = fence {
        code(&mut out, lang, &text[from..], base);
    }
    out
}

fn push(out: &mut Vec<Span>, base: usize, start: usize, end: usize, kind: HlKind) {
    if start < end {
        out.push(Span { start: base + start, end: base + end, kind });
    }
}

fn prose(line: &[char], base: usize, out: &mut Vec<Span>) {
    let indent = line.iter().take_while(|c| c.is_whitespace()).count();
    let body = &line[indent..];
    let hashes = body.iter().take_while(|&&c| c == '#').count();
    if (1..=6).contains(&hashes) && body.get(hashes) == Some(&' ') {
        let kind = [HlKind::Heading1, HlKind::Heading2, HlKind::Heading3][hashes.min(3) - 1];
        return push(out, base, 0, line.len(), kind);
    }
    let mut i = indent;
    match body {
        ['>', ..] => return push(out, base, 0, line.len(), HlKind::Comment),
        // What you asked, in a conversation, and what is happening to it: see
        // `runtime/modes/claude.lisp`.
        ['⋯', ..] => return push(out, base, 0, line.len(), HlKind::Comment),
        ['❯', ..] => return push(out, base, 0, line.len(), HlKind::Heading3),
        ['-' | '*' | '+', ' ', ..] => {
            push(out, base, i, i + 1, HlKind::Operator);
            i += 1;
        }
        _ => {
            let digits = body.iter().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && matches!(body.get(digits), Some('.' | ')')) && body.get(digits + 1) == Some(&' ') {
                push(out, base, i, i + digits + 1, HlKind::Operator);
                i += digits + 1;
            }
        }
    }
    while i < line.len() {
        let end = match line[i] {
            '\\' => {
                i += 2;
                continue;
            }
            '`' => {
                let n = line[i..].iter().take_while(|&&c| c == '`').count();
                let close = (i + n..line.len()).find(|&k| {
                    line[k..].iter().take_while(|&&c| c == '`').count() == n && line[k - 1] != '`'
                });
                close.map(|k| (k + n, HlKind::Code))
            }
            c @ ('*' | '_') => emphasis(line, i, c),
            '[' => link(line, i).map(|e| (e, HlKind::Link)),
            _ => None,
        };
        match end {
            Some((end, kind)) => {
                push(out, base, i, end, kind);
                i = end;
            }
            None => i += 1,
        }
    }
}

/// The end of the emphasis opened at `i`, and its face. `_` inside a word is a
/// name with an underscore in it.
fn emphasis(line: &[char], i: usize, c: char) -> Option<(usize, HlKind)> {
    let n = line[i..].iter().take_while(|&&x| x == c).count();
    let word = |k: Option<&char>| k.is_some_and(|c| c.is_alphanumeric());
    if n > 3 || line.get(i + n).is_none_or(|c| c.is_whitespace()) || (i > 0 && word(line.get(i - 1))) {
        return None;
    }
    let close = (i + n + 1..line.len()).find(|&k| {
        line[k..].iter().take_while(|&&x| x == c).count() == n
            && !line[k - 1].is_whitespace()
            && line[k - 1] != c
            && !word(line.get(k + n))
    })?;
    Some((close + n, if n == 1 { HlKind::Italic } else { HlKind::Bold }))
}

/// The end of `[text](url)` starting at `i`.
fn link(line: &[char], i: usize) -> Option<usize> {
    let close = (i + 1..line.len()).find(|&k| line[k] == ']')?;
    (line.get(close + 1) == Some(&'(')).then_some(())?;
    (close + 2..line.len()).find(|&k| line[k] == ')').map(|k| k + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, what: &str) -> Option<HlKind> {
        let start = text[..text.find(what).unwrap()].chars().count();
        highlight(text).iter().find(|s| s.start <= start && start < s.end).map(|s| s.kind)
    }

    #[test]
    fn an_answer_is_coloured_and_the_code_in_it_in_its_own_language() {
        let text = "# Why\nIt is **not** `x_y`, _see_ [here](http://a.b) or snake_case_names.\n- one é\n\n```py\ndef f():\n    return 1\n```\nafter\n";
        assert_eq!(at(text, "Why"), Some(HlKind::Heading1));
        assert_eq!(at(text, "**not"), Some(HlKind::Bold));
        assert_eq!(at(text, "x_y"), Some(HlKind::Code));
        assert_eq!(at(text, "_see"), Some(HlKind::Italic));
        assert_eq!(at(text, "here"), Some(HlKind::Link));
        assert_eq!(at(text, "snake"), None);
        assert_eq!(at(text, "case_"), None);
        assert_eq!(at(text, "- one"), Some(HlKind::Operator));
        assert_eq!(at(text, "def"), Some(HlKind::Keyword));
        assert_eq!(at(text, "1\n"), Some(HlKind::Number));
        assert_eq!(at(text, "after"), None);
        // Still being written.
        assert_eq!(at("```cpp\nnamespace a {", "namespace"), Some(HlKind::Keyword));
        assert_eq!(at("```\nif x\n```", "if"), None);
        // A conversation: `runtime/modes/claude.lisp`.
        assert_eq!(at("❯ why `x`?\n", "why"), Some(HlKind::Heading3));
        assert_eq!(at("⋯ a-model · thinking…\n", "thinking"), Some(HlKind::Comment));
    }

    #[test]
    fn through_the_front_door_it_does_not_borrow_the_session_twice() {
        assert!(!crate::highlight("markdown", "```rust\nfn main() {}\n```\n").is_empty());
    }
}
