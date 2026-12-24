//! What the image and the syntax thread are told each frame: the
//! `after-edit-hook` delta, `point-moved-hook`, mode hooks and JSON-RPC
//! events for the image; parse requests and adopted highlights for the
//! parser.

use super::*;

impl App {
    /// [`lisp_call`], sent. Four of the five signals build and send in the same
    /// breath; the fifth is `after-edit-hook`, whose payload has to be sliced
    /// where the lock is.
    pub(crate) fn call_lisp(&self, name: &str, args: &str) {
        self.lisp.eval(lisp_call(name, args));
    }

    /// Everything the image and the parser are told about this frame.
    ///
    /// One phase because the two of them ask the same question — what has
    /// happened since I last looked — and answer it from watermarks that have to
    /// move in step with the thing they describe. Under the lock, necessarily:
    /// the delta is *sliced* here so that whatever reads it a turn later is
    /// reading a record rather than a document that has moved on. See
    /// [`after_edit_form`], which is where that argument is written down.
    pub(crate) fn tell_readers(&mut self, editor: &mut Editor, highlighter: &zemacs_syntax::Worker) {
        // Hand each new revision to the syntax thread and carry on drawing.
        let mut edit_form = None;
        if editor.revision != self.last_revision {
            self.last_revision = editor.revision;
            // The image's one signal that the document moved. Core reports mode
            // *entry* and nothing else, so without this a language server could
            // never learn that a buffer changed — and neither could anything
            // else a config wants to hang off an edit. Queued through
            // `pending_hooks` so it takes the same route, and the same
            // `fboundp` guard, as every other hook.
            //
            // Not for a generated buffer: a terminal rewrites itself as fast as
            // the shell prints, and a Lisp form per frame of `ls -R` would
            // starve the image's queue for work no config can act on anyway —
            // every generated buffer is read-only.
            if !editor.buffer.kind.is_generated() {
                editor.pending_hooks.push("after-change-hook".into());
                edit_form = after_edit_form(editor, &mut self.told_lisp);
            }
            match &editor.buffer.language {
                Some(lang) => highlighter.request(zemacs_syntax::Request {
                    // The buffer's own change count, not the editor's revision:
                    // the answer has to be checked against *this* buffer when it
                    // lands, and a global counter that a keystroke anywhere else
                    // moves cannot say whether this text is still this text.
                    seen: editor.buffer.change_count(),
                    buffer: editor.buffer.id,
                    lang: lang.clone(),
                    text: editor.buffer.text.clone(),
                    // What the parser's tree has not been told yet. `None` —
                    // a different buffer, or a reader that fell further behind
                    // than core's log reaches — is "assume nothing", which
                    // costs the full parse every revision used to cost.
                    //
                    // Advanced only when a request is actually sent, and that
                    // is the point of it being its own watermark: a buffer with
                    // no language is highlighted by nobody, and sharing the
                    // image's watermark would hand the parser, the moment a
                    // language was set, a list of edits starting after text it
                    // never saw.
                    edits: self
                        .told_syntax
                        .filter(|(b, _)| *b == editor.buffer.id)
                        .and_then(|(_, seen)| editor.buffer.changes_since(seen))
                        .map(<[_]>::to_vec),
                    // The live buffer: the next request's edits are relative
                    // to this one, which is what a kept tree is for.
                    keep: true,
                }),
                // A generated buffer colours itself — dired and magit hand their
                // own spans straight to the editor — so clearing here would
                // wipe them one frame after they were produced.
                None if !editor.buffer.kind.is_generated() => editor.buffer.highlights.clear(),
                None => {}
            }
            if editor.buffer.language.is_some() {
                self.told_syntax = Some((editor.buffer.id, editor.buffer.change_count()));
            }
        }
        request_pending_parses(editor, highlighter);
        // ...and the cursor half of the same report, before the queue below is
        // drained so it goes out with this frame's hooks. Read against the live
        // buffer and not the focused window's, because a switch moves point too
        // even when the number does not change; see [`queue_point_moved`].
        queue_point_moved(editor, &mut self.last_point);

        // Mode hooks: core records that one is due, the image runs it. Guarded
        // with `fboundp` so a mode with no hook defined is silence rather than
        // an "undefined function" every time you open a file.
        for hook in std::mem::take(&mut editor.pending_hooks) {
            self.call_lisp(&hook.to_uppercase(), "");
        }
        // A codec buffer's save or revert, asking Lisp for the file's text or
        // for a rendering of it — see `Buffer::codec`.
        for form in std::mem::take(&mut editor.pending_lisp) {
            self.lisp.eval(form);
        }
        // ...and the one hook that carries arguments, queued after the
        // no-argument ones so that a config which uses both sees the order it
        // has always seen. It does not go through `pending_hooks` because that
        // channel carries a *name*: core asks for hooks by name and has no
        // business holding a Lisp form, and this call is only meaningful with
        // the delta baked in.
        if let Some(form) = edit_form {
            self.lisp.eval(form);
        }

        // Anything a JSON-RPC child said since the last frame. This is the whole
        // answer to "how does an async reply reach Lisp": a reader thread parses
        // the child's output and pushes it onto a channel, *this* thread turns
        // each message into a Lisp form, and the image evaluates it on its own
        // thread — the same route a mode hook takes, and the only one that never
        // calls into ECL from a foreign thread.
        //
        // `%rpc-event` is guarded exactly as a hook is: a build whose config
        // never loaded `runtime/rpc.lisp` has nothing to call, and that must be
        // silence rather than an error per message.
        while let Some((conn, event)) = zemacs_rpc::poll() {
            let (kind, form) = match event {
                zemacs_rpc::Event::Message(v) => (":message", zemacs_rpc::lisp::to_lisp(&v)),
                zemacs_rpc::Event::Protocol(e) => (":error", zemacs_rpc::lisp::string(&e)),
                zemacs_rpc::Event::Exited(e) => (":exit", zemacs_rpc::lisp::string(&e)),
            };
            self.call_lisp("%RPC-EVENT", &format!("{conn} {kind} '{form}"));
        }
    }
}

