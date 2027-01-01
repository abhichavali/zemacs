//! One paragraph's lines: its runs broken between words, and where each piece of
//! each run goes. The rule the whole crate exists to get right is at [`wrap`].

use crate::{Align, FaceId, Family, Ground, Measure, Run, Style, Tag};

/// One line of a wrapped paragraph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// Top of the line, relative to its frame's rect.
    pub y: i32,
    /// The ascent plus the descent — how far the next line has to start down.
    pub height: i32,
    /// Where the glyphs sit, measured down from the line's own top. The largest
    /// ascent claimed by anything on the line, so runs of different sizes, and
    /// an inline equation, all sit on one baseline instead of each floating in
    /// its own band.
    pub baseline: i32,
    /// Left to right.
    pub pieces: Vec<Piece>,
    /// How wide the ellipsis after the last of them is, which has the style of the
    /// last. 0 when the paragraph was not cut short here.
    pub more: i32,
}

impl Line {
    /// How far below the baseline the line reaches — a descender, or the depth
    /// of an inline bitmap. Not a field, because it is exactly this.
    pub fn descent(&self) -> i32 {
        self.height - self.baseline
    }
}

/// As much of one run as landed on one line.
///
/// A byte range rather than a copy of the text: the painter has the scene, and
/// a paragraph that stored its own words would go out of step with the document
/// the moment the scene was rebuilt around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Which run of the [`Node::Text`] this came from.
    pub run: usize,
    /// Byte offsets into that run's `text`, `[start, end)`, always on character
    /// boundaries — and both zero for a picture or an icon, which has no text
    /// to slice and is always drawn whole.
    pub start: usize,
    pub end: usize,
    /// Left edge, relative to the frame's rect.
    pub x: i32,
    pub width: i32,
    /// How much of `width` is air in the box behind the words, before them and
    /// after them.
    pub pad: (i32, i32),
    /// The run's own tag, copied here for the reason [`Frame::tag`] is.
    pub tag: Option<Tag>,
}

/// Where a line's last piece ends, which is the line's width.
pub(crate) fn line_width(l: &Line) -> i32 {
    l.pieces.last().map_or(0, |p| p.x + p.width) + l.more
}

/// Push each line across the measure it was wrapped in.
///
/// Done after wrapping rather than during, because a line's width is not known
/// until the line is finished and the whole point is to move a *finished* line.
pub(crate) fn align_lines(lines: &mut [Line], width: i32, align: Align) {
    if align == Align::Start {
        return;
    }
    for l in lines.iter_mut() {
        let slack = width - line_width(l);
        if slack <= 0 {
            continue;
        }
        let dx = if align == Align::Center { slack / 2 } else { slack };
        for p in &mut l.pieces {
            p.x += dx;
        }
    }
}

/// A stretch of one run that is all whitespace, all not, or a whole image.
struct Seg {
    run: usize,
    start: usize,
    end: usize,
    space: bool,
}

/// Break the runs of one paragraph into lines no wider than `max_w`: of no more than
/// `most` lines, the last ending in an ellipsis, if that is not 0, and each `leading`
/// percent taller than what is on it.
pub(crate) fn wrap_to(runs: &[Run], max_w: i32, most: u16, leading: u16, m: &dyn Measure) -> Vec<Line> {
    let mut lines = shortened(runs, max_w, most, m);
    if leading > 0 {
        let mut y = 0;
        for l in &mut lines {
            // Half above and half below, so that a paragraph's words are in the
            // middle of its box as one line's are.
            let more = l.height * i32::from(leading) / 100;
            (l.y, l.baseline, l.height) = (y, l.baseline + more / 2, l.height + more);
            y += l.height;
        }
    }
    lines
}

fn shortened(runs: &[Run], max_w: i32, most: u16, m: &dyn Measure) -> Vec<Line> {
    let mut lines = wrap(runs, max_w, m);
    let most = usize::from(most);
    if most == 0 || lines.len() <= most {
        return lines;
    }
    lines.truncate(most);
    // Set again from where it begins, as far as the edge: a break between words
    // is for a line that has another under it.
    if let Some(last) = lines.last_mut() {
        if let Some(first) = last.pieces.first() {
            let y = last.y;
            *last = cut(runs, (first.run, first.start), max_w, m);
            last.y = y;
        }
    }
    lines
}

