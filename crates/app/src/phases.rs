//! The rest of one loop iteration: how long to park, [`App::housekeep`],
//! [`App::draw`] and [`App::present`], and the title each OS window is given.

use super::*;

/// How long a frame may go undrawn when [`Editor::generation`] says nothing has
/// changed.
///
/// The safety net under the skip, and not a frame clock: nothing the user does
/// waits for it, because everything the user does moves the generation. What it
/// bounds is the cost of a *missing* `touch` — a writer added later in this
/// layer that reaches around `apply` and forgets to say so. Half a second of a
/// stale pane is a lag somebody notices and reports; a pane that silently stops
/// updating is the bug nobody can describe.
///
/// Half a second used to be the number here, and it was chosen against a loop
/// that woke sixty times a second anyway — two draws against sixty was a
/// rounding error. It is not one any more. With the loop parked until something
/// happens ([`App::park_ms`]) this net *is* the idle cost of the editor:
/// measured at HEAD, an idle window spent 1.2 ms drawing and 1.0 ms in a
/// present that the digest then discarded, per wakeup, for around 1.6% of a
/// core doing nothing — all of it this.
///
/// Two seconds cost a quarter of that, and was still the only thing drawing an
/// idle, focused window. Thirty is the honest trade: every known writer now
/// touches the generation or wakes the loop, so this net fires only on a bug —
/// and a bug that leaves a pane thirty seconds stale is noticed later than one
/// that leaves it two, but it is still noticed, and the fix is still "find the
/// writer that forgot to `touch`". What it no longer is, is a quarter of the
/// idle cost. It is also off altogether while the window is not focused — see
/// the `due` line in the loop.
pub(crate) const DRAW_AT_LEAST: Duration = Duration::from_secs(30);

/// How soon after a frame that was drawn and was the one already there another is
/// drawn because Lisp has written something. One that is shown waits for the display,
/// which is what paces everything else, and this one waited for nothing.
pub(crate) const WASTED_EVERY: Duration = Duration::from_millis(4);

/// The longest a frame waits for Lisp to finish a redraw it is part-way
/// through. See `zemacs_core::frame_held`.
pub(crate) const LISP_HOLD: Duration = Duration::from_millis(32);

/// The longest the loop will park without being woken, and the floor under
/// [`App::park_ms`]. See its header for what it is a net against.
const MAX_PARK: Duration = Duration::from_secs(1);

/// The glide's time constant: how long a wheel notch takes to spend about two
/// thirds of its distance. Short enough that the view still answers the hand,
/// long enough that a notch reads as motion rather than as a jump — and since
/// each notch adds to what is left, a fast spin builds speed instead of
/// queueing jumps.
pub(crate) const GLIDE_TAU: f32 = 0.06;

/// The same for a trackpad, whose deltas the system has already smoothed: a
/// frame or so, so the text stays under the finger. Not zero, because the
/// slowest move of a finger is several pixels of text at our three rows a
/// notch, and spent whole those are steps the eye can count.
pub(crate) const TRACKPAD_TAU: f32 = 0.015;

/// How long after a trackpad's last movement a whole delta is still its own.
const GESTURE: Duration = Duration::from_millis(200);

/// Which of the two a wheel delta of `y` is spent at, when `last` is what the
/// one before it was and the glide last moved `since` ago.
///
/// SDL does not name the device, but on macOS the number does: a wheel's notch
/// is rounded up to a whole tick and a trackpad's points arrive divided by ten.
/// Every tenth point is whole as well, so one of those in the middle of a
/// gesture belongs to the gesture.
pub(crate) fn wheel_tau(y: f32, last: f32, since: Duration) -> f32 {
    if y.fract() != 0.0 || (last == TRACKPAD_TAU && since < GESTURE) {
        TRACKPAD_TAU
    } else {
        GLIDE_TAU
    }
}

