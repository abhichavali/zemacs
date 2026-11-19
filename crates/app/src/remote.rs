//! `/ssh:` files: the jobs this layer sends the tramp IO thread and what it
//! does with each reply.

use super::*;

// --- remote files --------------------------------------------------------
//
// `/ssh:user@host:/etc/nginx.conf` in `find-file`, in `:w` and in dired.
// `crates/tramp` does all of the work — the syntax, the ssh, the quoting, the
// atomic remote write. What is left, and all that is here, is the one thing a
// library cannot decide: *when*.
//
// # Why none of it happens on the call
//
// An ssh round trip is tens of milliseconds on a warm control socket, a few
// hundred cold, and up to `tramp::TIMEOUT` — a minute — against a host that
// accepted a connection and then went away. `docs/threading.org` is the law:
// the main thread holds the editor lock for one iteration of input and
// drawing, and every Lisp primitive on the image's thread waits on that same
// lock. So a blocking read here would freeze the window *and* stop the config
// dead, for a minute, over a typo in a hostname.
//
// So it is the shape the rest of the editor already uses for slow work:
// `crates/rpc` runs its language servers on their own threads and delivers
// replies through this loop, `zemacs_syntax::Worker` highlights the same way,
// and `tramp::Worker` was built to match them. A request goes out, `poll`
// picks the answer up in `housekeep`, and the effect lands on a later frame.
// `find-file` from Lisp already lands a frame late (`docs/threading.org` says
// so out loud); this makes it several frames late, which is the same promise
// with a worse constant and no new rule to learn.
//
// # What the local path pays
//
// `tramp::parse` on the name, which is `strip_prefix("/ssh:")`, and nothing
// else. The worker thread is not spawned until the first remote name of the
// session, so a user who never types `/ssh:` has one extra `memcmp` per
// `find-file` and not one thread, socket or allocation.
//
// # What a remote buffer does not get
//
// Written down because each is a deliberate answer, not an omission:
//
//   * **auto-revert: off.** The sweep `stat`s every open file four times a
//     second. Over ssh that is a network round trip per buffer per 250ms,
//     which is a performance bug rather than a feature — and the sweep's own
//     header already named this crate as the condition for changing its
//     answer. See `Revert::poll`.
//   * **numbered backups: none.** `backup` is `fs::copy` of the file being
//     replaced, and the remote copy of that is a whole transfer per save.
//     ponytail: the upgrade is one line in `tramp`'s `write_script`, which
//     already `cp -p`s the target aside — it throws the copy away instead of
//     numbering it. The tearing half of the promise is *not* lost: the remote
//     write is temp-then-`mv`, exactly as `write_file` is here.
//   * **the changed-on-disk save guard: off**, since `visited` is a local
//     `stat`. Asking properly is a round trip per save.
//   * **auto-save: on, and local.** `~/.zemacs.d/auto-save/#!ssh:host:!etc!x#`
//     — the path mangler needs no help, the copy is on the machine that would
//     have crashed, and it is offered back on the next open because the
//     `stat` that opening does already carries the host's mtime. That is the
//     data-loss half, and it is the one that could not be skipped.
//
// All four are listed in `docs/boundary.org`.

/// One remote operation in flight, and what its answer is for.
pub(crate) enum Job {
    /// `find-file` on a name that cannot be classified without asking. One
    /// `stat` says file, directory, or nothing, and each answer queues its own
    /// follow-up. Two round trips to open a file — the second on a connection
    /// the first one opened, which is what `tramp`'s control socket is for.
    ///
    /// The line is a search hit's: the cursor can only be put on it once the
    /// text has arrived, which is two replies after the `Enter` that asked.
    Probe(tramp::RemotePath, Option<usize>),
    /// The read behind a `Probe`, carrying the metadata that `stat` already
    /// learned so the mode bits and the mtime are not asked for twice.
    Open(tramp::RemotePath, Option<tramp::RemoteEntry>, Option<usize>),
    /// A directory, for dired.
    List(tramp::RemotePath),
    /// A write, and the buffer that asked for it.
    ///
    /// Named by id *and* by change count, because a save is the one operation
    /// whose reply changes state: it lands hundreds of milliseconds later, by
    /// which time the user may have switched buffers and typed. Both have to
    /// still be true or the flag stays where it is.
    Save {
        buffer: BufferId,
        at: u64,
        path: tramp::RemotePath,
        bytes: usize,
    },
    /// One of dired's write verbs — `rm`, `mv`, `cp`, `mkdir`, `: >`. Carries
    /// the file it acted on rather than the operation, because that is all the
    /// answer is for: `Dired` counts it, and a failure has to name something.
    Dired(tramp::RemotePath),
    /// A remote project's file list, for the picker that asked.
    Files(project::Fetch),
    /// The climb above something just opened, for the project switcher's
    /// history — the remote half of `project_remember`.
    Remember(tramp::RemotePath),
    /// A directory the file prompt is typing into, under its `remote_query`
    /// key — `SPC p o` browsing a host the way it browses this machine.
    Complete(tramp::RemotePath, String),
}

