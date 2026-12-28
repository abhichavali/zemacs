//! Where a document asks for a film: HTML's `<video>`, and an org link to a film
//! alone on its line.
//!
//! The text is whatever somebody sent, so this only ever reads it: what comes out
//! is where to draw, a path, and a number. It is one pass however badly formed
//! the text is, since it runs over the whole document each time a changed line
//! is left. What is done with a path is `runtime/modes/video-inline.lisp`.
//!
//! Only a film on this machine is answered. A `src` with a scheme, `https:` or
//! any other, is left as the text it is: nothing here goes to the network because
//! a document was opened.

use std::collections::HashMap;
use std::ops::Range;

/// One film asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoTag {
    /// What to draw it in place of, in characters.
    pub start: usize,
    pub end: usize,
    /// A path, as written: relative to the document, or from `/` or `~`.
    pub path: String,
    /// As `zemacs_core::Film::width` has it.
    pub width: i32,
    /// HTML that stands in the text by itself, which markdown shows and org, where
    /// it has to be in an export block, does not.
    pub bare: bool,
}

/// Every film `text` asks for, in order.
pub fn video_tags(text: &str) -> Vec<VideoTag> {
    let lines = lines(text);
    let ends = block_ends(text, &lines);
    let mut found = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = text[lines[i].clone()].trim();
        let word = first_word(line).to_ascii_lowercase();
        // The line that closes the block this one opens, if there is one.
        let close = |name: &str| {
            let at = ends.get(name)?;
            at.get(at.partition_point(|l| *l <= i)).copied()
        };
        if let Some(name) = word.strip_prefix("#+begin_") {
            match (name, close(name)) {
                ("export", Some(end)) => {
                    let html = line.split_whitespace().nth(1).is_some_and(|w| w.eq_ignore_ascii_case("html"));
                    if html && end > i + 1 {
                        let body = lines[i + 1].start..lines[end - 1].end;
                        elements(text, body, lines[i].start..lines[end].end, false, &mut found);
                    }
                    i = end;
                }
                ("src" | "example" | "comment", Some(end)) => i = end,
                _ => {}
            }
        } else if let Some(fence) = fence(line) {
            i = close(fence).unwrap_or(i);
        } else if word == "#+html:" {
            let whole = trimmed(text, lines[i].clone());
            elements(text, whole.start + word.len()..whole.end, whole, false, &mut found);
        } else if line.starts_with("[[") {
            if let Some(path) = link(line) {
                let Range { start, end } = trimmed(text, lines[i].clone());
                found.push(VideoTag { start, end, path, width: 0, bare: false });
            }
        } else if line.starts_with('<') {
            // As markdown has it, HTML goes on to the next empty line.
            let more = lines[i..].iter().take_while(|l| {
                let line = text[(*l).clone()].trim();
                !line.is_empty() && !line.starts_with("#+")
            });
            let last = i + more.count().max(1) - 1;
            let body = lines[i].start..lines[last].end;
            elements(text, body.clone(), body, true, &mut found);
            i = last;
        }
        i += 1;
    }
    // In characters, in one walk: they are in order.
    let (mut at, mut chars) = (0, 0);
    let mut count = |to: usize| {
        chars += text[at..to].chars().count();
        at = to;
        chars
    };
    for f in &mut found {
        (f.start, f.end) = (count(f.start), count(f.end));
    }
    found
}

/// The lines of `text`, without their newlines.
fn lines(text: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    text.split('\n')
        .map(|l| {
            let here = start..start + l.len();
            start = here.end + 1;
            here
        })
        .collect()
}

/// Which lines close a block, by what it is called; and which are fences.
fn block_ends(text: &str, lines: &[Range<usize>]) -> HashMap<String, Vec<usize>> {
    let mut ends: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        let line = text[line.clone()].trim();
        if let Some(fence) = fence(line) {
            ends.entry(fence.into()).or_default().push(i);
        } else if line.starts_with("#+") {
            if let Some(name) = first_word(line).to_ascii_lowercase().strip_prefix("#+end_") {
                ends.entry(name.into()).or_default().push(i);
            }
        }
    }
    ends
}

fn first_word(line: &str) -> &str {
    line.split_whitespace().next().unwrap_or("")
}

fn fence(line: &str) -> Option<&'static str> {
    ["```", "~~~"].into_iter().find(|f| line.starts_with(f))
}

/// `at` without the blanks at either end.
fn trimmed(text: &str, at: Range<usize>) -> Range<usize> {
    let s = &text[at.clone()];
    let start = at.start + s.len() - s.trim_start().len();
    start..start + s.trim().len()
}

