//! The startup screen.
//!
//! Content is *data*, not layout: a banner, two lists of rows, and a footer. The
//! renderer decides where to put them, and Lisp decides what the second list is
//! — `init.lisp` can `clear-dashboard-items` and build its own from scratch.
//!
//! Recent files live in their own list precisely so that clearing works:
//! `clear-dashboard-items` is a config verb about *configured* items, and it
//! would be a nasty surprise if calling it silently cost you your history.
//!
//! # Why [`Row`] is an enum and not a string
//!
//! This used to hand the renderer `Vec<(String, bool)>` — a finished line and a
//! flag saying whether it was the selected one — and everything else was
//! recovered by looking at the characters. The key was baked into the label as
//! `[f]`, the marker was a `▸` glued to the front, and telling banner art from
//! prose was a *character-range test* on the line.
//!
//! That is the design that produces the screen it produced. A line that has
//! already been assembled can only be drawn in one colour and can only be
//! aligned by its own width, so the menu was centred row by row and came out
//! ragged down its left edge, with no way to tint a key differently from the
//! label it belongs to. Handing over the pieces instead costs one enum and buys
//! the whole layout: a block aligned as a block, a key in the accent colour, a
//! heading in bold, and a keybinding hint set flush right.

use crate::{HlKind, Key};

/// One selectable row. `action` is either a built-in verb (`quit`,
/// `find-file`, `scratch`, `config`, `open:<path>`) or the name of a Lisp
/// function, called as `(name)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: char,
    pub label: String,
    pub action: String,
    /// How to reach the same command once the dashboard is gone — `"SPC f f"`.
    /// Empty when there is no global binding, which is most recent files.
    ///
    /// A hint rather than a binding: nothing here *makes* the sequence work,
    /// and `init.lisp` fills these in from the leader table it built rather
    /// than from a second list of key names that could drift out of step.
    pub hint: String,
}

/// One character of a picture and where it goes: `(character, row, column)`. The
/// character is ASCII, with the number of its ink above the low seven bits.
pub type Cell = (u16, u16, u16);

/// Columns and rows of a picture that is not a full-screen scene. The size is
/// settled before a frame is drawn so that the menu is in its place at once
/// rather than being pushed down when the picture arrives.
pub const ART_SIZE: (usize, usize) = (56, 8);

/// The most characters a picture may hold over all of its frames. A full-screen
/// scene of a hundred frames comes to a third of this; past it the rest of the
/// frames are dropped and the loop is shorter, which is better than a theme that
/// quietly costs as much memory as a browser tab.
const MAX_CELLS: usize = 1_000_000;

/// The loaded theme's picture: ASCII frames that loop, and a colour per
/// character.
///
/// Lisp draws the frames (`runtime/theme-art.lisp`) and they stay here, so
/// playing them is an index going round and never a call into the image. They
/// arrive a few at a time, and only once somebody can see the dashboard: see
/// `App::play_art`, which asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Art {
    /// Each frame's characters, blanks left out, *sorted by character*. Every
    /// character has its own texture and its own colour, so drawing them in
    /// this order is a dozen batches for the GPU instead of one a character,
    /// and that is what makes a scene the size of the window cheap.
    pub frames: Vec<Vec<Cell>>,
    /// Frames in the whole loop; [`Art::frames`] is shorter until they are all
    /// drawn. Zero before the first of them.
    pub count: usize,
    /// Columns and rows the frames were drawn for.
    pub size: (usize, usize),
    /// The first column any frame so far has a character in, and the one past the
    /// last: what a pane narrower than the picture's canvas has to have room for.
    pub span: Option<(usize, usize)>,
    /// The scene takes over the dashboard, behind a menu kept clear for reading,
    /// rather than standing where the logo would.
    pub full: bool,
    /// Which face each character is drawn in. A dozen pairs or so, which a
    /// linear search goes through faster than a map hashes.
    colors: Vec<(char, HlKind)>,
    /// The faces of the numbered inks, for a character that is drawn in more
    /// than one colour. The first is ink 1.
    inks: Vec<HlKind>,
    /// How long one frame stays up.
    pub ms: u64,
    pub frame: usize,
    /// How many answers have come from Lisp, whatever was in them.
    pub chunks: u64,
    /// Which picture this is, counted over the session, so that an answer to a
    /// question asked about the last one cannot be mistaken for this one's.
    pub serial: u64,
    /// How long one frame of the game in this picture stays up, for a theme that
    /// has one: see [`Play`].
    pub play_ms: Option<u64>,
    /// The game, while somebody is playing it.
    pub play: Option<Play>,
}

