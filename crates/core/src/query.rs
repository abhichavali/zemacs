//! Reading editor state from Lisp.
//!
//! The write half of the bridge has always existed: a Lisp primitive emits an
//! [`EditorCommand`](crate::EditorCommand) and the app applies it. This is the
//! other direction, and it is what turns the image from a configuration DSL
//! into an extension language — `(point)`, `(region)` and `(buffer-substring)`
//! are what a command like "bold the selection" is made of.
//!
//! ponytail: every answer is a *string of Common Lisp source* that the caller
//! READs, rather than a tagged union marshalled through C. One C signature
//! (`const char *query(name, a, b)`) then serves integers, strings, `NIL`,
//! conses and lists alike, and adding a query is one arm of one `match`. The
//! ceiling is arguments: two integers is all a query gets. Anything needing a
//! string argument is a *command*, and commands already have a channel.
//!
//! The *other* ceiling was measured rather than argued about, and
//! [`query_string`] is the half of it that has been paid off. An answer that is
//! buffer text pays for the envelope twice — once here, escaping every
//! character of it into a literal, and once in the image, handing that literal
//! to READ to take the escapes back out — and on a 287 KB buffer the packaging
//! was 85% of `(buffer-string)`: 3.1 ms of READ against 0.3 ms to copy the same
//! string. It is charged where it hurts most, too, since the escape pass runs
//! with the editor mutex held and the render loop waits behind it.
//!
//! So the three readers whose answer *is* buffer text are also reachable
//! through `%query-string`, which hands the bytes over as themselves and lets
//! the shim make a string object out of them directly. Nothing else moved: an
//! answer that is a list or a number genuinely is source, needs a reader, and is
//! a few dozen bytes whatever the buffer holds.
//!
//! Unknown names answer `NIL` rather than erroring, so a config written against
//! a newer zemacs degrades instead of failing to load.

use crate::{Editor, HlKind, LineOverflow, Mode};

