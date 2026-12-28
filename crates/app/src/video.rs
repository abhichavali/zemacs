//! The players behind the buffers that show a film: opened, kept in step with
//! what `zemacs_core::Video` asks, and let go of.
//!
//! Nothing in Lisp or in core touches a player. They say what they want on the
//! buffer, and [`Videos::sync`] looks once a turn and makes it so, which is also
//! what makes the ends of a player's life one rule instead of several: a buffer
//! that is killed, used for another file or put back to text has no film any
//! more, so its player goes on the turn after, whoever did it.
//!
//! # Out of sight
//!
//! A film nobody can see is held where it is, sound and all, and goes on when it
//! is back: its buffer is in no pane, another window is over the whole frame, or
//! the OS window is minimised or hidden. Core still says it is playing, since
//! nobody asked for it to stop. One case is not that: an OS window with another
//! application's in front of it keeps its sound, like any player listened to
//! while reading something else, and takes no pictures until it is uncovered.
//!
//! # What it costs
//!
//! A film that plays wakes the loop once a picture (`zemacs_video`'s own thread
//! says when) and one that does not never wakes it. With no film in any buffer
//! [`Videos::sync`] is a look along the buffer list.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use sdl3::video::WindowFlags;
use zemacs_core::{BufferId, Editor, EditorCommand};
use zemacs_render::Renderer;
use zemacs_video::{Frame, Player};

use crate::App;

/// How often a headless editor turns the run loop a player reports through.
const HEADLESS_TURN: Duration = Duration::from_millis(10);

pub(crate) struct Videos {
    open: HashMap<BufferId, Open>,
    /// Nobody is there to hear it, and nothing runs the main run loop but us:
    /// see [`zemacs_video::pump`].
    headless: bool,
}

struct Open {
    /// `zemacs_core::Video::id` of the film this is the player of.
    film: u64,
    player: Player,
    ready: bool,
    seeking: bool,
    shown: bool,
    /// The rate and whether anybody is looking, as last told; and the volume.
    going: (f32, bool),
    sound: Option<(u32, bool)>,
}

/// How much of a buffer anybody can see. Ordered: the most of its windows' wins.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Seen {
    /// In a pane, of a window that has something in front of all of it.
    Covered,
    Yes,
}

impl Videos {
    /// `driver` is SDL's name for what it draws windows with.
    pub(crate) fn new(driver: &str) -> Self {
        Self { open: HashMap::new(), headless: driver == "dummy" }
    }

    pub(crate) fn sync(&mut self, editor: &mut Editor, renderers: &[Renderer]) {
        let films: Vec<BufferId> =
            editor.buffers().filter(|b| b.video.is_some()).map(|b| b.id).collect();
        self.open.retain(|id, _| films.contains(id));
        if films.is_empty() {
            return;
        }
        if self.headless {
            zemacs_video::pump();
        }
        let seen = seen(editor, renderers);
        for id in films {
            if let Err(why) = self.follow(editor, id, seen.get(&id).copied()) {
                let Some(b) = editor.buffer_by_id_mut(id) else { continue };
                b.video = None; // which shows the file's name, as any other binary
                let said = format!("{}: cannot play this: {why}", b.name());
                editor.apply(EditorCommand::Message(said));
            }
        }
    }

    /// Bring buffer `id`'s player and its film into line, both ways.
    fn follow(&mut self, editor: &mut Editor, id: BufferId, seen: Option<Seen>) -> Result<(), String> {
        let (volume, muted) = (editor.settings.video_volume, editor.settings.video_muted || self.headless);
        let Some(film) = editor.buffer_by_id_mut(id).and_then(|b| b.video.as_mut()) else {
            return Ok(());
        };
        if self.open.get(&id).is_none_or(|o| o.film != film.id) {
            self.open.insert(id, Open {
                film: film.id,
                player: Player::open(&film.path)?,
                ready: false,
                seeking: false,
                shown: false,
                going: (0.0, false),
                sound: None,
            });
        }
        let o = self.open.get_mut(&id).expect("just put there");
        o.shown = seen.is_some();
        if o.sound != Some((volume, muted)) {
            o.player.sound(volume, muted);
            o.sound = Some((volume, muted));
        }

        let says = o.player.state();
        if says.failed {
            return Err(o.player.why());
        }
        if !says.ready {
            return Ok(());
        }
        let second = |film: &zemacs_core::Video| (film.position / 1000, film.ended, film.duration);
        let was = second(film);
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
        // The clock under a film with no pictures to be drawn for.
        if was != second(film) {
            editor.touch();
        }
        Ok(())
    }

    /// The picture each film on screen is at, for the renderer.
    pub(crate) fn frames(&self) -> Vec<(BufferId, Arc<Frame>)> {
        self.open
            .iter()
            .filter(|(_, o)| o.shown)
            .filter_map(|(id, o)| Some((*id, o.player.frame()?)))
            .collect()
    }

    /// The longest the loop may sleep. Only a headless one has to come round for
    /// a player, and only while there is something it could say.
    pub(crate) fn park(&self) -> Option<Duration> {
        let busy = |o: &Open| !o.ready || o.seeking || o.going.0 > 0.0;
        (self.headless && self.open.values().any(busy)).then_some(HEADLESS_TURN)
    }

    /// Silence them all, on the way out: `_exit` runs no destructors.
    pub(crate) fn stop(&mut self) {
        self.open.clear();
    }
}

/// Every buffer in a pane somebody could be looking at.
fn seen(editor: &Editor, renderers: &[Renderer]) -> HashMap<BufferId, Seen> {
    let mut out = HashMap::new();
    for (i, (frame, renderer)) in editor.frames.iter().zip(renderers).enumerate() {
        let flags = WindowFlags::from(renderer.window().window_flags());
        if flags.intersects(WindowFlags::MINIMIZED | WindowFlags::HIDDEN) {
            continue;
        }
        let how = if flags.contains(WindowFlags::OCCLUDED) { Seen::Covered } else { Seen::Yes };
        // What a window over the whole frame hides is not among its panes.
        for pane in frame.panes(renderer.content_area()) {
            let buffer = match i == editor.focus_frame && pane.window == frame.current {
                // The live buffer, whose window can lag it within a turn.
                true => Some(editor.buffer.id),
                false => frame.window(pane.window).map(|w| w.buffer),
            };
            if let Some(id) = buffer {
                let best = out.entry(id).or_insert(how);
                *best = how.max(*best);
            }
        }
    }
    out
}

impl App {
    /// A press on the live buffer's film. What it means is Lisp's: `T` for the
    /// picture and a moment, in milliseconds, for a place on the bar. Answers
    /// whether there was one under the pointer.
    pub(crate) fn click_video(&self, editor: &Editor, frame: usize, x: i32, y: i32) -> bool {
        let Some(at) = self.renderers[frame].video_at(editor, frame, x, y) else { return false };
        self.call_lisp("%VIDEO-CLICK", &at.map_or("t".into(), |ms| ms.to_string()));
        true
    }
}