impl App {
    /// Spend part of the wheel distance not yet scrolled, in proportion to the
    /// time since the last frame. Draws come from the generation this touches,
    /// and are paced by the present, so this runs once per display frame while
    /// there is distance left; [`App::park_ms`] keeps the loop from parking.
    pub(crate) fn glide(&mut self, editor: &mut Editor) {
        if self.glide == 0.0 {
            return;
        }
        // Capped, so a frame that stalled does not spend the whole notch at once.
        let mut dt = self.glide_at.elapsed().as_secs_f32().min(1.0 / 30.0);
        if self.glide_tau == TRACKPAD_TAU {
            dt = dt.max(1.0 / 120.0); // the frame a finger moves in is one that moves
        }
        self.glide_at = Instant::now();
        let mut px = (self.glide * (1.0 - (-dt / self.glide_tau).exp())).round() as i32;
        if px == 0 && self.glide.abs() >= 0.5 {
            px = self.glide.signum() as i32; // the tail, a pixel a frame
        }
        self.glide -= px as f32;
        if self.glide.abs() < 0.5 {
            self.glide = 0.0;
        }
        let view = |e: &Editor| (e.view.scroll, e.view.scroll_row, e.view.scroll_px);
        let before = view(editor);
        self.dispatch(editor, EditorCommand::ScrollPixels(px));
        if view(editor) == before {
            self.glide = 0.0; // against an end of the document: nothing left to spend
        }
    }
}

/// How long a dashboard nobody touches goes on moving. Past it the picture
/// holds still: an editor left on its start screen overnight should cost what
/// an editor left on a file does.
const ART_FOR: Duration = Duration::from_secs(300);

/// A frame of the picture stays up for at least this many times what drawing it
/// took, which is the most of this thread it can have: one part in ten.
const ART_SHARE: u32 = 10;

/// How long a window must keep its size before the scene is drawn again for it.
const ART_SETTLE: Duration = Duration::from_millis(200);

/// Where [`App::play_art`] has got to.
pub(crate) struct Picture {
    /// When the frame on screen went up, and when to look again: `None` while
    /// nobody can see it.
    at: Instant,
    due: Option<Instant>,
    /// The picture and the stage the frames are wanted for, and since when.
    want: (u64, Option<zemacs_render::Stage>),
    since: Instant,
    /// Whether the window was the same size for the one before it.
    still: bool,
    /// How many answers had arrived when Lisp was last asked for that; `None`
    /// before it has been.
    asked: Option<u64>,
}

impl Default for Picture {
    fn default() -> Self {
        let now = Instant::now();
        Picture { at: now, due: None, want: (0, None), since: now, still: false, asked: None }
    }
}