/// A picture being played rather than watched.
///
/// The loop in [`Art::frames`] stays where it is, and goes on from there when
/// the game ends. Lisp makes the frames of this one as they are needed, each
/// from the keys since the last: see `App::play_game`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Play {
    /// Keys pressed since a frame was last asked for, in order. Only the going
    /// down: which are *held* is the keyboard's to say, and the app asks it.
    pub pressed: Vec<Key>,
    /// Whether Lisp has been told that this is a new game.
    pub begun: bool,
    /// The frame on screen; nothing before the first.
    frame: Option<Vec<Cell>>,
}

impl Art {
    /// The frame on screen, or nothing before the first has been drawn.
    pub fn now(&self) -> &[Cell] {
        self.play
            .as_ref()
            .and_then(|p| p.frame.as_ref())
            .or_else(|| self.frames.get(self.frame))
            .map_or(&[], Vec::as_slice)
    }

    /// The character of a cell and the face it is drawn in: its ink's, or else
    /// the one that goes with the character. `comment` for a character the theme
    /// said nothing about: a picture's background is the part nobody lists.
    pub fn glyph(&self, cell: u16) -> (char, HlKind) {
        let c = (cell as u8 & 0x7f) as char;
        let face = match (cell >> 7).checked_sub(1) {
            Some(ink) => self.inks.get(ink as usize).copied(),
            None => self.colors.iter().find(|(k, _)| *k == c).map(|(_, f)| *f),
        };
        (c, face.unwrap_or(HlKind::Comment))
    }

    /// Whether every frame is here.
    pub fn complete(&self) -> bool {
        self.count > 0 && self.frames.len() >= self.count
    }

    /// Move to the next frame that has been drawn. The loop closes only over a
    /// whole picture: until then it waits on the last frame there is, which in
    /// practice is never seen, since drawing one takes a hundredth of the time
    /// showing it does.
    pub fn turn(&mut self) {
        if self.frame + 1 < self.frames.len() {
            self.frame += 1;
        } else if self.complete() {
            self.frame = 0;
        }
    }

    /// Take the frames in `text`, form-feed separated, which start at `first` of
    /// `count`. Frames from 0 replace what is here: the picture was drawn again
    /// for a window that changed size. Frames that do not follow on are an old
    /// answer, and dropped.
    fn take(&mut self, text: &str, first: usize, count: usize) {
        self.chunks += 1;
        if first == 0 {
            self.frames.clear();
            self.size = (0, 0);
            self.span = None;
        }
        if first != self.frames.len() {
            return;
        }
        self.count = count;
        let mut held: usize = self.frames.iter().map(Vec::len).sum();
        for frame in text.split('\u{c}').skip(1) {
            let cells = self.cells(frame);
            held += cells.len();
            if held > MAX_CELLS {
                self.count = self.frames.len();
                break;
            }
            for &(_, _, col) in &cells {
                let (from, to) = self.span.unwrap_or((usize::MAX, 0));
                self.span = Some((from.min(col as usize), to.max(col as usize + 1)));
            }
            self.frames.push(cells);
        }
        self.frame = self.frame.min(self.frames.len().saturating_sub(1));
    }

    /// One frame's characters, in the order [`Art::frames`] keeps them.
    fn cells(&mut self, frame: &str) -> Vec<Cell> {
        let mut cells = Vec::new();
        let mut rows = 0;
        for (row, line) in frame.split('\n').enumerate() {
            rows = row + 1;
            for (col, c) in line.chars().enumerate() {
                self.size.0 = self.size.0.max(col + 1);
                // Which is also what drops a character that is not ASCII:
                // nobody has that many inks.
                let c = c as u32;
                if (c as u8 & 0x7f).is_ascii_graphic() && (c >> 7) as usize <= self.inks.len() {
                    cells.push((c as u16, row as u16, col as u16));
                }
            }
        }
        self.size.1 = self.size.1.max(rows);
        cells.sort_unstable();
        cells
    }
}