/// The film `[[file:clip.mp4]]` names, if `line` is that link and nothing more.
fn link(line: &str) -> Option<String> {
    let inner = line.strip_prefix("[[")?.strip_suffix("]]")?;
    let target = inner.split("][").next()?;
    if target.contains(['[', ']']) || inner.matches("][").count() > 1 {
        return None;
    }
    let path = local(target.strip_prefix("file:").unwrap_or(target))?;
    is_film(&path).then_some(path)
}

fn is_film(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(end.as_str(), "mp4" | "mov" | "m4v")
}

/// The `<video>` elements in `body`. One with nothing round it but other tags
/// stands for the `whole`; otherwise each stands for itself.
fn elements(text: &str, body: Range<usize>, whole: Range<usize>, bare: bool, found: &mut Vec<VideoTag>) {
    let from = found.len();
    // How many elements there are, films of this machine or not, and whether
    // there is anything between them to read.
    let (mut count, mut words) = (0, false);
    let mut at = body.start;
    while at < body.end {
        let rest = &text[at..body.end];
        let Some(open) = rest.find('<') else {
            words |= !rest.trim().is_empty();
            break;
        };
        words |= !rest[..open].trim().is_empty();
        at += open;
        if text[at..body.end].starts_with("<!--") {
            at = text[at..body.end].find("-->").map_or(body.end, |n| at + n + 3);
            continue;
        }
        // One that never ends is where this stops: looking for the end again from
        // each `<` after it is a walk to the end of the document for each.
        let Some(tag) = tag(text, at..body.end) else {
            words = true;
            break;
        };
        if !tag.name.eq_ignore_ascii_case("video") {
            at = tag.end;
            continue;
        }
        count += 1;
        let (end, sources) = inside(text, tag.end..body.end);
        let sources = match tag.get("src") {
            Some(src) => vec![src.to_string()],
            None => sources,
        };
        let sources: Vec<String> = sources.iter().filter_map(|s| url(s)).collect();
        let path = sources.iter().find(|s| is_film(s)).or(sources.first());
        // With words after it on its last line it cannot be drawn in place of its
        // first and leave them where they are.
        let line = |r: Range<usize>| text[r].contains('\n');
        let after = &text[end..body.end];
        let after = &after[..after.find('\n').unwrap_or(after.len())];
        if let Some(path) = path.filter(|_| after.trim().is_empty() || !line(at..end)) {
            let width = tag.get("width").map_or(0, width);
            found.push(VideoTag { start: at, end, path: path.clone(), width, bare });
        }
        at = end;
    }
    if count == 1 && !words {
        if let Some(only) = found.get_mut(from) {
            let whole = trimmed(text, whole);
            (only.start, only.end) = (whole.start, whole.end);
        }
    }
}

/// What a `<video>` whose tag ends at `at.start` holds: where the element ends,
/// and the `src` of each `<source>` in it. Without a `</video>` before the next
/// one, it is the tag alone.
fn inside(text: &str, at: Range<usize>) -> (usize, Vec<String>) {
    let mut sources = Vec::new();
    let mut i = at.start;
    while let Some(open) = text[i..at.end].find('<') {
        i += open;
        let Some(tag) = tag(text, i..at.end) else { break };
        if tag.name.eq_ignore_ascii_case("/video") {
            return (tag.end, sources);
        }
        if tag.name.eq_ignore_ascii_case("video") {
            break;
        }
        if tag.name.eq_ignore_ascii_case("source") {
            sources.extend(tag.get("src").map(str::to_string));
        }
        i = tag.end;
    }
    (at.start, sources)
}

struct Tag<'a> {
    name: &'a str,
    attributes: Vec<(&'a str, &'a str)>,
    end: usize,
}

impl Tag<'_> {
    /// The first of that name, which is the one a browser takes.
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| *v)
    }
}