impl App {
    /// Play the theme's picture: have Lisp draw what is missing of it, and turn
    /// it to the next frame when that is due.
    ///
    /// The picture is the least important thing the editor does, and is held to
    /// that in four places:
    ///
    /// - Nothing happens, here or in the image, until a focused window shows the
    ///   dashboard. Starting on a file, or trying themes over one, draws nothing.
    /// - Lisp is asked for a few milliseconds' worth of frames at a time and
    ///   asked again when they land, so a key bound to Lisp waits for a slice of
    ///   a picture and never for all of one. Every question is answered at most
    ///   once and every answer raises at most one question, so they cannot pile
    ///   up behind a slow form.
    /// - Playing never calls the image at all.
    /// - A frame that was slow to draw stays up longer ([`ART_SHARE`]), so a big
    ///   window on a busy machine gets a slower picture and not a slower editor.
    ///
    /// Called after the draw, which is what measures the stage.
    pub(crate) fn play_art(&mut self, editor: &mut Editor) {
        self.picture.due = None;
        // Going to another buffer is walking away from the machine.
        if editor.buffer.kind != BufferKind::Dashboard {
            editor.dashboard.stop_playing();
        }
        let watched = self.focused
            && self.last_input.elapsed() < ART_FOR
            && editor.settings.theme_animation
            && editor.dashboard_visible();
        let Some(art) = editor.dashboard.art.as_mut().filter(|_| watched) else {
            return;
        };
        // ponytail: one size of scene, the first window's that has a dashboard on
        // a stage. A second one of another size shows it centred and cut off.
        let stage = self.renderers.iter().find_map(zemacs_render::Renderer::stage).filter(|_| art.full);
        if art.play.is_some() {
            return self.play_game(editor, stage);
        }
        if art.full && stage.is_none() {
            return; // the pane is too small for one
        }
        if art.complete() && !self.renderers.iter().any(zemacs_render::Renderer::pictured) {
            return; // or too narrow, which is known once all of it is here
        }
        let now = Instant::now();
        if self.picture.want != (art.serial, stage) {
            let size = |stage: Option<zemacs_render::Stage>| stage.map(|s| (s.cols, s.rows));
            self.picture.still = size(self.picture.want.1) == size(stage);
            self.picture.want = (art.serial, stage);
            self.picture.since = now;
            self.picture.asked = None;
        }
        // A window being dragged to a new size is a new stage every frame: wait
        // for it to stop. A picture nobody has seen any of is wanted at once, and so
        // is one whose menu alone is another shape, as in the other style of it:
        // whoever stands on the menu is in the air until this one comes.
        let settled = match art.frames.is_empty() || self.picture.still {
            true => now,
            false => self.picture.since + ART_SETTLE,
        };
        let ask = match self.picture.asked {
            None => now >= settled,
            Some(chunks) => !art.complete() && art.chunks != chunks,
        };
        if ask {
            self.picture.asked = Some(art.chunks);
            self.lisp.eval(match stage {
                None => "(%draw-theme-art)".into(),
                Some(s) => format!(
                    "(%draw-theme-art {} {} '({} {} {} {}))",
                    s.cols, s.rows, s.menu.x, s.menu.y, s.menu.w, s.menu.h
                ),
            });
        }
        let mut due = self.picture.at + Duration::from_millis(art.ms).max(self.draw_cost * ART_SHARE);
        if now >= due && art.frames.len() > 1 {
            // One frame, however late: a picture that jumps to catch up is worse
            // than one that ran slow for a moment.
            art.turn();
            self.picture.at = now;
            due = now; // the draw it is owed
            editor.touch();
        }
        if self.picture.asked.is_none() {
            due = due.min(settled);
        }
        self.picture.due = Some(due);
    }

    /// A turn of the game in the theme's picture, when one is due.
    ///
    /// The one time a picture calls the image for every frame, and only while
    /// somebody plays. It is asked as the loop's frames are: one question at a
    /// time, the next when the answer is in and its time has come. So a slow form
    /// holds the game up rather than leaving it a queue of turns to hurry through,
    /// and with a prompt open over it, or the window behind another, it waits.
    fn play_game(&mut self, editor: &mut Editor, stage: Option<zemacs_render::Stage>) {
        if !editor.playing() {
            return;
        }
        let Some(art) = editor.dashboard.art.as_mut() else { return };
        if art.full && stage.is_none() {
            editor.dashboard.stop_playing();
            editor.apply(EditorCommand::Message("the window is too small to play in".into()));
            return;
        }
        let now = Instant::now();
        if self.picture.want.0 != art.serial {
            // No stage, so that the loop is drawn for the right one afterwards.
            self.picture.want = (art.serial, None);
            self.picture.asked = None;
        }
        let turn = Duration::from_millis(art.play_ms.unwrap_or(art.ms));
        let due = self.picture.at + turn;
        let answered = self.picture.asked != Some(art.chunks);
        if !answered || now < due {
            // The answer wakes the loop; the time is only for a turn that came
            // back early.
            self.picture.due = Some(if answered { due } else { now + turn });
            return;
        }
        // Counted from when it was due, or a loop that comes round a millisecond
        // late each time plays a slower game.
        self.picture.at = if now - due < turn { due } else { now };
        self.picture.asked = Some(art.chunks);
        self.picture.due = Some(self.picture.at + turn);
        let Some(play) = art.play.as_mut() else { return };
        let names = |keys: &[Key]| {
            keys.iter().map(|k| zemacs_core::query::lisp_string(&k.token())).collect::<Vec<_>>().join(" ")
        };
        let new = if std::mem::replace(&mut play.begun, true) { "nil" } else { "t" };
        let pressed = names(&std::mem::take(&mut play.pressed));
        let held = names(&held_keys());
        let stage = stage.filter(|_| art.full).map_or(String::new(), |s| {
            format!(" {} {} '({} {} {} {})", s.cols, s.rows, s.menu.x, s.menu.y, s.menu.w, s.menu.h)
        });
        self.lisp.eval(format!("(%play-theme-art {new} '({pressed}) '({held}){stage})"));
    }

