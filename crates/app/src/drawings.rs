//! The pointer on a drawing, told to Lisp: what a click on a shape means, and where a
//! hand that hovers or drags is, in the units the drawing was written in.
//!
//! A mouse reports itself hundreds of times a second and the image runs one form at a
//! time, so places are not queued one behind another: until the image has caught up
//! only the newest is kept. A press and a release are never dropped.

use super::*;
use zemacs_render::DrawingTag;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Over,
    Out,
    Down,
    Move,
    Up,
}

impl Phase {
    fn word(self) -> &'static str {
        match self {
            Phase::Over => ":over",
            Phase::Out => ":out",
            Phase::Down => ":down",
            Phase::Move => ":move",
            Phase::Up => ":up",
        }
    }

    /// Whether only the newest of a run of them matters.
    fn passing(self) -> bool {
        matches!(self, Phase::Over | Phase::Move)
    }
}

type Told = (Phase, DrawingTag, f32, f32);

/// What Lisp has yet to be told.
#[derive(Default)]
pub(crate) struct Hand {
    told: Vec<Told>,
    /// The canvas the pointer is over, of those that want to know.
    over: Option<DrawingTag>,
    /// It went down on one that is dragged on, in this frame.
    down: Option<usize>,
    /// The shape it went down on, which is clicked if it comes up there too.
    pressed: Option<DrawingTag>,
}

impl Hand {
    fn tell(&mut self, phase: Phase, tag: DrawingTag, x: f32, y: f32) {
        if let Some(last) = self.told.last_mut().filter(|l| (l.0, l.1) == (phase, tag) && phase.passing()) {
            return *last = (phase, tag, x, y);
        }
        self.told.push((phase, tag, x, y));
    }
}

impl App {
    /// Whether frame `i` shows a page under `(x, y)`, which is where drawings are.
    fn page_under(&self, editor: &Editor, i: usize, x: i32, y: i32) -> bool {
        let area = self.renderers[i].content_area();
        let window = editor.frames[i].window_at(area, x, y).and_then(|w| editor.frames[i].window(w));
        window.and_then(|w| editor.buffer_by_id(w.buffer)).is_some_and(|b| b.scene.is_some())
    }

    /// The button went down at `(x, y)`. Answers whether it was on a shape that means
    /// something: the page's own boxes are asked only when it was not.
    pub(crate) fn press_drawing(&mut self, editor: &Editor, i: usize, (x, y): (i32, i32)) -> bool {
        if !self.page_under(editor, i, x, y) {
            return false;
        }
        self.renderers[i].point_at(Some((x, y)));
        let tag = self.renderers[i].drawing_at(x, y).flatten();
        if tag.is_none() {
            if let Some((tag, px, py)) = self.renderers[i].drawing_point(x, y, Some(true)).filter(|_| self.renderers[i].drawing_held()) {
                self.hand.down = Some(i);
                self.hand.tell(Phase::Down, tag, px, py);
            }
        }
        self.hand.pressed = tag;
        tag.is_some()
    }

    /// The pointer moved to `(x, y)`, with the button down or not.
    pub(crate) fn move_on_drawing(&mut self, editor: &Editor, i: usize, (x, y): (i32, i32)) {
        if self.hand.down == Some(i) {
            if let Some((tag, px, py)) = self.renderers[i].drawing_point(x, y, None) {
                self.hand.tell(Phase::Move, tag, px, py);
            }
            return;
        }
        let at = match self.page_under(editor, i, x, y) {
            true => self.renderers[i].drawing_point(x, y, None),
            false => None,
        };
        let over = at.map(|a| a.0);
        if let Some(was) = self.hand.over.filter(|w| Some(*w) != over) {
            self.hand.tell(Phase::Out, was, 0.0, 0.0);
        }
        self.hand.over = over;
        if let Some((tag, px, py)) = at {
            self.hand.tell(Phase::Over, tag, px, py);
        }
    }

    /// The button came up at `(x, y)` of frame `i`: the shape that was clicked, if it
    /// went down on one and is still there.
    pub(crate) fn release_drawing(&mut self, i: usize, (x, y): (i32, i32)) -> Option<DrawingTag> {
        if let Some(r) = self.hand.down.take().and_then(|i| self.renderers.get_mut(i)) {
            if let Some((tag, px, py)) = r.drawing_point(x, y, Some(false)) {
                self.hand.tell(Phase::Up, tag, px, py);
            }
        }
        let tag = self.hand.pressed.take()?;
        (self.renderers.get(i)?.drawing_at(x, y).flatten() == Some(tag)).then_some(tag)
    }

    /// The pointer left the window.
    pub(crate) fn leave_drawing(&mut self) {
        if let Some(was) = self.hand.over.take() {
            self.hand.tell(Phase::Out, was, 0.0, 0.0);
        }
    }

    /// Once a turn of the loop: pass on what there is, if the image is free to hear
    /// it. When it is not, its finishing brings the loop round again.
    pub(crate) fn tell_hand(&mut self) {
        if self.hand.told.is_empty() || !self.lisp.settled() {
            return;
        }
        for (phase, tag, x, y) in std::mem::take(&mut self.hand.told) {
            self.call_lisp("%SCENE-POINT", &format!("{tag} {x:.3} {y:.3} {}", phase.word()));
        }
    }

    /// Whether [`App::tell_hand`] has something left to say.
    pub(crate) fn hand_waits(&self) -> bool {
        !self.hand.told.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_the_places_passed_only_the_newest_is_told_and_every_press_is() {
        let mut h = Hand::default();
        h.tell(Phase::Over, 1, 0.0, 0.0);
        h.tell(Phase::Over, 1, 5.0, 0.0);
        h.tell(Phase::Down, 2, 5.0, 0.0);
        for x in 0..9 {
            h.tell(Phase::Move, 2, x as f32, 1.0);
        }
        h.tell(Phase::Up, 2, 9.0, 1.0);
        h.tell(Phase::Down, 2, 9.0, 1.0);
        let told: Vec<(Phase, f32)> = h.told.iter().map(|t| (t.0, t.2)).collect();
        assert_eq!(told, [(Phase::Over, 5.0), (Phase::Down, 5.0), (Phase::Move, 8.0), (Phase::Up, 9.0), (Phase::Down, 9.0)]);
    }
}
