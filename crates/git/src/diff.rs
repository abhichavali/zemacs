//! Reading a diff of many files, and saying which words of a line changed.
//!
//! One `git diff` for the whole tree rather than one per file somebody opens:
//! it costs what one of those would (starting git is most of either), and it is
//! what makes `TAB` on a file a matter of drawing.

use std::path::PathBuf;

use crate::hunk::{split, Hunk};

/// Which pair of trees a diff compares, which is what decides whether a piece
/// of it can be staged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    /// The index against the working tree.
    Unstaged,
    /// HEAD against the index.
    Staged,
    /// Anything else: a commit, a stash, two branches.
    #[default]
    Settled,
}

/// One file's part of a diff, cut into hunks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileDiff {
    /// Relative to the root of the repository. The new name of a renamed file.
    pub path: PathBuf,
    pub from: Option<PathBuf>,
    pub side: Side,
    /// `modified`, `new file`, `deleted`, `renamed`…
    pub what: &'static str,
    /// The `diff --git`/`index`/`---`/`+++` lines. Not interesting to look at,
    /// but every hunk needs it in front to be a patch git will apply.
    pub preamble: String,
    /// Empty for a binary file, a pure rename and a change of mode.
    pub hunks: Vec<Hunk>,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
}

/// Cut `git diff`'s output into its files.
///
/// Every line of a hunk begins with a space, `+`, `-` or `\`, so a line that
/// begins `diff --` is always the start of the next file.
pub fn parse(text: &str, side: Side) -> Vec<FileDiff> {
    let mut starts: Vec<usize> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --git ") || line.starts_with("diff --cc ") || line.starts_with("diff --combined ") {
            starts.push(at);
        }
        at += line.len();
    }
    starts
        .iter()
        .enumerate()
        .map(|(i, &from)| file(&text[from..starts.get(i + 1).copied().unwrap_or(text.len())], side))
        .collect()
}

fn file(text: &str, side: Side) -> FileDiff {
    let (preamble, hunks) = split(text);
    let mut out = FileDiff { side, what: "modified", hunks, ..Default::default() };
    let name = |s: &str, prefix: &str| -> Option<PathBuf> {
        let s = unquote(s.trim_end_matches('\t'));
        (s != "/dev/null").then(|| PathBuf::from(s.strip_prefix(prefix).unwrap_or(&s)))
    };
    let (mut old, mut new) = (None, None);
    for line in preamble.lines() {
        let after = |p: &str| line.strip_prefix(p);
        if let Some(s) = after("--- ") {
            old = name(s, "a/");
        } else if let Some(s) = after("+++ ") {
            new = name(s, "b/");
        } else if let Some(s) = after("rename from ").or(after("copy from ")) {
            out.from = name(s, "");
        } else if let Some(s) = after("rename to ") {
            (new, out.what) = (name(s, ""), "renamed");
        } else if let Some(s) = after("copy to ") {
            (new, out.what) = (name(s, ""), "copied");
        } else if line.starts_with("new file mode") {
            out.what = "new file";
        } else if line.starts_with("deleted file mode") {
            out.what = "deleted";
        } else if line.starts_with("old mode") {
            out.what = "mode";
        } else if line.starts_with("Binary files") || line.starts_with("GIT binary patch") {
            out.binary = true;
        }
    }
    if out.what == "mode" && !out.hunks.is_empty() {
        out.what = "modified";
    }
    let first = preamble.lines().next().unwrap_or("");
    if first.starts_with("diff --cc ") || first.starts_with("diff --combined ") {
        out.what = "unmerged";
    }
    out.path = new.or(old).unwrap_or_else(|| from_header(first));
    let marks = out.hunks.iter().flat_map(|h| h.body.lines().skip(1));
    for line in marks {
        match line.as_bytes().first() {
            Some(b'+') => out.added += 1,
            Some(b'-') => out.removed += 1,
            _ => {}
        }
    }
    out.preamble = preamble;
    out
}

/// The path out of `diff --git a/P b/P`, for a file with nothing else that says
/// it: a binary one, an empty one, a change of mode. Both halves are the same
/// name there, which is the only thing that makes a path with spaces readable.
fn from_header(line: &str) -> PathBuf {
    let rest = line
        .strip_prefix("diff --git ")
        .or_else(|| line.strip_prefix("diff --cc "))
        .or_else(|| line.strip_prefix("diff --combined "))
        .unwrap_or(line);
    if !line.starts_with("diff --git ") {
        return PathBuf::from(unquote(rest));
    }
    if rest.starts_with('"') {
        let half = unquote(&rest[..=rest[1..].find("\" ").map_or(rest.len() - 1, |i| i + 1)]);
        return PathBuf::from(half.strip_prefix("a/").unwrap_or(&half));
    }
    let half = &rest[..rest.len().saturating_sub(1) / 2];
    PathBuf::from(half.strip_prefix("a/").unwrap_or(half))
}

/// Undo git's C-style quoting of a name with a quote, a tab or a newline in it.
fn unquote(s: &str) -> String {
    let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return s.to_string();
    };
    let mut out = Vec::new();
    let mut bytes = inner.bytes().peekable();
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match bytes.next() {
            Some(d @ b'0'..=b'3') => {
                let mut n = d - b'0';
                for _ in 0..2 {
                    match bytes.next_if(|b| b.is_ascii_digit()) {
                        Some(d) => n = n.wrapping_mul(8).wrapping_add(d - b'0'),
                        None => break,
                    }
                }
                out.push(n);
            }
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'r') => out.push(b'\r'),
            Some(c) => out.push(c),
            None => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How many columns of marks the lines of a hunk have, by its text. One; but what a