    /// How long the loop may park in `SDL_WaitEventTimeout` before it has to
    /// come round on its own.
    ///
    /// This used to be one display frame, always, and it was the whole idle
    /// cost of the editor: sixty wakeups a second — a hundred and twenty on a
    /// 120 Hz panel — each one taking the editor's lock, draining an empty
    /// queue and finding nothing, for as long as the process lived. Everything
    /// a *person* does raises an SDL event and always did; what the frame clock
    /// was standing in for was everything a *thread* does, and threads now say
    /// so themselves through `zemacs_core::wake`.
    ///
    /// So what is left to wake for is timers, and the answer is "when the first
    /// of them is due". Three of them: the auto-save sweep, the revert sweep,
    /// and the `DRAW_AT_LEAST` net — which only counts while somebody is
    /// looking, because that is the only condition it exists under.
    ///
    /// The PTY used to be the exception — alacritty's reader thread hands the
    /// grid over through its own lock, and only `Term::sync` noticed — so while
    /// a session existed this stayed a display frame, which is to say a shell
    /// prompt nobody was typing at cost sixty wakeups a second for the rest of
    /// the session. The child printing now wakes the loop itself, through
    /// `zemacs_term::set_waker`, and so does a `:!` finishing.
    ///
    /// `MAX_PARK` is the floor under the whole scheme, in the same spirit as
    /// `DRAW_AT_LEAST` above it: a producer added later that forgets to wake
    /// costs a second of staleness — a lag somebody notices and reports —
    /// rather than a pane that never updates again, which is the bug nobody can
    /// describe.
    /// Where `M-x new-frame` becomes a window. Core pushes the frame, the
    /// loop notices it has no renderer for it. Emacs spells extra frames
    /// `<2>`, `<3>`; so do we, so they are tellable apart in the dock. A restart
    /// opens its frames `hidden`, to be shown once the session is drawn.
    pub(crate) fn open_frames(&mut self, editor: &mut Editor, hidden: bool) -> anyhow::Result<()> {
        while self.renderers.len() < editor.frames.len() {
            let title = format!("zemacs <{}>", self.renderers.len() + 1);
            let mut renderer = Renderer::open(&self.sdl, &title, WINDOW_W, WINDOW_H, hidden)?;
            // Keys are routed to `focus_frame`, not to whichever window the OS
            // considers frontmost, so a new frame has to claim it here. macOS
            // does not always send `FocusGained` for a window the application
            // opened itself, and without this every keystroke kept going to the
            // frame you opened the new one *from*.
            renderer.focus();
            editor.focus_frame = self.renderers.len();
            self.renderers.push(renderer);
            // Text input is per-window in SDL3, and this one was born with
            // SDL's default rather than the editor's mode — so a frame opened
            // from Insert mode would take keys and compose nothing.
            self.apply_text_input(self.text_input_on);
        }
        Ok(())
    }

