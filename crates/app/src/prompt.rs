//! What fills the prompt from outside core: the find-file listing (local and
//! remote), grep's results, and the colours of the completion's doc panel.

use super::*;

// --- file completion -----------------------------------------------------

/// Feed directory listings to an open find-file prompt.
///
/// This lives here rather than in the prompt itself because core does no IO.
/// The listing is refreshed only when the *directory* part of the typed path
/// changes — the filename part is what the fuzzy matcher filters on, so
/// re-reading the directory per keystroke would be pure waste.
///
/// A `bare` prompt is one asking for a *name* — dired's `+` and `C-c n`, which
/// create in the directory on screen. Listing the filesystem into it is the
/// whole bug those two had: `Prompt::value` answers with the highlighted
/// candidate, so `+` typed `notes` and submitted a path, which
/// `zemacs_dired::child` then refused for having a separator in it.
pub(crate) fn refresh_file_completions(editor: &mut Editor, last_query: &mut Option<String>, remote: &mut Remote) {
    let Some(prompt) = editor.prompt.as_mut() else {
        *last_query = None;
        return;
    };
    if prompt.kind != PromptKind::File || prompt.bare {
        *last_query = None;
        return;
    }
    // Another machine: its hosts, then its directories. Never the local
    // listing, which for `/ssh:box` would be the contents of `/`.
    if prompt.text.starts_with("/ssh:") {
        let query = remote_query(&prompt.text);
        let key = match &query {
            Some((key, ..)) => key.clone(),
            // Still typing the host, perhaps behind a login and its `@` — or a
            // name `parse` refuses, which has no directory to ask about either.
            None => match prompt.text["/ssh:".len()..].split_once('@') {
                Some((user, _)) => format!("/ssh:{user}@"),
                None => "/ssh:".to_string(),
            },
        };
        if last_query.as_deref() == Some(key.as_str()) {
            return;
        }
        *last_query = Some(key.clone());
        match query {
            // The listing lands frames later, in `Remote::finish`; until then
            // the prompt offers nothing rather than the last directory's names.
            Some((key, dir, _)) => {
                prompt.set_items(Vec::new());
                remote.complete(dir, key);
            }
            None => prompt.set_items(
                tramp::config_hosts().into_iter().map(|h| format!("{key}{h}:")).collect(),
            ),
        }
        return;
    }
    let typed = expand_tilde(&prompt.text);
    let (dir, name) = match typed.rsplit_once('/') {
        Some((d, name)) => (if d.is_empty() { "/" } else { d }.to_string(), name),
        None => (".".to_string(), typed.as_str()),
    };
    // Hidden entries appear exactly when you have started typing one. Without
    // it `~/.config` and `~/.emacs.d` are unreachable from this prompt, which is
    // half of "look at the entire filesystem"; with it unconditional, every
    // listing in a repository opens on `.git`. The dot is part of the cache key
    // because it changes what the listing *is*, not merely how it is filtered.
    let hidden = name.starts_with('.');
    let key = format!("{}{dir}", if hidden { "." } else { "" });
    if last_query.as_deref() == Some(key.as_str()) {
        return;
    }
    *last_query = Some(key);

    let mut entries: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let name = e.file_name().to_string_lossy().into_owned();
            // Keep the prefix the user typed, so the completion is a path they
            // can hit Enter on, and mark directories so they read as such.
            let path = if dir == "/" {
                format!("/{name}")
            } else if dir == "." && !typed.starts_with("./") {
                name
            } else {
                format!("{dir}/{name}")
            };
            if is_dir {
                format!("{path}/")
            } else {
                path
            }
        })
        // The trim is load-bearing: a directory's entry carries a trailing `/`,
        // so the last component of `~/.config/` without it is the *empty
        // string* — which is how hidden directories slipped through this filter
        // for as long as it has existed while hidden files did not.
        .filter(|p| {
            hidden
                || !p
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .starts_with('.')
        })
        .collect();
    entries.sort();
    prompt.set_items(entries);
}

