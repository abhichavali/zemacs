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

use crate::page::{CellEdit, PageCell, PageRow, RowLook, Shape};
use crate::{HlKind, OverlayEdit};

/// Three strengths of the text's own colour and no more: a name is at full strength,
/// what says something about it is at the first of these, what is there to be looked
/// up is at the second.
const QUIET: u8 = 62;
const FAINT: u8 = 42;

/// Three sizes, in percent of `ui-size`; 0 is the coding font on its grid.
const TITLE: u16 = 120;
const TEXT: u16 = 100;
const SMALL: u16 = 88;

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
    /// What there is to read: a subject, a task.
    Text,
    /// A paragraph of it, and the same where its columns matter.
    Prose,
    Written,
    /// What is said about a name, beside it.
    Quiet,
    /// The directory in front of a name, and whatever else only places it.
    Place,
    /// The three again, smaller than what they are beside.
    Small,
    Note,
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
    /// The name of a branch, a tag, a remote.
    Ref,
    /// What state a thing is in: modified, pick, running.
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
    pub dim: u8,
    pub shape: Shape,
    pub bold: bool,
    /// The colour of its text, when the page gives it none.
    pub face: Option<HlKind>,
}

impl CellRole {
    /// Every role, by the name a page drawn from Lisp has for it.
    pub const ALL: [(&'static str, CellRole); 24] = [
        ("title", CellRole::Title),
        ("heading", CellRole::Heading),
        ("name", CellRole::Name),
        ("text", CellRole::Text),
        ("prose", CellRole::Prose),
        ("written", CellRole::Written),
        ("quiet", CellRole::Quiet),
        ("place", CellRole::Place),
        ("small", CellRole::Small),
        ("note", CellRole::Note),
        ("faint", CellRole::Faint),
        ("label", CellRole::Label),
        ("hash", CellRole::Hash),
        ("author", CellRole::Author),
        ("when", CellRole::When),
        ("key", CellRole::Key),
        ("button", CellRole::Button),
        ("count", CellRole::Count),
        ("ref", CellRole::Ref),
        ("mark", CellRole::Mark),
        ("stat", CellRole::Stat),
        ("fold", CellRole::Fold),
        ("icon", CellRole::Icon),
        ("graph", CellRole::Graph),
    ];

    pub fn from_name(name: &str) -> Option<CellRole> {
        Self::ALL.iter().find(|r| r.0.eq_ignore_ascii_case(name)).map(|r| r.1)
    }

    pub const fn style(self) -> CellStyle {
        const PLAIN: CellStyle = CellStyle { ui: TEXT, dim: 0, shape: Shape::None, bold: false, face: None };
        const LITTLE: CellStyle = CellStyle { ui: SMALL, ..PLAIN };
        match self {
            CellRole::Title => CellStyle { ui: TITLE, bold: true, ..PLAIN },
            CellRole::Heading | CellRole::Name => CellStyle { bold: true, ..PLAIN },
            CellRole::Text => PLAIN,
            CellRole::Prose => CellStyle { dim: 80, ..PLAIN },
            CellRole::Written => CellStyle { ui: 0, dim: 80, ..PLAIN },
            CellRole::Quiet => CellStyle { dim: QUIET, ..PLAIN },
            CellRole::Place => CellStyle { dim: FAINT, ..PLAIN },
            CellRole::Small | CellRole::Stat => LITTLE,
            CellRole::Note | CellRole::Author => CellStyle { dim: QUIET, ..LITTLE },
            CellRole::Faint | CellRole::Label | CellRole::Hash | CellRole::When | CellRole::Fold => {
                CellStyle { dim: FAINT, ..LITTLE }
            }
            CellRole::Key => CellStyle { shape: Shape::Key, ..LITTLE },
            CellRole::Button => CellStyle { shape: Shape::Button, dim: QUIET, ..LITTLE },
            CellRole::Count => CellStyle { shape: Shape::Chip, dim: QUIET, ..LITTLE },
            CellRole::Ref => CellStyle { shape: Shape::Chip, ..LITTLE },
            CellRole::Mark => CellStyle { shape: Shape::Chip, bold: true, ..LITTLE },
            // Of an icon the size is the share of its cells that it fills.
            CellRole::Icon => CellStyle { ui: 76, dim: QUIET, ..PLAIN },
            CellRole::Graph => CellStyle { ui: 0, shape: Shape::Graph, ..PLAIN },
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
            (s.dim > 0).then_some(CellEdit::Dim(s.dim)),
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
    /// The first line of a card, and of a part of one.
    Head,
    Part,
    /// A line in the coding font, as high as in any text, that goes on under itself.
    Code,
    /// A line of what somebody wrote or git says, and an empty one of it.
    Prose,
    Blank,
    /// The same where it is being written: the line that is the subject, the rest.
    Subject,
    Body,
    /// Where what is written ends, and what is said about it begins.
    Remark,
    /// A row of keys and buttons, a gap, a card that says one thing about the page,
    /// what a graph draws between two rows. The cursor goes past these.
    Actions,
    Gap,
    Notice,
    Trail,
}

impl RowRole {
    /// Every role, by the name a page drawn from Lisp has for it.
    pub const ALL: [(&'static str, RowRole); 16] = [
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
        ("body", RowRole::Body),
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
        let row = |tall| RowLook { tall, above: 0, below: 0, head: false, rule: false, wrap: false, skip: false, ..self };
        match role {
            RowRole::Title => RowLook { above: AIR, ..row(150) },
            RowRole::Heading => row(140),
            RowRole::Item => row(125),
            RowRole::Field => row(115),
            RowRole::Head => RowLook { head: true, ..row(160) },
            RowRole::Part => RowLook { rule: true, ..row(130) },
            RowRole::Code => RowLook { wrap: true, ..row(100) },
            RowRole::Prose => row(105),
            RowRole::Blank => row(55),
            RowRole::Subject => RowLook { wrap: true, ..row(140) },
            RowRole::Body => RowLook { wrap: true, ..row(105) },
            RowRole::Remark => RowLook { above: 2 * AIR, rule: true, ..row(115) },
            RowRole::Actions => RowLook { above: 20, skip: true, ..row(170) },
            RowRole::Gap => RowLook { skip: true, ..row(70) },
            RowRole::Notice => RowLook { skip: true, ..row(200) },
            RowRole::Trail => RowLook { skip: true, ..row(55) },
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