    pub(crate) fn park_ms(&self) -> u32 {
        // Either end of a restart is watching for something no event announces:
        // a file appearing, a child exiting, the image going quiet.
        if self.handoff.is_some() || self.arrival.is_some() {
            return crate::restart::RESTART_POLL_MS;
        }
        // A held frame is owed at the end of the hold even if Lisp, past it,
        // writes nothing more to wake us.
        if zemacs_core::frame_held(LISP_HOLD) {
            return LISP_HOLD.as_millis() as u32;
        }
        if self.glide != 0.0 || self.renderers.iter().any(Renderer::moving) {
            return 1; // mid-glide or mid-slide: the next frame is due now
        }
        let until = |since: Instant, every: Duration| every.saturating_sub(since.elapsed());
        let mut next = until(self.last_autosave, AUTOSAVE_EVERY)
            .min(until(self.last_revert, self.revert_every()));
        if self.focused {
            next = next.min(until(self.last_draw, DRAW_AT_LEAST));
        }
        if let Some(due) = self.held.due() {
            next = next.min(due.saturating_duration_since(Instant::now()));
        }
        if let Some(due) = self.picture.due {
            next = next.min(due.saturating_duration_since(Instant::now()));
        }
        // The other half of a blink, or a scroll bar that has been up long enough.
        if let Some(due) = self.renderers.iter().filter_map(Renderer::due).min() {
            next = next.min(due.saturating_duration_since(Instant::now()));
        }
        if self.hand_waits() {
            next = next.min(Duration::from_millis(8));
        }
        if let Some(due) = self.gutter.park() {
            next = next.min(due);
        }
        if let Some(due) = self.videos.park() {
            next = next.min(due);
        }
        (next.as_millis() as u32).clamp(1, MAX_PARK.as_millis() as u32)
    }

