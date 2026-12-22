//! Search: `/`, `?`, `n`/`N`, the hits lit on screen, and the translation
//! from vim's regex dialect into the `regex` crate's.

use super::*;

impl Editor {
    // --- search ----------------------------------------------------------

    /// Where the pattern next matches, wrapping at the end of the buffer.
    /// Char offsets in and out; the engine works in bytes, so the conversion
    /// happens here and nowhere else.
    ///
    /// ponytail: the rope is flattened on every call, and incremental search
    /// calls it once per keystroke rather than once per `n` — a whole-buffer
    /// allocation for what is usually a match a few characters away. 0.22 ms at
    /// 2.8 MB, which is the whole of what a keystroke here costs now that the
    /// compile comes from [`Vim::regex`]: the pattern was never the expensive
    /// half. Feed the engine the rope's chunks if a much larger file starts to
    /// feel it.
    pub(super) fn search_pos(&self, pat: &str, from: usize, forward: bool) -> Option<usize> {
        let re = self.vim.regex(pat, false)?;
        let hay = self.buffer.text.to_string();
        let start = self
            .buffer
            .text
            .char_to_byte(from.min(self.buffer.len_chars()));
        let hit = if forward {
            (re.find_at(&hay, start).map(|m| m.start())).or_else(|| re.find(&hay).map(|m| m.start()))
        } else {
            // The last match that begins before us — `find_iter` is
            // left-to-right and non-overlapping, so `take_while` is exactly
            // "everything behind the cursor".
            let backwards = || re.find_iter(&hay).map(|m| m.start());
            (backwards().take_while(|&s| s < start).last()).or_else(|| backwards().last())
        };
        hit.map(|b| self.buffer.text.byte_to_char(b))
    }

    /// The pattern the *hits* are drawn from, which is not always the one `n`
    /// repeats.
    ///
    /// While a `/` prompt is open it is what has been typed so far, so the file
    /// lights up as you type and you can see how much a pattern catches before
    /// committing to it — which is the half of incremental search this editor
    /// had no way to show. Otherwise it is `last_search`, so the hits stay up
    /// after Enter: vim's `hlsearch`. Esc in Normal and `:noh` put them away and
    /// leave the pattern, so `n` still repeats it, and lights it up again.
    fn highlight_pattern(&self) -> &str {
        match self.prompt.as_ref() {
            Some(p) if p.kind == PromptKind::Search => &p.text,
            _ if self.hits_hidden => "",
            _ => &self.last_search,
        }
    }

    /// Every search hit in `buf` between two buffer lines, as char ranges.
    ///
    /// **Bounded by the window on purpose.** The whole-buffer answer is what an
    /// index would be, and `HlKind::Match`'s own doc said an index was what this
    /// wanted — but the reason it said so was that the alternative on offer was
    /// *one overlay per hit*, and `overlays_for_line` is a linear scan per drawn
    /// line. A screenful of text scanned once per pane is neither: it is the
    /// same shape as the highlight spans beside it, it cannot grow with the
    /// file, and there is nothing to keep in step with an edit because it is
    /// recomputed from the text every time it is asked for.
    ///
    /// `last` is exclusive and clamped, so a pane whose rows outrun the buffer
    /// asks about lines that are not there and gets nothing rather than a panic.
    ///
    /// The pattern comes from [`Vim::regex`], so it is compiled once per
    /// *change* of pattern rather than once per pane per drawn frame — see
    /// there for what that was worth, which is less than it sounds.
    pub fn search_hits(
        &self,
        buf: &crate::Buffer,
        first: usize,
        last: usize,
    ) -> Vec<(usize, usize)> {
        let pat = self.highlight_pattern();
        if pat.is_empty() {
            return Vec::new();
        }
        let Some(re) = self.vim.regex(pat, false) else {
            return Vec::new();
        };
        let lines = buf.len_lines();
        if first >= lines {
            return Vec::new();
        }
        let from = buf.line_start(first);
        let to = match last >= lines {
            true => buf.len_chars(),
            false => buf.line_start(last),
        };
        let text = buf.slice_string(from, to);
        // One walk for the whole window rather than a byte-to-char conversion
        // per hit: matches come out left to right and non-overlapping, so the
        // count only ever moves forward.
        let mut hits = Vec::new();
        let (mut byte, mut chars) = (0usize, 0usize);
        for m in re.find_iter(&text) {
            // A pattern that can match nothing — `x*` against a line with no
            // `x` — reports a hit at every position. Painting a zero-width
            // band draws nothing and costs a fill per character.
            if m.start() == m.end() {
                continue;
            }
            chars += text[byte..m.start()].chars().count();
            byte = m.start();
            let s = chars;
            chars += text[byte..m.end()].chars().count();
            byte = m.end();
            hits.push((from + s, from + chars));
        }
        hits
    }

