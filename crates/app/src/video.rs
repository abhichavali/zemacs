//! The players behind the films in buffers: opened, kept in step with what
//! `zemacs_core::Video` asks, and let go of.
//!
//! Nothing in Lisp or in core touches a player. They say what they want of a
//! film, wherever it is, and [`Videos::sync`] looks once a turn and makes it so,
//! which is also what makes the ends of a player's life one rule instead of
//! several: when a buffer is killed, used for another file or put back to text,
//! or the lines a film stood among are deleted, there is no film any more, so its
//! player goes on the turn after, whoever did it.
//!
//! # Out of sight
//!
//! What can be seen is what the renderer drew: it keeps a list
//! ([`Renderer::placed`]), so a film scrolled away, in a buffer that is in no
//! pane, or behind another window over the whole frame is one case. Such a film
//! is held where it is, sound and all, and goes on when it is back, as it does
//! when the OS window is minimised or hidden. Core still says it is playing,
//! since nobody asked for it to stop. One case is not that: an OS window with
//! another application's in front of it keeps its sound, like any player listened
//! to while reading something else, and takes no pictures until it is uncovered.
//!
//! # What it costs
//!
//! A film that plays wakes the loop once a picture (`zemacs_video`'s own thread
//! says when) and one that does not never wakes it. A film has no player until it
//! is first drawn, and the last few out of sight keep theirs, so a document of
//! fifty opens the ones that are looked at. With no film anywhere [`Videos::sync`]
//! is a look along the buffer list.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use sdl3::video::WindowFlags;
use zemacs_core::{Buffer, Editor, EditorCommand, Video};
use zemacs_render::Renderer;
use zemacs_video::{Frame, Player};

use crate::App;

/// How often a headless editor turns the run loop a player reports through.
const HEADLESS_TURN: Duration = Duration::from_millis(10);

/// How many players of films that are out of sight are kept, for coming back to.
const KEPT: usize = 4;

/// How many there may be in all. A decoder is some tens of megabytes, and a page
/// from somewhere else can ask for a hundred films a line high.
const MOST: usize = 16;

pub(crate) struct Videos {
    /// By `zemacs_core::Video::id`.
    open: HashMap<u64, Open>,
    /// What was on screen when [`Videos::sync`] last looked, and what of it in a
    /// window that is; and whether a frame drawn since says otherwise.
    placed: HashSet<u64>,
    seen: HashMap<u64, Seen>,
    stale: bool,
    /// Counts the looks, for which player was longest out of sight.
    turn: u64,
    /// Nobody is there to hear it, and nothing runs the main run loop but us:
    /// see [`zemacs_video::pump`].
    headless: bool,
}

struct Open {
    player: Player,
    ready: bool,
    seeking: bool,
    /// The turn it was last on screen.
    seen: u64,
    /// The rate and whether anybody is looking, as last told; and the volume.
    going: (f32, bool),
    sound: Option<(u32, bool)>,
}

/// How much of a film anybody can see. Ordered: the most of its windows' wins.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Seen {
    /// In a pane, of a window that has something in front of all of it.
    Covered,
    Yes,
}

impl Videos {
    /// `driver` is SDL's name for what it draws windows with.
    pub(crate) fn new(driver: &str) -> Self {
        Self {
            open: HashMap::new(),
            placed: HashSet::new(),
            seen: HashMap::new(),
            stale: false,
            turn: 0,
            headless: driver == "dummy",
        }
    }

    pub(crate) fn sync(&mut self, editor: &mut Editor, renderers: &[Renderer]) {
        let films: Vec<u64> = editor.videos().map(|v| v.id).collect();
        self.open.retain(|id, _| films.contains(id));
        (self.placed, self.seen) = (placed(renderers), seen(renderers));
        let mut said = std::mem::take(&mut self.stale);
        if films.is_empty() {
            return;
        }
        if self.headless {
            zemacs_video::pump();
        }
        self.turn += 1;
        self.let_go();
        let (volume, muted) = (editor.settings.video_volume, editor.settings.video_muted || self.headless);
        let mut failed = Vec::new();
        for film in editor.videos_mut() {
            match self.follow(film, (volume, muted)) {
                Ok(news) => said |= news,
                Err(why) => failed.push((film.id, film.path.clone(), why)),
            }
        }
        for (id, path, why) in failed {
            editor.drop_video(id);
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            editor.apply(EditorCommand::Message(format!("{name}: cannot play this: {why}")));
        }
        if said {
            editor.touch();
        }
    }

    /// Close the players longest out of sight. Where each was is in core.
    fn let_go(&mut self) {
        let mut hidden: Vec<_> =
            self.open.iter().filter(|(id, _)| !self.seen.contains_key(id)).map(|(id, o)| (o.seen, *id)).collect();
        hidden.sort_unstable();
        for (_, id) in &hidden[..hidden.len().saturating_sub(KEPT)] {
            self.open.remove(id);
        }
    }