impl Job {
    /// What to blame when the operation fails. The remote path is the whole of
    /// the context a user needs: it names the host and the file.
    fn path(&self) -> &tramp::RemotePath {
        match self {
            Job::Probe(p, _)
            | Job::Open(p, ..)
            | Job::List(p)
            | Job::Save { path: p, .. }
            | Job::Dired(p)
            | Job::Files(project::Fetch { root: p, .. })
            | Job::Remember(p)
            | Job::Complete(p, _) => p,
        }
    }
}

/// The file a dired operation acts on — `from` for the two-name verbs, because
/// that is the line the cursor was on and the name the user will recognise.
///
/// Mechanical, and here rather than in `tramp` because it is this layer's
/// question: `Op` is a message, and only the thing reporting failures needs one
/// path out of it.
pub(crate) fn acted_on(op: &tramp::Op) -> tramp::RemotePath {
    match op {
        tramp::Op::Read(p)
        | tramp::Op::Write(p, _)
        | tramp::Op::List(p)
        | tramp::Op::Stat(p)
        | tramp::Op::Mkdir(p)
        | tramp::Op::CreateFile(p)
        | tramp::Op::Delete { path: p, .. }
        | tramp::Op::Rename { from: p, .. }
        | tramp::Op::Copy { from: p, .. }
        | tramp::Op::Probe { path: p, .. }
        | tramp::Op::Files { root: p, .. } => p.clone(),
    }
}

impl Remote {
    fn request(&mut self, op: tramp::Op, job: Job) {
        let id = self.next;
        self.next += 1;
        self.jobs.insert(id, job);
        self.worker
            .get_or_insert_with(tramp::spawn_worker)
            .request(id, op);
    }

    /// `find-file` on a remote name, and the line to land on once it has.
    pub(crate) fn open(&mut self, editor: &mut Editor, path: tramp::RemotePath, line: Option<usize>) {
        editor.apply(EditorCommand::Message(format!("opening {path}…")));
        self.request(tramp::Op::Stat(path.clone()), Job::Probe(path, line));
    }

    /// A remote project's listing, for [`Project::fill_prompt`]'s picker.
    pub(crate) fn fetch(&mut self, fetch: project::Fetch) {
        let op = tramp::Op::Files {
            root: fetch.root.clone(),
            skip: zemacs_project::SKIP.map(String::from).to_vec(),
            limit: zemacs_project::FILE_LIMIT,
        };
        self.request(op, Job::Files(fetch));
    }

    /// Put the project above `path` in the switcher's history, once per
    /// directory: a remote `SPC p p` can only offer where you have been, the
    /// same chicken-and-egg `project_remember` exists to break locally.
    /// Queued behind the open, so the file shows first.
    fn remember(&mut self, dir: tramp::RemotePath) {
        if self.climbed.insert(dir.to_string()) {
            let names = zemacs_project::marker_names();
            self.request(tramp::Op::Probe { path: dir.clone(), names }, Job::Remember(dir));
        }
    }

    /// A directory dired asked for. No message: dired said "listing …" when it
    /// decided to move, and this is the same event.
    fn list(&mut self, path: tramp::RemotePath) {
        self.request(tramp::Op::List(path.clone()), Job::List(path));
    }

    /// A directory the file prompt wants listed, for [`refresh_file_completions`].
    pub(crate) fn complete(&mut self, dir: tramp::RemotePath, key: String) {
        self.request(tramp::Op::List(dir.clone()), Job::Complete(dir, key));
    }

