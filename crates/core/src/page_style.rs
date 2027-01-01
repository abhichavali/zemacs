//! What each kind of thing on a page looks like: the one table of it.
//!
//! Whoever writes a page says what a row and a cell *are*, as a mode says a word is a
//! comment and not that it is grey: this is a heading, this is a hash, this is when.
//! How one of those is set is said here and nowhere else, for magit's pages and for
//! every page drawn from Lisp, where the same names follow `:as`. So the pages are of
//! one piece, and another look is another column of this file and no page's business.
//!
//! What a page does say for itself is where a cell goes (`wide`, `right`, `cut`), what
//! a click does, and the face of a colour that means something, such as a branch's.
//! The strengths and shapes of what is drawn *behind* them are at the top of
//! `crates/render/src/page.rs`.

use crate::page::{CellEdit, Ink, PageCell, PageRow, RowLook, Shape};
use crate::{HlKind, OverlayEdit};

/// Air before the first line of a page and round each card, in percent of a line.
const AIR: u16 = 30;

/// What a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellRole {
    /// What the page is of; what a section, or a part of a page, is called.
    Title,
    Heading,
    /// The name of a thing: a file, a command.
    Name,
    /// What there is to read: a subject, a task, a paragraph.
    Text,
    /// What is said about a name, beside it; the directory it is in.
    Quiet,
    /// What is only there to be looked up.
    Faint,
    /// The name in a name and a value.
    Label,
    Hash,
    Author,
    /// A date, an age.
    When,
    /// A key that can be pressed, a word that can be clicked.
    Key,
    Button,
    /// How many there are.
    Count,
    /// The name of a branch, a tag, a remote; and the one of them you are on, or
    /// whatever else there is only one of and has to be found at once.
    Ref,
    Current,
    /// What state a thing is in: modified, squash, running.
    Mark,
    /// How many lines came or went.
    Stat,
    /// The mark that says a thing is folded.
    Fold,
    Icon,
    /// A line of a graph.
    Graph,
}

/// How a cell is set.
#[derive(Clone, Copy, Default)]
pub struct CellStyle {
    /// As the fields of [`crate::CellLook`].
    pub ui: u16,
    pub ink: Ink,
    pub shape: Shape,
    pub bold: bool,
    /// The colour of its text, when the page gives it none.
    pub face: Option<HlKind>,
}

impl CellRole {
    /// Every role, by the name a page drawn from Lisp has for it.
    pub const ALL: [(&'static str, CellRole); 20] = [
        ("title", CellRole::Title),
        ("heading", CellRole::Heading),
        ("name", CellRole::Name),
        ("text", CellRole::Text),
        ("quiet", CellRole::Quiet),
        ("faint", CellRole::Faint),
        ("label", CellRole::Label),
        ("hash", CellRole::Hash),
        ("author", CellRole::Author),
        ("when", CellRole::When),
        ("key", CellRole::Key),
        ("button", CellRole::Button),
        ("count", CellRole::Count),
        ("ref", CellRole::Ref),
        ("current", CellRole::Current),
        ("mark", CellRole::Mark),
        ("stat", CellRole::Stat),
        ("fold", CellRole::Fold),
        ("icon", CellRole::Icon),
        ("graph", CellRole::Graph),
    ];

    pub fn from_name(name: &str) -> Option<CellRole> {
        Self::ALL.iter().find(|r| r.0.eq_ignore_ascii_case(name)).map(|r| r.1)
    }

    /// All of it in the coding font and on its grid, as an Emacs buffer is: what tells
    /// one thing from another is its colour and its weight.
    pub const fn style(self) -> CellStyle {
        const PLAIN: CellStyle = CellStyle { ui: 0, ink: Ink::Full, shape: Shape::None, bold: false, face: None };
        const BOLD: CellStyle = CellStyle { bold: true, ..PLAIN };
        const QUIET: CellStyle = CellStyle { ink: Ink::Quiet, ..PLAIN };
        const FAINT: CellStyle = CellStyle { ink: Ink::Faint, ..PLAIN };
        match self {
            CellRole::Title => BOLD,
            CellRole::Heading => CellStyle { face: Some(HlKind::Heading1), ..BOLD },
            CellRole::Name => BOLD,
            CellRole::Text | CellRole::Ref | CellRole::Mark | CellRole::Stat => PLAIN,
            CellRole::Quiet | CellRole::Label | CellRole::Author | CellRole::Count => QUIET,
            CellRole::Faint | CellRole::Hash | CellRole::When | CellRole::Fold => FAINT,
            CellRole::Key => CellStyle { face: Some(HlKind::Constant), ..BOLD },
            CellRole::Button => CellStyle { shape: Shape::Button, ..PLAIN },
            CellRole::Current => CellStyle { shape: Shape::Chip, face: Some(HlKind::Accent), ..BOLD },
            // Of an icon the size is the share of its cells that it fills.
            CellRole::Icon => CellStyle { ui: 80, ..QUIET },
            CellRole::Graph => CellStyle { shape: Shape::Graph, ..PLAIN },
        }
    }
}

impl PageCell {
    /// `text`, which is a `role`.
    pub fn of(role: CellRole, text: impl Into<String>) -> PageCell {
        PageCell::new(text).as_a(role)
    }