/// Answer `name`, with up to two integer arguments, as readable Lisp source.
pub fn query(ed: &Editor, name: &str, a: i64, b: i64) -> String {
    // The text readers are spelled once, in `query_string`, and escaped into a
    // literal here. So `%query` answers exactly the source it always did — a
    // config calling it by hand is unaffected by any of this — while
    // `%query-string` gets the same text with neither the escape pass nor the
    // READ, which is the whole of the saving.
    if let Some(text) = query_string(ed, name, a, b) {
        return string(&text);
    }
    let buf = &ed.buffer;
    let n = buf.len_chars();
    let (line, col) = buf.cursor_line_col();
    let at = |a: i64| line_at(buf, a);
    match name {
        "buffer-id" => buf.id.to_string(),
        "point" => buf.cursor.to_string(),
        "point-min" => "0".into(),
        "point-max" => n.to_string(),
        "line-number" => (line + 1).to_string(), // 1-based, as in Emacs
        "column" => col.to_string(),             // 0-based, as in Emacs

        // The cells one character draws in — the single fact about layout the
        // image cannot work out for itself, since `(length "\u{6f22}")` is 1 and the
        // renderer gives it 2. A *character* rather than a string because a
        // query carries two integers and no text (see the module header); the
        // caller memoises, and a table or a modeline is drawn out of a few
        // dozen distinct characters. `org-table.lisp' is the caller that needed
        // it: column widths counted in characters pad a table of Japanese to a
        // ragged edge.
        "char-cells" => char::from_u32(a as u32)
            .map_or(0, crate::display::char_cells)
            .to_string(),
        "line-count" => buf.len_lines().to_string(),
        "line-start" => buf.line_start(at(a)).to_string(),
        "line-end" => buf.line_end(at(a)).to_string(),

        // The bracket matching the one at `a`, or NIL. Zero means point, the
        // way every other position argument here does.
        //
        // In Rust because it is a scan of the rope with a depth counter, and
        // because `%` in the evil grammar asks the same question — one matcher,
        // so the highlight can never disagree with where `%` would jump.
        "matching-bracket" => {
            let at = if a > 0 { a as usize } else { buf.cursor };
            match buf.matching_bracket(at.min(n)) {
                Some(p) => p.to_string(),
                None => "nil".into(),
            }
        }
        "buffer-size" => n.to_string(),
        // What line `a` of a drawn page is about, or NIL: see [`crate::page`].
        "row-key" => match buf.row_key(at(a)) {
            0 => "nil".into(),
            key => key.to_string(),
        },
        // ...and where the row about `a` starts, NIL when it is not on the page.
        "row-position" => buf.row_of(a).map_or("nil".into(), |line| {
            buf.row_start(line).to_string()
        }),
        "dired-state" => ed.listing.state_form(),
        // The sections the cursor is in, or line `a - 1`, innermost first, each
        // `(KIND VALUE)`; and the siblings a selection covers, or that one.
        "sections" => match &buf.sections {
            Some(o) => {
                let line = if a > 0 { a as usize - 1 } else { buf.text.char_to_line(buf.cursor.min(buf.len_chars())) };
                list(o.chain(line).map(|s| format!("({} {})", string(&s.kind), string(&s.value))))
            }
            None => "nil".into(),
        },
        "selected-sections" => match &buf.sections {
            Some(o) => {
                let line = |at: usize| buf.text.char_to_line(at.min(buf.len_chars()));
                let (from, to) = match ed.selection() {
                    Some((a, b)) => (line(a), line(b.saturating_sub(1).max(a))),
                    None => (line(buf.cursor), line(buf.cursor)),
                };
                list(o.between(from, to).iter().map(|s| format!("({} {})", string(&s.kind), string(&s.value))))
            }
            None => "nil".into(),
        },
        // `(VIEW ROOT OF)`: which magit page this is, of what repository.
        "magit-page" => match &buf.sections {
            Some(o) => format!("({} {} {})", string(&o.view), string(&o.root.to_string_lossy()), string(&o.of)),
            None => "nil".into(),
        },
        // `(NAME ARG…)`: the transient that is open, and what is on in it.
        "transient-open" => match &ed.transients.open {
            Some(o) => list(std::iter::once(&o.def.name).chain(&o.args).map(|s| string(s))),
            None => "nil".into(),
        },
        "dired-listing" => ed.listing.form(),
        // The URL of the link the character at `a` is in, by the finder that
        // underlines them.
        "link-at" => buf.link_at(a.max(0) as usize).map_or("nil".into(), |u| string(&u)),
        "buffer-name" => string(&buf.name()),
        // The half-typed key sequence, space-separated as which-key is handed it.
        "pending-keys" => string(&ed.typed_keys()),
        "buffer-text-info" => {
            let target = if a == 0 {
                Some(buf)
            } else {
                usize::try_from(a).ok().and_then(|id| ed.buffer_by_id(id))
            };
            match target.filter(|b| b.read_only() == crate::ReadOnly::No && b.id != 0) {
                Some(b) => format!("({} {} {})", b.id, b.change_count(), string(&b.name())),
                None => "nil".into(),
            }
        }
        // The rest of what the live readers say, for a buffer that is not live:
        // `(PATH MODE LINE LINES)`.
        "buffer-place" => match usize::try_from(a).ok().and_then(|id| ed.buffer_by_id(id)) {
            Some(b) => format!(
                "({} {} {} {})",
                b.path.as_ref().map_or("nil".into(), |p| string(&p.to_string_lossy())),
                string(&b.major_mode),
                b.cursor_line_col().0 + 1,
                b.len_lines(),
            ),
            None => "nil".into(),
        },
        "buffer-file-name" => match &buf.path {
            Some(p) => string(&p.to_string_lossy()),
            None => "nil".into(),
        },
        "buffer-modified-p" => boolean(buf.modified),
        // NIL, `:generated` or `:claimed` — truthy exactly where it used to be
        // truthy, so `(unless (buffer-read-only-p) ...)` in `lsp.lisp` reads the
        // same and a frozen org buffer, like dired, has nothing to say to a
        // language server.
        //
        // A keyword rather than T because the *reason* is the one thing a caller
        // wanting to write anyway has to know, and there is no second reader to
        // ask. `with-inhibited-read-only` lifts a claim a mode made and must
        // leave a generated buffer alone — dired quietly becoming writable is
        // the kind of bug that surfaces as data loss much later — so it needs
        // these two told apart. A keyword and not a symbol because
        // `ecl_read_from_cstring` reads in whatever package is current, and
        // `:claimed` means the same thing in all of them.
        "buffer-read-only-p" => match buf.read_only() {
            crate::ReadOnly::No => "nil".into(),
            crate::ReadOnly::Generated => ":generated".into(),
            crate::ReadOnly::Claimed => ":claimed".into(),
        },
        // clipboard: vim's `""`, which is also the system clipboard — writing
        // it has always worked (`copy-region`, `set-register`), and this is the
        // read that `boundary.org` listed as missing. `(TEXT . LINEWISE-P)`
        // rather than two readers, because a linewise register pastes on its
        // own line and text that forgot which it was pastes wrong.
        "register" => match ed.register() {
            ("", _) => "nil".into(),
            (text, linewise) => format!("({} . {})", string(text), boolean(linewise)),
        },
        "buffer-list" => list(ed.buffer_names().iter().map(|s| string(s))),
        // The switcher's list carries a `[+]` on a modified buffer, which is
        // right for a menu and wrong for anything that has to *match* a name.
        // This is the same buffers with their fields apart:
        // `(NAME FILE MODIFIED-P MAJOR-MODE)`, live buffer first.
        "buffer-info" => list(ed.buffers().map(|b| {
            format!(
                "({} {} {} {})",
                string(&b.name()),
                match &b.path {
                    Some(p) => string(&p.to_string_lossy()),
                    None => "nil".into(),
                },
                boolean(b.modified),
                string(&b.major_mode),
            )
        })),

        "major-mode" => string(&buf.major_mode),
        "minor-modes" => list(buf.minor_modes.iter().map(|m| string(m))),
        "evil-state" => string(state_name(ed.mode)),
        // The keymaps the *next* key will be looked up in, nearest first —
        // `Editor::keymaps` spelled as a list, and usually just `(evil-state)`.
        //
        // It is more than that exactly where dired, magit and the dashboard
        // *layer over* Normal: `SPC` in a listing reaches the leader map, so
        // anything reasoning about what a key will do there has to know that
        // Normal is still in reach. which-key is the reason this exists — it
        // was asked about a pending prefix on the dashboard, looked only in the
        // dashboard's own map, found nothing, and said nothing.
        "evil-keymaps" => list(ed.keymaps().map(|m| string(state_name(m)))),

        // `(BEG . END)`, or NIL with no selection — so `(when (region) ...)`
        // reads the way `(when (use-region-p) ...)` does in Emacs.
        "region" => match ed.selection() {
            Some((start, end)) => format!("({start} . {end})"),
            None => "nil".into(),
        },
        // Block mode selects several disjoint runs; this is all of them.
        "region-ranges" => list(
            ed.selection_ranges()
                .iter()
                .map(|(s, e)| format!("({s} . {e})")),
        ),

        // Every cursor's position, point first. One, nearly always.
        "cursors" => list(ed.cursors().iter().map(|p| p.to_string())),

        // `a` is a marker handle. NIL once it has been deleted, or while the
        // buffer it names is not the live one, so a holder that kept it too long
        // learns that rather than being handed a position in someone else's text.
        "marker-position" => match u64::try_from(a).ok().and_then(|id| ed.marker_position(id)) {
            Some(p) => p.to_string(),
            None => "nil".into(),
        },

        // --- overlays -------------------------------------------------------
        //
        // The read half. Everything that *changes* an overlay is a command, and
        // making one is `Editor::make_overlay`, because it has to answer with a
        // handle. Same contract as `marker-position`: NIL once it is gone, or
        // while the buffer it belongs to is not the live one.
        "overlay-position" => match u64::try_from(a).ok().and_then(|id| ed.overlay_span(id)) {
            Some((start, end)) => format!("({start} . {end})"),
            None => "nil".into(),
        },
        // The same for any buffer, which is why it says which: `(BUFFER START
        // END FIRST-LINE LAST-LINE)`, lines 1-based. What keeps breakpoints
        // right in a file that is open and not on screen.
        "overlay-place" => match u64::try_from(a).ok().and_then(|id| ed.overlay_place(id)) {
            Some((b, start, end)) => format!(
                "({} {start} {end} {} {})",
                b.id,
                b.line_of(start) + 1,
                b.line_of(end.saturating_sub(1).max(start)) + 1,
            ),
            None => "nil".into(),
        },
        // Overlapping `[a, b)`, oldest first — which is also the order the
        // renderer resolves them in, so a caller reading this sees them in
        // priority order. `(ID START END)` each, so the common walk needs no
        // second query per overlay.
        "overlays-in" => {
            let (start, end) = clamp(a, b, n);
            list(ed
                .overlays_in(start, end)
                .iter()
                .map(|(id, s, e)| format!("({id} {s} {e})")))
        }

        // What git's index has differently, top to bottom: `(LINE COUNT KIND
        // START END OLD)` with LINE 1-based and KIND `:added`, `:changed` or
        // `:deleted`. COUNT is lines of *this* text, so 0 for a deletion, whose
        // LINE is the one above the gap. `[START, END)` is what OLD would
        // replace to undo it. The marks move with the text, so these are true of
        // it even while the next answer is still being worked out.
        "git-hunks" => list(buf.git.hunks.iter().map(|h| {
            let (first, last) = h.lines(&buf.text);
            let (kind, count) = match h.kind {
                crate::HunkKind::Added => (":added", last - first + 1),
                crate::HunkKind::Changed => (":changed", last - first + 1),
                crate::HunkKind::Deleted => (":deleted", 0),
            };
            format!("({} {count} {kind} {} {} {})", first + 1, h.start, h.end, string(&h.old))
        })),
        // The index into that list of the one `a` (a line, 0 for point's) is in.
        "git-hunk-at" => crate::hunk_at(&buf.git.hunks, &buf.text, at(a))
            .map_or("nil".into(), |i| i.to_string()),

        // corfu: where the live completion popup is anchored, or NIL when there
        // is none — which includes one core is hiding because point has walked
        // out of the word it describes. That second case is the reason this
        // exists at all: the image knows what it asked for and cannot know what
        // is on screen, so a command that inserts a candidate has to ask, or it
        // will happily complete a word nobody can see the popup for.
        "completion-at" => match ed.completion() {
            Some(c) => c.at.to_string(),
            None => "nil".into(),
        },
        // Whether the notice is still up — Esc takes it down without telling the
        // image, so a stream deciding whether to keep redrawing has to ask.
        "notice-shown-p" => boolean(ed.notice.is_some()),
        "server-socket" => ed.server_socket.as_deref().map_or("nil".into(), string),

        "window-scroll" => ed.view.scroll.to_string(),
        // The characters on screen, `(BEG END)`: from the top line down for as many
        // drawn lines as there are rows, so rather more than less.
        "window-text" => {
            let (mut last, mut left) = (ed.view.scroll.min(buf.last_line()), ed.view.viewport_lines.max(1));
            while left > 1 && last < buf.last_line() {
                last += 1;
                left -= usize::from(buf.fold_over(last).is_none());
            }
            format!("({} {})", buf.line_start(ed.view.scroll.min(buf.last_line())), buf.line_end(last))
        }
        // How many cells the text from `a` to `b`, on one line, is drawn in, once
        // the overlays on it have had their say: what a table needs to line up a
        // column with an equation in it.
        "drawn-width" => {
            let (from, to) = clamp(a, b, buf.len_chars());
            let line = buf.line_of(from);
            let start = buf.line_start(line);
            let cells = ed.laid(line).map_or(0, |l| {
                l.cells.iter().filter(|c| from <= start + c.1 && start + c.1 < to).count()
            });
            cells.to_string()
        }
        "window-height" => ed.view.viewport_lines.to_string(),
        // In characters, and 0 before anything has been drawn.
        "window-width" => ed.viewport_cols.to_string(),
        // The page area of the focused pane in device pixels, `(W H)` — what a
        // scene is laid out in, so what a figure fitted to the window needs.
        "window-pixel-size" => format!("({} {})", ed.viewport_px.0, ed.viewport_px.1),
        "display-scale" => ed.display_scale.to_string(),
        // How far the live buffer's scene is scrolled, in pixels, or NIL when it
        // is showing text.
        "scene-scroll" => buf.scene.as_ref().map_or("nil".into(), |s| s.scroll.to_string()),
        // The item of the page the keyboard is on, as (NUMBER TAG ROW): its tag,
        // and its row's number in the table if it is one of a list.
        "scene-item" => buf.scene.as_ref().map_or("nil".into(), |s| {
            let Some((n, (tag, row))) = s.selected.and_then(|n| Some((n, s.says(n)?))) else {
                return "nil".into();
            };
            format!("({n} {tag} {})", row.map_or("nil".into(), |r| r.to_string()))
        }),
        // How many items it has.
        "scene-items" => buf.scene.as_ref().map_or(0, |s| s.count()).to_string(),
        // Every word on the page.
        // ponytail: in the order of the arena, in which a row that is reversed is as it
        // was written.
        "scene-words" => buf.scene.as_ref().map_or("nil".into(), |s| string(&crate::scene::words(s))),
        // What is typed in the page's field.
        "scene-text" => buf.scene.as_ref().and_then(|s| s.field()).map_or("nil".into(), |f| string(&f.text)),
        // How many rows the page's lists show.
        "scene-tally" => buf.scene.as_ref().map_or(0, |s| s.tally()).to_string(),
        // The cells of row `b` of table `a`.
        "scene-row" => ed.tables.get(&a).map_or("nil".into(), |t| {
            let row = usize::try_from(b).unwrap_or(usize::MAX);
            if row >= t.len() {
                return "nil".into();
            }
            list((0..t.columns()).map(|c| string(t.cell(row, c))))
        }),
        // The films the text from `a` to `b` asks for, as (START END PATH WIDTH
        // BARE). See `video_tags.rs`.
        "video-tags" => {
            let (from, to) = clamp(a, b, buf.len_chars());
            list(crate::video_tags(&buf.slice_string(from, to)).iter().map(|t| {
                let bare = if t.bare { "t" } else { "nil" };
                format!("({} {} {} {} {bare})", from + t.start, from + t.end, string(&t.path), t.width)
            }))
        }
        // What the film on overlay `a` is doing, or the live buffer's own for 0,
        // as a plist; NIL when there is none.
        "video-state" => {
            let film = match a {
                0 => buf.video.as_ref(),
                _ => buf.overlays.film_on(a as u64).map(|f| &f.video),
            };
            film.map_or("nil".into(), |v| v.describe())
        }
        // `(W H)` of an id `image-file` or `latex-preview` answered, or NIL.
        "image-size" => match u64::try_from(a).ok().and_then(|id| ed.image(id)) {
            Some(i) => format!("({} {})", i.width, i.height),
            None => "nil".into(),
        },
        "frame-count" => ed.frames.len().to_string(),
        // Windows of the *focused* frame — the only one a Lisp command can act
        // on, since `select-window` addresses ids within it. `(ID NAME)` each,
        // in the order the windows were created rather than in tree order:
        // `select-window` takes the id, so the order is a listing detail.
        "window-list" => {
            let frame = ed.frame();
            list(frame.windows.iter().map(|w| {
                let name = ed.buffer_by_id(w.buffer).map(|b| b.name()).unwrap_or_default();
                format!("({} {})", w.id, string(&name))
            }))
        }
        // Whether window `a` floats, and `(window-floating-p)` the current one.
        "window-floating-p" => {
            let id = if a > 0 { a as usize } else { ed.frame().current };
            if ed.frame().is_floating(id) { "t" } else { "nil" }.into()
        }
        // ...and whether it has the whole frame: `C-w m`.
        "window-full-p" => {
            let id = if a > 0 { a as usize } else { ed.frame().current };
            boolean(ed.frame().full == Some(id))
        }
        "window-id" => ed.frame().current.to_string(),
        "frame-index" => ed.focus_frame.to_string(),

        // --- introspection: what this editor knows about itself ---
        //
        // Both keymaps in one list, as `(MODE KEYS COMMAND)`. MODE is either an
        // editing state ("normal") or a major/minor mode name ("org-mode") —
        // exactly the two things `define-key` accepts, so a row can be fed
        // straight back to it. Sorted, because a HashMap has no order and a
        // dashboard that reshuffles itself every redraw is unreadable.
        "key-bindings" => {
            let mut rows: Vec<(String, String, String)> = ed
                .keymap
                .iter()
                .map(|((m, k), c)| (state_name(*m).to_string(), k.clone(), c.clone()))
                .chain(
                    ed.mode_keymap
                        .iter()
                        .map(|((m, k), c)| (m.clone(), k.clone(), c.clone())),
                )
                .collect();
            rows.sort();
            list(rows
                .iter()
                .map(|(m, k, c)| format!("({} {} {})", string(m), string(k), string(c))))
        }
        "command-list" => list(ed.commands.iter().map(|c| string(c))),
        "status" => string(&ed.status),
        // `a` messages from the end, or all of them at 0 — the log is capped at
        // 500 and a status-line widget wants the last few, not all of it.
        "messages" => {
            let from = match a {
                v if v > 0 => ed.messages.len().saturating_sub(v as usize),
                _ => 0,
            };
            list(ed.messages[from..].iter().map(|m| string(m)))
        }

        // --- settings ---
        //
        // The write half of every one of these has existed since the beginning;
        // this is the read half, and it closes the hole `runtime/modes/modes.lisp`
        // works around by wrapping the setter to remember what it was handed.
        // Every row of `settings::SETTINGS`, with its range, default and value;
        // each row's own reader is the fallback at the bottom of this match.
        "settings" => crate::settings::describe_all(&ed.settings),
        "text-width" => ed.settings.text_width.to_string(),
        // The gutter went per buffer, so this answers the *buffer's* effective
        // value — its override, falling back to the editor-wide setting — which
        // is the pair `gutter_on` in `crates/render/src/lines.rs` draws from.
        // Emacs' own
        // semantics: `display-line-numbers` is buffer-local with a global
        // default, and reading it gives you the buffer you are in. Reading only
        // `settings.line_numbers` told a mode `t` in an org buffer on the
        // no-gutter list while no gutter was drawn beside it.
        //
        // ponytail: the rule is spelled twice — a dashboard and a terminal have
        // no buffer lines to number, and `gutter_on` says so where this does
        // not. Harmless because nothing asks a menu whether it is numbered; hoist
        // `gutter_on` into core and call it from both if that stops being true.
        "line-numbers-p" => boolean(buf.line_numbers.unwrap_or(ed.settings.line_numbers)),
        "line-overflow" => string(match ed.settings.line_overflow {
            LineOverflow::Truncate => "truncate",
            LineOverflow::Wrap => "wrap",
        }),
        "background" => rgb(ed.settings.background),
        "foreground" => rgb(ed.settings.foreground),
        // A face is named by a *string* everywhere else, and a query only takes
        // integers — so `a` is an index into `face-list`, and the Lisp wrapper
        // does the lookup. That keeps the vocabulary in one place: here.
        "face-list" => list(HlKind::ALL.iter().map(|k| string(k.name()))),
        "syntax-color" => match usize::try_from(a).ok().and_then(|i| HlKind::ALL.get(i)) {
            Some(k) => rgb(ed.theme.color(*k, ed.settings.foreground)),
            None => "nil".into(),
        },

        // A setting's reader (`tab-width`, `scroll-past-end-p`) is its row in
        // the table, so a new setting needs no arm here.
        _ => match crate::settings::by_reader(name) {
            Some(row) => row.read(&ed.settings),
            None => "nil".into(),
        },
    }
}

