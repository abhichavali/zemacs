//! What dired knows about the directory on screen, parked where Lisp can read it.
//!
//! The app reads the disk (or the far end of an ssh connection), holds the marks
//! and runs the operations; `runtime/modes/dired.lisp` decides what a line looks
//! like. This is the one thing they share. It goes one way: the app fills it in
//! and asks for a drawing, Lisp reads it with `(%query "dired-listing")` and draws
//! a page whose rows are keyed by [`FileRow::id`], and the app reads the keys
//! back to know what the cursor is on. So a config may draw a listing in any
//! shape it likes, and `D` still cannot delete a file it is not pointing at.

use super::*;
use crate::query::{list, string};

/// The live listing. One, as dired has one state; [`Listing::buffer`] says which
/// buffer it belongs to.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub buffer: BufferId,
    /// Moved whenever anything below did, so a drawing queued behind another
    /// can see that it has nothing to add.
    pub version: u64,
    pub dir: String,
    /// On another machine, so nothing in Lisp may go and look at it.
    pub remote: bool,
    /// Dotfiles are being shown.
    pub hidden: bool,
    /// How many dotfiles are not.
    pub concealed: usize,
    /// Where the next drawing puts the cursor. On the first file when the
    /// directory has just been opened, whichever one the drawing puts there.
    pub cursor: PageCursor,
    /// The page has been drawn since this was parked, so another listing may be
    /// parked in its place without this one being lost.
    pub drawn: bool,
    /// The branch checked out here, when git knows this directory.
    pub branch: Option<String>,
    /// Every file, in name order within its directory, a directory that has been
    /// opened in place followed by what is in it.
    pub files: Vec<FileRow>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileRow {
    /// Dired's number for the path. Never given to another one, so a page drawn
    /// from an older listing can name a file that has gone and never a wrong one.
    /// Negative for `..` and `.`, which are ways to go and not files.
    pub id: i64,
    /// The id of the directory this was opened in place under; 0 at the top.
    pub parent: i64,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub target: Option<String>,
    pub len: u64,
    /// Seconds since 1970, as the disk has it.
    pub modified: Option<i64>,
    pub mode: u32,
    pub mark: Option<char>,
    /// Git's letter: `M`, `A`, `D`, `R`, `U`, `?`, or `!` for ignored. On a
    /// directory, that something under it has changed.
    pub git: Option<char>,
    /// A directory whose files are listed below it.
    pub open: bool,
}

/// Seconds between the epoch of `get-universal-time`, 1900, and that of 1970.
const LISP_EPOCH: i64 = 2_208_988_800;

impl Listing {
    /// `(BUFFER VERSION DIR REMOTE HIDDEN CONCEALED CURSOR BRANCH)`,
    /// CURSOR being `%draw-page`'s: NIL to keep it, T for the first file, or a key.
    pub(crate) fn state_form(&self) -> String {
        if self.buffer == 0 {
            return "nil".into();
        }
        let flag = |b: bool| if b { "t" } else { "nil" };
        format!(
            "({} {} {} {} {} {} {} {})",
            self.buffer,
            self.version,
            string(&self.dir),
            flag(self.remote),
            flag(self.hidden),
            self.concealed,
            match self.cursor {
                PageCursor::Keep => "nil".into(),
                PageCursor::First => "t".into(),
                PageCursor::On(key) => key.to_string(),
            },
            self.branch.as_deref().map_or("nil".into(), string),
        )
    }

    /// `(STATE FILE…)`. In one answer, so that a page is never one listing's
    /// header over another's files.
    pub(crate) fn form(&self) -> String {
        list(std::iter::once(self.state_form()).chain(self.files.iter().map(Self::file_form)))
    }

    /// One file, in the order `runtime/modes/dired.lisp` names the
    /// places of: `(ID PARENT NAME PATH DIR LINK SIZE TIME MODE MARK GIT OPEN)`.
    fn file_form(f: &FileRow) -> String {
        let flag = |b: bool| if b { "t" } else { "nil" };
        let letter = |c: Option<char>| c.map_or("nil".into(), |c| string(&c.to_string()));
        // `t` for a link whose target nobody could read: it is still one.
        let link = match (&f.target, f.is_symlink) {
            (Some(target), _) => string(target),
            (None, linked) => flag(linked).into(),
        };
        format!(
            "({} {} {} {} {} {link} {} {} {} {} {} {})",
            f.id,
            f.parent,
            string(&f.name),
            string(&f.path),
            flag(f.is_dir),
            f.len,
            f.modified.map_or("nil".into(), |t| (t + LISP_EPOCH).to_string()),
            f.mode,
            letter(f.mark),
            letter(f.git),
            flag(f.open),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_is_printed_the_way_dired_lisp_reads_it() {
        let listing = Listing {
            buffer: 3,
            version: 9,
            dir: "/tmp/a \"b\"".into(),
            branch: Some("main".into()),
            concealed: 2,
            files: vec![
                FileRow {
                    id: 1,
                    name: "src".into(),
                    path: "/tmp/src".into(),
                    is_dir: true,
                    modified: Some(0),
                    mode: 0o755,
                    open: true,
                    ..Default::default()
                },
                FileRow {
                    id: 2,
                    parent: 1,
                    name: "now".into(),
                    path: "/tmp/src/now".into(),
                    is_symlink: true,
                    len: 11,
                    mark: Some('*'),
                    git: Some('M'),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(listing.state_form(), r#"(3 9 "/tmp/a \"b\"" nil nil 2 nil "main")"#);
        assert_eq!(
            listing.form(),
            "((3 9 \"/tmp/a \\\"b\\\"\" nil nil 2 nil \"main\") \
             (1 0 \"src\" \"/tmp/src\" t nil 0 2208988800 493 nil nil t) \
             (2 1 \"now\" \"/tmp/src/now\" nil t 11 nil 0 \"*\" \"M\" nil))"
        );
        assert_eq!(Listing::default().form(), "(nil)");
    }
}
