//! Which git commands lose work, read off the command itself.
//!
//! Every command magit runs, from a key, from Lisp or typed at `Q`, passes
//! [`question`] on its way out. It looks at the arguments and not at who is
//! asking, so a command written next year in somebody's config is covered by the
//! rule that covers the shipped ones.
//!
//! Deliberately *not* everything git can undo. A dropped commit is in the
//! reflog, a stash can be popped, and the remote checks a push by itself; asking
//! about those is how a question becomes something you answer without reading,
//! and that would cost the ones below all their worth.

use std::path::Path;

/// What to ask before running `git ARGV` in `repo`, or `None` to run it.
pub fn question(repo: &Path, argv: &[String]) -> Option<String> {
    let mut rest = argv;
    let mut renamed = false;
    // `git -c key=value -C dir --no-pager VERB …`
    let verb = loop {
        match rest {
            [flag, value, tail @ ..] if flag == "-c" || flag == "-C" => {
                renamed |= value.starts_with("alias.");
                rest = tail;
            }
            // These take the next word too. Read as the verb it would be a command
            // nobody knows, and the `reset --hard` after it would run unasked.
            [flag, _, tail @ ..]
                if matches!(flag.as_str(), "--git-dir" | "--work-tree" | "--namespace" | "--super-prefix" | "--config-env" | "--attr-source") =>
            {
                rest = tail
            }
            [flag, tail @ ..] if flag.starts_with('-') => rest = tail,
            [verb, tail @ ..] => {
                rest = tail;
                break verb.as_str();
            }
            [] => return None,
        }
    };
    if renamed {
        return Some(format!("Run git {}?", argv.join(" ")));
    }
    if !KNOWN.contains(&verb) {
        // An alias is whatever the user's config says, so it is read there.
        let out = crate::git(repo, ["config", "--get", &format!("alias.{verb}")]).ok()?;
        let alias = String::from_utf8_lossy(&out).trim().to_string();
        if alias.starts_with('!') {
            return Some(format!("Run the shell command {:?}?", &alias[1..]));
        }
        let mut whole: Vec<String> = alias.split_whitespace().map(str::to_string).collect();
        // One that names itself, or another that names it back, would go round.
        if whole.first().is_none_or(|w| !KNOWN.contains(&w.as_str())) {
            return (!alias.is_empty()).then(|| format!("Run git {verb}, which is {alias:?}?"));
        }
        whole.extend(rest.iter().cloned());
        return question(repo, &whole);
    }
    destructive(repo, verb, rest)
}

/// The commands judged below, or known to need no judging. Not a list of
/// everything git has: a word missing here costs one look at the config.
const KNOWN: &[&str] = &[
    "add", "am", "apply", "bisect", "blame", "branch", "checkout", "checkout-index", "cherry", "cherry-pick", "clean", "clone",
    "commit", "config", "describe", "diff", "fetch", "filter-branch", "for-each-ref", "format-patch", "gc", "init", "log",
    "ls-files", "merge", "mv", "notes", "prune", "pull", "push", "read-tree", "rebase", "reflog", "remote", "reset", "restore",
    "rev-list", "rev-parse", "revert", "rm", "show", "stash", "status", "submodule", "subtree", "switch", "tag", "update-index",
    "update-ref", "worktree",
];