/// What a file prompt's `/ssh:` text asks the host to list: the key the
/// listing is cached under, the directory, and whether dotfiles are wanted —
/// the local rule, a name that starts with one. `None` while there is no host.
///
/// One function for both ends of the round trip, so a reply is kept only when
/// the prompt still asks what it was the answer to.
pub(crate) fn remote_query(typed: &str) -> Option<(String, tramp::RemotePath, bool)> {
    let there = tramp::parse(typed)?;
    // After the last `/`, or the whole path when there is none: `/ssh:box:`
    // and `/ssh:box:proj` both list the login's home.
    let cut = there.path.rfind('/').map_or(0, |i| i + 1);
    let hidden = there.path[cut..].starts_with('.');
    let dir = tramp::RemotePath { path: there.path[..cut].to_string(), ..there };
    Some((format!("{}{dir}", if hidden { "." } else { "" }), dir, hidden))
}

/// `~/x` -> `/Users/you/x`. Mirrors the core-side expansion so what the user
/// types, what gets completed, and what gets opened all agree.
pub(crate) fn expand_tilde(p: &str) -> String {
    match p.strip_prefix("~/") {
        Some(rest) => match std::env::var_os("HOME") {
            Some(home) => format!("{}/{rest}", home.to_string_lossy()),
            None => p.to_string(),
        },
        None => p.to_string(),
    }
}

/// Ask ripgrep for matches. Empty for a pattern too short to be worth running —
/// one character across a large tree is tens of thousands of hits.
///
/// This used to be a second `Command` built here, next to a first one in
/// `zemacs_project::search` that nothing outside its own tests ever called. Two
/// copies of one question, and the copy the editor actually ran was the one
/// without the streaming: it buffered every line ripgrep printed and then threw
/// all but 2000 away, synchronously, under the editor lock. On a tree with
/// nothing gitignored that is 1168 ms against 7.7 ms, and every window, every
/// keystroke and every Lisp primitive waits it out.
///
/// So there is one now, and it is the crate's. What stays here is the only part
/// that was ever this layer's: the minimum length, which is a property of the
/// *prompt* — it fires per keystroke, and the first character of what you are
/// about to type is never a search worth running.
pub(crate) fn grep(root: &Path, pattern: &str) -> Vec<String> {
    const MIN: usize = 2;
    if pattern.trim().len() < MIN {
        return Vec::new();
    }
    // A failure is shown as the one row rather than raised: the grep prompt has
    // nowhere to put an error, and "ripgrep (rg) is not installed" in the
    // candidate list is the message anyway.
    zemacs_project::search(root, pattern).unwrap_or_else(|e| vec![e.to_string()])
}

/// Hand the prompt whatever ripgrep has finished, and ask again when the
/// pattern changed.
///
/// Mirrors [`refresh_file_completions`]: core does no IO, so the candidates are
/// pushed in from here.
pub(crate) fn refresh_grep(editor: &mut Editor, grep: &mut Grep) {
    adopt_grep(editor, &grep.hits, &mut grep.shown);
    let Some(prompt) = editor.prompt.as_mut() else {
        grep.last = None;
        return;
    };
    if prompt.kind != PromptKind::Grep {
        grep.last = None;
        return;
    }
    if grep.last.as_deref() == Some(prompt.text.as_str()) {
        return;
    }
    grep.last = Some(prompt.text.clone());
    let pattern = prompt.text.clone();
    let start = editor
        .buffer
        .path
        .clone()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let _ = grep.ask.send((start, pattern));
}

