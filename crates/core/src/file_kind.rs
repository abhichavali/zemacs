//! What a file's name says about it: the icon and the colour it is listed with.
//!
//! The table is Lisp's (`add-dired-type` in `runtime/modes/dired.lisp`), where a
//! config adds to it, and dired draws from it there. This is a copy, pushed here a
//! type at a time as it is written, for the lists that Rust draws: the file and
//! buffer pickers mark their rows with the same shapes, and could not ask the image
//! about each one on the way to the screen.

use std::collections::HashMap;
use std::sync::Arc;

use crate::HlKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileKind {
    /// The icon's own file, an SVG.
    pub icon: Arc<str>,
    pub face: HlKind,
}

/// Kinds by a whole name or an ending from a dot on, in small letters; `/` is a
/// directory, and the empty name is whatever nobody has said anything about.
#[derive(Debug, Default)]
pub struct FileKinds(HashMap<String, FileKind>);

impl FileKinds {
    pub fn set(&mut self, name: &str, kind: FileKind) {
        self.0.insert(name.to_lowercase(), kind);
    }

    /// The kind of the file called `name`, with or without the directories in front
    /// of it. The whole name first and then its longest ending, as `dired-type`
    /// has it; one that ends in a slash is a directory. `None` only while nothing
    /// has been said at all, which is how a list knows to leave no room for icons.
    pub fn of(&self, name: &str) -> Option<&FileKind> {
        let other = self.0.get("");
        if name.ends_with('/') {
            return self.0.get("/").or(other);
        }
        let name = name.rsplit('/').next().unwrap_or(name).to_lowercase();
        let endings = name.match_indices('.').map(|(i, _)| &name[i..]);
        std::iter::once(name.as_str()).filter(|n| !n.is_empty()).chain(endings).find_map(|n| self.0.get(n)).or(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_name_wins_then_the_longest_ending_then_whatever_is_left() {
        let mut kinds = FileKinds::default();
        assert_eq!(kinds.of("a.rs"), None, "nothing said, so nothing to draw");
        let kind = |icon: &str| FileKind { icon: icon.into(), face: HlKind::Default };
        for (name, icon) in
            [("", "file"), ("/", "folder"), (".gz", "archive"), (".tar.gz", "tar"), ("Cargo.toml", "package"), (".toml", "config")]
        {
            kinds.set(name, kind(icon));
        }
        let icon = |name| &*kinds.of(name).unwrap().icon;
        assert_eq!(icon("src/a.tar.gz"), "tar");
        assert_eq!(icon("b.gz"), "archive");
        assert_eq!(icon("/x/cargo.toml"), "package", "case does not matter");
        assert_eq!(icon("y.toml"), "config");
        assert_eq!(icon("crates/"), "folder");
        assert_eq!(icon("nothing"), "file");
    }
}