    /// Bring a film and its player into line, both ways. Answers whether there is
    /// something new to draw that no picture will come for.
    fn follow(&mut self, film: &mut Video, sound: (u32, bool)) -> Result<bool, String> {
        let seen = self.seen.get(&film.id).copied();
        if !self.open.contains_key(&film.id) {
            if seen.is_none() || self.open.len() >= MOST {
                return Ok(false);
            }
            let player = Player::open(&film.path)?;
            if film.position > 0 && film.seek.is_none() {
                film.seek = Some(film.position); // one that had been let go of
            }
            let new = Open { player, ready: false, seeking: false, seen: 0, going: (0.0, false), sound: None };
            self.open.insert(film.id, new);
        }
        let o = self.open.get_mut(&film.id).expect("just put there");
        if seen.is_some() {
            o.seen = self.turn;
        }
        if o.sound != Some(sound) {
            o.player.sound(sound.0, sound.1);
            o.sound = Some(sound);
        }

        let says = o.player.state();
        if says.failed {
            return Err(o.player.why());
        }
        if !says.ready {
            return Ok(false);
        }
        let news = |film: &Video| (film.position / 1000, film.ended, film.duration, film.size);
        let was = news(film);
        if !std::mem::replace(&mut o.ready, true) {
            (film.size, film.duration) = (says.size, says.duration);
            o.player.look();
        }
        // One seek at a time, to wherever the last key left it: a held `l` asks
        // for thirty a second, and each is a decode from the keyframe before.
        if std::mem::replace(&mut o.seeking, says.seeking) && !says.seeking {
            o.player.look();
        }
        if !says.seeking {
            if let Some(ms) = film.seek.take() {
                o.player.seek(ms);
                o.seeking = true;
            } else {
                film.position = says.position;
                if says.ended && film.playing {
                    (film.playing, film.ended, film.position) = (false, true, film.duration);
                }
            }
        }
        let going = match film.playing && seen.is_some() {
            true => (film.speed as f32 / 100.0, seen == Some(Seen::Yes)),
            false => (0.0, false),
        };
        if o.going != going {
            o.player.rate(going.0, going.1);
            o.going = going;
        }
        // The clock, that is, and the room it takes.
        Ok(was != news(film))
    }

    /// The picture each film is at, for the renderer. Those out of sight too, or
    /// one scrolled back would be black for a frame.
    pub(crate) fn frames(&self) -> Vec<(u64, Arc<Frame>)> {
        self.open.iter().filter_map(|(id, o)| Some((*id, o.player.frame()?))).collect()
    }

    /// A frame has been drawn. If it shows other films than the last, or made
    /// room for one and so moved what is below it, the loop is to come round
    /// again, and nothing else might make it.
    pub(crate) fn drew(&mut self, editor: &Editor, renderers: &[Renderer]) {
        self.stale = editor.view_is_stale() || placed(renderers) != self.placed;
    }

    /// The longest the loop may sleep. But for a change of what is on screen, only
    /// a headless one has to come round for a player, and only while there is
    /// something it could say.
    pub(crate) fn park(&self) -> Option<Duration> {
        if self.stale {
            return Some(Duration::ZERO);
        }
        let busy = |o: &Open| !o.ready || o.seeking || o.going.0 > 0.0;
        (self.headless && self.open.values().any(busy)).then_some(HEADLESS_TURN)
    }

    /// Silence them all, on the way out: `_exit` runs no destructors.
    pub(crate) fn stop(&mut self) {
        self.open.clear();
    }
}

/// Work out how large the films among text are to be drawn, before any frame is:
/// a buffer can be in several, and what is in it has one size.
pub(crate) fn fit(editor: &mut Editor, renderers: &mut [Renderer]) -> anyhow::Result<()> {
    if !editor.buffers().any(Buffer::has_films) {
        return Ok(());
    }
    let mut rooms = HashMap::new();
    for (i, renderer) in renderers.iter_mut().enumerate() {
        renderer.sync(editor)?; // the cell it is about to draw with
        renderer.film_rooms(editor, i, &mut rooms);
    }
    for (buffer, room) in rooms {
        editor.fit_films(buffer, room);
    }
    Ok(())
}

fn placed(renderers: &[Renderer]) -> HashSet<u64> {
    renderers.iter().flat_map(Renderer::placed).map(|p| p.film).collect()
}

/// Every film the last frame drew in an OS window somebody could be looking at.
fn seen(renderers: &[Renderer]) -> HashMap<u64, Seen> {
    let mut out = HashMap::new();
    for renderer in renderers.iter().filter(|r| !r.placed().is_empty()) {
        let flags = WindowFlags::from(renderer.window().window_flags());
        if flags.intersects(WindowFlags::MINIMIZED | WindowFlags::HIDDEN) {
            continue;
        }
        let how = if flags.contains(WindowFlags::OCCLUDED) { Seen::Covered } else { Seen::Yes };
        for p in renderer.placed() {
            let best = out.entry(p.film).or_insert(how);
            *best = how.max(*best);
        }
    }
    out
}

impl App {
    /// A press on a film. What it means is Lisp's, which is told `T` for the
    /// picture and a moment, in milliseconds, for a place on the bar, and then
    /// the overlay the film is on or 0 for the live buffer's own. Answers whether
    /// there was one under the pointer.
    pub(crate) fn click_video(&self, editor: &Editor, frame: usize, x: i32, y: i32) -> bool {
        let Some((film, at)) = self.renderers[frame].video_at(editor, frame, x, y) else { return false };
        let at = at.map_or("t".into(), |ms| ms.to_string());
        let on = editor.buffer.film_overlay(film).unwrap_or(0);
        self.call_lisp("%VIDEO-CLICK", &format!("{at} {on}"));
        true
    }
}