/// Put each finished search on the prompt — but only one for the pattern the
/// prompt still holds. A result for `fo` landing after you typed `foo` is the
/// wrong list, and showing it for a frame reads as the search having gone
/// backwards; the answer for `foo` is already on its way.
pub(crate) fn adopt_grep(
    editor: &mut Editor,
    hits: &std::sync::mpsc::Receiver<(String, PathBuf, Vec<String>)>,
    shown: &mut Option<(PathBuf, String)>,
) {
    while let Ok((pattern, root, found)) = hits.try_recv() {
        let Some(prompt) = editor.prompt.as_mut() else {
            continue;
        };
        if prompt.kind == PromptKind::Grep && prompt.text == pattern {
            prompt.set_items(found);
            *shown = Some((root, pattern));
            editor.touch();
        }
    }
}

/// Colour the documentation panel beside the completion popup.
///
/// Mirrors [`refresh_file_completions`] exactly: core holds the state and
/// cannot fill this field in, because `zemacs-syntax` depends on core rather
/// than the other way round, and the renderer has no parser either. So the app
/// — the one layer that has both — does it, the same way it does the IO.
///
/// Highlighted as the *buffer's* language, which is right for the thing being
/// documented: a docstring for a Rust function is a Rust signature and some
/// prose, and the prose falls out of the parse uncoloured, which the renderer
/// draws in the comment face. A buffer with no language leaves the spans empty
/// and gets plain text.
///
/// Runs once per doc change and not per frame: `CompletionEdit::Doc` clears the
/// spans, and a non-empty list is the flag that says this has already been
/// done. ponytail: on the main thread rather than through the highlighter's
/// worker, because a docstring is a dozen lines against a buffer's thousands.
/// The upgrade path is the same `request`/`poll` pair, if a server ever sends a
/// page of prose.
pub(crate) fn highlight_completion_doc(editor: &mut Editor) {
    let Some(doc) = editor.completion_doc_to_colour() else {
        return;
    };
    let text = doc.join("\n");
    // No language means nothing to parse *with*, and the empty span list is
    // still recorded: it says "parsed, nothing to colour", which is what stops
    // this running again on the next frame.
    let spans = match &editor.buffer.language {
        Some(lang) => zemacs_syntax::highlight(lang, &text),
        None => Vec::new(),
    };
    editor.set_completion_doc_spans(spans);
}

/// Lines a preview holds: more than any pane shows, so the renderer can put
/// the focus line a third of the way down without running out.
const PREVIEW_LINES: usize = 200;

/// Fill the picker's preview pane for the highlighted candidate, once per
/// change of selection: core does no IO, so the file is read here. A file
/// already open is shown from its buffer, with the buffer's colours.
///
/// ponytail: a file read on the frame, bounded by `PREVIEW_LINES` lines past
/// the focus and by skipping anything that looks binary. Ceiling: a grep hit
/// deep in a very long file reads every line before it. Upgrade path: read on
/// the IO thread `remote` already has, and draw the pane when it lands.
///
/// `grep_root` is asked only when a relative path needs it. Finding a project
/// climbs to `/` with a `stat` per marker per directory, and this runs on every
/// turn of the loop, almost always with no picker open.
pub(crate) fn refresh_preview(editor: &mut Editor, grep_root: impl FnOnce(&Editor) -> PathBuf) {
    let Some(source) = editor.prompt.as_ref().and_then(|p| p.preview_source()) else {
        editor.preview = None;
        return;
    };
    let key = format!("{source:?}");
    if editor.preview.as_ref().is_some_and(|p| p.key == key) {
        return;
    }
    let (preview, path) = match source {
        zemacs_core::PreviewSource::Buffer(id) => match editor.buffer_by_id(id) {
            Some(b) => (Some(from_buffer(b, None)), b.path.clone()),
            None => (None, None),
        },
        zemacs_core::PreviewSource::Line(l) => (Some(from_buffer(&editor.buffer, Some(l))), editor.buffer.path.clone()),
        zemacs_core::PreviewSource::Path(path, focus) => {
            // `find-file` completes and opens from the directory the process is in;
            // everything else that names a file relatively names it in a project.
            let root = match editor.prompt.as_ref().map(|p| &p.kind) {
                Some(PromptKind::File) => PathBuf::new(),
                _ => grep_root(editor),
            };
            let file = root.join(expand_tilde(&path));
            match editor.buffers().find(|b| b.path.as_deref() == Some(file.as_path())) {
                Some(b) => (Some(from_buffer(b, focus)), Some(file)),
                None => (from_disk(&file, focus), Some(file)),
            }
        }
    };
    let mut preview = preview.unwrap_or_default();
    // Coloured by the same grammars as an open buffer, over just these lines,
    // when nothing has coloured them yet: a file not open, or a buffer that was
    // never live long enough to be highlighted. A window into the middle of a
    // file parses a little wrong at its top edge, which a preview survives.
    if preview.runs.iter().all(Vec::is_empty) {
        if let Some(lang) = path.as_deref().and_then(zemacs_syntax::language_for_path) {
            preview.runs = line_runs(&preview.lines, zemacs_syntax::highlight(&lang, &preview.lines.join("\n")));
        }
    }
    preview.key = key;
    editor.preview = Some(preview);
}