    /// The per-frame housekeeping: everything core holds but cannot fill in
    /// itself.
    ///
    /// One phase and not eight because they are all the same shape and all have
    /// the same reason — core does no IO, owns no window and has no parser, and
    /// this is the one layer with all three. The order is the order they depend
    /// on each other in, which is the only thing that stops them being eight
    /// separate methods: a frame gets its window before a terminal inside it is
    /// measured against the pane it now has.
    pub(crate) fn housekeep(
        &mut self,
        editor: &mut Editor,
        highlighter: &zemacs_syntax::Worker,
    ) -> anyhow::Result<()> {
        // First, because a reply can replace the whole document — the highlight
        // adoption and the parse request below should see the buffer this frame
        // rather than the next one.
        self.remote.poll(editor, &mut self.dired, &mut self.project);

        // ...and immediately after it, because dired owns no ssh worker and no
        // buffers: it sets a field and someone else spends it. Here rather than
        // under `EditorCommand::Dired`, where the listing's ask used to be
        // drained, because every *write* verb reaches dired through
        // `EditorCommand::Confirmed` or through the file prompt instead — so a
        // per-arm drain was a request that sat unsent until the next unrelated
        // verb, and a verb added later through a fourth door would have been
        // unsent again. Once a frame, unconditionally, is the shape that cannot
        // be arrived at from the wrong side. See [`Remote::take_from`].
        // Files on disk are looked at when the watcher says one changed, and
        // every so often in case it could not: a file open here, and further
        // down a directory that is listed.
        let sweep = self.revert_watch.watch.take_fired() || self.last_revert.elapsed() >= self.revert_every();
        self.follow_drop(editor);
        self.dired.attend(editor, sweep);
        if let Some(path) = self.dired.open_file.take() {
            open_file(editor, &path, &self.init_path, &mut self.remote);
        }
        if let Some(path) = self.dired.open_with.take() {
            self.call_lisp("%DIRED-OPEN", &zemacs_rpc::lisp::string(&path.to_string_lossy()));
        }
        if std::mem::take(&mut self.dired.want_draw) {
            self.call_lisp("%DIRED-DRAW", "");
        }
        self.remote.take_from(&mut self.dired);

        refresh_file_completions(editor, &mut self.last_file_query, &mut self.remote);
        refresh_grep(editor, &mut self.grep);
        let (grep, project) = (&self.grep, &self.project);
        refresh_preview(editor, |ed| match &grep.shown {
            Some((root, _)) => root.clone(),
            None => project.search_root(ed),
        });

        adopt_highlights(editor, highlighter);

        highlight_completion_doc(editor);

        self.open_frames(editor, false)?;
        self.videos.sync(editor, &self.renderers);

        // Each OS window named for what its frame is showing. A buffer with no
        // path — a terminal, magit, the dashboard — leaves the name as it was,
        // so an agent's frame still says which project it is working in.
        for (i, renderer) in self.renderers.iter_mut().enumerate() {
            let Some(path) = frame_path(editor, i) else {
                continue;
            };
            if let Some(title) = self.titles.get(path) {
                renderer.set_title(title);
                continue;
            }
            let (title, settled) = frame_title(path, &self.remote.roots);
            renderer.set_title(&title);
            if settled {
                self.titles.insert(path.to_path_buf(), title);
            }
        }

        // Size each session to the pane it is actually shown in, then let them
        // all catch up. `sync` is also what answers a child's queries, so it has
        // to run every frame whether or not the terminal is on screen — a
        // program asking how big its window is blocks until it is told, and a
        // background agent that nobody polls is a background agent that hangs.
        //
        // Measured out here because `Term` owns no renderer: it says which
        // buffers it has, this says how big each one's pane is.
        if self.term.is_live() {
            let sizes: Vec<(zemacs_core::BufferId, usize, usize)> = self
                .term
                .buffers()
                .into_iter()
                .map(|id| {
                    let (cols, rows) = terminal_size(editor, &self.renderers, id);
                    (id, cols, rows)
                })
                .collect();
            self.term.sync(editor, &sizes);
        }

        // Wall-clock rather than keystroke-counted: the loop already runs at
        // vsync, so an elapsed check is free, and a crash costs at most this
        // interval's worth of typing either way. What this costs the loop is a
        // copy per modified buffer and nothing else — the writes leave on
        // `autosave_queue`, which is what keeps a big buffer on a slow disk from
        // being a hitch every thirty seconds.
        if self.last_autosave.elapsed() >= AUTOSAVE_EVERY {
            autosave_all(editor);
            self.last_autosave = Instant::now();
        }

        // Same shape, same argument, one order of magnitude more often: this one
        // is a `stat` rather than a write, and five seconds is how long a file
        // is allowed to be stale on screen.
        //
        // ...or at once, when the watcher says a file changed: an agent's edit
        // should be on screen within a frame, not within a tick.
        if sweep {
            self.revert_watch.also = self.gutter.watched();
            self.revert_watch.also.extend(self.dired.watched());
            self.revert_watch.also.extend(self.magit.watched());
            self.revert_watch.poll(editor);
            self.gutter.check_indexes();
            self.magit.sweep();
            self.last_revert = Instant::now();
        }
        // After the sweep, so a file it just reread is asked about as it now is.
        self.gutter.poll(editor);
        self.magit.poll(editor);
        self.after_magit(editor);

        // After the whole batch, so a yank and the delete before it push once
        // rather than twice — the register only has to be right by the time
        // anyone outside can ask.
        self.clipboard.push(editor);
        Ok(())
    }