    /// Everything dired has queued this frame, in the order it queued it.
    ///
    /// Called once per frame from [`App::housekeep`] and from nowhere else,
    /// which is the whole of why it is a method rather than four lines in a
    /// `match` arm. Every one of dired's write verbs arrives on the far side of
    /// a confirmation or a file prompt — `EditorCommand::Confirmed`,
    /// `EditorCommand::OpenFile` — so a drain sitting under
    /// `EditorCommand::Dired` reached none of them, and the next verb to be
    /// added through a door nobody has built yet would be silently unsent too.
    /// A drain that runs every frame cannot be arrived at from the wrong side.
    ///
    /// The writes before the listing, because the worker is one thread: the
    /// re-read that dired queued behind them is then the directory as they
    /// left it.
    pub(crate) fn take_from(&mut self, dired: &mut Dired) {
        for op in dired.want_op.drain(..) {
            let job = Job::Dired(acted_on(&op));
            self.request(op, job);
        }
        if let Some(dir) = dired.want_list.take() {
            self.list(dir);
        }
    }

    /// `:w` on a remote buffer.
    ///
    /// The buffer stays `modified` until the host confirms, which is the whole
    /// difference from a local save: there is a window here in which the text
    /// has been *sent* and not *written*, and a buffer that looked saved during
    /// it would be lying about a file on another machine.
    pub(crate) fn save(&mut self, editor: &mut Editor, path: tramp::RemotePath) {
        let text = editor.buffer.text.to_string();
        let job = Job::Save {
            buffer: editor.buffer.id,
            at: editor.buffer.change_count(),
            path: path.clone(),
            bytes: text.len(),
        };
        self.request(tramp::Op::Write(path.clone(), text.into_bytes()), job);
        editor.apply(EditorCommand::Message(format!("writing {path}…")));
    }

    /// Everything that finished since the last frame.
    ///
    /// Drained until empty rather than one per frame: every reply here matters,
    /// and one of them is a save. Costs a `try_recv` on an empty channel in a
    /// session that never typed `/ssh:` — and not even that, since there is no
    /// channel until there is a worker.
    pub(crate) fn poll(&mut self, editor: &mut Editor, dired: &mut Dired, project: &mut Project) {
        while let Some((id, reply)) = self.worker.as_ref().and_then(tramp::Worker::poll) {
            let Some(job) = self.jobs.remove(&id) else {
                continue;
            };
            match job {
                // dired's verbs report as a *set* — "deleted 3, failed 1" is
                // one sentence about however many round trips it took — so a
                // failure goes to its tally rather than to the status line on
                // its own. Everything below has one answer and one message.
                Job::Dired(path) => dired.did(editor, &path, reply),
                // History is a by-product of opening; a climb that failed has
                // nothing to tell someone who is reading the file it opened.
                Job::Remember(_) if reply.is_err() => {}
                job => match reply {
                    Ok(reply) => self.finish(editor, dired, project, job, reply),
                    // Errors are values. `tramp::Error`'s own words are better
                    // than anything this layer could write — they distinguish
                    // "add your key to the agent" from "accept the host key"
                    // from "cannot reach" — so they go to the status line
                    // unedited and the editor carries on. A failed save leaves
                    // the buffer modified, because it is.
                    Err(e) => {
                        editor.apply(EditorCommand::Message(format!("{}: {e}", job.path())));
                    }
                },
            }
        }
    }

