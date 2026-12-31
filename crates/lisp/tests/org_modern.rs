//! Headless proof of `runtime/modes/org-modern.lisp` — org's markup drawn
//! instead of typed, and revealed again under the cursor.
//!
//! The feature is entirely Lisp over `make-overlay` and the `display` property,
//! so the only honest way to check it is to boot the real image against a real
//! [`Editor`] and read back the overlays the editor actually holds. That is
//! also the only way to prove the *glyphs* survive: `●` is a non-ASCII literal
//! in a `load`ed file, which arrives in the image as an extended string and has
//! to be UTF-8 encoded on its way through the shim.
//!
//! Deliberately a single `#[test]`, as in every file beside it: `cl_boot`
//! initialises a process-wide Lisp image, so there is exactly one `spawn` per
//! test binary and a new file is the only way to add one.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Mode, Shared};

const PATIENCE: Duration = Duration::from_secs(20);
static NTH: AtomicUsize = AtomicUsize::new(0);

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!(
                "timed out waiting for {what}; status={:?} overlays={:?} last={seen:#?}",
                ed.status,
                displays(&ed),
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_message(shared: &Shared, what: &str, pred: impl Fn(&str) -> bool) {
    wait(shared, what, |ed| {
        ed.messages.iter().any(|m| pred(m)).then_some(())
    });
}

/// Evaluate `form` and wait for its value, printed with `~a`, to be `want`.
///
/// Numbered, because the log is cumulative: without the counter a second
/// `NIL` would be satisfied by the first one and the wait would prove nothing.
fn says(shared: &Shared, lisp: &zemacs_lisp::Lisp, form: &str, want: &str) {
    let tag = NTH.fetch_add(1, Ordering::Relaxed);
    lisp.eval(format!("(message (format nil \"#{tag} ~a\" {form}))"));
    let want = format!("#{tag} {want}");
    wait_message(shared, form, |m| m == want);
}

/// Every overlay the editor holds, as `(start, end, display)`, in the order the
/// renderer resolves them.
///
/// Takes the `Editor` rather than the `Shared`: `wait` runs its predicate with
/// the lock held, and a second `lock()` in there is a deadlock, not a wait.
/// The overlays that *substitute* — the ones carrying a display string.
///
/// Filtered, because org-modern also makes overlays that only claim an
/// attribute: a heading's text takes `bold` and nothing else, since weight is a
/// per-run property and the heading's own overlay covers only the stars it
/// replaces with a bullet. Those are not substitutions and counting them here
/// would make "one glyph per substitution" a statement about something else.
fn displays(ed: &Editor) -> Vec<(usize, usize, Option<String>)> {
    ed.buffer
        .overlays()
        .iter()
        .filter(|o| o.display.is_some())
        .map(|o| (o.start, o.end, o.display.clone()))
        .collect()
}

/// True when some overlay covering `at` claims bold.
fn bold_at(ed: &Editor, at: usize) -> bool {
    ed.buffer
        .overlays()
        .iter()
        .any(|o| o.start <= at && at < o.end && o.bold == Some(true))
}

/// The display string of the one overlay starting at `at`, or `None`.
fn display_at(ed: &Editor, at: usize) -> Option<String> {
    ed.buffer
        .overlays()
        .iter()
        .filter(|o| o.start == at)
        .find_map(|o| o.display.clone())
}

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

/// Put `text` in the live buffer as an org file, cursor at 0.
///
/// A fresh path every time, for the reason `lisp_mode.rs` gives: `Editor::load`
/// switches to a buffer already holding that path rather than reloading it.
fn load(shared: &Shared, text: &str, nth: usize) {
    let mut ed = shared.lock().unwrap();
    ed.load(
        text,
        Some(PathBuf::from(format!("/tmp/zemacs_test_modern_{nth}.org"))),
        Some("org".into()),
    );
    ed.apply(EditorCommand::SetMode(Mode::Normal));
    ed.apply(EditorCommand::MoveTo(0));
}

/// A buffer holding one of everything org-modern substitutes, plus three things
/// it must leave alone: a bullet inside a source block, arithmetic that looks
/// like emphasis, and a URL whose slashes look like italics.
const NOTES: &str = "\
* Alpha
Some *bold* text and a [[https://x/a/b][link]].
** Beta
- item one
- [X] done
#+begin_src sh
- not a bullet
#+end_src
2 * 3 is not bold.
";

#[test]
fn org_markup_is_drawn_as_glyphs_and_revealed_under_the_cursor() {
    let init = std::env::temp_dir()
        .join(format!("zemacs_test_org_modern_init-{}.lisp", std::process::id()));
    std::fs::write(
        &init,
        format!(
            r#"(in-package :zemacs)
(load {:?} :verbose nil :print nil)
(load {:?} :verbose nil :print nil)
(message "org-modern test init loaded")
"#,
            runtime("modes/modes.lisp"),
            runtime("modes/org-modern.lisp"),
        ),
    )
    .unwrap();

    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);

    wait_message(&shared, "the runtime files to load", |m| {
        m == "org-modern test init loaded"
    });
    let seen = shared.lock().unwrap().messages.clone();
    assert!(
        !seen.iter().any(|m| m.contains("error")),
        "org-modern.lisp must load cleanly; got {seen:#?}"
    );

    load(&shared, NOTES, 0);

    // --- turning it on -------------------------------------------------------
    //
    // Through the mode hook rather than by calling the toggle, because the hook
    // is what the editor calls and the auto-enable is the part worth proving:
    // `org-modern.lisp` re-declares `org-mode` with a body, so opening a `.org`
    // file is the whole installation.
    //
    // Point goes to the end first, onto the empty last line. Left at 0 it would
    // be *inside* the first heading's overlay, and org-appear would rightly
    // reveal it — which is a different assertion from this one.
    lisp.eval("(progn (goto-char (point-max)) (org-mode-hook))".into());
    says(&shared, &lisp, "(if (minor-mode-p 'org-modern) t nil)", "T");

    // One overlay per substitution, and not one more: the `- ` inside
    // `#+begin_src` is a shell flag, `2 * 3` is arithmetic, and the `//` in the
    // URL is a path separator. All three are inside the range that was scanned.
    let ovs = wait(&shared, "the substitutions", |ed| {
        let d = displays(ed);
        (d.len() == 7).then_some(d)
    });

    let want: Vec<&str> = vec![
        "●",    // `*` — level 1: no padding
        "bold", // `*bold*` — markers gone, one overlay over the whole run
        "link", // `[[https://x/a/b][link]]` — the description alone
        "○ ",   // `**` — level 2: bullet first, then the space that keeps the
        // heading text where it was. The space *trails* the glyph so that a
        // level-2 bullet lines up with a level-1 one instead of sitting a
        // column to its right.
        "•",    // `- item one`
        "•",    // `- [X] done`
        "✓",    // `[X]`
    ];
    let got: Vec<String> = ovs.iter().map(|o| o.2.clone().unwrap_or_default()).collect();
    assert_eq!(got, want, "one glyph per substitution: {ovs:#?}");

    // A heading's *text* is bold, and its stars are not the thing that carries
    // that. `bold` is a per-run attribute, so claiming it on the overlay that
    // replaces the stars would embolden exactly the bullet glyph; it needs the
    // range after them. Checked one character into the heading text, which is
    // inside that range and outside the bullet's.
    {
        let ed = shared.lock().unwrap();
        let heading_text = ovs[0].1 + 1; // just past `*` on the level-1 heading
        assert!(bold_at(&ed, heading_text), "a heading's text is bold");
        assert!(
            !bold_at(&ed, ed.buffer.len_chars() - 1),
            "and ordinary prose is not"
        );
    }

    // A level-2 heading substitutes exactly as many cells as it covers, which
    // is what keeps `Beta` in the column it was typed in.
    let (start, end, _) = ovs[3];
    assert_eq!(end - start, 2, "the level-2 overlay covers both stars");

    // --- org-appear ----------------------------------------------------------
    //
    // The cursor inside a run means its markup is real again: `display` is
    // cleared, so the renderer draws the characters underneath.
    lisp.eval(r#"(progn (goto-char (1+ (search-forward "*bold*" 0))) (org-modern-appear))"#.into());
    let emph = ovs[1].0;
    wait(&shared, "the emphasis to reveal its asterisks", |ed| {
        display_at(ed, emph).is_none().then_some(())
    });
    // ...and only that one. Everything else is still a glyph.
    assert_eq!(display_at(&shared.lock().unwrap(), ovs[0].0).as_deref(), Some("●"));

    // Moving out puts it back, and the string is *recomputed* from the text
    // rather than restored from a copy — which is what makes editing inside a
    // revealed fragment safe.
    lisp.eval("(progn (goto-char (point-max)) (org-modern-appear))".into());
    wait(&shared, "the emphasis to hide again", |ed| {
        (display_at(ed, emph).as_deref() == Some("bold")).then_some(())
    });

    // Edit inside the revealed run, then leave it: the glyph that comes back is
    // the *new* text. A saved string would put `bold` back over `bo0ld`.
    lisp.eval(
        r#"(let ((at (search-forward "*bold*" 0)))
             (goto-char (1+ at))
             (org-modern-appear)
             (insert-at (+ at 3) "0")
             (goto-char (point-max))
             (org-modern-appear))"#
            .into(),
    );
    wait(&shared, "the glyph to follow the edit", |ed| {
        (display_at(ed, emph).as_deref() == Some("bo0ld")).then_some(())
    });

    // The one hook there is drives the same thing, which is what makes this
    // happen while you type rather than only when you ask.
    lisp.eval(r#"(progn (goto-char (1+ (search-forward "*bo0ld*" 0))) (after-change-hook))"#.into());
    wait(&shared, "after-change-hook to reveal", |ed| {
        display_at(ed, emph).is_none().then_some(())
    });

    // --- turning it off ------------------------------------------------------
    //
    // Exactly its own overlays. A foreign one — a LaTeX preview, an avy hint —
    // is invisible to every command in the file, which is what the `:org-modern`
    // mark is for and what `remove-overlays` would have got wrong.
    lisp.eval(r#"(overlay-put (make-overlay 3 6) 'display "XX")"#.into());
    // Six of org-modern's substitutions plus this one. Six and not seven: the
    // emphasis run was revealed a few lines above, so its overlay is still there
    // but no longer carries a display — and `displays` counts substitutions, not
    // overlays.
    wait(&shared, "the foreign overlay", |ed| {
        (displays(ed).len() == 7).then_some(())
    });
    lisp.eval("(org-modern)".into());
    let left = wait(&shared, "org-modern to clear up after itself", |ed| {
        let d = displays(ed);
        (d.len() == 1).then_some(d)
    });
    assert_eq!(left[0], (3, 6, Some("XX".into())), "the foreign overlay survives");
    says(&shared, &lisp, "(if (minor-mode-p 'org-modern) t nil)", "NIL");

    // --- a paste is not a keystroke ------------------------------------------
    //
    // The change hook's unit used to be *the line point is on*, which is
    // everything a keystroke can dirty and nothing like what `p` lands. A
    // linewise paste leaves point on the **first** line of the block, so every
    // line below it kept the punctuation it arrived with — paste a section of
    // org into an org buffer and one line of it came out drawn.
    //
    // A fresh buffer, because this is about counts and the one above has been
    // edited by every section since it was loaded. Hooks called by hand rather
    // than pumped from a thread, as everywhere else in this file: what is being
    // asserted is *when* the hook ran relative to the paste, and a poller cannot
    // say that.
    load(&shared, "* One\n", 1);
    lisp.eval("(progn (goto-char (point-min)) (org-mode-hook))".into());
    // One change hook before the paste, which is what a file arriving fires. It
    // is where the buffer's size is first remembered, and the paste is measured
    // against it — the first change seen in a buffer has nothing to compare
    // with and redraws one line, exactly as it always did.
    lisp.eval("(after-change-hook)".into());
    // A barrier as well as an assertion: `says` waits for the queue to drain
    // past both evaluations above, so the paste below cannot overtake them.
    says(&shared, &lisp, "(if (minor-mode-p 'org-modern) t nil)", "T");

    {
        let mut ed = shared.lock().unwrap();
        ed.apply(EditorCommand::SetRegister {
            text: "* Two\n- two\n** Three\n".into(),
            linewise: true,
        });
        ed.apply(EditorCommand::Paste { after: true });
    }
    lisp.eval("(after-change-hook)".into());

    // Byte offsets stand in for character ones because this buffer is ASCII —
    // the glyphs live in the overlays, not in the text.
    let at = |needle: &str| {
        let text = shared.lock().unwrap().buffer.text.to_string();
        text.find(needle)
            .unwrap_or_else(|| panic!("the paste landed: {needle} not in {text:?}"))
    };
    let (one, two, bullet, three) = (at("* One"), at("* Two"), at("- two"), at("** Three"));
    wait(&shared, "every line of the paste to be drawn", |ed| {
        (displays(ed).len() == 4).then_some(())
    });
    {
        let ed = shared.lock().unwrap();
        assert_eq!(display_at(&ed, one).as_deref(), Some("●"), "the line above the paste");
        // The line point landed on, which is the only one that used to be drawn.
        assert_eq!(display_at(&ed, two).as_deref(), Some("●"), "the first pasted line");
        // ...and the two it did not, which are the bug.
        assert_eq!(display_at(&ed, bullet).as_deref(), Some("•"), "the second pasted line");
        assert_eq!(display_at(&ed, three).as_deref(), Some("○ "), "the third pasted line");
    }

    // ...and the window collapses to one line when nothing was pasted, which is
    // what keeps the per-keystroke path costing what it cost before: another
    // change hook with the line count unmoved redraws the same four and no more.
    lisp.eval("(after-change-hook)".into());
    // Two for each heading, its stars and its words, and two for the item, its
    // bullet and where its second row starts.
    says(&shared, &lisp, "(length (%org-modern-overlays))", "8");

    // --- a line that is already right is left alone ---------------------------
    //
    // The hook used to take the line's overlays out and make the same ones
    // again on every keystroke. Nobody saw it, and it asked for a second frame
    // per letter typed. So: a hook over a line that needs nothing writes nothing.
    let settle = || {
        let deadline = Instant::now() + PATIENCE;
        while !lisp.settled() {
            assert!(Instant::now() < deadline, "the image never went idle");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let ids = || -> Vec<u64> { shared.lock().unwrap().buffer.overlays().iter().map(|o| o.id).collect() };
    let hook = |lisp: &zemacs_lisp::Lisp| {
        settle();
        let was = shared.lock().unwrap().generation;
        lisp.eval("(after-change-hook)".into());
        settle();
        shared.lock().unwrap().generation - was
    };
    load(&shared, "- a *bold* and [[u][link]] end\n", 10);
    lisp.eval("(progn (goto-char (point-max)) (org-mode-hook))".into());
    lisp.eval("(progn (goto-char (search-forward \"end\" 0)) (org-modern-appear) (after-change-hook))".into());
    settle();
    let drawn = ids();
    assert_eq!(drawn.len(), 4, "a bullet and where its text is, a word and a link");
    assert_eq!(hook(&lisp), 0, "nothing changed, so nothing is written and no frame is asked for");
    // Edits, with point put back at the end of the line, out of every run: an
    // edit leaves point behind it, and a run point is in is open.
    let edit = |cmds: Vec<EditorCommand>| {
        let mut ed = shared.lock().unwrap();
        cmds.into_iter().for_each(|c| ed.apply(c));
        let end = ed.buffer.text.to_string().find("end").unwrap();
        ed.apply(EditorCommand::MoveTo(end + 1));
    };
    // A letter typed in front of them moves them, and they are still right.
    edit(vec![EditorCommand::InsertAt(2, "x".into())]);
    assert_eq!(hook(&lisp), 0, "the overlays moved with the text");
    assert_eq!(ids(), drawn);
    // One typed *inside* the word leaves its overlay saying the old one.
    let word = shared.lock().unwrap().buffer.text.to_string().find("*bold*").unwrap();
    edit(vec![EditorCommand::InsertAt(word + 3, "0".into())]);
    assert!(hook(&lisp) > 0, "the word on screen is not the word in the text");
    assert_eq!(display_at(&shared.lock().unwrap(), word).as_deref(), Some("bo0ld"));
    assert_eq!(ids().len(), 4);
    // Markup broken, then finished as another kind, over the same characters.
    edit(vec![EditorCommand::DeleteRange(word, word + 1)]);
    assert!(hook(&lisp) > 0);
    assert_eq!(ids().len(), 3, "no opener, no emphasis");
    edit(vec![
        EditorCommand::InsertAt(word, "/".into()),
        EditorCommand::DeleteRange(word + 6, word + 7),
        EditorCommand::InsertAt(word + 6, "/".into()),
    ]);
    assert!(hook(&lisp) > 0);
    assert_eq!(display_at(&shared.lock().unwrap(), word).as_deref(), Some("bo0ld"));
    assert!(!bold_at(&shared.lock().unwrap(), word), "italic now, over the same cells");
    // ...and changed from one kind to the other between two hooks, which keeps
    // the range and the word on screen and moves only the face.
    edit(vec![
        EditorCommand::DeleteRange(word, word + 1),
        EditorCommand::InsertAt(word, "*".into()),
        EditorCommand::DeleteRange(word + 6, word + 7),
        EditorCommand::InsertAt(word + 6, "*".into()),
    ]);
    assert!(hook(&lisp) > 0);
    assert!(bold_at(&shared.lock().unwrap(), word), "bold again");
    // The run under point is open when the hook has run, whichever hook ran
    // last: the cursor can be put in it without the cursor hook hearing of it.
    shared.lock().unwrap().apply(EditorCommand::MoveTo(word + 2));
    assert!(hook(&lisp) > 0);
    assert_eq!(display_at(&shared.lock().unwrap(), word), None, "open under the cursor");
    assert_eq!(hook(&lisp), 0, "and open is right too");

    // --- the scanner, without the editor -------------------------------------
    //
    // Cheap to ask directly, and it pins the three exclusions to a reason
    // rather than to a count.
    // A *plist* of overlay properties, so that giving a kind of markup another
    // one — a bigger type size for a heading, say — is a line in
    // `%org-modern-render` and no change to the two functions that apply it.
    // Read with GETF here for the same reason.
    //
    // Two spaces then the third bullet: as wide as the stars it replaces, which
    // is the whole reason a heading's text does not move when it is drawn.
    says(&shared, &lisp, r#"(length (getf (%org-modern-render :heading "***") 'display))"#, "3");
    // ...and the property that made the plist worth having: a heading is
    // *larger type*, said from here as one more entry on the overlay this file
    // was already making. Nothing in the renderer knows the word "heading" —
    // `scale` is a multiple of the body size and this list is the whole policy.
    says(&shared, &lisp, r#"(getf (%org-modern-render :heading "*") 'scale)"#, "1.5");
    says(&shared, &lisp, r#"(getf (%org-modern-render :heading "**") 'scale)"#, "1.25");
    // Past the end of `*org-modern-heading-scale*` is body size, which is what
    // stops a deep outline from being a wall of large type.
    says(&shared, &lisp, r#"(getf (%org-modern-render :heading "****") 'scale)"#, "NIL");
    // Emphasis is really bold and really italic now, rather than the colour that
    // stood in for both while the renderer opened exactly one font face. The
    // face stays: it is what carries `code` and `comment`.
    says(&shared, &lisp, r#"(getf (%org-modern-render :emphasis "*x*") 'weight)"#, "BOLD");
    says(&shared, &lisp, r#"(getf (%org-modern-render :emphasis "/x/") 'slant)"#, "ITALIC");
    says(&shared, &lisp, r#"(getf (%org-modern-render :emphasis "=x=") 'weight)"#, "NIL");
    says(&shared, &lisp, r#"(getf (%org-modern-render :emphasis "/x/") 'face)"#, "italic");
    says(&shared, &lisp, r#"(getf (%org-modern-render :link "[[a][b]]") 'display)"#, "b");
    says(&shared, &lisp, r#"(getf (%org-modern-render :link "[[a]]") 'display)"#, "a");
    // Nothing claims a face where the highlighter already has the colour right.
    says(&shared, &lisp, r#"(getf (%org-modern-render :heading "**") 'face)"#, "NIL");
    // An overlay whose text stopped being markup cannot draw itself, and says
    // so — which is how `%org-modern-rehide` knows to retire it.
    says(&shared, &lisp, r#"(%org-modern-render :emphasis "*half")"#, "NIL");
    says(&shared, &lisp, r#"(%org-modern-render :checkbox "[?]")"#, "NIL");
    // Org's pre/body/post triple, which is the whole difficulty of `*`.
    says(&shared, &lisp, r#"(%org-emphasis-at "2 * 3" 2)"#, "NIL");
    says(&shared, &lisp, r#"(%org-emphasis-at "a *b* c" 2)"#, "4");
    says(&shared, &lisp, r#"(%org-emphasis-at "http://x/a/b/" 5)"#, "NIL");

    // --- what a block scan costs ---------------------------------------------
    //
    // `%org-modern-block-lines` reads the buffer *once* rather than once per
    // line. `buffer-lines` is a `line-string` — a `%query` round trip — apiece,
    // and this reruns whenever `%org-modern-in-block-p` misses its cache, which
    // is every edit that changes how many lines there are. Pressing RET in a
    // three-thousand-line file therefore paid three thousand round trips before
    // the next character could be typed.
    //
    // What it *answers* has to be unchanged, and that is what is pinned here:
    // the block's body, delimiters excluded, because those are the lines
    // `org-modern-refresh-line` escalates a full redraw on and it can only
    // notice them if they do not already read as inside a block.
    load(&shared, "a\n#+begin_src sh\n- x\n- y\n#+end_src\nb\n", 2);
    says(&shared, &lisp, "(%org-modern-block-lines)", "((3 . 4))");
    says(&shared, &lisp, "(if (%org-modern-in-block-p 3) t nil)", "T");
    says(&shared, &lisp, "(if (%org-modern-in-block-p 2) t nil)", "NIL");
    says(&shared, &lisp, "(if (%org-modern-in-block-p 6) t nil)", "NIL");

    // The walk goes from one `#` to the next and the lookup halves the ranges,
    // so both are held to the slow way of asking: every line, one at a time.
    // Indented, upper-case and empty blocks; a delimiter that is not first on
    // its line; an end with no begin; a begin inside a block; one never closed.
    let awkward = "#+begin_src a\n1\n#+end_src\nx #+begin_src no\n  #+BEGIN_SRC\n2\n\t#+End_quote\n\
                   #+end_src\n#+begin_x\n#+end_x\n# note\n#+begin_a\n3\n#+begin_export\n4\n#+end_b\n\
                   ##+begin_src\n#+begin\n#+begin_example\n5\n\n6";
    load(&shared, awkward, 11);
    let slowly = "(let ((n 0) (open nil) (out nil)) \
                    (dolist (l (append (mapcar #'first (%org-lines)) '(:end)) (nreverse out)) \
                      (incf n) \
                      (cond ((eq l :end) (when (and open (< open n)) (push (cons open (1- n)) out))) \
                            ((%org-opaque-fence-p l) (setf open (1+ n))) \
                            ((%org-directive-p l \"#+end_\") \
                             (when (and open (< open n)) (push (cons open (1- n)) out)) \
                             (setf open nil)))))";
    says(&shared, &lisp, slowly, "((2 . 2) (6 . 6) (15 . 15) (20 . 22))");
    says(&shared, &lisp, &format!("(equal {slowly} (%org-modern-block-lines))"), "T");
    says(
        &shared,
        &lisp,
        &format!(
            "(let ((slow {slowly})) (loop for l from 1 to (line-count) always \
               (eq (and (%org-modern-in-block-p l) t) \
                   (and (some (lambda (r) (<= (car r) l (cdr r))) slow) t))))"
        ),
        "T",
    );
    load(&shared, "no blocks here\n", 12);
    says(&shared, &lisp, "(list (%org-modern-block-lines) (%org-modern-in-block-p 1))", "(NIL NIL)");

    // --- links that used to open nothing, or signal --------------------------
    //
    // A fresh buffer, because everything below is about the file the links are
    // resolved *relative to*.
    load(&shared, "See https://plain.example/a. and more.\n", 3);

    // Org's `::` search option names a place in a file, not part of its name.
    // Left on, `[[file:./a.org::*Heading]]` — org's own spelling for the
    // cross-file case — probed for a path nobody has; and because the `*` in it
    // makes a *wild* pathname, ECL signalled a FILE-ERROR rather than answering
    // NIL, so following one was an error and not even a "no such file".
    says(&shared, &lisp, r#"(%org-expand-file "./a.org::*H")"#, "/tmp/a.org");
    // The wild-pathname half on its own: a name with a glob in it is a message.
    lisp.eval(r#"(org-link-open-file "file:no*such.png")"#.into());
    wait_message(&shared, "a wild path to be refused rather than signalled", |m| {
        m == "no such file: /tmp/no*such.png"
    });

    // A bare URL is org's *plain* link and the one people actually type — a URL
    // pasted into notes has no brackets round it, and `RET` on one said "no link
    // at point". The trailing full stop is punctuation, not part of the URL.
    says(
        &shared,
        &lisp,
        r#"(progn (goto-char (search-forward "plain.example" 0))
                  (car (%org-plain-link-at-point)))"#,
        "https://plain.example/a",
    );
    // ...and the word after it is prose. `*org-link-open-functions*` having an
    // entry for the scheme is the whole test, which is what keeps `2:30` and
    // `Fix: the thing` from being followed.
    says(
        &shared,
        &lisp,
        r#"(progn (goto-char (search-forward "more" 0)) (%org-plain-link-at-point))"#,
        "NIL",
    );
    // End to end, and without launching a browser: with no opener configured
    // `org-link-open-url` says so and names the target, which is exactly the
    // proof that `org-open-at-point` reached the plain reader and handed it on.
    lisp.eval(
        r#"(let ((*org-link-opener* nil))
             (goto-char (search-forward "plain.example" 0))
             (org-open-at-point))"#
            .into(),
    );
    wait_message(&shared, "a bare URL to be followed", |m| {
        m == "no opener for https://plain.example/a"
    });

    // --- a run with an equation in it -----------------------------------------
    //
    // A `display` string has no room for a picture, so a run drawn as one spelled
    // its equations out. One that may hold an equation is hidden at its two ends
    // instead, and what is between them stays in the buffer's own cells, where
    // `org-latex.lisp` can put an image. `\u{200b}` is a marker drawn as nothing.
    const GONE: &str = "\u{200b}";
    let source = "a *so $x$ is* and [[u][the $y$]] or =$z$= end\n";
    load(&shared, source, 13);
    lisp.eval("(progn (goto-char (point-max)) (org-mode-hook))".into());
    lisp.eval("(progn (goto-char (search-forward \"end\" 0)) (org-modern-appear) (after-change-hook))".into());
    settle();
    let find = |needle: &str| source.find(needle).unwrap();
    let hidden = |ed: &Editor| -> Vec<(usize, usize)> {
        displays(ed).into_iter().filter(|d| d.2.as_deref() == Some(GONE)).map(|d| (d.0, d.1)).collect()
    };
    let (bold, link) = (find("*so"), find("[[u]"));
    let ends = [(bold, bold + 1), (bold + 10, bold + 11), (link, link + 5), (link + 12, link + 14)];
    {
        let ed = shared.lock().unwrap();
        assert_eq!(hidden(&ed), ends, "the four ends, and nothing between them");
        assert!(bold_at(&ed, find("$x$")), "the words between are still bold");
        // Verbatim says its characters are themselves, equation or not.
        assert_eq!(display_at(&ed, find("=$z$=")).as_deref(), Some("$z$"));
    }
    assert_eq!(hook(&lisp), 0, "right already, so nothing is written");
    // The cursor in a run opens both of its ends, and leaving closes them.
    let visit = |at: usize| {
        lisp.eval(format!("(progn (goto-char {at}) (org-modern-appear))"));
        settle();
        hidden(&shared.lock().unwrap())
    };
    assert_eq!(visit(bold + 2), ends[2..], "the bold run is open at both ends");
    assert_eq!(hook(&lisp), 0, "and open is right too");
    assert_eq!(visit(link + 7), ends[..2], "that one closed, and the link opened");
    assert_eq!(visit(find("end") + 1), ends, "both closed");
    // Drawn with the cursor already at one end, both are born open.
    lisp.eval(format!("(progn (goto-char {bold}) (org-modern-refresh))"));
    settle();
    assert_eq!(hidden(&shared.lock().unwrap()), ends[2..]);
    // Turning it off takes the markers too.
    lisp.eval("(org-modern)".into());
    settle();
    assert_eq!(shared.lock().unwrap().buffer.overlays().len(), 0);

    // --- what else is written on a line ---------------------------------------
    //
    // Asked of the scanner, one line at a time: kinds and the text they are over.
    let kinds = |line: &str| {
        format!("(let ((l \"{line}\")) (format nil \"~{{~a~^ ~}}\" (loop for (a b k) in (%org-modern-line l) \
                 unless (member k '(:heading :heading-line)) collect (format nil \"~(~a~)<~a>\" k (subseq l a b)))))")
    };
    says(&shared, &lisp, &kinds("* TODO [#A] Write it :draft:v_2:"),
         "todo<TODO> priority<[#A]> tag-colon<:> tag<draft> tag-colon<:> tag<v_2> tag-colon<:>");
    says(&shared, &lisp, &kinds("* What std::vector is: a list"), "");
    says(&shared, &lisp, &kinds("DEADLINE: <2027-01-15 Fri> SCHEDULED: <2027-01-02>"),
         "planning<DEADLINE:> planning<SCHEDULED:> stamp<<2027-01-15 Fri>> stamp<<2027-01-02>>");
    says(&shared, &lisp, &kinds("the DEADLINE: is a < b and [2027] too"), "");
    // A list item says where its text starts, so that its second row starts there.
    says(&shared, &lisp, &kinds("  12. twelfth"), "item<  12. >");
    says(&shared, &lisp, &kinds("- heat :: what moves"), "item<- > list<-> term<heat> marker< ::>");
    says(&shared, &lisp, &kinds("-----"), "rule<----->");
    says(&shared, &lisp, &kinds("#+caption: a *bold* one"), "emphasis<*bold*>");
    says(&shared, &lisp, &kinds("#+name: a *bold* one"), "");
    says(&shared, &lisp, &kinds("as in [[[ref-1][1]]]"), "link<[[ref-1][1]]>");
    says(&shared, &lisp, "(%org-modern-render :item \"  12. \")", "(HANG 6)");
    says(&shared, &lisp, "(%org-modern-render :todo \"DONE\")", "(BADGE string)");
}