/// How wide the longest thing in `runs` that is not broken between words is.
pub(crate) fn longest_word(runs: &[Run], m: &dyn Measure) -> i32 {
    let (mut word, mut most) = (0.0f32, 0.0f32);
    for s in segments(runs) {
        word = if s.space { 0.0 } else { word + metrics(&s, runs, m).0 };
        most = most.max(word);
    }
    most.ceil() as i32
}

/// Where a word that has to be broken is best broken: after one of these, as a path or
/// a name with dashes in it would be by hand.
fn joint(c: char) -> bool {
    matches!(c, '/' | '-' | '.' | '_' | ',' | ':' | '=' | '&' | '?' | '\u{2013}' | '\u{2014}')
}

/// The part of `text` about the first of the `words` in it, put in `out`: from a word or
/// two before that one, with every one of them in the colour `mark`.
pub(crate) fn excerpt(text: &str, words: &str, style: Style, mark: FaceId, out: &mut Vec<Run>) {
    // How much of a text comes before the word it is shown for, which a narrow column has
    // to have room for and the word too; and how much is set at all, more than fits on
    // the lines a cell has.
    const BEFORE: usize = 20;
    const MOST: usize = 480;
    let plain = |text: &str| Run::Text { text: text.to_string(), style, tag: None };
    let words: Vec<Vec<char>> = words.split_whitespace().map(|w| w.chars().flat_map(char::to_lowercase).collect()).collect();
    // How much of `text` from `at` on is one of the words, whatever case it is in.
    let is = |at: usize| {
        words.iter().find_map(|w| {
            let mut want = w.iter().copied().peekable();
            for (n, c) in text[at..].char_indices() {
                for low in c.to_lowercase() {
                    if want.next() != Some(low) {
                        return None;
                    }
                }
                if want.peek().is_none() {
                    return Some(at + n + c.len_utf8());
                }
            }
            None
        })
    };
    let found = text.char_indices().map(|(at, _)| at).find(|&at| is(at).is_some());
    let first = found.unwrap_or(0);
    let mut from = text[..first].char_indices().rev().nth(BEFORE).map_or(0, |(at, _)| at);
    if from > 0 {
        from += text[from..first].find(char::is_whitespace).map_or(0, |at| at + 1);
        out.push(plain("\u{2026}"));
    }
    let end = text[from..].char_indices().nth(MOST).map_or(text.len(), |(at, _)| from + at);
    let (mut at, mut since) = (first, from);
    while found.is_some() && at < end {
        match is(at) {
            Some(to) => {
                if at > since {
                    out.push(plain(&text[since..at]));
                }
                let style = Style { face: Some(mark), ground: Ground::Mark, ..style };
                out.push(Run::Text { text: text[at..to].to_string(), style, tag: None });
                (at, since) = (to, to);
            }
            None => at += text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    if since < end {
        out.push(plain(&text[since..end]));
    }
}

/// As much of `runs` from `from` on as goes on one line with an ellipsis after it.
fn cut(runs: &[Run], from: (usize, usize), max_w: i32, m: &dyn Measure) -> Line {
    let (mut line, mut desc, mut x) = (Line::default(), 0, 0.0);
    let dots = |run: usize| runs[run].style().map_or(0.0, |s| m.advance("\u{2026}", Style { ground: Ground::None, ..s }));
    let mut segs = segments(runs).into_iter().skip_while(|s| (s.run, s.start) < from);
    let over = |x: f32, run: usize| (x + dots(run)).round() as i32 > max_w;
    let mut last = from.0;
    for s in segs.by_ref() {
        let (w, ascent, descent) = metrics(&s, runs, m);
        last = s.run;
        if !over(x + w, s.run) {
            x += put(&mut line, &mut desc, &s, runs, x, (w, ascent, descent), m);
            continue;
        }
        if let (Run::Text { text, style, .. }, false) = (&runs[s.run], solid(&runs[s.run])) {
            let mut end = s.start;
            for (at, ch) in text[s.start..s.end].char_indices() {
                let to = s.start + at + ch.len_utf8();
                if over(x + m.advance(&text[s.start..to], *style), s.run) {
                    break;
                }
                end = to;
            }
            if end > s.start {
                let w = m.advance(&text[s.start..end], *style);
                put(&mut line, &mut desc, &Seg { end, ..s }, runs, x, (w, ascent, descent), m);
            }
        }
        break;
    }
    line.more = dots(last).round() as i32;
    line.height = line.baseline + desc;
    line
}

/// Break the runs of one paragraph into lines no wider than `max_w`.
///
/// The rule the whole crate exists to get right: **the runs are one flow**. A
/// bold word mid-sentence does not start a new box, a break may fall inside a
/// run, and a word split across a run boundary — "hel" upright and "lo" bold —
/// is still one word that moves to the next line whole. So the runs are
/// flattened into segments first and the words found afterwards, across them.
/// An image run is one such segment, which is what makes `$x_1$` glue to the
/// comma after it instead of stranding the comma on the next line.
///
/// Greedy: each word goes on the current line if it fits and starts a new one
/// if it does not. Knuth-Plass would break a paragraph better and would need
/// the whole paragraph's badness before it could place the first line, which is
/// not a trade a document that relays out whole should be making yet.
///
/// The whitespace a break lands on is dropped, so the next line starts at the
/// word rather than one space in. Whitespace anywhere else is kept exactly as
/// written, including a newline: a paragraph is prose, and if it wanted a hard
/// break it wanted two paragraphs.
pub(crate) fn wrap(runs: &[Run], max_w: i32, m: &dyn Measure) -> Vec<Line> {
    let max_w = max_w.max(0);
    let segs = segments(runs);
    let mut lines = Vec::new();
    let mut cur = Line::default();
    // The descent is not a field of `Line` — it is `height - baseline` there —
    // so it rides alongside until the line is finished and the two become one.
    let mut desc = 0;
    let mut y = 0;
    // In fractions of a pixel, and rounded only into a piece. Rounded a word at a
    // time, a 4.45-pixel space is a 4-pixel one everywhere it occurs, and the line
    // ends up a tenth of a space short for every word in it.
    let mut x = 0.0;
    let over = |x: f32| x.round() as i32 > max_w;
    // Whitespace waiting to hear whether the next word is joining this line. If
    // it is not, this is the space the break ate.
    let mut pending: Vec<usize> = Vec::new();
    let mut pending_w = 0.0;

    let mut i = 0;
    while i < segs.len() {
        if segs[i].space {
            pending_w += metrics(&segs[i], runs, m).0;
            pending.push(i);
            i += 1;
            continue;
        }
        let start = i;
        while i < segs.len() && !segs[i].space {
            i += 1;
        }
        let word = &segs[start..i];
        let word_w: f32 = word.iter().map(|s| metrics(s, runs, m).0).sum();

        if !cur.pieces.is_empty() && over(x + pending_w + word_w) {
            flush(&mut lines, &mut cur, &mut desc, &mut y);
            x = 0.0;
        } else {
            for &p in &pending {
                x += emit(&mut cur, &mut desc, &segs[p], runs, x, m);
            }
        }
        pending.clear();
        pending_w = 0.0;

        if !over(x + word_w) {
            for s in word {
                x += emit(&mut cur, &mut desc, s, runs, x, m);
            }
        } else {
            // A word with nowhere to fit, even alone on a line. It breaks at its
            // last joint that fits, and failing one at the character that
            // overflows, rather than running off the edge, because a URL that
            // vanished into the margin is worse than an ugly break. At least one character goes on every line — the check is
            // against a line that already has something on it — so this
            // terminates even when the viewport is a single pixel wide.
            //
            // The overflowing character is found by measuring what of the word
            // is on the line so far, with and without it, because the letters of
            // a word set in a proportional face are not as wide together as they
            // are apart, and the painter sets what lands on the line as one
            // word. A character's own share is the difference. That measures a
            // line's worth of characters over again for each of them, and a
            // line's worth is what bounds it.
            for s in word {
                match &runs[s.run] {
                    // A bitmap cannot be broken into characters, nor may a key's
                    // name. If it does not fit a line of its own it overflows,
                    // because the alternative is not drawing it.
                    r if solid(r) => {
                        let w = metrics(s, runs, m).0;
                        if !cur.pieces.is_empty() && over(x + w) {
                            flush(&mut lines, &mut cur, &mut desc, &mut y);
                            x = 0.0;
                        }
                        x += emit(&mut cur, &mut desc, s, runs, x, m);
                    }
                    Run::Text { text, style, .. } => {
                        // Where this word's part of the line begins, and how
                        // wide it is so far.
                        let (mut from, mut wide) = (s.start, 0.0);
                        // A joint at a time, and a character at a time where even
                        // that is too much for a line of its own.
                        for (at, end) in parts(text, s.start, s.end, |t| !over(m.advance(t, *style))) {
                            let mut w = m.advance(&text[from..end], *style) - wide;
                            if !cur.pieces.is_empty() && over(x + w) {
                                flush(&mut lines, &mut cur, &mut desc, &mut y);
                                x = 0.0;
                                (from, wide) = (at, 0.0);
                                w = m.advance(&text[from..end], *style);
                            }
                            wide += w;
                            let one = Seg { run: s.run, start: at, end, space: false };
                            let (_, ascent, descent) = metrics(&one, runs, m);
                            x += put(&mut cur, &mut desc, &one, runs, x, (w, ascent, descent), m);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // A paragraph that is *only* whitespace has parked every segment in
    // `pending` and never met a word to flush them in front of, so it would
    // finish with no lines and therefore no height at all. That is right for a
    // trailing space after a word — it is the space a break ate — and wrong for
    // the one case where the whitespace is the whole content: a blank line in a
    // listing, which `docs/gui.org` says is a `text` node of its own, would
    // silently close up and the code block would lose its paragraphing.
    if cur.pieces.is_empty() && lines.is_empty() && !pending.is_empty() {
        for &p in &pending {
            x += emit(&mut cur, &mut desc, &segs[p], runs, x, m);
        }
    }
    if !cur.pieces.is_empty() {
        flush(&mut lines, &mut cur, &mut desc, &mut y);
    }
    lines
}

/// `text` from `start` to `end`, a word too long for a line, cut where it may be broken:
/// after its joints, and between any two characters of a part that does not fit either.
fn parts(text: &str, start: usize, end: usize, fits: impl Fn(&str) -> bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = start;
    for (at, c) in text[start..end].char_indices() {
        let to = start + at + c.len_utf8();
        if !joint(c) && to < end {
            continue;
        }
        match fits(&text[from..to]) {
            true => out.push((from, to)),
            false => out.extend(text[from..to].char_indices().map(|(n, c)| (from + n, from + n + c.len_utf8()))),
        }
        from = to;
    }
    out
}

/// Every run cut into alternating stretches of whitespace and not — and an
/// image run into exactly one stretch, since it is one indivisible thing.
fn segments(runs: &[Run]) -> Vec<Seg> {
    let mut segs = Vec::new();
    for (run, r) in runs.iter().enumerate() {
        let text = match r {
            Run::Text { text, .. } if text.is_empty() => continue,
            Run::Text { text, .. } if !solid(r) => text,
            Run::Text { text, .. } => {
                segs.push(Seg { run, start: 0, end: text.len(), space: false });
                continue;
            }
            _ => {
                segs.push(Seg { run, start: 0, end: 0, space: false });
                continue;
            }
        };
        let mut start = 0;
        let mut kind: Option<bool> = None;
        for (at, ch) in text.char_indices() {
            // A no-break space is for exactly this.
            let space = ch.is_whitespace() && ch != '\u{a0}';
            match kind {
                Some(k) if k == space => {}
                Some(k) => {
                    segs.push(Seg { run, start, end: at, space: k });
                    start = at;
                    kind = Some(space);
                }
                None => {
                    start = at;
                    kind = Some(space);
                }
            }
        }
        if let Some(k) = kind {
            segs.push(Seg { run, start, end: text.len(), space: k });
        }
    }
    segs
}

/// Whether a run is one thing and never broken: a picture, a chip, a key.
fn solid(run: &Run) -> bool {
    match run {
        Run::Text { style, .. } => matches!(style.ground, Ground::Chip | Ground::Key),
        _ => true,
    }
}

/// The air inside a run's box, before this segment and after it. Only the ends of
/// the run have any, so that code which breaks across lines is not padded at the
/// break.
fn padding(s: &Seg, runs: &[Run], m: &dyn Measure) -> (i32, i32) {
    match &runs[s.run] {
        Run::Text { text, style, .. } if style.ground != Ground::None => {
            let (x, y) = style.ground.pad();
            let mut x = m.pt(x);
            if style.ground == Ground::Key {
                // The cap of a narrow letter is as wide as it is tall.
                let tall = m.line(*style).0 + 2 * m.pt(y);
                x = x.max((tall - m.advance(text, *style).ceil() as i32) / 2);
            }
            (if s.start == 0 { x } else { 0 }, if s.end == text.len() { x } else { 0 })
        }
        _ => (0, 0),
    }
}

/// A segment's advance, and how far it rises above the baseline and hangs below
/// it — the three numbers a line is built out of.
fn metrics(s: &Seg, runs: &[Run], m: &dyn Measure) -> (f32, i32, i32) {
    match &runs[s.run] {
        Run::Text { text, style, .. } => {
            let (h, ascent) = m.line(leading(runs, *style));
            let (before, after) = padding(s, runs, m);
            let (_, y) = style.ground.pad();
            let y = m.pt(y);
            let w = m.advance(&text[s.start..s.end], *style) + (before + after) as f32;
            (w, ascent + y, (h - ascent).max(0) + y)
        }
        // The bitmap rises `height - depth` above the baseline and hangs
        // `depth` below it. That is the whole of why `depth` exists: without it
        // an inline `$x_1$` sits on the baseline by its bottom edge and the
        // subscript floats above the text it belongs to.
        Run::Image { width, height, depth, .. } => {
            let (h, d) = (clamp_u32(*height), clamp_u32(*depth));
            (clamp_u32(*width) as f32, (h - d).max(0), d)
        }
        // A square the size of the line, whose middle is the middle of a capital.
        Run::Icon { style, .. } => {
            let (h, ascent) = m.line(*style);
            (h as f32, ascent, (h - ascent).max(0))
        }
        // Text by the time a line is made of them: `layout::resolve`.
        Run::Cell { .. } | Run::Field { .. } | Run::Tally { .. } => (0.0, 0, 0),
    }
}

/// The style whose line box text in `style` takes, in a paragraph of `runs`.
///
/// Its own, except for a word of code in a sentence: that takes the sentence's.
/// A coding face is drawn on a taller line than a text face of the same size, and
/// a paragraph would open up by a pixel or two at every line with a key's name in
/// it. The letters themselves are no taller, so nothing is cut or touches.
fn leading(runs: &[Run], style: Style) -> Style {
    if style.family != Family::Mono {
        return style;
    }
    let prose = runs.iter().filter_map(|r| match r {
        Run::Text { style: s, .. } if s.family != Family::Mono && s.size >= style.size => Some(*s),
        _ => None,
    });
    prose.min_by_key(|s| s.size).unwrap_or(style)
}

/// Put a segment on the current line at `x`, and answer how wide it was.
///
/// Adjacent text from the same run is merged into one piece rather than left as
/// several, so the painter makes one call per run per line and a kerning pair is
/// not split down the middle by an accident of how the words were found. An
/// image run has one segment and so never merges with anything.
fn emit(cur: &mut Line, desc: &mut i32, s: &Seg, runs: &[Run], x: f32, m: &dyn Measure) -> f32 {
    put(cur, desc, s, runs, x, metrics(s, runs, m), m)
}

/// [`emit`] for a segment whose three numbers are known.
fn put(
    cur: &mut Line,
    desc: &mut i32,
    s: &Seg,
    runs: &[Run],
    x: f32,
    (w, ascent, descent): (f32, i32, i32),
    m: &dyn Measure,
) -> f32 {
    let pad = padding(s, runs, m);
    let end = (x + w).round() as i32;
    // The line clears the tallest thing on it and sits on the lowest baseline
    // claimed, which is what puts a 200% word, an inline equation and the body
    // text around them on one line instead of three overlapping bands.
    cur.baseline = cur.baseline.max(ascent);
    *desc = (*desc).max(descent);
    match cur.pieces.last_mut() {
        Some(p) if p.run == s.run && p.end == s.start => {
            p.end = s.end;
            p.width = end - p.x;
            p.pad.1 = pad.1;
        }
        _ => cur.pieces.push(Piece {
            run: s.run,
            start: s.start,
            end: s.end,
            x: x.round() as i32,
            width: end - x.round() as i32,
            pad,
            tag: runs[s.run].tag(),
        }),
    }
    w
}

fn flush(lines: &mut Vec<Line>, cur: &mut Line, desc: &mut i32, y: &mut i32) {
    cur.height = cur.baseline + *desc;
    cur.y = *y;
    *y += cur.height;
    lines.push(std::mem::take(cur));
    *desc = 0;
}

pub(crate) fn clamp_u32(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}