/// The readers whose answer is buffer text, handed back *raw* — not escaped into
/// a Lisp literal, because `%query-string` makes a string object out of these
/// bytes directly rather than READing them.
///
/// `None` for every other name, which is what makes it safe for [`query`] to try
/// this first: a reader that is not here has not moved, and falls through to the
/// source channel unchanged.
///
/// These readers are together because what they have in common is *size*.
/// Their answers grow with the document, so the escape pass and the
/// READ cost more than a second entry point does. `buffer-name`, `status` and
/// the rest are strings too, and are a dozen bytes each; moving them would buy
/// nothing and would spend a DEFUN apiece.
pub fn query_string(ed: &Editor, name: &str, a: i64, b: i64) -> Option<String> {
    let buf = &ed.buffer;
    let n = buf.len_chars();
    Some(match name {
        "buffer-string" => buf.slice_string(0, n),
        "buffer-text" => {
            let target = ed.buffer_by_id(usize::try_from(a).ok()?)?;
            let n = target.len_chars();
            target.slice_string(0, n)
        }
        "buffer-substring" => {
            let (start, end) = clamp(a, b, n);
            buf.slice_string(start, end)
        }
        "line-string" => {
            let l = line_at(buf, a);
            buf.slice_string(buf.line_start(l), buf.line_end(l))
        }
        _ => return None,
    })
}

