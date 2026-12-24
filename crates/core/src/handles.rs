//! What Lisp holds by number: markers, overlays and bitmaps. The numbers are the
//! editor's, so none can name another buffer's by accident; the tables are each
//! buffer's own (`marker.rs`, `overlay.rs`), except the bitmaps, one cache for
//! the whole editor, which is swept when an overlay lets go of one.

use super::*;

impl Editor {
    /// A marker at `pos` in the live buffer, as a handle Lisp can hold.
    ///
    /// Ids are handed out per *editor* rather than per buffer, so a handle can
    /// never name a marker in the buffer you have since switched to: the answer
    /// for a marker belonging elsewhere is "gone", never someone else's offset.
    pub fn make_marker(&mut self, pos: usize, insertion: Insertion) -> MarkerId {
        let id = self.next_marker_id;
        self.next_marker_id += 1;
        let pos = pos.min(self.buffer.len_chars());
        self.buffer.markers.add(id, pos, insertion);
        id
    }

    /// Where a marker is now, or `None` if it was deleted, never existed, or
    /// belongs to a buffer that is not the live one.
    ///
    /// Clamped on the way out: the rope is replaced whole by undo and by a
    /// reload, so the buffer's current length has the last word on any position.
    pub fn marker_position(&self, id: MarkerId) -> Option<usize> {
        let n = self.buffer.len_chars();
        self.buffer.markers.position(id).map(|p| p.min(n))
    }

    pub fn set_marker(&mut self, id: MarkerId, pos: usize) {
        let pos = pos.min(self.buffer.len_chars());
        self.buffer.markers.set(id, pos);
    }

    pub fn delete_marker(&mut self, id: MarkerId) {
        self.buffer.markers.remove(id);
    }

    // --- overlays ---------------------------------------------------------
    //
    // Everything that *changes* one is an `EditorCommand::Overlay`, since it
    // needs no answer. These three are the exceptions: one hands a handle back,
    // and two are questions.

    /// An overlay over `[start, end)` in the live buffer, as a handle Lisp can
    /// hold. `0` — never a live overlay — for an empty or inverted range, which
    /// is what arithmetic in Lisp produces and not something to panic on.
    ///
    /// Ids come from the *editor*, like marker ids, so a handle can never name
    /// an overlay in the buffer you have since switched to.
    pub fn make_overlay(&mut self, start: usize, end: usize) -> OverlayId {
        self.make_overlay_in(self.buffer.id, start, end)
    }

    /// [`Editor::make_overlay`] in whichever buffer has that id, and `0` when
    /// none does. What a page redrawn from an answer needs: a debugger's panel is
    /// rewritten at every step, and it is never the buffer you are in then.
    pub fn make_overlay_in(&mut self, buffer: BufferId, start: usize, end: usize) -> OverlayId {
        let id = self.next_overlay_id;
        let Some(buf) = self.buffer_by_id_mut(buffer) else { return 0 };
        let n = buf.len_chars();
        let (start, end) = (start.min(n), end.min(n));
        if start >= end {
            return 0;
        }
        buf.overlays.add(id, start, end);
        self.next_overlay_id += 1;
        id
    }

    /// The buffer an overlay is in and its `(start, end)` there, live or not.
    /// [`Editor::overlay_span`] answers only for the live buffer, because a bare
    /// offset would be read as one into that; this says whose offsets they are.
    pub fn overlay_place(&self, id: OverlayId) -> Option<(&Buffer, usize, usize)> {
        self.buffers().find_map(|b| b.overlays.span(id).map(|(start, end)| (b, start, end)))
    }

    /// [`Editor::make_overlay`], with the payload set in the same call — see
    /// [`overlay::Overlays::add_with`] for why that is worth a second method.
    pub fn make_overlay_with(
        &mut self,
        start: usize,
        end: usize,
        f: impl FnOnce(&mut Overlay),
    ) -> OverlayId {
        let n = self.buffer.len_chars();
        let (start, end) = (start.min(n), end.min(n));
        if start >= end {
            return 0;
        }
        let id = self.next_overlay_id;
        self.next_overlay_id += 1;
        self.buffer.overlays.add_with(id, start, end, f);
        id
    }