/// What `load-theme` says about a theme: the tagline, a form feed, then one
/// `FACE CHARACTERS` line per colour, an `ink FACE` line per ink and, for a
/// picture that is also a game, `play MS`. `ms` is zero for a theme with no
/// picture.
pub fn parse_character(text: &str, ms: i64, full: bool) -> (String, Option<Art>) {
    let (tagline, colors) = text.split_once('\u{c}').unwrap_or((text, ""));
    let art = (ms > 0).then(|| Art {
        inks: colors
            .lines()
            .filter_map(|l| l.strip_prefix("ink "))
            .map(|face| HlKind::from_name(face).unwrap_or(HlKind::Comment))
            .collect(),
        colors: colors
            .lines()
            .filter_map(|l| l.split_once(' '))
            .filter_map(|(face, chars)| Some((HlKind::from_name(face)?, chars)))
            .flat_map(|(face, chars)| chars.chars().map(move |c| (c, face)))
            .collect(),
        // Faster than the display is a spin, and slower than a minute is a still.
        ms: ms.clamp(16, 60_000) as u64,
        play_ms: colors
            .lines()
            .find_map(|l| l.strip_prefix("play ")?.trim().parse::<u64>().ok())
            .map(|ms| ms.clamp(16, 1000)),
        full,
        ..Art::default()
    });
    (tagline.trim().to_string(), art)
}

/// One line of the screen, in pieces, so the renderer can align and colour it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// The loaded theme's line about itself, under its picture. Its own variant
    /// because it is the one line of prose that is *about* the picture: it takes
    /// the accent, and it stays when a short window drops the rest of the banner.
    Tagline(String),
    /// Prose above the menu, centred line by line: the tagline, the epigraph,
    /// the version. Centred *individually* because it is prose and a ragged
    /// edge is what centred prose is supposed to look like.
    Banner(String),
    /// A section title. Part of the menu block, so it aligns with the rows
    /// under it rather than with the banner above it.
    Heading(&'static str),
    Blank,
    Item {
        key: char,
        label: String,
        hint: String,
        /// A recent file, whose hint is the directory it is in and not the keys
        /// that reach it.
        file: bool,
        /// Which of [`Dashboard::entries`] it is, for a renderer that has not room
        /// for all of them.
        nth: usize,
        selected: bool,
    },
    /// Where the config lives, and what is running. The one genuinely secondary
    /// thing on the screen.
    Footer(String),
}

/// Above the recent files. Not in capitals: that it is a label and not a row is
/// said by its size and how faint it is.
const RECENT: &str = "Recent";
/// Above the configured items.
const START: &str = "Start";

#[derive(Clone)]
pub struct Dashboard {
    pub banner: String,
    /// A picture drawn above the banner, or `None` for the text alone.
    ///
    /// An [`ImageId`](crate::ImageId) rather than a path, so the dashboard
    /// borrows the image machinery inline figures already use — one decoder,
    /// one cache, one texture lifetime — instead of learning to read files.
    /// Lisp makes the id with `image-file` and hands it over, which is also
    /// what keeps *which* picture a matter of configuration.
    pub logo: Option<crate::ImageId>,
    /// The loaded theme's picture, drawn where the logo would be while
    /// `theme-animation` is on.
    pub art: Option<Art>,
    /// How many pictures there have been: the last one's [`Art::serial`].
    pub arts: u64,
    /// The loaded theme's tagline; empty when it has none.
    pub tagline: String,
    /// Recently opened files. Owned by the editor, seeded at startup.
    pub recents: Vec<Item>,
    /// Configured rows. Owned by Lisp.
    pub items: Vec<Item>,
    pub selected: usize,
    /// The row under the pointer, counted as [`Dashboard::selected`] is.
    pub hover: Option<usize>,
    /// Shown under the rows — set by the app once it knows where config lives.
    pub footer: String,
}