/// The lines around `focus` (or the top) of a buffer, with its highlight runs.
fn from_buffer(b: &zemacs_core::Buffer, focus: Option<usize>) -> zemacs_core::Preview {
    let focus = focus.or_else(|| Some(b.cursor_line_col().0).filter(|&l| l > 0));
    let first = focus.unwrap_or(0).saturating_sub(PREVIEW_LINES / 4);
    let last = (first + PREVIEW_LINES).min(b.len_lines());
    let (mut lines, mut runs) = (Vec::new(), Vec::new());
    for l in first..last {
        let (start, end) = (b.line_start(l), b.line_end(l));
        lines.push(b.slice_string(start, end).replace('\t', "    "));
        runs.push(
            b.highlights
                .iter()
                .filter(|s| s.end > start && s.start < end)
                .map(|s| (s.start.max(start) - start, s.end.min(end) - start, s.kind))
                .collect(),
        );
    }
    zemacs_core::Preview { title: b.name(), lines, first, focus, runs, ..Default::default() }
}

/// A file or a directory from disk: the lines around `focus`, or the listing.
fn from_disk(path: &Path, focus: Option<usize>) -> Option<zemacs_core::Preview> {
    use std::io::{BufRead, Read};
    let title = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into());
    if tramp::parse(&path.to_string_lossy()).is_some() {
        return None; // a round trip to the host per keystroke is not a preview
    }
    if path.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .ok()?
            .flatten()
            .map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                if e.path().is_dir() { n + "/" } else { n }
            })
            .collect();
        names.sort();
        names.truncate(PREVIEW_LINES);
        return Some(zemacs_core::Preview { title: title + "/", lines: names, ..Default::default() });
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 4096];
    let n = file.read(&mut head).ok()?;
    if head[..n].contains(&0) {
        let lines = vec!["(binary file)".to_string()];
        return Some(zemacs_core::Preview { title, lines, ..Default::default() });
    }
    let first = focus.unwrap_or(0).saturating_sub(PREVIEW_LINES / 4);
    let reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let lines = reader
        .lines()
        .skip(first)
        .take(PREVIEW_LINES)
        .map(|l| l.unwrap_or_default().replace('\t', "    "))
        .collect();
    Some(zemacs_core::Preview { title, lines, first, focus, ..Default::default() })
}

/// Spans over `lines` joined with newlines, cut into per-line runs.
fn line_runs(lines: &[String], spans: Vec<zemacs_core::Span>) -> Vec<Vec<(usize, usize, zemacs_core::HlKind)>> {
    let mut out = Vec::with_capacity(lines.len());
    let mut start = 0;
    for line in lines {
        let end = start + line.chars().count();
        out.push(
            spans
                .iter()
                .filter(|s| s.end > start && s.start < end)
                .map(|s| (s.start.max(start) - start, s.end.min(end) - start, s.kind))
                .collect(),
        );
        start = end + 1;
    }
    out
}