    /// [`Editor::make_overlay_with`] in a buffer that need not be the live one.
    pub fn overlay_in(&mut self, buffer: BufferId, start: usize, end: usize, f: impl FnOnce(&mut Overlay)) {
        let id = self.next_overlay_id;
        self.next_overlay_id += 1;
        let Some(b) = self.buffer_by_id_mut(buffer) else { return };
        let n = b.len_chars();
        if start.min(n) < end.min(n) {
            b.overlays.add_with(id, start.min(n), end.min(n), f);
        }
    }

    /// `(start, end)` now, or `None` if it was deleted, never existed, or
    /// belongs to a buffer that is not the live one — the same contract
    /// [`Editor::marker_position`] has.
    pub fn overlay_span(&self, id: OverlayId) -> Option<(usize, usize)> {
        self.buffer.overlays.span(id)
    }

    /// Every overlay overlapping `[start, end)` of the live buffer, oldest
    /// first, as `(id, start, end)`.
    pub fn overlays_in(&self, start: usize, end: usize) -> Vec<(OverlayId, usize, usize)> {
        self.buffer
            .overlays
            .in_range(start, end)
            .map(|o| (o.id, o.start, o.end))
            .collect()
    }

    /// One overlay changed: off [`Editor::apply`]'s own path, because a mode
    /// writes these by the thousand and the end of `apply` measures two
    /// screenfuls of rows. Nothing here moves point (only a fold can hide it), and
    /// whether the view still holds it is asked once, by [`Editor::settle_view`].
    ///
    /// Ids are the editor's, not the buffer's, so an edit naming one the live
    /// buffer does not hold goes to the buffer that does. Without that, a mode
    /// that kept an overlay and touched it after a switch (show-paren's lit pair,
    /// org-modern's revealed markup) reached nothing, and the overlay stayed as it
    /// was in the buffer left behind. The live buffer is asked first, so the
    /// common case is one lookup.
    ///
    /// The sweep for bitmaps runs only when the overlay says it let go of one
    /// ([`overlay::Overlays::edit`]): it walks every buffer, and doing that on
    /// every delete made clearing a mode's overlays quadratic in the whole editor.
    pub(crate) fn apply_overlay(&mut self, edit: OverlayEdit) {
        let folds = matches!(edit, OverlayEdit::Fold(..));
        let elsewhere = edit
            .id()
            .filter(|&id| self.buffer.overlays.span(id).is_none())
            .and_then(|id| self.others.iter_mut().find(|b| b.overlays.span(id).is_some()));
        let live = elsewhere.is_none();
        let buffer = elsewhere.unwrap_or(&mut self.buffer);
        buffer.overlays.edit(edit);
        if buffer.overlays.take_dropped() {
            self.prune_images();
        }
        if live && folds {
            self.clamp_cursor();
        }
        self.view_stale |= live;
    }

    /// Remember a rendered bitmap under `id`, which the caller derived from
    /// whatever produced it. Already present is a no-op, which is the point:
    /// previewing the same fragment twice reuses the renderer's texture.
    pub fn add_image(&mut self, id: ImageId, image: Image) {
        self.images.entry(id).or_insert(image);
    }

    pub fn image(&self, id: ImageId) -> Option<&Image> {
        self.images.get(&id)
    }

    pub fn has_image(&self, id: ImageId) -> bool {
        self.images.contains_key(&id)
    }

    /// Whether *any* bitmap exists. One `is_empty` rather than a scan, and the
    /// renderer's guard against paying for images on a session that has none:
    /// counting the rows an image claims means walking a line's overlays a
    /// second time, and with nothing rasterised the answer is one row every
    /// time. True the moment anything is previewed, editor-wide rather than per
    /// buffer, which is the cheap and safe direction — a buffer with no
    /// fragments pays a scan it did not need rather than skipping one it did.
    pub fn has_images(&self) -> bool {
        !self.images.is_empty()
    }