impl Default for Dashboard {
    fn default() -> Self {
        Self {
            banner: DEFAULT_BANNER.into(),
            logo: None,
            art: None,
            arts: 0,
            tagline: String::new(),
            recents: Vec::new(),
            items: vec![
                item('f', "Find file", "find-file", "SPC f f"),
                item('s', "Scratch buffer", "scratch", "SPC b s"),
                item('c', "Edit configuration", "config", ""),
                item('q', "Quit", "quit", "SPC q q"),
            ],
            selected: 0,
            hover: None,
            footer: String::new(),
        }
    }
}

fn item(key: char, label: &str, action: &str, hint: &str) -> Item {
    Item {
        key,
        label: label.into(),
        action: action.into(),
        hint: hint.into(),
    }
}

impl Dashboard {
    /// A theme was loaded. Its picture has no frames yet.
    pub fn set_character(&mut self, tagline: String, art: Option<Art>) {
        self.arts += 1;
        self.tagline = tagline;
        self.art = art.map(|a| Art { serial: self.arts, ..a });
    }

    /// Frames for the picture on show; see [`Art::take`]. A `count` of zero is a
    /// picture that could not be drawn, which costs the theme its picture and
    /// brings the logo back.
    pub fn take_frames(&mut self, text: &str, first: usize, count: usize) {
        match (&mut self.art, count) {
            (art, 0) => *art = None,
            (Some(art), _) => art.take(text, first, count),
            (None, _) => {}
        }
    }

    /// Whether the picture is being played, and so has the plain keys.
    pub fn playing(&self) -> bool {
        self.art.as_ref().is_some_and(|a| a.play.is_some())
    }

    /// Start the game in the theme's picture, or start it over. False when the
    /// theme has none.
    pub fn play(&mut self) -> bool {
        match &mut self.art {
            Some(art) if art.play_ms.is_some() => {
                art.play = Some(Play::default());
                true
            }
            _ => false,
        }
    }

    /// The game is over, or nobody is at it any more: back to the loop.
    pub fn stop_playing(&mut self) {
        if let Some(art) = &mut self.art {
            art.play = None;
        }
    }

    /// A key went down in the game. Shift makes no difference to one: a hand on
    /// the wrong key in the middle of a fight still means the letter.
    pub(crate) fn press(&mut self, key: Key) {
        let key = match key {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            Key::ShiftLeft => Key::Left,
            Key::ShiftRight => Key::Right,
            Key::ShiftUp => Key::Up,
            Key::ShiftDown => Key::Down,
            key => key,
        };
        if let Some(play) = self.art.as_mut().and_then(|a| a.play.as_mut()) {
            play.pressed.push(key);
        }
    }

    /// Lisp's answer to a turn of the game: the frame it came to, or nothing for
    /// one that is over. Counted as an answer even when the player has left in
    /// the meantime, so that the next question is not held up waiting for it.
    pub(crate) fn take_turn(&mut self, frame: &str) {
        let Some(art) = &mut self.art else { return };
        art.chunks += 1;
        if frame.is_empty() {
            art.play = None;
        } else if art.play.is_some() {
            let cells = art.cells(frame);
            if let Some(play) = &mut art.play {
                play.frame = Some(cells);
            }
        }
    }

    /// Every selectable row, in display order — which is also the order
    /// `selected` indexes.
    pub fn entries(&self) -> Vec<&Item> {
        self.recents.iter().chain(self.items.iter()).collect()
    }

    pub fn len(&self) -> usize {
        self.recents.len() + self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Keep `selected` pointing at a row that exists.
    pub fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.len().saturating_sub(1));
    }

    /// The screen, top to bottom, as pieces for the renderer to arrange.
    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        if !self.tagline.is_empty() {
            out.push(Row::Tagline(self.tagline.clone()));
        }
        out.extend(self.banner.lines().map(|l| Row::Banner(l.to_string())));

        let mut row = 0;
        for (heading, items) in [(RECENT, &self.recents), (START, &self.items)] {
            if items.is_empty() {
                // No heading over an empty section, and no blank line where one
                // would have been: a dashboard with no history should look like
                // a dashboard with one section, not like one with a hole.
                continue;
            }
            out.push(Row::Blank);
            out.push(Row::Heading(heading));
            for it in items {
                out.push(Row::Item {
                    key: it.key,
                    label: it.label.clone(),
                    hint: it.hint.clone(),
                    file: heading == RECENT,
                    nth: row,
                    selected: row == self.selected,
                });
                row += 1;
            }
        }

        if !self.footer.is_empty() {
            out.push(Row::Blank);
            for l in self.footer.lines() {
                out.push(Row::Footer(l.to_string()));
            }
        }
        out
    }
}