/// The `after-edit-hook` call for whatever has happened to the live buffer
/// since the image was last told, or `None` when the answer is "nothing".
///
/// `(after-edit-hook START OLD-END NEW-END TEXT)` — character offsets, and
/// `TEXT` is what now occupies `START..NEW-END`. Replaying it against any copy
/// of the document is "replace `START..OLD-END` with `TEXT`", which is
/// `textDocument/didChange` with a range, and `parinfer`'s smart mode, and
/// anything else that keeps a shadow of the buffer.
///
/// **The text is sliced here, and that is the whole answer to the threading
/// gap.** Lisp is not synchronous with the command loop: this form goes onto
/// the image's queue and is evaluated a turn or more later, by which time the
/// buffer will happily have moved on. A hook that was handed three offsets and
/// told to read the text back would read a *different* document — offsets that
/// were exact when the record was made and are nonsense two keystrokes later —
/// and a language server fed that would desynchronise permanently and silently.
/// So the record is made self-contained under the same lock that produced it,
/// and nothing downstream ever has to look at the live buffer to interpret it.
/// See `docs/threading.org`; this is the same rule `replace-region` follows,
/// applied in the other direction.
///
/// `OLD-END` is `nil` when the app cannot say what the reader had — a buffer
/// switch, a document replaced wholesale, or a reader further behind than
/// core's log reaches. The meaning is "replace everything you have", and
/// `TEXT` is then `nil` rather than the whole buffer. It used to be the whole
/// buffer, on the argument above, and it cost every file its own size in Lisp
/// heap on every load: the string is spliced into a form the image has to
/// *read* — a Lisp string as long as the file, on the image's heap, which
/// Boehm grows to fit and never gives back — before the `fboundp` guard finds
/// there is nobody to hand it to. Measured at 45 MB of image heap for a 3 MB
/// file, for a hook nothing yet defines.
///
// ponytail: a consumer of the resync case has to read the buffer itself, one
// turn late — which is the threading gap the paragraph above warns about. When
// one arrives, stash the snapshot on the app under a serial and hand the form
// `(%edit-text serial)`, so the text crosses only when asked for and is still
// the one the record was made from.
/// One thing a consumer still owes itself, because no delta shape can supply
/// it: `OLD-END` is an offset into the document *before* the edit, and LSP
/// wants it as a line and a character. The buffer no longer holds that text, so
/// a ranged `didChange` needs the shadow copy of each open file that the client
/// is already building every keystroke — kept, and updated by applying this
/// record to it, rather than rebuilt. Emacs' eglot solves the same problem the
/// other way, with a *before*-change hook, which would be the alternative here
/// and costs a second signal per keystroke to save one string per open file.
pub(crate) fn after_edit_form(editor: &Editor, told: &mut Option<(BufferId, u64)>) -> Option<String> {
    let buffer = editor.buffer.id;
    let log = told
        .filter(|(b, _)| *b == buffer)
        .and_then(|(_, seen)| editor.buffer.changes_since(seen));
    *told = Some((buffer, editor.buffer.change_count()));
    let (change, old_end) = match log {
        // The revision moved and the text did not: `set-language`, a mode
        // change, a scene. There is no edit, so there is nothing to say — and
        // saying it anyway would cost a `didChange` per minor-mode toggle.
        Some([]) => return None,
        Some(log) => {
            let change = Change::coalesce(log)?;
            (change, change.old_end.to_string())
        }
        None => (
            Change { start: 0, old_end: 0, new_end: editor.buffer.len_chars() },
            "nil".to_string(),
        ),
    };
    let text = match old_end.as_str() {
        "nil" => "nil".to_string(),
        _ => zemacs_rpc::lisp::string(&editor.buffer.slice_string(change.start, change.new_end)),
    };
    Some(lisp_call(
        "AFTER-EDIT-HOOK",
        &format!("{} {old_end} {} {text}", change.start, change.new_end),
    ))
}