    pub(super) fn search_from(&mut self, from: usize, forward: bool) -> Vec<EditorCommand> {
        if self.last_search.is_empty() {
            return vec![EditorCommand::Message("no previous search".into())];
        }
        self.hits_hidden = false;
        let pat = self.last_search.clone();
        if self.vim.regex(&pat, false).is_none() {
            return vec![EditorCommand::Message(format!("bad pattern: {pat}"))];
        }
        match self.search_pos(&pat, from, forward) {
            Some(at) => vec![EditorCommand::MoveTo(at)],
            None => vec![EditorCommand::Message(format!("pattern not found: {pat}"))],
        }
    }
}

// --- regex ---------------------------------------------------------------

/// The characters vim and PCRE disagree about, and they disagree *only* about
/// the backslash: in vim's default magic level `(` `)` `{` `}` `|` `+` `?` are
/// literal text and `\(` `\)` … are the operators. Exactly backwards.
const SWAPPED: &str = "(){}|+?";

/// A vim pattern, translated into the dialect the `regex` crate speaks.
///
/// Worth doing rather than telling everyone to write PCRE, because the whole
/// value of `/` is that it takes what your fingers already know: `\(foo\|bar\)`
/// has to mean a group, and `foo(1)` has to find a literal `foo(1)`. Swapping
/// the backslash on [`SWAPPED`], mapping `\<`/`\>` onto `\b` and honouring
/// `\c` is all of the difference that gets used.
///
/// Returns the pattern and whether it asked for case folding.
///
/// ponytail: the ceiling is everything vim spells with a backslash that has no
/// PCRE spelling at all — `\zs`/`\ze` (match boundaries inside a match),
/// `\{-}` (non-greedy), `\%(`, `\%V`, `\&`, and the `\v`/`\V`/`\M` magic-level
/// switches. Each passes straight through and therefore fails to compile,
/// which is the honest failure: you get "bad pattern" and not a silently
/// different match. Add them here, one at a time; there is nowhere else they
/// could go. Also passing through unchanged, and meaning the wrong thing:
/// `~` (vim's "the last replacement") is a literal tilde here.
pub(super) fn vim_regex(pat: &str) -> (String, bool) {
    let mut out = String::with_capacity(pat.len() + 8);
    let mut fold = false;
    let mut chars = pat.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                None => out.push_str("\\\\"),
                Some('<' | '>') => out.push_str("\\b"),
                Some('=') => out.push('?'),
                Some('c') => fold = true,
                Some('C') => {}
                Some(e) if SWAPPED.contains(e) => out.push(e),
                // `\.`, `\*`, `\[`, `\\`, and the classes `\w` `\s` `\d` `\b`,
                // all of which already mean the same thing in both.
                Some(e) => {
                    out.push('\\');
                    out.push(e);
                }
            },
            c if SWAPPED.contains(c) => {
                out.push('\\');
                out.push(c);
            }
            // `.` `*` `[` `]` `^` `$` need no help: same character, same job.
            c => out.push(c),
        }
    }
    (out, fold)
}

pub(super) fn compile(pat: &str, ignore_case: bool) -> Option<Regex> {
    let (src, fold) = vim_regex(pat);
    let src = match fold || ignore_case {
        true => format!("(?i){src}"),
        false => src,
    };
    Regex::new(&src).ok()
}

/// Vim writes `\1` for a capture and `&` for the whole match; the `regex` crate
/// writes `${1}` and `${0}`. Braced, so `\1x` is group 1 followed by an `x`
/// rather than a group named `1x`.
pub(super) fn vim_replacement(rep: &str) -> String {
    let mut out = String::with_capacity(rep.len());
    let mut chars = rep.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(d @ '0'..='9') => out.push_str(&format!("${{{d}}}")),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(e) => out.push(e),
                None => {}
            },
            '&' => out.push_str("${0}"),
            // A literal `$` in the replacement, which is the engine's sigil.
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out
}