/// Used only when Lisp sets no banner of its own, which in a normal boot it
/// always does — `init.lisp` builds one that names the running image. Kept
/// deliberately plain: this is what a checkout with a broken config shows, and
/// the thing to say there is what the program is, not artwork.
const DEFAULT_BANNER: &str = "a common lisp machine that edits text";

#[cfg(test)]
mod tests {
    use super::*;

    fn with_recents() -> Dashboard {
        let mut d = Dashboard::default();
        d.recents = vec![item('1', "~/a.lisp", "open:/home/a.lisp", "")];
        d
    }

    fn selected(d: &Dashboard) -> Vec<String> {
        d.rows()
            .into_iter()
            .filter_map(|r| match r {
                Row::Item {
                    label,
                    selected: true,
                    ..
                } => Some(label),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn recents_come_first_and_selection_indexes_across_both() {
        let mut d = with_recents();
        assert_eq!(d.len(), 5);
        assert_eq!(d.entries()[0].key, '1');
        assert_eq!(d.entries()[1].key, 'f');

        d.selected = 1;
        assert_eq!(selected(&d), vec!["Find file"]);
    }

    #[test]
    fn clearing_configured_items_keeps_recents() {
        let mut d = with_recents();
        d.items.clear();
        assert_eq!(d.len(), 1);
        assert!(d.rows().iter().any(|r| matches!(r, Row::Item { label, .. } if label == "~/a.lisp")));
    }

    /// An empty section takes no heading and no blank line with it — otherwise
    /// a first boot, which has no history at all, opens on a gap.
    #[test]
    fn a_section_with_nothing_in_it_is_not_drawn() {
        let d = Dashboard::default();
        assert!(d.recents.is_empty());
        let headings: Vec<&str> = d
            .rows()
            .into_iter()
            .filter_map(|r| match r {
                Row::Heading(h) => Some(h),
                _ => None,
            })
            .collect();
        assert_eq!(headings, vec![START]);
    }

    /// A dashboard whose theme has a picture of `count` frames, none drawn.
    fn with_art(count: usize) -> Dashboard {
        let mut d = Dashboard::default();
        let (tagline, art) = parse_character("rain, mostly\u{c}accent |'\nnonsense x\nstring o\nink error\n", 90, false);
        d.set_character(tagline, art);
        d.take_frames("", 0, count);
        d
    }

    #[test]
    fn a_theme_character_is_a_tagline_and_colours() {
        let d = with_art(2);
        let art = d.art.unwrap();
        assert_eq!((d.tagline.as_str(), art.ms, art.full), ("rain, mostly", 90, false));
        assert_eq!(art.glyph(b'\''.into()), ('\'', HlKind::Accent));
        assert_eq!(art.glyph(b'o'.into()), ('o', HlKind::String));
        // The same letter in the first ink, whatever its own colour is.
        assert_eq!(art.glyph(u16::from(b'o') + 128), ('o', HlKind::Error));
        // A face that does not exist and a character nobody listed are both dim.
        assert_eq!(art.glyph(b'x'.into()), ('x', HlKind::Comment));
        // A theme with no picture, and one with no character at all.
        assert_eq!(parse_character("only words\u{c}", 0, false), ("only words".into(), None));
        assert_eq!(parse_character("", 0, true), (String::new(), None));
    }

    #[test]
    fn a_picture_plays_as_it_arrives_and_loops_once_it_is_whole() {
        let mut d = with_art(3);
        d.take_frames("\u{c}| o\n  o\u{c}o |\n   ", 0, 3);
        let art = d.art.as_mut().unwrap();
        // Blanks are gone and the rest is in character order, not reading order.
        assert_eq!(art.now(), [(b'o'.into(), 0, 2), (b'o'.into(), 1, 2), (b'|'.into(), 0, 0)]);
        assert_eq!((art.size, art.complete()), ((3, 2), false));
        art.turn();
        art.turn();
        assert_eq!(art.frame, 1, "waits on the last frame there is");
        // Frames that do not follow on are for a picture that is gone.
        d.take_frames("\u{c}stale", 1, 3);
        assert_eq!(d.art.as_ref().unwrap().frames.len(), 2);
        d.take_frames("\u{c}!", 2, 3);
        let art = d.art.as_mut().unwrap();
        assert!(art.complete());
        art.turn();
        assert_eq!(art.now(), [(b'!'.into(), 0, 0)]);
        art.turn();
        assert_eq!(art.frame, 0);
        // An inked character is one column. One in an ink there is none of, which
        // is what anything that is not ASCII amounts to, is a blank.
        d.take_frames("\u{c}\u{ef}\u{2588}o", 0, 3);
        let art = d.art.as_ref().unwrap();
        assert_eq!((art.now(), art.size), (&[(b'o'.into(), 0, 2), (0xef, 0, 0)][..], (3, 1)));
        // Drawn again for a smaller window, from the start.
        d.take_frames("\u{c}o", 0, 3);
        let art = d.art.as_ref().unwrap();
        assert_eq!((art.frames.len(), art.size), (1, (1, 1)));
        // ...and one that failed takes itself away.
        d.take_frames("", 0, 0);
        assert!(d.art.is_none() && d.tagline == "rain, mostly");
    }

    #[test]
    fn a_picture_that_is_a_game_is_played_and_then_goes_on_as_it_was() {
        let mut d = with_art(1);
        d.take_frames("\u{c}o", 0, 1);
        assert!(!d.play() && !d.playing(), "this theme has no game");

        let (tagline, art) = parse_character("a duel\u{c}string o\nink error\nplay 33\n", 90, true);
        d.set_character(tagline, art);
        assert_eq!(d.art.as_ref().unwrap().play_ms, Some(33));
        d.take_frames("\u{c}o", 0, 1);
        assert!(d.play() && d.playing());
        // Until the first frame of the game is here the loop stays up.
        assert_eq!(d.art.as_ref().unwrap().now(), [(b'o'.into(), 0, 0)]);
        d.press(Key::Char('A'));
        d.press(Key::ShiftLeft);
        let play = d.art.as_ref().unwrap().play.as_ref().unwrap();
        assert_eq!(play.pressed, [Key::Char('a'), Key::Left]);

        let asked = d.art.as_ref().unwrap().chunks;
        d.take_turn(" o\n!");
        let art = d.art.as_ref().unwrap();
        assert_eq!(art.now(), [(b'!'.into(), 1, 0), (b'o'.into(), 0, 1)]);
        assert_eq!((art.chunks, art.frames.len()), (asked + 1, 1), "an answer, and not one of the loop's");

        d.take_turn("");
        assert!(!d.playing());
        assert_eq!(d.art.as_ref().unwrap().now(), [(b'o'.into(), 0, 0)]);
        // An answer that comes after the player has gone draws nothing.
        d.take_turn("late");
        let art = d.art.as_ref().unwrap();
        assert_eq!((art.now().len(), art.chunks), (1, asked + 3));
    }

    #[test]
    fn a_picture_too_big_to_keep_is_a_shorter_loop() {
        let mut d = with_art(9);
        let frame = format!("\u{c}{}", "x".repeat(MAX_CELLS / 2 - 1));
        d.take_frames(&frame.repeat(3), 0, 9);
        let art = d.art.unwrap();
        assert_eq!((art.frames.len(), art.count, art.complete()), (2, 2, true));
    }

    /// The banner is prose and the menu is a block, and the renderer tells them
    /// apart by the variant rather than by inspecting the characters — which is
    /// what it used to do, and why a tagline that happened to be box-drawing art
    /// was tinted as art.
    #[test]
    fn the_banner_is_its_own_variant() {
        let mut d = Dashboard::default();
        d.banner = "one\ntwo".into();
        let banners: Vec<String> = d
            .rows()
            .into_iter()
            .filter_map(|r| match r {
                Row::Banner(s) => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(banners, vec!["one", "two"]);
    }
}