    /// Set the way a `role` is. What is said of the cell after this wins over it.
    pub fn as_a(mut self, role: CellRole) -> PageCell {
        let s = role.style();
        // What is not said is the default, and an edit for it would be an overlay
        // for a cell that needs none.
        let looks = [
            (s.ui > 0).then_some(CellEdit::Ui(s.ui)),
            (s.ink != Ink::Full).then_some(CellEdit::Ink(s.ink)),
            (s.shape != Shape::None).then_some(CellEdit::Shape(s.shape)),
        ];
        self.looks.extend(looks.into_iter().flatten().map(|e| OverlayEdit::Cell(0, e)));
        if s.bold {
            self.looks.push(OverlayEdit::Bold(0, Some(true)));
        }
        self.face = self.face.or(s.face);
        self
    }

    /// A column with room for `n` letters, set as this cell so far is. Not a number of
    /// columns, which would be right for one face and cut a hash short in another.
    pub fn letters(self, n: usize) -> PageCell {
        let ui = self.looks.iter().rev().find_map(|l| if let OverlayEdit::Cell(_, CellEdit::Ui(ui)) = l { Some(*ui) } else { None });
        self.wide(columns(n, ui.unwrap_or(0)))
    }
}

/// Columns of the page that `letters` of a cell take, as a row's width is counted: one
/// more on the grid, so that the next column is not against it. A letter of the
/// editor's own face at its full size is nine tenths of one, or a little less.
pub fn columns(letters: usize, ui: u16) -> usize {
    match usize::from(ui) {
        0 => letters + 1,
        ui => (letters * ui * 9).div_ceil(1000),
    }
}

/// What a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRole {
    /// What the page is of; the name of a section.
    Title,
    Heading,
    /// One of the things the page lists.
    Item,
    /// A name and a value, a line of a legend.
    Field,
    /// The first line of a card; the line over a part of something, such as a hunk.
    Head,
    Part,
    /// A line of code, which goes on under itself.
    Code,
    /// A line of what somebody wrote, and an empty one of it.
    Prose,
    Blank,
    /// The first line of it, which is what it is about.
    Subject,
    /// Where it ends, and what is said about it begins.
    Remark,
    /// A row of keys and buttons, a gap, a line that says one thing about the page,
    /// what a graph draws between two rows. The cursor goes past these.
    Actions,
    Gap,
    Notice,
    Trail,
}