/// conflict left is compared with both sides at once, `@@@`, and has one for each.
pub fn marks(hunk: &str) -> usize {
    hunk.bytes().take_while(|&b| b == b'@').count().saturating_sub(1).max(1)
}

/// What a line with `marks` columns of them says happened to it: `+`, `-`, or nothing. A
/// line that only one side of a conflict has not is one that came.
pub fn mark(line: &str, marks: usize) -> Option<u8> {
    line.bytes().take(marks).find(|b| *b != b' ').filter(|b| matches!(b, b'+' | b'-'))
}

/// Which characters of each changed line are the ones that changed.
///
/// `lines` are a hunk's, without its header. A run of removed lines followed by
/// as many added ones is taken to be the same lines edited, first with first;
/// what the two share at each end is not the change, and what is left between is.
/// It finds the one word that was renamed, which is what this is for.
///
/// ponytail: one stretch per line, so two edits far apart in one line are marked
/// with everything between them. A diff of the words is the upgrade.
pub fn refine(lines: &[&str]) -> Vec<Option<(usize, usize)>> {
    let mut out = vec![None; lines.len()];
    let run = |from: usize, mark: char| lines[from..].iter().take_while(|l| l.starts_with(mark)).count();
    let mut i = 0;
    while i < lines.len() {
        let gone = run(i, '-');
        if gone == 0 {
            i += 1;
            continue;
        }
        let come = run(i + gone, '+');
        if come == gone {
            for k in 0..gone {
                let (a, b) = (i + k, i + gone + k);
                if let Some((x, y)) = between(&lines[a][1..], &lines[b][1..]) {
                    (out[a], out[b]) = (Some(x), Some(y));
                }
            }
        }
        i += gone + come;
    }
    out
}

/// The stretch of each of two lines that the other does not have, one past the
/// marker in column 0. `None` when they share too little for it to mean
/// anything: a line that was replaced is not a line that was edited.
fn between(a: &str, b: &str) -> Option<((usize, usize), (usize, usize))> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // Back to the start of the word the difference is in.
    while head > 0 && word(a[head - 1]) {
        head -= 1;
    }
    let most = a.len().min(b.len()) - head;
    let mut tail = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
    while tail > 0 && word(a[a.len() - tail]) {
        tail -= 1;
    }
    let shared = a[..head].iter().chain(&a[a.len() - tail..]).filter(|c| !c.is_whitespace()).count();
    let longer = a.len().max(b.len());
    if shared * 4 < longer {
        return None;
    }
    Some(((head + 1, a.len() - tail + 1), (head + 1, b.len() - tail + 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "diff --git a/a b.txt b/a b.txt\nindex 1..2 100644\n--- a/a b.txt\t\n+++ b/a b.txt\t\n\
@@ -1,2 +1,2 @@ fn x\n one\n-diff --git two\n+TWO\n\
diff --git a/old.rs b/new.rs\nsimilarity index 100%\nrename from old.rs\nrename to new.rs\n\
diff --git a/pic.png b/pic.png\nnew file mode 100644\nindex 000..111\nBinary files /dev/null and b/pic.png differ\n\
diff --git \"a/q\\\"\\303\\251.txt\" \"b/q\\\"\\303\\251.txt\"\nold mode 100644\nnew mode 100755\n";

    #[test]
    fn a_diff_is_cut_into_its_files() {
        let d = parse(TWO, Side::Unstaged);
        let names: Vec<_> = d.iter().map(|f| (f.path.to_str().unwrap(), f.what)).collect();
        assert_eq!(
            names,
            [("a b.txt", "modified"), ("new.rs", "renamed"), ("pic.png", "new file"), ("q\"é.txt", "mode")]
        );
        assert_eq!((d[0].added, d[0].removed, d[0].hunks.len()), (1, 1, 1));
        assert_eq!(d[1].from.as_deref(), Some(std::path::Path::new("old.rs")));
        assert!(d[2].binary);
        assert_eq!(d[0].patch(0).unwrap(), &TWO[..TWO.find("diff --git a/old").unwrap()]);
    }

    #[test]
    fn a_conflict_has_a_mark_for_either_side_and_either_makes_a_line_new() {
        assert_eq!((marks("@@ -1,2 +1,2 @@ fn x\n"), marks("@@@ -1,2 -1,2 +1,3 @@@"), marks("")), (1, 2, 1));
        let of = |line| mark(line, 2).map(char::from);
        assert_eq!([of("++<<<<<<< HEAD"), of(" +ours"), of("+ theirs"), of(" -old"), of("  +same"), of("")], [Some('+'), Some('+'), Some('+'), Some('-'), None, None]);
        assert_eq!(mark(" +x", 1), None, "one mark, and the plus is the line's own");
    }

    #[test]
    fn the_word_that_changed_is_found_whole() {
        let lines = ["-let count = old_name(x);", "+let count = new_name(x);", " same", "-gone", "+one", "+two"];
        let words = refine(&lines);
        let of = |i: usize| words[i].map(|(a, b)| &lines[i][a..b]);
        assert_eq!((of(0), of(1)), (Some("old_name"), Some("new_name")));
        assert_eq!(words[2..], [None, None, None, None], "one line replaced by two is not an edit");
    }

    #[test]
    fn two_lines_with_nothing_in_common_are_not_an_edit_of_each_other() {
        assert_eq!(refine(&["-alpha beta gamma", "+one two three four"]), [None, None]);
    }
}