fn destructive(repo: &Path, verb: &str, args: &[String]) -> Option<String> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let (flags, paths) = (&args[..end], args.get(end + 1..).unwrap_or(&[]));
    // A long option, spelled out or cut short as git allows, with or without a
    // value; and a letter, alone or in a bunch like `-fd`.
    let long = |name: &str, least: usize| {
        flags.iter().any(|a| {
            let a = a.split('=').next().unwrap_or(a);
            a.starts_with("--") && a.len() >= least + 2 && format!("--{name}").starts_with(a)
        })
    };
    let letter = |c: char| flags.iter().any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(c));
    let words: Vec<&str> = flags.iter().filter(|a| !a.starts_with('-')).map(String::as_str).collect();
    let word = |i: usize| words.get(i).copied().unwrap_or("");
    let listed = |names: &[&str]| match names {
        [] => String::new(),
        [one] => format!(" {one}"),
        many => format!(" {} and {} more", many[0], many.len() - 1),
    };
    let named: Vec<&str> = paths.iter().map(String::as_str).collect();
    let ask = |s: String| Some(s);
    match verb {
        "reset" if long("hard", 1) => {
            let to = if words.is_empty() { "HEAD" } else { word(0) };
            ask(format!("Reset --hard to {to}, discarding all uncommitted changes?"))
        }
        // Keeps what is not staged, and only that.
        "reset" if long("merge", 1) => ask("Reset --merge, discarding what is staged?".into()),
        "push" => {
            let gone = words.iter().skip(1).find(|w| w.starts_with(':')).map(|w| &w[1..]);
            if long("delete", 1) || letter('d') {
                ask(format!("Delete{} on {}?", listed(&words[words.len().min(1)..]), word(0)))
            } else if let Some(gone) = gone {
                ask(format!("Delete {gone} on {}?", word(0)))
            } else if long("mirror", 1) || long("prune", 3) {
                ask(format!("Make {} a mirror, deleting what is only there?", word(0)))
            } else if flags.iter().any(|a| a.starts_with("--force")) || letter('f') || words.iter().skip(1).any(|w| w.starts_with('+')) {
                ask(format!("Force-push, overwriting the branch on {}?", if words.is_empty() { "the remote" } else { word(0) }))
            } else {
                None
            }
        }
        "branch" if letter('D') || ((letter('d') || long("delete", 1)) && (letter('f') || long("force", 1))) => {
            ask(format!("Delete the branch{} even if it is not merged?", listed(&words)))
        }
        "branch" if letter('f') || long("force", 1) || letter('M') => {
            ask(format!("Move the branch {}, whatever it points at now?", word(0)))
        }
        "stash" if word(0) == "drop" => {
            ask(format!("Drop {} for good?", if word(1).is_empty() { "the newest stash" } else { word(1) }))
        }
        "stash" if word(0) == "clear" => ask("Drop every stash for good?".into()),
        // Without `-f` git refuses, unless `clean.requireForce` is off.
        "clean" if !(letter('n') || long("dry-run", 1)) => {
            ask(format!("Delete the untracked files{}? There is no copy of them.", listed(&named)))
        }
        "checkout" | "switch" if letter('f') || long("force", 1) || long("discard-changes", 2) => {
            ask(format!("Switch to {}, discarding all uncommitted changes?", word(0)))
        }
        "checkout" if letter('B') => ask(format!("Move the branch {}, whatever it points at now?", word(0))),
        "switch" if letter('C') || long("force-create", 6) => ask(format!("Move the branch {}, whatever it points at now?", word(0))),
        "checkout" => {
            // A path need not come after `--`: `git checkout main.rs` puts the
            // file back too, when nothing else is called that. Nor need it be a
            // file: no branch can have `*`, `?`, `[` or `:` in its name, so a
            // word with one is a pattern of paths.
            let bare = words.iter().filter(|w| **w == "." || w.contains(['*', '?', '[', ':']) || repo.join(w).exists());
            let all: Vec<&str> = bare.copied().chain(named.iter().copied()).collect();
            let side = if long("ours", 2) { "Take our side of" } else if long("theirs", 2) { "Take their side of" } else { "Discard the uncommitted changes to" };
            if long("pathspec-from-file", 1) {
                return ask(format!("{side} every file in that list?"));
            }
            (!all.is_empty()).then(|| format!("{side}{}?", listed(&all)))
        }
        "restore" if !(long("staged", 3) || letter('S')) || long("worktree", 1) || letter('W') => {
            let all: Vec<&str> = words.iter().copied().chain(named.iter().copied()).collect();
            ask(format!("Discard the uncommitted changes to{}?", listed(&all)))
        }
        "rebase" | "merge" | "cherry-pick" | "revert" | "am" if long("abort", 1) => {
            ask(format!("Abort the {verb} and throw away its work?"))
        }
        "merge" if word(0) == "--abort" => None,
        "tag" if letter('d') || long("delete", 1) => ask(format!("Delete the tag{}?", listed(&words))),
        "tag" if letter('f') || long("force", 1) => ask(format!("Move the tag {}, whatever it points at now?", word(0))),
        "worktree" if word(0) == "remove" => {
            ask(format!("Remove the working tree {}{}?", word(1), if long("force", 1) || letter('f') { " and its uncommitted changes" } else { "" }))
        }
        "remote" if matches!(word(0), "remove" | "rm") => ask(format!("Remove the remote {} and its branches here?", word(1))),
        "submodule" if word(0) == "deinit" => ask(format!("Empty the submodule{}?", listed(&[&words[1..], &named[..]].concat()))),
        "submodule" if word(0) == "update" && (letter('f') || long("force", 1)) => {
            ask(format!("Discard the uncommitted changes in the submodule{}?", listed(&[&words[1..], &named[..]].concat())))
        }
        "rm" if !long("cached", 1) => ask(format!("Delete{} from the working tree?", listed(&[&words[..], &named[..]].concat()))),
        "reflog" if matches!(word(0), "expire" | "delete") => ask("Forget those reflog entries, and what only they lead back to?".into()),
        "update-ref" if letter('d') || long("delete", 1) => ask(format!("Delete {}?", word(0))),
        "notes" if matches!(word(0), "remove" | "prune") => ask("Remove those notes?".into()),
        "gc" | "prune" if verb == "prune" || long("prune", 1) => ask("Delete every object nothing leads to?".into()),
        "filter-branch" => ask("Rewrite the history of those branches?".into()),
        "read-tree" if letter('u') || long("reset", 1) => ask("Overwrite the working tree?".into()),
        "checkout-index" if letter('f') || long("force", 1) => ask("Overwrite the working tree from the index?".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &str) -> Option<String> {
        let argv: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        question(Path::new("/nowhere"), &argv)
    }

    #[test]
    fn everything_that_can_lose_work_is_asked_about() {
        for line in [
            "reset --hard HEAD~3", "reset --har x", "-c core.pager=cat reset --hard", "branch -D topic", "branch -d -f topic",
            "branch --delete --force topic", "branch -f main HEAD~2", "push --force", "push -f origin main", "push --force-with-lease origin main",
            "push origin +main", "push origin :topic", "push --delete origin v1", "push -d origin topic", "push --mirror backup",
            "stash drop stash@{1}", "stash drop", "stash clear", "clean -fd", "clean --force -- x", "checkout -- a.rs", "checkout .",
            "checkout -f main", "checkout HEAD~1 -- a.rs", "checkout --ours -- a.rs", "checkout -B main", "restore a.rs", "restore --staged --worktree a.rs",
            "switch --discard-changes main", "rebase --abort", "merge --abort", "cherry-pick --abort", "revert --abort", "am --abort",
            "tag -d v1", "worktree remove --force ../x", "remote remove origin", "rm a.rs", "rm -f a.rs", "reflog expire --all",
            "-c alias.x=reset x", "checkout *.rs", "checkout :/", "checkout --pathspec-from-file=list", "reset --merge", "reset --h",
            "--git-dir .git --work-tree . reset --hard", "-c clean.requireForce=false clean", "submodule update --init --force",
        ] {
            assert!(asked(line).is_some(), "git {line} ran without asking");
        }
    }

    #[test]
    fn what_git_can_undo_is_not() {
        for line in [
            "reset HEAD~1", "reset --soft x", "reset --keep main", "branch topic", "branch -d topic", "branch -m new", "push", "push -u origin main",
            "push --dry-run origin", "stash push -m f", "stash pop", "clean -n", "checkout main", "checkout -b topic", "checkout --track origin/x",
            "restore --staged a.rs", "switch main", "rebase --continue", "rebase --skip", "rebase -i HEAD~3", "merge topic", "commit --amend",
            "tag v1", "worktree add ../x", "remote add o url", "rm --cached a.rs", "fetch --all", "pull --rebase", "bisect reset", "submodule update --init", "clean --dry-run", "--git-dir .git status", "",
        ] {
            assert_eq!(asked(line), None, "git {line}");
        }
    }

    #[test]
    fn the_question_names_what_would_go() {
        assert_eq!(asked("branch -D topic").unwrap(), "Delete the branch topic even if it is not merged?");
        assert_eq!(asked("push origin :topic").unwrap(), "Delete topic on origin?");
        assert_eq!(asked("checkout -- a b c").unwrap(), "Discard the uncommitted changes to a and 2 more?");
    }
}