impl RowRole {
    /// Every role, by the name a page drawn from Lisp has for it.
    pub const ALL: [(&'static str, RowRole); 15] = [
        ("title", RowRole::Title),
        ("heading", RowRole::Heading),
        ("item", RowRole::Item),
        ("field", RowRole::Field),
        ("head", RowRole::Head),
        ("part", RowRole::Part),
        ("code", RowRole::Code),
        ("prose", RowRole::Prose),
        ("blank", RowRole::Blank),
        ("subject", RowRole::Subject),
        ("remark", RowRole::Remark),
        ("actions", RowRole::Actions),
        ("gap", RowRole::Gap),
        ("notice", RowRole::Notice),
        ("trail", RowRole::Trail),
    ];

    pub fn from_name(name: &str) -> Option<RowRole> {
        Self::ALL.iter().find(|r| r.0.eq_ignore_ascii_case(name)).map(|r| r.1)
    }

    /// The row with nothing said but what it is.
    pub fn look(self) -> RowLook {
        RowLook::default().as_a(self)
    }
}

impl RowLook {
    /// Drawn the way a `role` is, and on the card, with the numbers and in the place
    /// that were said of it.
    pub fn as_a(self, role: RowRole) -> RowLook {
        let row = |tall| RowLook { tall, above: 0, below: 0, head: false, rule: false, wrap: false, skip: false, ground: None, ..self };
        // What is listed is a line high, as in any buffer, and the air is between the
        // parts of a page and not between its rows.
        match role {
            RowRole::Title => RowLook { above: AIR, below: AIR, ..row(120) },
            RowRole::Heading => row(120),
            RowRole::Item | RowRole::Field => row(100),
            RowRole::Head => RowLook { head: true, ..row(120) },
            RowRole::Part => RowLook { ground: Some(HlKind::DiffHunk), ..row(100) },
            RowRole::Code | RowRole::Prose => RowLook { wrap: true, ..row(100) },
            RowRole::Blank => row(70),
            RowRole::Subject => RowLook { wrap: true, ..row(120) },
            RowRole::Remark => RowLook { above: 3 * AIR, rule: true, ..row(100) },
            RowRole::Actions => RowLook { above: AIR, skip: true, ..row(120) },
            RowRole::Gap => RowLook { skip: true, ..row(70) },
            RowRole::Notice => RowLook { skip: true, ..row(120) },
            RowRole::Trail => RowLook { skip: true, ..row(60) },
        }
    }
}

/// Give a sheet the air that depends on what is next to what: before its first line,
/// and round every card. Said here and not by the pages because which line of a card
/// is its last is only known when they are all there.
pub(crate) fn settle(rows: &mut [PageRow]) {
    if rows.iter().all(|r| r.look == RowLook::default()) {
        return;
    }
    let card = |r: Option<&PageRow>| r.map_or(0, |r| r.look.card);
    for i in 0..rows.len() {
        let me = rows[i].look.card;
        if i == 0 || me != 0 && card(rows.get(i - 1)) != me {
            rows[i].look.above = rows[i].look.above.max(AIR);
        }
        if me != 0 && card(rows.get(i + 1)) != me {
            rows[i].look.below = rows[i].look.below.max(AIR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_has_one_name_and_is_found_by_it() {
        for (n, (name, role)) in CellRole::ALL.into_iter().enumerate() {
            assert_eq!((CellRole::from_name(name), role as usize), (Some(role), n), "{name}");
        }
        for (n, (name, role)) in RowRole::ALL.into_iter().enumerate() {
            assert_eq!((RowRole::from_name(name), role as usize), (Some(role), n), "{name}");
        }
        assert_eq!((CellRole::Graph as usize + 1, RowRole::Trail as usize + 1), (CellRole::ALL.len(), RowRole::ALL.len()));
    }

    #[test]
    fn a_column_has_room_for_its_letters_in_either_face() {
        let wide = |c: PageCell| c.looks.iter().find_map(|l| if let OverlayEdit::Cell(_, CellEdit::Wide(n)) = l { Some(*n) } else { None });
        let hash = "da2a7c1";
        assert_eq!(wide(PageCell::new(hash).letters(7)), Some(8), "on the grid all seven, and a blank");
        assert_eq!(wide(PageCell::new(hash).ui(88).letters(7)), Some(6));
        assert_eq!(wide(PageCell::new(hash).ui(88).ui(0).letters(7)), Some(8), "by what was said last");
    }

    #[test]
    fn a_row_keeps_its_card_and_its_numbers_whatever_it_is_called() {
        let of = RowLook { card: 3, part: 2, numbers: (4, 5), inset: 2, tall: 999, skip: true, ..Default::default() };
        let item = of.as_a(RowRole::Item);
        assert_eq!((item.card, item.part, item.numbers, item.inset), (3, 2, (4, 5), 2));
        assert_eq!((item.tall, item.skip), (RowRole::Item.look().tall, false));
    }

    #[test]
    fn a_card_has_air_round_it_and_a_page_of_text_has_none() {
        let on = |card| PageRow { look: RowLook { card, ..RowRole::Item.look() }, ..Default::default() };
        let mut rows = [on(0), on(1), on(1), on(2), on(0)];
        settle(&mut rows);
        assert_eq!(rows.each_ref().map(|r| (r.look.above, r.look.below)), [(AIR, 0), (AIR, 0), (0, AIR), (AIR, AIR), (0, 0)]);
        let mut text = [PageRow::default(), PageRow::default()];
        settle(&mut text);
        assert!(text.iter().all(|r| r.look == RowLook::default()));
    }
}