/// Queue `point-moved-hook` if point is somewhere it has not been reported
/// from, and remember where that is.
///
/// The other signal the image gets about a buffer, and the twin of
/// [`after_edit_form`]: the *cursor* moved. Without it a config only ever hears
/// about a buffer when the document changes, which is the wrong half for
/// anything whose job is to react to where you are looking — org's markup would
/// reveal itself as you typed and stay hidden as you navigated, because `j` and
/// `w` change no text at all.
///
/// Queued rather than called, through the same `pending_hooks` and the same
/// `fboundp` guard, so it costs nothing until something defines
/// `point-moved-hook` — `runtime/modes/modes.lisp` does. It is appended to
/// whatever core already put there, so a switch reaches a config as
/// `buffer-switch-hook` then `point-moved-hook`: the mode's global settings are
/// re-resolved before anything re-renders against them, which is the order a
/// config that has both wants and the one it has always seen.
///
/// **A buffer and an offset, because an offset alone is not a position.** The
/// question being asked is "is the text under point the text that was under
/// point", and `buffer.cursor` on its own only answers it for a switch that
/// happens to land somewhere else. Offset 0 is where two freshly opened files
/// both sit, and where a jump out to a generated buffer and back leaves you, and
/// every one of those switches used to be silent — the equation preview,
/// org-appear and show-paren went on rendering the buffer you had left.
///
/// A generated buffer is excluded rather than merely skipped, and `last` is
/// deliberately left standing when it is: a terminal rewrites itself as fast as
/// the shell prints and no config can act on it anyway, and holding the position
/// keeps the return trip honest — coming back to the same offset in the same
/// file after a detour through one really is no move at all.
///
/// ponytail: the previous position is remembered here but never *carried* to the
/// image, so a config that wants to act on the range you left — re-rendering the
/// equation you just stepped out of, say — still has to remember it in the
/// image. The upgrade is what [`after_edit_form`] already does for the document:
/// build the call here, where the lock is held, rather than queueing a name.
pub(crate) fn queue_point_moved(editor: &mut Editor, last: &mut Option<(BufferId, usize)>) {
    let now = (editor.buffer.id, editor.buffer.cursor);
    if *last != Some(now) && !editor.buffer.kind.is_generated() {
        *last = Some(now);
        editor.pending_hooks.push("point-moved-hook".into());
    }
}

/// The one shape every signal this layer sends the image takes: look the symbol
/// up in `ZEMACS`, and call it only if a config actually defined it.
///
/// Five call sites wrote this out by hand, which is five chances to drop the
/// `fboundp` — and dropping it turns a config that never loaded `runtime/rpc.lisp`
/// into an "undefined function" per message rather than into silence, which is
/// the behaviour every one of the five wanted and none of them stated. `args` is
/// already spelled as Lisp, because the only thing that varies between the five
/// is how their arguments are spelled and two of them have none.
///
/// A `String` rather than a send, because [`after_edit_form`] has to build its
/// call under the lock and hand it over — the delta is only meaningful sliced
/// from the document that produced it. [`App::call_lisp`] is the other four.
pub(crate) fn lisp_call(name: &str, args: &str) -> String {
    format!(
        "(let ((h (find-symbol {} :zemacs))) (when (and h (fboundp h)) (funcall h {args})))",
        zemacs_rpc::lisp::string(name)
    )
}