    pub(crate) fn finish(
        &mut self,
        editor: &mut Editor,
        dired: &mut Dired,
        project: &mut Project,
        job: Job,
        reply: tramp::Reply,
    ) {
        match (job, reply) {
            // A directory: dired's, and the listing is the second round trip.
            (Job::Probe(path, _), tramp::Reply::Stat(Some(meta))) if meta.is_dir => {
                dired.adopt_remote(&path);
                self.list(path.clone());
                self.remember(path);
            }
            (Job::Probe(path, line), tramp::Reply::Stat(meta @ Some(_))) => {
                self.request(tramp::Op::Read(path.clone()), Job::Open(path.clone(), meta, line));
                if let Some(dir) = path.parent() {
                    self.remember(dir);
                }
            }
            // Not there. Emacs visits the name in an empty buffer, and so do we:
            // it is the only way to *create* a remote file, and the save that
            // follows is the same save as any other.
            (Job::Probe(path, _), tramp::Reply::Stat(None)) => {
                visit(editor, &path, String::new(), None);
                editor.apply(EditorCommand::Message(format!("{path} (new file)")));
            }
            (Job::Files(fetch), tramp::Reply::Files(files, truncated)) => {
                project.listed(editor, fetch, files, truncated);
            }
            (Job::Remember(dir), tramp::Reply::Probe(hits)) => {
                let found = zemacs_project::pick(&hits);
                if let Some(found) = &found {
                    zemacs_project::remember(&found.root);
                }
                self.roots.insert(dir.to_string(), found.map(|f| f.name()));
            }
            (Job::Open(path, meta, line), tramp::Reply::Read(bytes)) => match String::from_utf8(bytes) {
                Ok(text) => {
                    visit(editor, &path, text, meta);
                    if let Some(line) = line {
                        goto_hit_line(editor, line);
                    }
                }
                // Same refusal as `tramp::read_to_string`, and for the reason
                // given there: replacing undecodable bytes with U+FFFD in a
                // buffer somebody will save destroys the file.
                Err(_) => editor.apply(EditorCommand::Message(format!(
                    "{path} is not UTF-8 text"
                ))),
            },
            (Job::List(path), tramp::Reply::List(entries)) => dired.listed(editor, &path, entries),
            (Job::Complete(dir, key), tramp::Reply::List(entries)) => {
                let Some(prompt) = editor.prompt.as_mut() else {
                    return;
                };
                // Typed on past it, or closed and opened again: not the question.
                let hidden = match remote_query(&prompt.text) {
                    Some((now, _, hidden)) if now == key && prompt.kind == PromptKind::File => hidden,
                    _ => return,
                };
                let mut items: Vec<String> = entries
                    .into_iter()
                    .filter(|e| hidden || !e.name.starts_with('.'))
                    .map(|e| format!("{dir}{}{}", e.name, if e.is_dir { "/" } else { "" }))
                    .collect();
                items.sort();
                prompt.set_items(items);
            }
            (
                Job::Save {
                    buffer,
                    at,
                    path,
                    bytes,
                },
                tramp::Reply::Done,
            ) => {
                let name = PathBuf::from(path.to_string());
                let mut named = false;
                if let Some(b) = editor.buffer_by_id_mut(buffer) {
                    // Only the text that went out is on the host. Anything
                    // typed since is not, and the buffer has to keep saying so.
                    if b.change_count() == at {
                        b.modified = false;
                        // ...and only then is the recovery copy stale. Cleared
                        // by name rather than through `autosave_forget`,
                        // because that reads a buffer we are already holding.
                        if let Some(copy) = autosave_file(&name) {
                            autosave_drop(copy);
                        }
                    }
                    if b.path.is_none() {
                        b.language = zemacs_syntax::language_for_path(&name);
                        b.path = Some(name);
                        named = true;
                    }
                }
                // The text did not change but the *language* did, and the
                // highlight request is gated on the revision — the same reason
                // the local `save_file` bumps it.
                if named {
                    editor.revision += 1;
                }
                editor.apply(EditorCommand::Message(format!("wrote {path} ({bytes} bytes)")));
            }
            // `execute` answers each `Op` with its own `Reply` variant, so this
            // is a bug in this file rather than anything a host can cause.
            // Nothing to say about a history entry that could not be made.
            (Job::Remember(_), _) => {}
            (job, reply) => editor.apply(EditorCommand::Message(format!(
                "tramp: {} answered with {reply:?}",
                job.path()
            ))),
        }
    }
}

/// A remote file's text, in a buffer.
///
/// The `Ok` arm of [`open_file`], minus the parts that mean nothing off this
/// machine and plus the two the `stat` already paid for.
fn visit(
    editor: &mut Editor,
    path: &tramp::RemotePath,
    text: String,
    meta: Option<tramp::RemoteEntry>,
) {
    // The tramp name *is* the buffer's path, so it survives into the modeline,
    // into `:w`, into dired's `locate`, and back through `tramp::parse` —
    // `Display` is an exact inverse of `parse`, which is what makes that safe.
    let name = PathBuf::from(path.to_string());
    let lang = zemacs_syntax::language_for_path(&name);
    editor.load(&text, Some(name.clone()), lang);
    editor.buffer.file_mode = meta.as_ref().map(|m| m.mode);
    // Left `None` deliberately: `visited` is only ever compared against
    // `disk_stamp`, which is a local `stat`, and a remote one would be a round
    // trip per save. See the header.
    editor.buffer.visited = None;
    let recovery = meta
        .as_ref()
        .and_then(|m| m.modified)
        .and_then(|on_host| recovery_against(&name, on_host));
    editor.apply(EditorCommand::Message(match recovery {
        Some(copy) => format!("opened {path} — newer auto-save at {}", copy.display()),
        None => format!("opened {path} ({} bytes)", text.len()),
    }));
    remember_recent(&name);
}