    /// Drop bitmaps nothing in the editor still names.
    ///
    /// Three roots, and every one of them is a way a bitmap gets pointed at
    /// rather than a place bitmaps are kept:
    ///
    /// - the overlays of every buffer, which is where a LaTeX preview over text
    ///   lives;
    /// - the **scene** of every buffer, because a figure or an inline fragment
    ///   on a page is named by no overlay at all. Without this root a preview
    ///   that only a scene points at is dropped by the next prune — which is
    ///   triggered by deleting some *unrelated* overlay, in some other buffer —
    ///   and the page then paints an id that resolves to nothing;
    /// - the dashboard's logo, which belongs to the editor rather than to any
    ///   document, and would otherwise survive until the first prune and then
    ///   vanish.
    ///
    /// A miss in any of the three is the same shape of bug and it is not a
    /// crash: the image simply stops being drawn, some time later, for a reason
    /// nowhere near where it went.
    pub(crate) fn prune_images(&mut self) {
        if self.images.is_empty() {
            return;
        }
        let live: std::collections::HashSet<ImageId> = std::iter::once(&self.buffer)
            .chain(self.others.iter())
            .flat_map(|b| {
                let scene = b.scene.iter().flat_map(|s| scene::images(s).map(|(id, ..)| id));
                b.overlays.images().chain(scene)
            })
            .chain(self.dashboard.logo)
            .collect();
        self.images.retain(|id, _| live.contains(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{fresh, marked};

    #[test]
    fn a_marker_still_names_its_character_after_typing_in_front_of_it() {
        let (mut ed, m) = marked("alpha beta", 6);
        assert_eq!(ed.buffer.slice_string(6, 10), "beta");
        ed.apply(EditorCommand::MoveTo(0));
        ed.apply(EditorCommand::InsertText("xy".into()));
        assert_eq!(ed.marker_position(m), Some(8));
        assert_eq!(ed.buffer.slice_string(8, 12), "beta");
    }

    /// The reason every edit is a splice: a path that forgets to adjust is the
    /// bug markers exist to prevent, so each of them is checked by name.
    #[test]
    fn every_editing_command_moves_a_marker_that_follows_it() {
        let cases = [
            (vec![EditorCommand::InsertChar('z')], 6),
            (vec![EditorCommand::InsertText("zz".into())], 7),
            (vec![EditorCommand::InsertNewline], 6),
            (vec![EditorCommand::DeleteForward], 4),
            (vec![EditorCommand::DeleteRange(0, 2)], 3),
            (
                vec![EditorCommand::MoveTo(3), EditorCommand::DeleteBackward],
                4,
            ),
            (
                vec![
                    EditorCommand::SetRegister {
                        text: "pp".into(),
                        linewise: false,
                    },
                    EditorCommand::Paste { after: false },
                ],
                7,
            ),
        ];
        for (cmds, want) in cases {
            let (mut ed, m) = marked("abcdef", 5);
            for cmd in cmds.clone() {
                ed.apply(cmd);
            }
            assert_eq!(ed.marker_position(m), Some(want), "after {cmds:?}");
        }
    }

    #[test]
    fn a_marker_is_never_past_the_end_of_its_buffer() {
        let (mut ed, m) = marked("alpha beta", 10);
        ed.apply(EditorCommand::DeleteRange(0, 10));
        assert_eq!(ed.marker_position(m), Some(0));
        assert_eq!(ed.buffer.len_chars(), 0);
    }

    #[test]
    fn markers_belong_to_the_buffer_they_were_made_in() {
        let (mut ed, m) = marked("alpha", 3);
        ed.load("elsewhere", Some(PathBuf::from("/tmp/elsewhere")), None);
        assert_eq!(ed.marker_position(m), None, "another buffer's marker");
        // Editing the other buffer must not move it either.
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        ed.apply(EditorCommand::InsertText("xxxx".into()));
        ed.switch_buffer(1);
        assert_eq!(ed.buffer.text.to_string(), "alpha");
        assert_eq!(ed.marker_position(m), Some(3));
    }

    #[test]
    fn a_deleted_marker_reads_as_gone_rather_than_as_a_position() {
        let (mut ed, m) = marked("alpha", 3);
        ed.delete_marker(m);
        assert_eq!(ed.marker_position(m), None);
        // Deleting it twice, or a handle that was never a marker, is not an error.
        ed.delete_marker(m);
        ed.set_marker(m, 1);
        assert_eq!(ed.marker_position(m), None);
        assert_eq!(ed.marker_position(9999), None);
    }

    /// An overlay id is the editor's, so an edit naming one reaches it from
    /// any buffer: show-paren clears the pair it lit after you have switched
    /// away, rather than leaving it lit in the buffer behind you.
    #[test]
    fn an_overlay_is_edited_and_deleted_from_whichever_buffer_is_live() {
        let mut ed = Editor::new();
        ed.load("( one two )", None, None);
        let home = ed.buffer.id;
        let lit = ed.make_overlay(0, 1);
        ed.apply(EditorCommand::CreateBuffer("*elsewhere*".into()));
        assert_ne!(ed.buffer.id, home);

        ed.apply(EditorCommand::Overlay(OverlayEdit::Bold(lit, Some(true))));
        ed.switch_buffer_id(home);
        assert_eq!(ed.buffer.overlays()[0].bold, Some(true), "the edit reached it");

        ed.apply(EditorCommand::CreateBuffer("*again*".into()));
        ed.apply(EditorCommand::Overlay(OverlayEdit::Delete(lit)));
        ed.switch_buffer_id(home);
        assert_eq!(ed.overlay_span(lit), None, "and so did the delete");
    }

    /// A debugger's marks: made in a file you are not in, and asked where they
    /// have got to from anywhere.
    #[test]
    fn an_overlay_is_made_in_and_found_in_a_buffer_that_is_not_live() {
        let mut ed = Editor::new();
        ed.load("one\ntwo\nthree\n", None, None);
        let home = ed.buffer.id;
        ed.apply(EditorCommand::CreateBuffer("*elsewhere*".into()));
        let mark = ed.make_overlay_in(home, 4, 7);
        assert_ne!(mark, 0);
        assert!(ed.buffer.overlays().is_empty(), "not in the buffer that is live");
        assert_eq!(ed.overlay_span(mark), None, "an offset into another buffer is not one here");
        let place = |ed: &Editor| ed.overlay_place(mark).map(|(b, start, end)| (b.id, start, end));
        assert_eq!(place(&ed), Some((home, 4, 7)));

        let version = ed.buffer_by_id(home).unwrap().change_count();
        assert!(ed.replace_buffer_range(home, version, 0, 0, "zero\n"));
        assert_eq!(place(&ed), Some((home, 9, 12)), "it moved with its text");

        assert_eq!(ed.make_overlay_in(home, 4, 4), 0, "an empty range is no overlay");
        assert_eq!(ed.make_overlay_in(9999, 0, 1), 0, "and neither is one in no buffer");
        ed.apply(EditorCommand::Overlay(OverlayEdit::Delete(mark)));
        assert_eq!(place(&ed), None);
    }

    /// A bitmap a scene names and no overlay does survives the prune that some
    /// unrelated overlay's deletion triggers.
    ///
    /// The bug this is here for is quiet: the page keeps its `ImageId`, the
    /// image table stops resolving it, and the equation simply stops being
    /// drawn — some time after the edit that dropped it, in a buffer that had
    /// nothing to do with the page.
    #[test]
    fn deleting_an_overlay_does_not_drop_an_image_only_a_scene_still_names() {
        let mut ed = fresh("hello");
        let bitmap = |n| Image { width: n, height: n, depth: 0, rgba: vec![0; (n * n * 4) as usize] };
        ed.add_image(7, bitmap(10)); // the scene's figure
        ed.add_image(8, bitmap(12)); // an inline fragment on the same page
        ed.add_image(9, bitmap(14)); // nobody's, once the overlay below goes

        // An overlay naming an image, in the buffer that will hold the page —
        // and a *second* buffer with the scene on it, so the prune has to walk
        // more than the live one.
        let home = ed.buffer.id;
        let doomed = ed.make_overlay(0, 3);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(doomed, Some(9))));

        let mut scene = zemacs_gui::Scene::default();
        let figure = scene.push(zemacs_gui::Node::Image {
            image: 7,
            width: 10,
            height: 10,
            depth: 0,
        });
        let sentence = scene.push(zemacs_gui::Node::Text {
            runs: vec![zemacs_gui::Run::Image {
                image: 8,
                width: 12,
                height: 12,
                depth: 2,
                tag: None,
            }],
            align: zemacs_gui::Align::Start,
        });
        let root = scene.push(zemacs_gui::Node::Block(zemacs_gui::Block {
            children: vec![figure, sentence],
            ..Default::default()
        }));
        scene.set_root(root);
        ed.apply(EditorCommand::CreateBuffer("*page*".into()));
        ed.apply(EditorCommand::SetScene(Some(scene)));
        ed.switch_buffer_id(home);

        ed.apply(EditorCommand::Overlay(OverlayEdit::Delete(doomed)));
        assert!(ed.has_image(7), "the figure is named by the page");
        assert!(ed.has_image(8), "so is the fragment in the sentence");
        assert!(!ed.has_image(9), "and nothing at all names the overlay's");

        // The renderer's O(1) guard, asserted on the same events, because it is
        // what decides whether a line's overlays get walked for the rows an
        // image claimed at all: `false` while a bitmap is live is a display
        // equation the row count silently stops seeing, and `true` forever is a
        // scan every line of every buffer pays for nothing.
        assert!(ed.has_images(), "three bitmaps went in, two survived");
        assert!(!Editor::new().has_images(), "and a fresh editor has none");
    }

    /// Deleting the *text* under a preview frees its bitmap, not just deleting
    /// the overlay.
    ///
    /// The sweep used to hang off `EditorCommand::Overlay` alone, so the way you
    /// actually get rid of a preview — select the equation, `d`, the overlay
    /// collapses inside `splice` — left a few hundred KB and the renderer's
    /// texture for it sitting there until some unrelated overlay elsewhere
    /// happened to be deleted. Bounded, and still a leak with no upper bound
    /// anybody could name.
    #[test]
    fn deleting_the_text_under_a_preview_frees_its_bitmap() {
        let mut ed = fresh("hello world");
        ed.add_image(9, Image { width: 4, height: 4, depth: 0, rgba: vec![0; 64] });
        let preview = ed.make_overlay(0, 5);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(preview, Some(9))));
        assert!(ed.has_image(9));

