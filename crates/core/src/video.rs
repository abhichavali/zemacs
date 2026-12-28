//! A film: what it has been asked to do, and what its player last said of it.
//!
//! There are two places for one. [`Buffer::video`](crate::Buffer::video) is drawn
//! instead of a buffer's text, over the whole of its window, and a [`Film`] hangs
//! on an overlay, among the text. Both hold the same [`Video`], and every command
//! says which it means. Being a field on the buffer or on the overlay is what
//! gives a film its lifetime: it follows its buffer from pane to pane, a split
//! shows it twice, and a buffer killed or a line deleted takes it along.
//!
//! The player itself is the app's (`crates/app/src/video.rs`), which looks here
//! once a turn and brings it into line. So Lisp *says what it wants* rather than
//! handing a command on: a mode hook that runs after another buffer has come up,
//! as a restart's do, still means the buffer it ran in, and a reader that follows
//! a writer sees what was written. No picture passes through here.
//!
//! Times are in milliseconds.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::{Buffer, BufferId, Editor, EditorCommand, Overlay, OverlayId};

/// How long the time and the bar stay up after a key, while it plays.
const CONTROLS_FOR: Duration = Duration::from_secs(2);

/// Slower than a quarter is a slide show; faster than four times has no sound.
const SPEEDS: std::ops::RangeInclusive<u32> = 25..=400;

/// What [`EditorCommand::Video`] asks of a film: of the live buffer's own, or of
/// the one on the overlay it names.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoEdit {
    /// Show the film the buffer's file holds, playing or not. One already up
    /// goes on as it was, unless `again`: the file may be another one by now.
    Open { playing: bool, again: bool },
    /// Hang the film at this path on the overlay, standing still. `width` is
    /// [`Film::width`].
    Inline { path: PathBuf, width: i32 },
    /// Show the overlay's text with the film under it, or the film in its place.
    Source(bool),
    /// Play or stop; `None` is whichever it is not doing.
    Play(Option<bool>),
    /// To a moment, or by so much from the one it is at.
    Seek(u64),
    SeekBy(i64),
    /// In percent of its own.
    Speed(u32),
    /// Nothing but the time and the bar, for a moment.
    Show,
}

/// When the time and the bar are drawn over the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoControls {
    /// While it stands still, and for a moment after a key.
    #[default]
    Auto,
    Always,
    Never,
}

/// See the module docs.
#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    /// One per opening, so a film opened again, or another file's in a buffer
    /// used again, is not taken for the one there is a player for.
    pub id: u64,
    pub path: PathBuf,

    // Asked for.
    pub playing: bool,
    pub speed: u32,
    /// Where to go, until the app has passed it on.
    pub seek: Option<u64>,

    // Told, by the app.
    /// Where it is, or is going.
    pub position: u64,
    /// 0 until it is known, and for a film that does not say.
    pub duration: u64,
    /// As it is to be shown. `(0, 0)` until it is known, and for sound alone.
    pub size: (u32, u32),
    /// It ran to its end and stopped there.
    pub ended: bool,

    touched: Instant,
}

impl Video {
    pub fn new(path: &Path, playing: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            path: path.to_path_buf(),
            playing,
            speed: 100,
            seek: None,
            position: 0,
            duration: 0,
            size: (0, 0),
            ended: false,
            touched: Instant::now(),
        }
    }

    /// Go to `ms`. Where it *is* moves at once, so that three steps typed before
    /// the first has been found come to three steps.
    pub fn go(&mut self, ms: u64) {
        self.position = if self.duration > 0 { ms.min(self.duration) } else { ms };
        self.seek = Some(self.position);
        // It stopped because there was no more of it, not because it was told to.
        if std::mem::take(&mut self.ended) {
            self.playing = true;
        }
    }

    fn play(&mut self, on: bool) {
        self.playing = on;
        if on && self.ended {
            self.go(0);
        }
    }

    /// Whether the time and the bar are drawn now.
    pub fn controls(&self, when: VideoControls) -> bool {
        match when {
            VideoControls::Always => true,
            VideoControls::Never => false,
            // One with nothing to see has nothing for them to be in the way of.
            VideoControls::Auto => !self.playing || self.size.0 == 0 || self.touched.elapsed() < CONTROLS_FOR,
        }
    }

    /// The `video-state` reader's answer.
    pub(crate) fn describe(&self) -> String {
        let flag = |b| if b { "t" } else { "nil" };
        format!(
            "(:playing {} :position {} :duration {} :size ({} {}) :speed {} :ended {})",
            flag(self.playing),
            self.position,
            self.duration,
            self.size.0,
            self.size.1,
            self.speed,
            flag(self.ended),
        )
    }
}