/// A 1-based line number, spelled the way `line-number` answers one. Zero is
/// "the line point is on", which is what the zero-argument call sends — so
/// `(line-start)` keeps meaning what it always did and `(line-start 7)` is new.
///
/// A free function rather than the closure it used to be because `line-string`
/// reads it from the other channel now, and two spellings of "which line did you
/// mean" is how `(line-start 7)` and `(line-string 7)` come to disagree.
fn line_at(buf: &crate::Buffer, a: i64) -> usize {
    match a {
        v if v > 0 => ((v - 1) as usize).min(buf.len_lines().saturating_sub(1)),
        _ => buf.cursor_line_col().0,
    }
}

fn state_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "normal",
        Mode::Insert => "insert",
        Mode::Visual => "visual",
        Mode::VisualLine => "visual-line",
        Mode::VisualBlock => "visual-block",
        Mode::Dashboard => "dashboard",
        Mode::Magit => "magit",
        Mode::Dired => "dired",
        Mode::Terminal => "terminal",
    }
}

/// A Lisp string literal. Only `\` and `"` are special inside one — a newline
/// stands for itself, so unlike C or Rust there is nothing else to escape.
pub(crate) fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// lisp-api: the same escaping, for a caller outside this module.
/// `evil/prompt.rs` has to spell a prompt's answer as source before handing it
/// to the image, and there is no second right way to write a Lisp string
/// literal.
///
/// `pub` rather than crate-private since the readers that cannot live here moved
/// out: an `ask_here` arm in `crates/lisp` answers in the same envelope, so it
/// needs the same escaping, and a second copy of it in another crate is a second
/// chance to get a backslash wrong.
pub fn lisp_string(s: &str) -> String {
    string(s)
}