/// The tag that begins at `at.start`, a `<`; `None` when it never ends.
fn tag(text: &str, at: Range<usize>) -> Option<Tag<'_>> {
    let s = &text[..at.end];
    let until = |from: usize, stop: fn(char) -> bool| s[from..].find(stop).map(|n| from + n);
    let name_end = until(at.start + 1, |c| c.is_whitespace() || c == '>')?;
    let name = s[at.start + 1..name_end].trim_end_matches('/');
    let mut attributes = Vec::new();
    let mut i = name_end;
    loop {
        i = until(i, |c| !c.is_whitespace() && c != '/')?;
        if s[i..].starts_with('>') {
            return Some(Tag { name, attributes, end: i + 1 });
        }
        // From the character after, so that a stray `=` is a name and not a halt.
        let first = s[i..].chars().next()?.len_utf8();
        let end = until(i + first, |c| c.is_whitespace() || matches!(c, '=' | '/' | '>'))?;
        let key = &s[i..end];
        i = until(end, |c| !c.is_whitespace())?;
        let mut value = "";
        if s[i..].starts_with('=') {
            i = until(i + 1, |c| !c.is_whitespace())?;
            let quoted = match s.as_bytes()[i] {
                b'"' => Some(until(i + 1, |c| c == '"')?),
                b'\'' => Some(until(i + 1, |c| c == '\'')?),
                _ => None,
            };
            (value, i) = match quoted {
                Some(end) => (&s[i + 1..end], end + 1),
                None => {
                    let end = until(i, |c| c.is_whitespace() || c == '>')?;
                    (&s[i..end], end)
                }
            };
        }
        attributes.push((key, value));
    }
}

/// `720`, `720px` or `50%`, as [`VideoTag::width`]; 0 for anything else.
fn width(value: &str) -> i32 {
    let value = value.trim();
    let digits = value.len() - value.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let n = value[..digits].parse::<i32>().unwrap_or(0).min(1 << 16);
    match value[digits..].trim_start_matches(|c| c == '.' || char::is_ascii_digit(&c)).trim() {
        "%" => -n.min(100),
        "" | "px" => n,
        _ => 0,
    }
}

/// The path a `src` is, which is a URL written in HTML.
fn url(src: &str) -> Option<String> {
    let src = [("&quot;", "\""), ("&#39;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")]
        .iter()
        .fold(src.trim().to_string(), |s, (from, to)| s.replace(from, to));
    // The part of the film to play, and what a server would be asked.
    let path = src.split(['#', '?']).next()?;
    local(&unescaped(path))
}