/// A film among a buffer's text. See [`Overlay::film`].
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub video: Video,
    /// What the document asks for: pixels of a page, percent of the pane when
    /// negative, and 0 for as wide as the film is.
    pub width: i32,
    /// The device pixels it is laid out in. [`Editor::fit_films`] says.
    pub size: (u32, u32),
    /// Under the text it is about, which is shown, rather than in its place.
    pub under: bool,
}

/// What a pane has for the films among its text, in device pixels.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub width: i32,
    pub height: i32,
    pub cell_w: i32,
    /// How many of them there are to one of a page's.
    pub density: f32,
}

impl Room {
    /// What there is in both.
    pub fn and(self, other: Self) -> Self {
        Self {
            width: self.width.min(other.width),
            height: self.height.min(other.height),
            cell_w: self.cell_w.max(other.cell_w),
            density: self.density.min(other.density),
        }
    }
}

impl Film {
    /// The size it is asked for at, and no more than there is room for.
    fn fit(&mut self, room: Room) {
        // Any film's shape, until this one has said its own.
        let own = match self.video.size {
            (0, _) | (_, 0) => (640, 360),
            known => known,
        };
        let (rw, rh) = (room.width.max(1) as f32, room.height.max(1) as f32);
        let wanted = match self.width {
            0 => own.0 as f32 * room.density,
            w if w < 0 => rw * w.unsigned_abs() as f32 / 100.0,
            w => w as f32 * room.density,
        };
        let shape = own.1 as f32 / own.0 as f32;
        let w = wanted.min(rw).min(rh / shape).max(1.0);
        self.size = (w.round() as u32, (w * shape).round().max(1.0) as u32);
    }
}

impl Buffer {
    pub fn has_films(&self) -> bool {
        self.overlays.has_films()
    }

    /// The overlay film `id` is on, if it is one among this buffer's text.
    pub fn film_overlay(&self, id: u64) -> Option<OverlayId> {
        self.overlays.film_overlay(id)
    }

    /// Every film of this buffer's: its own, and those among its text.
    pub fn videos(&self) -> impl Iterator<Item = &Video> {
        self.video.iter().chain(self.overlays.films().map(|(_, f)| &f.video))
    }

    pub fn videos_mut(&mut self) -> impl Iterator<Item = &mut Video> {
        self.video.iter_mut().chain(self.overlays.films_mut().map(|(_, f)| &mut f.video))
    }

    /// See [`Editor::fit_films`]. Answers whether any of them changed.
    fn fit_films(&mut self, room: Room) -> bool {
        let mut changed = false;
        for (start, film) in self.overlays.films_mut() {
            let start = start.min(self.text.len_chars());
            let column = start - self.text.line_to_char(self.text.char_to_line(start));
            let was = film.size;
            film.fit(Room { width: room.width - column as i32 * room.cell_w, ..room });
            changed |= film.size != was;
        }
        changed
    }
}

/// The box of what `o` draws in place of its text: an image's or a film's width,
/// height and depth, or `None` for an overlay that draws neither.
pub fn picture(editor: &Editor, o: &Overlay) -> Option<(u32, u32, u32)> {
    match &o.film {
        Some(f) => (!f.under).then_some((f.size.0, f.size.1, 0)),
        None => o.image.and_then(|id| editor.image(id)).map(|i| (i.width, i.height, i.depth)),
    }
}

/// `0:07`, `12:30`, `1:02:03`.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

impl Editor {
    /// Every film there is.
    pub fn videos(&self) -> impl Iterator<Item = &Video> {
        self.buffers().flat_map(Buffer::videos)
    }