        // A real splice over exactly the overlay's range, which is what a visual
        // selection and `d` comes down to.
        ed.apply(EditorCommand::DeleteRange(0, 5));
        assert_eq!(ed.buffer.overlays.span(preview), None, "the overlay went");
        assert!(!ed.has_image(9), "and its bitmap went with it");

        // Undo brings the text back but not the overlay — an overlay is not in
        // the snapshot — so the bitmap stays gone rather than coming back
        // unreferenced.
        ed.apply(EditorCommand::Undo);
        assert!(!ed.has_image(9));
    }

    /// Re-typesetting frees the bitmap it replaced.
    ///
    /// The sibling of the entry above, and it hid for the same reason in
    /// reverse: `Image(_, None)` was in the `drops` list and `Image(_, Some)`
    /// was not, so *clearing* a preview swept and *replacing* one did not. Every
    /// route that re-renders the same fragment — a theme change, a zoom, an edit
    /// inside `$…$` — goes through the second arm, so the leak was one per
    /// re-render of every equation on screen rather than a rarity.
    #[test]
    fn re_typesetting_a_preview_frees_the_bitmap_it_replaced() {
        let mut ed = fresh("hello world");
        ed.add_image(9, Image { width: 4, height: 4, depth: 0, rgba: vec![0; 64] });
        let preview = ed.make_overlay(0, 5);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(preview, Some(9))));

        // The same overlay, a second bitmap: nothing points at 9 any more, and
        // no overlay was dropped, so the text path's flag never fires for this.
        ed.add_image(10, Image { width: 8, height: 8, depth: 0, rgba: vec![0; 256] });
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(preview, Some(10))));
        assert!(!ed.has_image(9), "the bitmap it replaced went");
        assert!(ed.has_image(10), "and the one that replaced it stayed");
    }

    /// Regenerating a listing frees the bitmaps that were on the old one.
    ///
    /// `Buffer::adopt` drops every overlay at once, and `show_named` — which
    /// rebuilds a dired or magit listing in place — does not go through
    /// [`Editor::apply`], so the drain at the end of it never came here.
    ///
    /// `load` was the other suspect and turned out not to be one, which is worth
    /// recording so nobody "fixes" it: opening a file *stacks* the outgoing
    /// buffer unless it was pristine, so its overlays are still live in
    /// `others` and its bitmap is still named. Freeing there would be the bug.
    #[test]
    fn regenerating_a_listing_frees_the_bitmaps_that_were_on_it() {
        let mut ed = fresh("listing");
        ed.add_image(11, Image { width: 4, height: 4, depth: 0, rgba: vec![0; 64] });
        let mark = ed.make_overlay(0, 4);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(mark, Some(11))));
        assert!(ed.has_image(11));

        ed.show_named(BufferKind::Text, None, "regenerated");
        assert!(!ed.has_image(11), "a regenerated listing keeps none of its marks");
    }

    /// The buffer a file-open pushed aside keeps its previews, because it keeps
    /// its overlays — see the note above. The other half of that pair.
    #[test]
    fn a_stacked_buffer_keeps_the_preview_that_was_on_it() {
        let mut ed = fresh("$x^2$ and more");
        ed.add_image(9, Image { width: 4, height: 4, depth: 0, rgba: vec![0; 64] });
        let preview = ed.make_overlay(0, 5);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(preview, Some(9))));

        ed.load("something else entirely", None, None);
        assert!(ed.has_image(9), "the buffer it belongs to is stacked, not gone");
    }

    /// The other half of the policy: an edit that dropped *nothing* must not pay
    /// for the sweep, and must not lose a bitmap to it either.
    #[test]
    fn an_ordinary_edit_leaves_every_bitmap_alone() {
        let mut ed = fresh("hello world");
        ed.add_image(9, Image { width: 4, height: 4, depth: 0, rgba: vec![0; 64] });
        let preview = ed.make_overlay(6, 11);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(preview, Some(9))));

        ed.apply(EditorCommand::InsertAt(0, "say ".into()));
        assert!(!ed.buffer.overlays.take_dropped(), "nothing collapsed");
        assert!(ed.has_image(9), "so nothing was swept");
        assert_eq!(ed.buffer.overlays.span(preview), Some((10, 15)));
    }

    /// Clearing a mode's overlays one at a time leaves the image table exactly
    /// right — nothing leaked, nothing swept that something still names.
    ///
    /// The shape of `(mapc #'delete-overlay ovs)` in `org-modern.lisp` and
    /// `org-latex.lisp`, and the reason the sweep is armed per *overlay* rather
    /// than per delete: almost none of these carries a bitmap, so almost none of
    /// them may cost a walk over every buffer — but the two that do must still
    /// free theirs, and the walk they arm must not take the page's figure or the
    /// dashboard's logo with it.
    #[test]
    fn clearing_a_thousand_overlays_leaves_the_image_table_exact() {
        let mut ed = Editor::new();
        let bitmap = |n| Image { width: n, height: n, depth: 0, rgba: vec![0; (n * n * 4) as usize] };
        for id in 1..=5 {
            ed.add_image(id, bitmap(4));
        }
        ed.dashboard.logo = Some(1); // the editor's own, owned by no document

        // A second document holding a page, so the sweep has more than the live
        // buffer to walk and something to wrongly free.
        ed.apply(EditorCommand::CreateBuffer("*page*".into()));
        let mut scene = zemacs_gui::Scene::default();
        let figure = scene.push(zemacs_gui::Node::Image { image: 2, width: 4, height: 4, depth: 0 });
        scene.set_root(figure);
        ed.apply(EditorCommand::SetScene(Some(scene)));

        ed.apply(EditorCommand::CreateBuffer("*doc*".into()));
        ed.apply(EditorCommand::InsertText("x".repeat(4100)));
        // A preview that survives the clear, because nothing deletes it.
        let keeper = ed.make_overlay(0, 4);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(keeper, Some(3))));

        // A thousand plain overlays, two of them previews, cleared oldest-first.
        let mut doomed = Vec::new();
        for i in 0..1000 {
            let ov = ed.make_overlay(i * 4 + 8, i * 4 + 12);
            if i == 250 {
                ed.apply(EditorCommand::Overlay(OverlayEdit::Image(ov, Some(4))));
            }
            if i == 750 {
                ed.apply(EditorCommand::Overlay(OverlayEdit::Image(ov, Some(5))));
            }
            doomed.push(ov);
        }
        assert!((1..=5).all(|id| ed.has_image(id)), "all five are named");

        for ov in doomed {
            ed.apply(EditorCommand::Overlay(OverlayEdit::Delete(ov)));
        }

        assert_eq!(ed.buffer.overlays().len(), 1, "only the keeper is left");
        assert!(ed.has_image(1), "the dashboard's logo belongs to no document");
        assert!(ed.has_image(2), "the other buffer's page still names its figure");
        assert!(ed.has_image(3), "the preview nobody deleted keeps its bitmap");
        assert!(!ed.has_image(4), "the deleted preview's bitmap went");
        assert!(!ed.has_image(5), "and so did the second one's");
    }
}