/// `%20` and its like as what they stand for; as they are if that is no text.
fn unescaped(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = |at: usize| b.get(at).and_then(|c| char::from(*c).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(c)) => {
                out.push((a * 16 + c) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.into())
}

/// `path`, if it is one on this machine.
fn local(path: &str) -> Option<String> {
    let path = match path.strip_prefix("file://") {
        Some(rest) => rest.strip_prefix("localhost").unwrap_or(rest),
        None => path,
    };
    let scheme = path.split('/').next()?.contains(':');
    let fine = !path.is_empty() && !scheme && !path.starts_with("//") && !path.contains(char::is_control);
    fine.then(|| path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each film as what it is drawn in place of, its path and its width; a `*`
    /// before the path of one that is only markdown's.
    fn found(text: &str) -> Vec<(String, String, i32)> {
        let slice = |a: usize, b: usize| text.chars().skip(a).take(b - a).collect::<String>();
        video_tags(text)
            .into_iter()
            .map(|t| (slice(t.start, t.end), format!("{}{}", if t.bare { "*" } else { "" }, t.path), t.width))
            .collect()
    }

    fn films(text: &str) -> Vec<(String, i32)> {
        found(text).into_iter().map(|(_, path, width)| (path, width)).collect()
    }

    #[test]
    fn an_export_block_with_a_film_in_it_is_the_film() {
        let block = "#+begin_export html\n<video controls width=\"720\" src=\"../videos/01_jax.mp4\"></video>\n#+end_export";
        let text = format!("* Één kop\n\n{block}\n\nafter\n");
        assert_eq!(found(&text), [(block.into(), "../videos/01_jax.mp4".into(), 720)]);
        // Indented, in capitals, and with other tags round it.
        let block = "#+BEGIN_EXPORT HTML\n  <p align=center><!-- <video src=no.mp4> -->\n<VIDEO SRC=a.mp4></VIDEO></p>\n  #+END_EXPORT";
        assert_eq!(found(&format!("- x\n  {block}\n")), [(block.into(), "a.mp4".into(), 0)]);
    }

    #[test]
    fn a_tag_is_read_as_a_browser_reads_it() {
        let one = |tag: &str| films(&format!("#+html: {tag}\n")).pop();
        let a = |path: &str, width| Some((path.to_string(), width));
        assert_eq!(one("<video src='a b.mp4' width=300px controls>"), a("a b.mp4", 300));
        assert_eq!(one("<video width = '50%' src = a.mp4 />"), a("a.mp4", -50));
        assert_eq!(one("<video title='x > y' src=\"a.mp4\" src=\"b.mp4\"></video>"), a("a.mp4", 0));
        assert_eq!(one("<video src=\"a%20b%26c.mp4#t=10\"></video>"), a("a b&c.mp4", 0));
        assert_eq!(one("<video src=\"a&amp;b.mov?v=2\"></video>"), a("a&b.mov", 0));
        assert_eq!(one("<video src=\"100%.mp4\" width=\"wide\"></video>"), a("100%.mp4", 0));
        assert_eq!(one("<video src=file:///tmp/a.mp4></video>"), a("/tmp/a.mp4", 0));
        assert_eq!(one("<video width=99999999999 src=a.mp4></video>"), a("a.mp4", 0));
        assert_eq!(one("<videos src=a.mp4></videos>"), None);
        assert_eq!(one("<video controls></video>"), None);
    }

    #[test]
    fn a_tag_may_run_over_lines_and_name_its_film_in_a_source() {
        let text = "#+begin_export html\n<video\n  controls\n  width='400'>\n  <source src=\"a.webm\" type=\"video/webm\">\n  \
                    <source src='a.mp4'>\n  Your browser has no video.\n</video>\n#+end_export";
        assert_eq!(found(text), [(text.into(), "a.mp4".into(), 400)]);
    }

    #[test]
    fn what_stands_beside_a_film_stays_to_be_read() {
        let text = "#+begin_export html\n<video src=a.mp4></video>\n<video src=b.mp4></video>\n<p>Two.</p>\n#+end_export\n";
        let own = |f: &str| (format!("<video src={f}></video>"), f.to_string(), 0);
        assert_eq!(found(text), [own("a.mp4"), own("b.mp4")]);
        // Its first line is where it would be drawn, and the words are on its last.
        assert_eq!(films("#+begin_export html\n<video\nsrc=a.mp4></video> A caption.\n#+end_export"), []);
        // One of the two is not here, so the block is not the other.
        let text = "#+begin_export html\n<video src=https://x.org/a.mp4></video>\n<video src=b.mp4></video>\n#+end_export";
        assert_eq!(found(text), [own("b.mp4")]);
    }

    #[test]
    fn markdown_has_its_tags_bare_and_code_has_none() {
        let text = "Text.\n\n<center>\n<video src=\"a.mp4\"></video>\n</center>\n\nMore `<video src=\"b.mp4\">` text.\n\
                    ```html\n<video src=\"c.mp4\"></video>\n```\n#+begin_src html\n<video src=\"d.mp4\"></video>\n#+end_src\n\
                    <video src=\"e.mp4\">\n";
        assert_eq!(
            found(text),
            [
                ("<center>\n<video src=\"a.mp4\"></video>\n</center>".into(), "*a.mp4".into(), 0),
                ("<video src=\"e.mp4\">".into(), "*e.mp4".into(), 0),
            ]
        );
    }

    #[test]
    fn a_link_alone_on_its_line_to_a_film_is_one() {
        let text = "  [[file:clips/A.MOV]]\n[[./b.m4v][The second]]\nsee [[file:c.mp4]]\n[[file:d.png]]\n[[https://x.org/e.mp4]]\n[[a.mp4]] [[b.mp4]]\n";
        assert_eq!(films(text), [("clips/A.MOV".into(), 0), ("./b.m4v".into(), 0)]);
        assert_eq!(found(text)[0].0, "[[file:clips/A.MOV]]");
    }

    #[test]
    fn a_film_on_another_machine_is_left_as_its_text() {
        for src in ["https://x.org/a.mp4", "HTTP://x.org/a.mp4", "//x.org/a.mp4", "data:video/mp4;base64,AAAA", "a\u{7}.mp4", ""] {
            assert_eq!(films(&format!("<video src=\"{src}\"></video>")), [], "{src}");
        }
    }

    #[test]
    fn text_that_makes_no_sense_is_over_in_one_pass() {
        let n = 200_000;
        for bad in ["<video src=\"", "<video a ", "<video>", "#+begin_export html\n", "<!--", "<video =", "[[", "```\n", "<é"] {
            let text = bad.repeat(n / bad.len());
            let start = std::time::Instant::now();
            let _ = video_tags(&text);
            assert!(start.elapsed().as_secs() < 2, "{bad:?} took {:?}", start.elapsed());
        }
        assert_eq!(films("#+begin_export html\n<video src=a.mp4></video>\n"), [("*a.mp4".into(), 0)], "never closed");
        assert_eq!(films(""), []);
    }
}