// --- highlighting ----------------------------------------------------------
//
// The two ends of the syntax thread, as free functions rather than methods on
// `App`, because between them they are the whole answer to "is this buffer the
// right colour" and a test that cannot construct an `App` — it owns a window —
// still has to be able to ask.

/// Ask the syntax thread for a fresh parse of every buffer core has named.
///
/// Core names one when it replaces a buffer's text without anyone typing —
/// auto-revert, which is now the common case rather than the exotic one, since
/// a coding agent rewrites the files you are *not* looking at.
///
/// The live buffer is skipped, and not because it does not need a parse: the
/// revision block in [`App::tell_readers`] has already asked, and asked better.
/// It has the change log and this does not, so re-asking here would trade an
/// incremental parse for a full one on the one buffer whose latency is felt.
pub(crate) fn request_pending_parses(editor: &mut Editor, highlighter: &zemacs_syntax::Worker) {
    for id in std::mem::take(&mut editor.pending_highlight) {
        if id == editor.buffer.id {
            continue;
        }
        // Killed between the revert and this frame, or a buffer with no
        // language — a `.txt` file is highlighted by nobody.
        let Some(buffer) = editor.buffer_by_id(id) else {
            continue;
        };
        let Some(lang) = buffer.language.clone() else {
            continue;
        };
        highlighter.request(zemacs_syntax::Request {
            seen: buffer.change_count(),
            buffer: id,
            lang,
            text: buffer.text.clone(),
            // No log to hand over, and none wanted: a revert replaces the whole
            // document, so there is no edit small enough to be worth describing.
            edits: None,
            // ...and no tree to keep. The next edits sent for this buffer, if
            // any, start from the text `told_syntax` last told the parser —
            // not this one — so a tree of this text is one they would lie to.
            keep: false,
        });
    }
}

/// Put each finished parse on the buffer it was a parse *of*.
///
/// Every result, not only the newest. "The newest" — which is what a single
/// slot keyed by the editor's revision amounted to — was right while the live
/// buffer was the only thing ever parsed, and became the bug the moment it was
/// not: a parked buffer's colours were thrown away by whatever the live buffer
/// finished next.
///
/// The safety property the revision compare had is kept, and made per-buffer,
/// which is what it should have been all along: spans are adopted only if the
/// buffer's own change count *and* its language are still the ones the text was
/// snapshotted under. A parse of text that has since moved is dropped, because
/// colouring the wrong characters is worse than colouring none — and a newer
/// parse is already in flight for exactly that buffer.
pub(crate) fn adopt_highlights(editor: &mut Editor, highlighter: &zemacs_syntax::Worker) {
    while let Some(done) = highlighter.poll() {
        adopt_parse(editor, done);
    }
}

/// One of them; see [`adopt_highlights`].
pub(crate) fn adopt_parse(editor: &mut Editor, done: zemacs_syntax::Done) {
    let Some(buffer) = editor.buffer_by_id_mut(done.buffer) else {
        return;
    };
    if buffer.change_count() != done.seen || buffer.language.as_deref() != Some(&done.lang) {
        return;
    }
    // An edit moves the colours with the text, so what the parse says is nearly
    // always on the screen already, and then there is no frame to ask for.
    // The definitions the same way; where the cursor is can be read off them, so
    // a new list is something to draw.
    let defs = done.defs.filter(|defs| *defs != buffer.defs);
    if buffer.highlights == done.spans && defs.is_none() {
        return;
    }
    if let Some(defs) = defs {
        buffer.defs = defs;
        // Whoever shows them, or marks a line by them.
        if editor.buffer.id == done.buffer {
            editor.pending_hooks.push("definitions-hook".into());
        }
    }
    let Some(buffer) = editor.buffer_by_id_mut(done.buffer) else {
        return;
    };
    buffer.highlights = done.spans;
    // A parse landing is the classic thing that happens between keystrokes: the
    // file arrives grey and turns colour a frame or two later, off a worker
    // thread that raises no event of its own. Nothing else would tell the draw
    // loop about it.
    editor.touch();
}
