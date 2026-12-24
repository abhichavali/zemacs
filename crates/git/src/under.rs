//! What git says about the files under one directory: a letter each, for a
//! listing to put beside their names.
//!
//! Not [`crate::status`], which reads a whole repository five ways for a status
//! buffer. This is one `git status` of one directory, with what is ignored in it
//! as well, since a listing shows those files and wants to say so quietly.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::{git, to_path};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Under {
    /// The branch, or `None` when nothing is checked out by name.
    pub branch: Option<String>,
    /// The letter of each path git named, joined onto the directory asked about
    /// in the spelling it was asked in.
    own: HashMap<PathBuf, char>,
    /// The letter of each directory that is not itself new or ignored and has
    /// something changed in it.
    inside: HashMap<PathBuf, char>,
}

impl Under {
    /// `M` changed, `A` added, `D` deleted, `R` renamed, `U` in conflict, `?`
    /// new to git, `!` ignored; `None` for a file git has and has as it is. A
    /// directory answers for what is in it: `U`, or `M`, or `?`.
    pub fn letter(&self, path: &Path) -> Option<char> {
        let of = |p: &Path| self.own.get(p).copied();
        of(path)
            // Git names a directory that is wholly new or wholly ignored and
            // says nothing of the files in it.
            .or_else(|| path.ancestors().skip(1).find_map(of).filter(|c| matches!(c, '?' | '!')))
            .or_else(|| self.inside.get(path).copied())
    }
}

/// Ask git about `dir`. `None` when it is in no repository.
///
/// Slow the way a status is, so not on a thread anyone is waiting for.
pub fn under(dir: &Path) -> Option<Under> {
    // Where this directory is in its repository, `src/` or nothing. Porcelain
    // names are from the top, and joining them onto the top git reports would
    // spell `/tmp/x` as `/private/tmp/x`, which matches nothing in the listing.
    let mut prefix = git(dir, ["rev-parse", "--show-prefix"]).ok()?;
    while matches!(prefix.last(), Some(b'\n' | b'\r')) {
        prefix.pop();
    }
    let args = ["status", "--porcelain=v1", "--branch", "--untracked-files=normal", "--ignored=matching", "-z", "--", "."];
    Some(parse(dir, &prefix, &git(dir, args).ok()?))
}

fn parse(dir: &Path, prefix: &[u8], out: &[u8]) -> Under {
    let mut said = Under::default();
    let mut records = out.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let Some((code, path)) = record.split_at_checked(3) else { continue };
        if code == b"## " {
            said.branch = branch(&String::from_utf8_lossy(path));
            continue;
        }
        if matches!(code[0], b'R' | b'C') {
            records.next(); // the name it had, which is not here any more
        }
        let letter = match (code[0], code[1]) {
            (b'?', _) => '?',
            (b'!', _) => '!',
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => 'U',
            (staged, b' ') => staged as char,
            (_, changed) => changed as char,
        };
        // The whole of `dir` new or ignored comes back as `dir` itself, or as
        // the directory over it that is.
        let path = path.strip_prefix(prefix).map_or(dir.to_path_buf(), |rest| dir.join(to_path(rest)));
        if letter != '!' {
            for over in path.ancestors().skip(1).take_while(|over| *over != dir && over.starts_with(dir)) {
                let was = said.inside.entry(over.to_path_buf()).or_insert('?');
                *was = match (*was, letter) {
                    ('U', _) | (_, 'U') => 'U',
                    ('?', '?') => '?',
                    _ => 'M',
                };
            }
        }
        said.own.insert(path, letter);
    }
    said
}

/// `main...origin/main [ahead 1]`, `No commits yet on main`, `HEAD (no branch)`.
fn branch(line: &str) -> Option<String> {
    let line = line.strip_prefix("No commits yet on ").unwrap_or(line);
    let name = line.split("...").next()?.split(' ').next()?;
    (!line.starts_with("HEAD (")).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_is_a_letter_for_each_file_and_for_what_holds_it() {
        let out = b"## main...origin/main [ahead 1]\0 M src/a.rs\0A  src/new.rs\0R  src/deep/to.rs\0src/from.rs\0\
                    UU src/both.rs\0?? src/fresh/\0?? src/other/x\0!! src/target/\0";
        let said = parse(Path::new("/r/src"), b"src/", out);
        let letter = |p: &str| said.letter(&Path::new("/r/src").join(p));
        assert_eq!(said.branch.as_deref(), Some("main"));
        assert_eq!((letter("a.rs"), letter("new.rs"), letter("both.rs")), (Some('M'), Some('A'), Some('U')));
        assert_eq!((letter("deep/to.rs"), letter("deep")), (Some('R'), Some('M')));
        assert_eq!(letter("from.rs"), None, "the name a file had is not a file");
        // Wholly new, and so is everything in it; the same for ignored.
        assert_eq!((letter("fresh"), letter("fresh/in/it.rs")), (Some('?'), Some('?')));
        assert_eq!((letter("target"), letter("target/debug")), (Some('!'), Some('!')));
        // Holding something new does not make its neighbours new.
        assert_eq!((letter("other"), letter("other/x"), letter("other/y")), (Some('?'), Some('?'), None));
        assert_eq!(letter("clean.rs"), None);
    }

    #[test]
    fn inside_an_ignored_directory_everything_is_ignored() {
        let said = parse(Path::new("/r/target/debug"), b"target/debug/", b"## main\0!! target/\0");
        assert_eq!(said.letter(Path::new("/r/target/debug/zemacs")), Some('!'));
    }

    #[test]
    fn a_branch_is_named_only_when_there_is_one() {
        assert_eq!(branch("No commits yet on trunk").as_deref(), Some("trunk"));
        assert_eq!(branch("wip/dired").as_deref(), Some("wip/dired"));
        assert_eq!(branch("HEAD (no branch)"), None);
    }
}