    pub fn videos_mut(&mut self) -> impl Iterator<Item = &mut Video> {
        std::iter::once(&mut self.buffer).chain(self.others.iter_mut()).flat_map(Buffer::videos_mut)
    }

    /// Lay the films among a buffer's text out. One has one size, like an image,
    /// so `room` is what there is in every pane the buffer is in.
    pub fn fit_films(&mut self, buffer: BufferId, room: Room) {
        if self.buffer_by_id_mut(buffer).is_some_and(|b| b.fit_films(room)) {
            self.view_stale |= buffer == self.buffer.id;
        }
    }

    /// Whether something since the view was last settled has moved the rows in it.
    pub fn view_is_stale(&self) -> bool {
        self.view_stale
    }

    /// Take away a film that cannot be played, and show the text it was drawn
    /// over: a file's name, or the lines that asked for it. The overlay stays,
    /// which is how the mode that made it knows not to ask again.
    pub fn drop_video(&mut self, id: u64) {
        for b in std::iter::once(&mut self.buffer).chain(self.others.iter_mut()) {
            if b.video.as_ref().is_some_and(|v| v.id == id) {
                b.video = None;
            }
            b.overlays.drop_film(id);
        }
        self.view_stale = true;
    }

    /// Carry out [`EditorCommand::Video`].
    pub(crate) fn edit_video(&mut self, on: Option<OverlayId>, edit: VideoEdit) {
        let edit = match edit {
            VideoEdit::Open { playing, again } => {
                let Some(path) = &self.buffer.path else {
                    return self.apply(EditorCommand::Message("no file here to play".into()));
                };
                if again || self.buffer.video.as_ref().is_none_or(|v| v.path != *path) {
                    self.buffer.video = Some(Video::new(path, playing));
                }
                return;
            }
            edit => edit,
        };
        // The overlay may be another buffer's: a film's text is put away when
        // point is no longer in it, and that can be because it is elsewhere.
        let video = match on {
            None => self.buffer.video.as_mut(),
            Some(on) => {
                let mut all = std::iter::once(&mut self.buffer).chain(self.others.iter_mut());
                let Some(b) = all.find(|b| b.overlays.span(on).is_some()) else { return };
                match edit {
                    VideoEdit::Inline { path, width } => {
                        let video = Video::new(&path, false);
                        let mut film = Film { video, width, size: (0, 0), under: false };
                        // As the pane it will be drawn in is not known yet.
                        film.fit(Room { width: 640, height: 360, cell_w: 1, density: 1.0 });
                        return b.show_film(on, Some(film), false);
                    }
                    VideoEdit::Source(shown) => return b.show_film(on, None, shown),
                    _ => b.overlays.film_on_mut(on).map(|f| &mut f.video),
                }
            }
        };
        let Some(v) = video else {
            self.status = "no video here".into();
            return;
        };
        v.touched = Instant::now();
        match edit {
            VideoEdit::Play(on) => v.play(on.unwrap_or(!v.playing)),
            VideoEdit::Seek(ms) => v.go(ms),
            VideoEdit::SeekBy(ms) => v.go(v.position.saturating_add_signed(ms)),
            VideoEdit::Speed(percent) => v.speed = percent.clamp(*SPEEDS.start(), *SPEEDS.end()),
            VideoEdit::Show | VideoEdit::Open { .. } | VideoEdit::Inline { .. } | VideoEdit::Source(_) => {}
        }
    }
}