    /// Draw every window, and answer how many draw calls it took.
    ///
    /// Every window, every iteration, and `render` syncs the font itself.
    /// Drawing is the cheap half — measured at 2.4 ms for a full screen of
    /// text, against 14 ms of vertical blank below — so nothing here is
    /// conditional. What it produces besides pixels is a digest of every draw
    /// call it made, which is what lets the present be skipped.
    ///
    /// This used to carry a `ponytail:` saying an idle editor redraws at the
    /// refresh rate anyway and throws the frame away, with "core stamping a
    /// generation on every mutation" as the upgrade. **That upgrade landed**,
    /// and the note outlived it: the caller gates on `editor.generation`, which
    /// is the one signal that also catches a Lisp primitive editing the buffer
    /// through the shared mutex, and an idle loop now skips the draw as well as
    /// the present. Measured idle at HEAD: 0.0 presents per iteration, 0.02 ms
    /// of draw averaged, and 16.2 ms of a 16.3 ms iteration parked in
    /// `wait_event_timeout`. `DRAW_AT_LEAST` is the safety net underneath it.
    ///
    /// The scroll fixup at the top is `settle_scene`, which core cannot do for itself: a scene is swapped in whole and
    /// carries the outgoing page's offset across, so a page that re-rendered
    /// *shorter* is left scrolled past its own end — until here, because the
    /// height that says so belongs to a laid-out scene and laying one out needs
    /// a font. A no-op on every frame where the offset was already legal, and
    /// the layout it asks for is the one the pane loop below is about to want
    /// anyway.
    pub(crate) fn draw(
        &mut self,
        editor: &mut Editor,
        screens: &[(BufferId, zemacs_term::Screen)],
    ) -> anyhow::Result<u32> {
        let focus = editor.focus_frame;
        if let Some(renderer) = self.renderers.get_mut(focus) {
            settle_scene(editor, renderer, focus);
        }

        crate::video::fit(editor, &mut self.renderers)?;
        let films = self.videos.frames();
        for (i, renderer) in self.renderers.iter_mut().enumerate() {
            renderer.set_attended(self.focused);
            renderer.render(editor, i, screens, films.clone())?;
        }
        self.videos.drew(editor, &self.renderers);
        Ok(self.renderers.iter().map(Renderer::draw_calls).sum())
    }

    /// Put on screen what changed, and answer how many windows that was.
    ///
    /// The one method here with no `Editor`, and deliberately: `main` drops the
    /// lock immediately above the call, because presenting parks this thread
    /// until the display's next vertical blank and holding the editor across
    /// that would put every Lisp primitive behind the display.
    pub(crate) fn present(&mut self) -> (u32, u32) {
        let (mut presents, mut discards) = (0, 0);
        for renderer in self.renderers.iter_mut() {
            // Only what changed. A present of an identical picture costs a whole
            // vertical blank and shows the user nothing, and it is the frame the
            // *next* keystroke would rather have been drawn in.
            //
            // Measured, since the comment that used to sit here guessed
            // otherwise: two visible windows both presenting take one vertical
            // blank between them on macOS/Metal, not two — the second swapchain
            // has a free drawable and returns at once. So this is not about the
            // count of presents; it is about not spending a blank at all on a
            // frame nobody asked for.
            if !renderer.changed() {
                // Not a bare `continue`. The frame we are refusing to show is
                // still sitting in SDL's command list, and only a flush takes it
                // out — leaving it there leaks every draw call of every skipped
                // frame, for as long as the editor is open. See
                // [`Renderer::discard`].
                renderer.discard();
                discards += 1;
                continue;
            }
            renderer.present();
            presents += 1;
        }
        (presents, discards)
    }
}

/// The path of the buffer frame `i` is showing, if it has one.
fn frame_path(editor: &Editor, i: usize) -> Option<&Path> {
    let buffer = match i == editor.focus_frame {
        // The live buffer, whose window id can lag it within a frame.
        true => &editor.buffer,
        false => {
            let id = editor.frames.get(i)?.current_window().buffer;
            editor.buffers().find(|b| b.id == id)?
        }
    };
    buffer.path.as_deref()
}

/// What the OS calls a frame showing `path`: its project's name, else its own
/// name — and whether that is final, which a remote path's is not until the
/// climb [`Remote::remember`] sent off when it opened has answered.
pub(crate) fn frame_title(path: &Path, roots: &std::collections::HashMap<String, Option<String>>) -> (String, bool) {
    let own = || {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    };
    let Some(there) = tramp::parse(&path.to_string_lossy()) else {
        return (zemacs_project::find(path).map_or_else(own, |p| p.name()), true);
    };
    // Asked from the directory itself for a listing, from the parent for a file.
    let known = roots
        .get(&there.to_string())
        .or_else(|| roots.get(&there.parent()?.to_string()));
    match known {
        Some(name) => (name.clone().unwrap_or_else(own), true),
        None => (own(), false),
    }
}