fn boolean(b: bool) -> String {
    if b { "t" } else { "nil" }.into()
}

/// `{:?}` rather than `{}` because it always prints the decimal point: `22`
/// would read back as an integer, and `(set-font-size (font-size))` has to
/// round-trip through a primitive that wants a float.
fn float(v: f32) -> String {
    format!("{v:?}")
}

fn rgb(c: [f32; 3]) -> String {
    format!("({} {} {})", float(c[0]), float(c[1]), float(c[2]))
}

pub(crate) fn list(items: impl Iterator<Item = String>) -> String {
    let body: Vec<String> = items.collect();
    format!("({})", body.join(" "))
}

/// Arguments come from Lisp, so they can be anything. Clamp rather than reject:
/// `(buffer-substring 0 most-positive-fixnum)` should mean "to the end".
fn clamp(a: i64, b: i64, len: usize) -> (usize, usize) {
    let to = |v: i64| v.clamp(0, len as i64) as usize;
    let (a, b) = (to(a), to(b));
    (a.min(b), a.max(b))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::EditorCommand;

    fn editor(text: &str) -> Editor {
        let mut ed = Editor::new();
        ed.load(text, None, None);
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        ed
    }

    fn q(ed: &Editor, name: &str) -> String {
        query(ed, name, 0, 0)
    }

    #[test]
    fn position_queries_agree_with_the_cursor() {
        let mut ed = editor("alpha\nbeta\ngamma\n");
        ed.buffer.move_to_line_col(1, 2);
        assert_eq!(q(&ed, "point"), "8");
        assert_eq!(q(&ed, "line-number"), "2"); // 1-based, like Emacs
        assert_eq!(q(&ed, "column"), "2"); // 0-based, like Emacs
        assert_eq!(q(&ed, "line-start"), "6");
        assert_eq!(q(&ed, "line-end"), "10");
        assert_eq!(q(&ed, "line-string"), "\"beta\"");
        assert_eq!(q(&ed, "point-max"), "17");
    }

    #[test]
    fn substring_arguments_are_clamped_and_ordered() {
        let ed = editor("hello");
        assert_eq!(query(&ed, "buffer-substring", 0, 4), "\"hell\"");
        // reversed
        assert_eq!(query(&ed, "buffer-substring", 4, 0), "\"hell\"");
        // past the end, and before the start
        assert_eq!(query(&ed, "buffer-substring", 0, 9999), "\"hello\"");
        assert_eq!(query(&ed, "buffer-substring", -50, 2), "\"he\"");
    }

    /// The whole point of returning source: it has to survive READ.
    #[test]
    fn strings_are_escaped_for_the_reader() {
        let ed = editor(r#"say "hi\there""#);
        assert_eq!(q(&ed, "buffer-string"), r#""say \"hi\\there\"""#);
        // ...and a newline needs no escape in a Lisp string literal
        let ed = editor("a\nb");
        assert_eq!(q(&ed, "buffer-string"), "\"a\nb\"");
    }

    /// which-key's bug in one assertion: on the dashboard the leader map is
    /// still in reach, so anything asking "what will the next key do here" has
    /// to be told about Normal as well as about the mode's own map.
    #[test]
    fn a_layered_mode_reports_normal_as_a_keymap_too() {
        let mut ed = editor("x");
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        assert_eq!(q(&ed, "evil-keymaps"), r#"("normal")"#);
        ed.apply(EditorCommand::SetMode(Mode::Dashboard));
        assert_eq!(q(&ed, "evil-keymaps"), r#"("dashboard" "normal")"#);
        // Insert and the visual modes replace Normal rather than layering over
        // it, so they answer only for themselves.
        ed.apply(EditorCommand::SetMode(Mode::Visual));
        assert_eq!(q(&ed, "evil-keymaps"), r#"("visual")"#);
    }

    #[test]
    fn region_is_nil_until_something_is_selected() {
        let mut ed = editor("abcdef");
        assert_eq!(q(&ed, "region"), "nil");
        ed.apply(EditorCommand::SetMode(Mode::Visual));
        ed.apply(EditorCommand::MoveTo(3));
        // Inclusive of the character under the cursor, as Visual mode draws it,
        // so this is "abcd" and not "abc".
        assert_eq!(q(&ed, "region"), "(0 . 4)");
        assert_eq!(query(&ed, "buffer-substring", 0, 4), "\"abcd\"");
        assert_eq!(q(&ed, "region-ranges"), "((0 . 4))");
        assert_eq!(q(&ed, "evil-state"), "\"visual\"");
    }

    #[test]
    fn buffer_identity_is_readable() {
        let ed = editor("x");
        assert_eq!(q(&ed, "buffer-file-name"), "nil");
        assert_eq!(q(&ed, "major-mode"), "\"fundamental-mode\"");
        assert_eq!(q(&ed, "minor-modes"), "()");
        assert!(q(&ed, "buffer-list").starts_with('('));
        assert_eq!(q(&ed, "buffer-modified-p"), "nil");
    }

    /// clipboard: an empty register is NIL rather than `("" . NIL)`, so
    /// `(when (register) ...)` reads the way every other optional does here.
    #[test]
    fn the_register_reads_as_text_and_its_linewise_ness() {
        let mut ed = editor("abcd\n");
        assert_eq!(q(&ed, "register"), "nil");

        ed.apply(crate::EditorCommand::Yank {
            start: 0,
            end: 4,
            linewise: false,
        });
        assert_eq!(q(&ed, "register"), "(\"abcd\" . nil)");

        // What the app layer does with text arriving from outside. The newline
        // goes through raw, which READs as itself — Lisp string literals span
        // lines, so there is nothing here to escape.
        ed.adopt_register("line\n".into(), true);
        assert_eq!(q(&ed, "register"), "(\"line\n\" . t)");
    }

    /// The Lisp contract for a handle: an integer while it names something, and
    /// a real NIL — not the string "nil" — once it does not.
    #[test]
    fn a_marker_reads_as_a_position_until_it_is_deleted() {
        let mut ed = editor("alpha beta");
        let m = ed.make_marker(6, crate::Insertion::Stay);
        assert_eq!(query(&ed, "marker-position", m as i64, 0), "6");
        ed.delete_marker(m);
        assert_eq!(query(&ed, "marker-position", m as i64, 0), "nil");
        // Arithmetic in Lisp can produce anything, including a handle no marker
        // ever had.
        assert_eq!(query(&ed, "marker-position", -1, 0), "nil");
    }

    /// An overlay handle has the same contract, and answers a pair rather than a
    /// position because it names a *range*.
    #[test]
    fn overlays_read_back_as_ranges_and_survive_an_edit() {
        let mut ed = editor("alpha beta gamma");
        let o = ed.make_overlay(6, 10);
        assert_eq!(query(&ed, "overlay-position", o as i64, 0), "(6 . 10)");
        assert_eq!(query(&ed, "overlays-in", 0, 100), format!("(({o} 6 10))"));
        // Touching at a boundary is not overlapping.
        assert_eq!(query(&ed, "overlays-in", 0, 6), "()");
        assert_eq!(query(&ed, "overlays-in", 10, 16), "()");

        // The point of the exercise: it moves with the text.
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        ed.apply(EditorCommand::MoveTo(0));
        ed.apply(EditorCommand::InsertText("XX".into()));
        assert_eq!(query(&ed, "overlay-position", o as i64, 0), "(8 . 12)");

        ed.apply(EditorCommand::Overlay(crate::OverlayEdit::Delete(o)));
        assert_eq!(query(&ed, "overlay-position", o as i64, 0), "nil");
        // Arithmetic in Lisp can produce anything, including a handle no overlay
        // ever had — and an empty range, which makes no overlay at all.
        assert_eq!(query(&ed, "overlay-position", -1, 0), "nil");
        assert_eq!(ed.make_overlay(4, 4), 0);
    }

    /// The reader that answers for any buffer, so it has to say which. The last
    /// line is the one the last character is on: a newline ends its own line.
    #[test]
    fn an_overlay_says_which_buffer_and_lines_it_is_on() {
        let mut ed = editor("alpha\nbeta\ngamma\n");
        let home = ed.buffer.id;
        let one = ed.make_overlay(6, 11);
        let two = ed.make_overlay(7, 12);
        ed.apply(EditorCommand::CreateBuffer("*elsewhere*".into()));
        assert_eq!(query(&ed, "overlay-place", one as i64, 0), format!("({home} 6 11 2 2)"));
        assert_eq!(query(&ed, "overlay-place", two as i64, 0), format!("({home} 7 12 2 3)"));
        assert_eq!(query(&ed, "overlay-place", 9999, 0), "nil");
    }

    /// A config written against a newer zemacs must still load.
    #[test]
    fn an_unknown_query_is_nil_rather_than_an_error() {
        let ed = editor("x");
        assert_eq!(q(&ed, "no-such-query"), "nil");
    }

    /// The zero-argument spelling has to keep meaning "the line point is on",
    /// or every existing config breaks the day the argument is added.
    #[test]
    fn the_line_readers_take_an_optional_line_number() {
        let mut ed = editor("alpha\nbeta\ngamma\n");
        ed.buffer.move_to_line_col(1, 2);
        assert_eq!(query(&ed, "line-start", 0, 0), "6");
        assert_eq!(query(&ed, "line-string", 0, 0), "\"beta\"");
        // 1-based, agreeing with `line-number`.
        assert_eq!(query(&ed, "line-string", 1, 0), "\"alpha\"");
        assert_eq!(query(&ed, "line-start", 3, 0), "11");
        assert_eq!(query(&ed, "line-end", 3, 0), "16");
        // A line past the end clamps rather than panicking: the argument came
        // from arithmetic in Lisp and can be anything.
        assert_eq!(query(&ed, "line-string", 9999, 0), "\"\"");
    }

    #[test]
    fn buffer_info_gives_names_that_can_be_matched() {
        let mut ed = editor("x");
        ed.load("y", Some(PathBuf::from("/tmp/notes.org")), Some("org".into()));
        let info = q(&ed, "buffer-info");
        assert!(
            info.starts_with(r#"(("notes.org" "/tmp/notes.org" nil "org-mode")"#),
            "live buffer first, with its file and mode; got {info}"
        );
        // ...and unlike `buffer-list`, the name carries no `[+]` to strip.
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        ed.apply(EditorCommand::InsertText("z".into()));
        assert!(q(&ed, "buffer-list").contains("[+]"));
        assert!(q(&ed, "buffer-info").contains(r#"("notes.org" "/tmp/notes.org" t"#));
    }

    /// A Lisp machine has to be able to ask what it is bound to.
    #[test]
    fn both_keymaps_are_readable_as_one_sorted_list() {
        let mut ed = editor("x");
        ed.apply(EditorCommand::BindKey {
            mode: "org-mode".into(),
            keys: "SPC m b".into(),
            command: "org-bold".into(),
        });
        ed.apply(EditorCommand::BindKey {
            mode: "normal".into(),
            keys: "SPC f f".into(),
            command: "find-file".into(),
        });
        // Sorted, so the two maps interleave by mode name rather than by which
        // HashMap happened to be walked first.
        assert_eq!(
            q(&ed, "key-bindings"),
            r#"(("normal" "SPC f f" "find-file") ("org-mode" "SPC m b" "org-bold"))"#
        );
    }

    #[test]
    fn the_message_log_and_the_command_list_read_back() {
        let mut ed = editor("x");
        for m in ["one", "two", "three"] {
            ed.apply(EditorCommand::Message(m.into()));
        }
        assert_eq!(q(&ed, "messages"), r#"("one" "two" "three")"#);
        assert_eq!(query(&ed, "messages", 2, 0), r#"("two" "three")"#);
        assert_eq!(q(&ed, "status"), "\"three\"");
        ed.apply(EditorCommand::RegisterCommand("lisp-version".into()));
        assert_eq!(q(&ed, "command-list"), "(\"lisp-version\")");
    }

    /// Every setting had a writer and no reader, which is why the mode
    /// machinery in `runtime/modes/` has to wrap the writers to remember what
    /// it asked for. Reading them back is the other half.
    #[test]
    fn settings_read_back_as_the_values_that_were_written() {
        let mut ed = editor("x");
        for (name, value) in [("font-size", "22"), ("tab-width", "2"), ("completion-style", "center")] {
            ed.apply(EditorCommand::Set { name: name.into(), value: value.into() });
        }
        ed.apply(EditorCommand::SetLineOverflow("wrap".into()));
        ed.apply(EditorCommand::SetBackground([0.5, 0.25, 0.0]));
        // A decimal point, always: an integer here would not survive being fed
        // back to `set-font-size`.
        assert_eq!(q(&ed, "font-size"), "22.0");
        assert_eq!(q(&ed, "tab-width"), "2");
        assert_eq!(q(&ed, "line-overflow"), "\"wrap\"");
        assert_eq!(q(&ed, "completion-style"), "\"center\"");
        assert_eq!(q(&ed, "background"), "(0.5 0.25 0.0)");
        assert_eq!(q(&ed, "line-numbers-p"), "t");
        // The whole table is one reader, and a row carries its current value.
        let all = q(&ed, "settings");
        assert!(all.contains(r#"(:name "tab-width" :kind :integer :range (1 16) :default 4 :value 2 "#), "{all}");
    }

    /// The gutter is decided per buffer, so the reader has to be too. A mode
    /// asking "am I showing line numbers?" in an org buffer on the no-gutter
    /// list was told `t` while the renderer drew none — it read the editor-wide
    /// default and the renderer read the buffer's override of it.
    #[test]
    fn line_numbers_p_answers_the_buffer_not_the_editor_wide_default() {
        let mut ed = editor("x");
        // What `set-no-gutter-modes` stamps on a buffer whose mode is on the
        // list, while the editor-wide setting stays on for everything else.
        ed.buffer.line_numbers = Some(false);
        assert!(ed.settings.line_numbers, "the default is still on");
        assert_eq!(q(&ed, "line-numbers-p"), "nil");
        // Relative numbering has no per-buffer half, so it keeps answering for
        // the editor.
        assert_eq!(q(&ed, "relative-line-numbers-p"), "nil");
    }

    /// A face is named by a string everywhere else, but a query only takes
    /// integers — so the name is looked up in `face-list` and the index comes
    /// back here. The two have to agree or the lookup silently reads the wrong
    /// colour.
    #[test]
    fn a_face_colour_is_addressed_by_its_position_in_the_face_list() {
        let mut ed = editor("x");
        ed.apply(EditorCommand::SetSyntaxColor("string".into(), [0.0, 1.0, 0.5]));
        let faces = q(&ed, "face-list");
        let at = faces
            .split_whitespace()
            .position(|f| f.trim_matches(['(', ')', '"']) == "string")
            .expect("`string` must be in face-list");
        assert_eq!(query(&ed, "syntax-color", at as i64, 0), "(0.0 1.0 0.5)");
        assert_eq!(query(&ed, "syntax-color", 9999, 0), "nil");
    }

    #[test]
    fn windows_are_enumerable_with_the_buffers_they_show() {
        let mut ed = editor("x");
        assert_eq!(q(&ed, "window-id"), "0");
        assert_eq!(q(&ed, "frame-index"), "0");
        ed.apply(EditorCommand::SplitWindow(crate::frame::Split::Columns));
        let windows = q(&ed, "window-list");
        assert_eq!(windows.matches("(").count(), 3, "two windows: {windows}");
        // The split focuses the new window, so this is the id `select-window`
        // would need to get back.
        assert_eq!(q(&ed, "window-id"), "1");
    }
}