impl Buffer {
    /// Put `film` on overlay `on`, or say of the one it has whether it is `under`
    /// its text. In its place it hides every line the text has but the first.
    fn show_film(&mut self, on: OverlayId, film: Option<Film>, under: bool) {
        let Some((start, end)) = self.overlays.span(on) else { return };
        let lines = self.text.char_to_line(start) != self.text.char_to_line(end - 1);
        self.overlays.show_film(on, film, under, lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReadOnly;

    fn film() -> Editor {
        let mut ed = Editor::new();
        ed.load("a.mp4", Some("/tmp/a.mp4".into()), None);
        ed.apply(EditorCommand::Video(None, VideoEdit::Open { playing: true, again: false }));
        ed.buffer.video.as_mut().unwrap().duration = 60_000;
        ed
    }

    fn at(ed: &Editor) -> u64 {
        ed.buffer.video.as_ref().unwrap().position
    }

    #[test]
    fn steps_add_up_before_the_player_has_found_the_first_and_stop_at_the_ends() {
        let mut ed = film();
        for _ in 0..3 {
            ed.apply(EditorCommand::Video(None, VideoEdit::SeekBy(5000)));
        }
        assert_eq!((at(&ed), ed.buffer.video.as_ref().unwrap().seek), (15_000, Some(15_000)));
        ed.apply(EditorCommand::Video(None, VideoEdit::SeekBy(-20_000)));
        assert_eq!(at(&ed), 0);
        ed.apply(EditorCommand::Video(None, VideoEdit::Seek(90_000)));
        assert_eq!(at(&ed), 60_000);
    }

    #[test]
    fn a_film_that_ran_out_plays_on_from_wherever_it_is_sent() {
        let mut ed = film();
        let over = |ed: &mut Editor| {
            let v = ed.buffer.video.as_mut().unwrap();
            (v.playing, v.ended, v.position) = (false, true, 60_000);
        };
        over(&mut ed);
        ed.apply(EditorCommand::Video(None, VideoEdit::Play(None)));
        let v = ed.buffer.video.as_ref().unwrap();
        assert_eq!((v.playing, v.ended, v.position), (true, false, 0), "play is play it again");
        over(&mut ed);
        ed.apply(EditorCommand::Video(None, VideoEdit::SeekBy(-5000)));
        let v = ed.buffer.video.as_ref().unwrap();
        assert_eq!((v.playing, v.position), (true, 55_000));
        // One that was stopped stays stopped.
        ed.apply(EditorCommand::Video(None, VideoEdit::Play(Some(false))));
        ed.apply(EditorCommand::Video(None, VideoEdit::Seek(0)));
        assert!(!ed.buffer.video.as_ref().unwrap().playing);
    }

    #[test]
    fn opening_it_twice_goes_on_and_opening_it_again_starts_over() {
        let mut ed = film();
        let first = ed.buffer.video.as_ref().unwrap().id;
        ed.apply(EditorCommand::Video(None, VideoEdit::Seek(9000)));
        ed.apply(EditorCommand::Video(None, VideoEdit::Open { playing: true, again: false }));
        assert_eq!((ed.buffer.video.as_ref().unwrap().id, at(&ed)), (first, 9000));
        ed.apply(EditorCommand::Video(None, VideoEdit::Open { playing: true, again: true }));
        assert_ne!(ed.buffer.video.as_ref().unwrap().id, first);
        assert_eq!(at(&ed), 0);
    }

    /// What is typed at a film is not typed into the name under it, and the name
    /// is an ordinary buffer's again when the film has gone.
    #[test]
    fn a_buffer_is_read_only_while_it_shows_one() {
        let mut ed = film();
        assert_eq!(ed.buffer.read_only(), ReadOnly::Claimed);
        ed.apply(EditorCommand::SetMajorMode("text-mode".into()));
        assert_eq!(ed.buffer.read_only(), ReadOnly::No);
        ed.apply(EditorCommand::Video(None, VideoEdit::Play(None)));
        assert_eq!(ed.status, "no video here");
    }

    #[test]
    fn the_controls_go_away_while_it_plays_and_come_back_when_it_stops() {
        let mut v = Video::new(Path::new("a.mp4"), true);
        v.size = (320, 180);
        assert!(v.controls(VideoControls::Auto), "just opened");
        v.touched = Instant::now().checked_sub(CONTROLS_FOR).unwrap();
        assert!(!v.controls(VideoControls::Auto) && v.controls(VideoControls::Always));
        v.playing = false;
        assert!(v.controls(VideoControls::Auto) && !v.controls(VideoControls::Never));
    }

    /// A document of five lines, the middle three asking for a film.
    fn page() -> (Editor, OverlayId) {
        let mut ed = Editor::new();
        ed.load("above\n#+begin\n<video>\n#+end\nbelow\n", Some("/tmp/a.org".into()), None);
        let id = ed.make_overlay(6, 26);
        let edit = VideoEdit::Inline { path: "/tmp/a.mp4".into(), width: 300 };
        ed.apply(EditorCommand::Video(Some(id), edit));
        (ed, id)
    }

    #[test]
    fn a_film_among_text_waits_and_takes_the_place_of_its_lines_until_they_are_wanted() {
        let (mut ed, id) = page();
        let folded = |ed: &Editor| (0..5).filter(|&l| ed.buffer.fold_over(l).is_some()).collect::<Vec<_>>();
        assert!(!ed.videos().next().unwrap().playing, "nothing starts by itself");
        assert_eq!(folded(&ed), [2, 3]);
        ed.apply(EditorCommand::Video(Some(id), VideoEdit::Source(true)));
        assert!(folded(&ed).is_empty());
        ed.apply(EditorCommand::Video(Some(id), VideoEdit::Play(None)));
        ed.apply(EditorCommand::Video(Some(id), VideoEdit::Source(false)));
        assert_eq!(folded(&ed), [2, 3]);
        assert!(ed.videos().next().unwrap().playing, "and looking at them stops nothing");
        // Its buffer is not one that shows a film: it is typed in as before.
        assert_eq!(ed.buffer.read_only(), ReadOnly::No);
    }

    #[test]
    fn a_film_among_text_goes_with_the_text_and_one_that_cannot_play_shows_it() {
        let (mut ed, id) = page();
        let film = ed.videos().next().unwrap().id;
        ed.drop_video(film);
        assert_eq!(ed.videos().count(), 0);
        assert!(ed.overlay_span(id).is_some() && ed.buffer.fold_over(2).is_none());

        let (mut ed, _) = page();
        ed.apply(EditorCommand::DeleteRange(0, 30));
        assert_eq!(ed.videos().count(), 0);
    }

    #[test]
    fn a_film_among_text_is_as_wide_as_asked_and_never_wider_than_the_pane() {
        let (mut ed, _) = page();
        ed.videos_mut().next().unwrap().size = (320, 180);
        let mut fitted = |width: i32, (w, h): (i32, i32), density| {
            ed.buffer.overlays.films_mut().next().unwrap().1.width = width;
            let id = ed.buffer.id;
            ed.fit_films(id, Room { width: w, height: h, cell_w: 10, density });
            ed.buffer.overlays.films().next().unwrap().1.size
        };
        assert_eq!(fitted(720, (2000, 2000), 2.0), (1440, 810), "a page's pixels, on a fine display");
        assert_eq!(fitted(720, (800, 2000), 2.0), (800, 450));
        assert_eq!(fitted(-50, (800, 2000), 2.0), (400, 225));
        assert_eq!(fitted(0, (2000, 2000), 1.0), (320, 180));
        assert_eq!(fitted(720, (2000, 90), 1.0), (160, 90), "nor taller");
        assert_eq!(fitted(720, (-5, -5), 1.0), (1, 1));
    }

    #[test]
    fn a_film_takes_rows_in_the_place_of_its_lines_or_under_the_last_of_them() {
        let (mut ed, id) = page();
        ed.fit_films(ed.buffer.id, Room { width: 400, height: 400, cell_w: 10, density: 1.0 }); // 300 by 169: nine of 20
        let rows = |ed: &Editor| {
            let m = crate::rows::Metrics { editor: ed, cell_w: 10, line_h: 20, ascent: 16 };
            (0..5).map(|l| crate::rows::line_rows(m, &ed.buffer, l, 400, true, 4)).collect::<Vec<_>>()
        };
        assert_eq!(rows(&ed), [1, 9, 0, 0, 1]);
        ed.apply(EditorCommand::Video(Some(id), VideoEdit::Source(true)));
        assert_eq!(rows(&ed), [1, 1, 1, 1 + 9, 1]);
    }

    #[test]
    fn a_moment_reads_as_a_clock_does() {
        assert_eq!([0, 7_999, 754_000, 3_723_000].map(clock), ["0:00", "0:07", "12:34", "1:02:03"]);
    }
}
