//! Drawings read back out of printed Lisp: `zemacs_paint`'s [`Canvas`], [`Style`]
//! and [`Paint`], from the plain lists an author writes them in.
//!
//! The same bridge `scene.rs` is, for the same reasons: one string crosses into
//! Rust, nothing in it is ever evaluated, and nothing here panics whatever it says.
//! It is a reader of its own because a drawing is made of fractions, colours by name
//! and things that move, and a scene of integers. `runtime/graphics.lisp` prints what
//! this reads and `docs/graphics.org` is what an author reads.
//!
//! ```text
//! (canvas :units (100 40)
//!   (rect 0 0 100 40 :radius 6 :fill (linear 90 "accent" "string"))
//!   (circle 20 20 (animate 6 9 :ms 900 :repeat t :direction alternate) :fill "page"))
//! ```
//!
//! An item is a head, its places, and keywords in any order. What is under the
//! pointer, `:hover`, and what a thing comes in from, `:enter`, are more of the same
//! keywords, read on top of the item's own: see [`Reader::states`].

use std::sync::Arc;
use zemacs_core::HlKind;
use zemacs_paint::*;

/// How deep a form may nest: `scene.rs` has the reason.
const MAX_DEPTH: usize = 64;
/// How many things one drawing may hold. A loop that does not end is a message then
/// and not a machine out of memory.
const MAX_ITEMS: usize = 50_000;

type Read<T> = Result<T, String>;

/// A drawing: `(canvas ITEM...)`.
pub fn canvas(src: &str) -> Read<Canvas> {
    let forms = parse(src)?;
    let r = Reader { src, left: std::cell::Cell::new(MAX_ITEMS) };
    let (head, rest) = r.head(&forms)?;
    if head != "canvas" {
        return r.wrong(&forms, "expected (canvas ...)");
    }
    let (args, keys) = r.split(rest)?;
    let mut c = Canvas::default();
    for (key, form) in keys {
        match key {
            "units" => {
                let [w, h] = r.pair(form)?;
                c.units = Some([F::from(w.v()), F::from(h.v())]);
            }
            "transition" => c.transition = r.timing(form)?,
            "on-hover" => c.hover = r.tag(form)?,
            "on-drag" => c.drag = r.tag(form)?,
            _ => return r.wrong(form, &format!("(canvas ...) has no `:{key}`")),
        }
    }
    c.items = args.iter().map(|f| r.item(f)).collect::<Read<_>>()?;
    Ok(c)
}

/// How a box looks: `(:fill PAINT :shadow (...) ...)`.
pub fn style(src: &str) -> Read<Style> {
    let form = parse(src)?;
    let r = Reader { src, left: std::cell::Cell::new(MAX_ITEMS) };
    let Is::List(items) = &form.is else { return r.wrong(&form, "expected a list of keywords") };
    let (args, keys) = r.split(items)?;
    if let Some(a) = args.first() {
        return r.wrong(a, "a style is keywords and their values");
    }
    let (mut s, over, enter) = r.states(&keys, |keys| {
        let mut s = Style::default();
        for (key, form) in keys {
            match *key {
                "radius" => s.radii = Some(r.radii(form)?),
                "key" => s.key = r.key(form)?,
                "border" => s.border.get_or_insert_default().paint = r.paint(form)?,
                key => {
                    if !r.look(key, form, &mut s.fill, &mut s.border, &mut s.fx)? {
                        return r.wrong(form, &format!("a style has no `:{key}`"));
                    }
                }
            }
        }
        if let Some(b) = &mut s.border {
            b.side = Side::Inside;
        }
        Ok(s)
    })?;
    let mut all: Vec<Style> = over.into_iter().chain(enter).collect();
    for other in &mut all {
        alike(&mut s.fill, &mut other.fill, &mut s.border, &mut other.border, &mut s.fx, &mut other.fx);
        if s.radii.is_some() != other.radii.is_some() {
            other.radii = s.radii.clone().or(other.radii.take());
        }
    }
    // What the second needed, the first now has as well.
    for other in &mut all {
        alike(&mut s.fill, &mut other.fill, &mut s.border, &mut other.border, &mut s.fx, &mut other.fx);
    }
    let mut all = all.into_iter().map(Arc::new);
    let has = |k: &str| keys.iter().any(|(key, _)| *key == k);
    s.over = has("hover").then(|| all.next()).flatten();
    s.enter = has("enter").then(|| all.next()).flatten();
    if s.fx.transition.is_none() && (s.over.is_some() || s.enter.is_some()) {
        s.fx.transition = Some(Timing::default());
    }
    Ok(s)
}

/// What fills an area, by itself: a backdrop.
pub fn paint(src: &str) -> Read<Paint> {
    let form = parse(src)?;
    Reader { src, left: std::cell::Cell::new(MAX_ITEMS) }.paint(&form)
}

/// Where the file of a shader is: `NAME.metal` in `shaders/` beside your init file,
/// or else the one that ships. A name with a separator in it is a path.
pub fn shader_file(name: &str) -> Option<Arc<str>> {
    if name.contains('/') {
        return std::path::Path::new(name).is_file().then(|| name.into());
    }
    let shipped = std::env::var_os("ZEMACS_RUNTIME").map(std::path::PathBuf::from);
    let dirs = crate::INIT_DIR.get().cloned().into_iter().chain(shipped);
    let path = dirs.map(|d| d.join("shaders").join(format!("{name}.metal"))).find(|p| p.is_file())?;
    Some(path.to_string_lossy().into())
}

// --- forms ------------------------------------------------------------------

struct Form {
    /// Where it begins and ends, for a message to quote.
    at: (usize, usize),
    is: Is,
}

enum Is {
    Num(f32),
    Str(String),
    /// In small letters, whatever the printer made of them.
    Sym(String),
    Key(String),
    List(Vec<Form>),
}

/// The one form `src` holds.
fn parse(src: &str) -> Read<Form> {
    fn space(src: &str, at: &mut usize) {
        *at += src[*at..].len() - src[*at..].trim_start().len();
    }
    fn form(src: &str, at: &mut usize, depth: usize) -> Read<Form> {
        space(src, at);
        let from = *at;
        let is = match src[from..].chars().next() {
            None => return Err("the drawing ends in the middle".into()),
            Some(')') => return Err(format!("a `)` that closes nothing, at {from}")),
            Some('(') => {
                if depth >= MAX_DEPTH {
                    return Err(format!("nested deeper than {MAX_DEPTH} lists"));
                }
                *at += 1;
                let mut items = Vec::new();
                loop {
                    space(src, at);
                    match src[*at..].chars().next() {
                        Some(')') => break,
                        None => return Err(format!("a `(` that is never closed, at {from}")),
                        Some(_) => items.push(form(src, at, depth + 1)?),
                    }
                }
                *at += 1;
                Is::List(items)
            }
            Some('"') => {
                let mut out = String::new();
                let mut chars = src[from + 1..].char_indices();
                loop {
                    match chars.next() {
                        Some((i, '"')) => break *at = from + 1 + i + 1,
                        Some((_, '\\')) => out.extend(chars.next().map(|c| c.1)),
                        Some((_, c)) => out.push(c),
                        None => return Err(format!("a string that never ends, at {from}")),
                    }
                }
                Is::Str(out)
            }
            Some(_) => {
                let end = src[from..].find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"'));
                *at = end.map_or(src.len(), |e| from + e);
                let word = &src[from..*at];
                match word.parse::<f32>() {
                    // `nan` and `inf` are words to Rust and no numbers of a drawing.
                    Ok(n) if n.is_finite() && word.contains(|c: char| c.is_ascii_digit()) => Is::Num(n),
                    _ => match word.strip_prefix(':') {
                        Some(k) => Is::Key(k.to_ascii_lowercase()),
                        // A symbol of another package prints with its name on it.
                        None => Is::Sym(word.rsplit(':').next().unwrap_or(word).to_ascii_lowercase()),
                    },
                }
            }
        };
        Ok(Form { at: (from, *at), is })
    }
    let mut at = 0;
    let one = form(src, &mut at, 0)?;
    space(src, &mut at);
    if at < src.len() {
        return Err("more than one form".into());
    }
    Ok(one)
}

type Keys<'f> = Vec<(&'f str, &'f Form)>;

struct Reader<'s> {
    src: &'s str,
    /// How many more things there may be.
    left: std::cell::Cell<usize>,
}

impl Reader<'_> {
    /// `what` is wrong, and the form it is wrong with.
    fn wrong<T>(&self, form: &Form, what: &str) -> Read<T> {
        let text = &self.src[form.at.0..form.at.1];
        let shown: String = text.chars().take(48).collect();
        let more = if shown.len() < text.len() { "…" } else { "" };
        Err(format!("{what}: {shown}{more}"))
    }

    fn head<'f>(&self, form: &'f Form) -> Read<(&'f str, &'f [Form])> {
        match &form.is {
            Is::List(items) => match items.first() {
                Some(Form { is: Is::Sym(name), .. }) => Ok((name, &items[1..])),
                _ => self.wrong(form, "expected a name first"),
            },
            _ => self.wrong(form, "expected a list"),
        }
    }

    /// The places of a form, and its keywords with their values.
    fn split<'f>(&self, items: &'f [Form]) -> Read<(Vec<&'f Form>, Keys<'f>)> {
        let (mut args, mut keys) = (Vec::new(), Vec::new());
        let mut items = items.iter();
        while let Some(f) = items.next() {
            match &f.is {
                Is::Key(k) => match items.next() {
                    Some(v) => keys.push((k.as_str(), v)),
                    None => return self.wrong(f, "a keyword with nothing after it"),
                },
                _ => args.push(f),
            }
        }
        Ok((args, keys))
    }

    // --- values --------------------------------------------------------------

    fn num(&self, form: &Form) -> Read<Num> {
        match &form.is {
            Is::Num(n) => Ok((*n).into()),
            Is::List(_) if self.head(form)?.0 == "animate" => {
                Ok(Num::Moves(Box::new(self.track(form, |f| self.num(f))?)))
            }
            _ => self.wrong(form, "expected a number"),
        }
    }

    /// A number written out of a hundred, for what is a share of something.
    fn share(&self, form: &Form) -> Read<Num> {
        fn of(n: Num) -> Num {
            match n {
                Num::Is(f) => (f.0 / 100.0).into(),
                Num::Moves(t) => {
                    let keys = t.keys.into_iter().map(|(at, n)| (at, of(n))).collect();
                    Num::Moves(Box::new(Track { keys, timing: t.timing }))
                }
            }
        }
        Ok(of(self.num(form)?))
    }

    fn plain(&self, form: &Form) -> Read<f32> {
        match form.is {
            Is::Num(n) => Ok(n),
            _ => self.wrong(form, "expected a number that does not move"),
        }
    }

    fn list<'f>(&self, form: &'f Form) -> Read<&'f [Form]> {
        match &form.is {
            Is::List(items) => Ok(items),
            Is::Sym(s) if s == "nil" => Ok(&[]),
            _ => self.wrong(form, "expected a list"),
        }
    }

    fn pair(&self, form: &Form) -> Read<Point> {
        match self.list(form)? {
            [a, b] => Ok([self.num(a)?, self.num(b)?]),
            _ => self.wrong(form, "expected two numbers"),
        }
    }

    /// Two numbers, or one that is both.
    fn both(&self, form: &Form) -> Read<Point> {
        match &form.is {
            Is::List(items) if items.len() == 2 => self.pair(form),
            _ => self.num(form).map(|n| [n.clone(), n]),
        }
    }

    fn shares(&self, form: &Form) -> Read<Point> {
        match self.list(form)? {
            [a, b] => Ok([self.share(a)?, self.share(b)?]),
            _ => self.wrong(form, "expected two shares, in percent"),
        }
    }

    fn word<'f>(&self, form: &'f Form) -> Read<&'f str> {
        match &form.is {
            Is::Sym(s) | Is::Key(s) | Is::Str(s) => Ok(s),
            _ => self.wrong(form, "expected a word"),
        }
    }

    fn one_of<T: Copy>(&self, form: &Form, words: &[(&str, T)]) -> Read<T> {
        let w = self.word(form)?;
        match words.iter().find(|(name, _)| *name == w) {
            Some((_, v)) => Ok(*v),
            None => {
                let names: Vec<&str> = words.iter().map(|w| w.0).collect();
                self.wrong(form, &format!("expected one of {}", names.join(", ")))
            }
        }
    }

    fn flag(&self, form: &Form) -> Read<bool> {
        self.one_of(form, &[("t", true), ("nil", false)])
    }

    fn tag(&self, form: &Form) -> Read<Option<Tag>> {
        match &form.is {
            Is::Num(n) => Ok(Some(*n as Tag)),
            Is::Sym(s) if s == "nil" => Ok(None),
            _ => self.wrong(form, "expected a tag"),
        }
    }

    fn key(&self, form: &Form) -> Read<Option<u64>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        match &form.is {
            Is::Num(n) => n.to_bits().hash(&mut h),
            Is::Str(s) | Is::Key(s) => s.hash(&mut h),
            Is::Sym(s) if s == "nil" => return Ok(None),
            Is::Sym(s) => s.hash(&mut h),
            Is::List(_) => return self.wrong(form, "expected a number or a name for :key"),
        }
        Ok(Some(h.finish() >> 1))
    }

    /// `V...`, evenly over the time or each `(at PERCENT V)`, and how it goes.
    fn track<T>(&self, form: &Form, value: impl Fn(&Form) -> Read<T>) -> Read<Track<T>> {
        let (args, keys) = self.split(self.head(form)?.1)?;
        let last = args.len().saturating_sub(1).max(1) as f32;
        let mut track = Track { keys: Vec::new(), timing: Timing { ms: 1000, ..Timing::default() } };
        for (n, a) in args.iter().enumerate() {
            let key = match &a.is {
                Is::List(_) if self.head(a).is_ok_and(|h| h.0 == "at") => match self.head(a)?.1 {
                    [at, v] => (F::from(self.plain(at)? / 100.0), value(v)?),
                    _ => return self.wrong(a, "expected (at PERCENT VALUE)"),
                },
                _ => (F::from(n as f32 / last), value(a)?),
            };
            track.keys.push(key);
        }
        if track.keys.is_empty() {
            return self.wrong(form, "nothing to go through");
        }
        track.keys.sort_by(|a, b| a.0 .0.total_cmp(&b.0 .0));
        for (key, f) in keys {
            if !self.time(key, f, &mut track.timing)? {
                return self.wrong(f, &format!("(animate ...) has no `:{key}`"));
            }
        }
        Ok(track)
    }

    fn time(&self, key: &str, form: &Form, t: &mut Timing) -> Read<bool> {
        match key {
            "ms" => t.ms = self.plain(form)?.clamp(0.0, 1e9) as u32,
            "delay" => t.delay = self.plain(form)? as i32,
            "ease" => t.ease = self.ease(form)?,
            "repeat" => {
                t.repeat = match &form.is {
                    Is::Sym(s) if s == "t" => Repeat::Forever,
                    Is::Sym(s) if s == "nil" => Repeat::Times(F(1.0)),
                    _ => Repeat::Times(self.plain(form)?.into()),
                }
            }
            "direction" => {
                t.direction = self.one_of(form, &[
                    ("forward", Direction::Forward),
                    ("backward", Direction::Backward),
                    ("alternate", Direction::Alternate),
                ])?
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn ease(&self, form: &Form) -> Read<Ease> {
        if let Is::List(_) = form.is {
            let (head, rest) = self.head(form)?;
            let n: Vec<f32> = rest.iter().map(|f| self.plain(f)).collect::<Read<_>>()?;
            return match (head, &n[..]) {
                ("bezier", [a, b, c, d]) => Ok(Ease::bezier(*a, *b, *c, *d)),
                ("spring", [k, c]) => Ok(Ease::Spring { stiffness: F(*k), damping: F(*c) }),
                ("steps", [n]) => Ok(Ease::Steps(*n as u16)),
                _ => self.wrong(form, "expected (bezier X1 Y1 X2 Y2), (spring STIFFNESS DAMPING) or (steps N)"),
            };
        }
        let w = self.word(form)?;
        Ease::named(w).map_or_else(|| self.wrong(form, "no such ease"), Ok)
    }

    /// `MS`, `(MS EASE DELAY)`, `t` for the usual one, or nothing.
    fn timing(&self, form: &Form) -> Read<Option<Timing>> {
        let mut t = Timing::default();
        match &form.is {
            Is::Sym(s) if s == "nil" => return Ok(None),
            Is::Sym(s) if s == "t" => {}
            Is::List(items) => {
                let (args, keys) = self.split(items)?;
                for (i, f) in args.iter().enumerate() {
                    let key = ["ms", "ease", "delay"].get(i).copied().unwrap_or("");
                    if !self.time(key, f, &mut t)? {
                        return self.wrong(form, "expected (MS EASE DELAY)");
                    }
                }
                for (key, f) in keys {
                    if !self.time(key, f, &mut t)? {
                        return self.wrong(f, &format!("a transition has no `:{key}`"));
                    }
                }
            }
            _ => t.ms = self.plain(form)?.clamp(0.0, 1e9) as u32,
        }
        Ok(Some(t))
    }

    // --- colours and paints ----------------------------------------------------

    /// `"#f80"`, `"accent"`, `"accent 20%"` for that much of it over the page, and any
    /// of them with `"/ 50%"` after it for how solid it is.
    fn ink(&self, form: &Form) -> Read<Ink> {
        if let Is::List(_) = form.is {
            if self.head(form)?.0 == "animate" {
                return Ok(Ink::Moves(Box::new(self.track(form, |f| self.ink(f))?)));
            }
        }
        let text = self.word(form)?;
        let percent = |s: &str| s.trim().strip_suffix('%').and_then(|n| n.trim().parse::<f32>().ok()).filter(|n| n.is_finite()).map(|n| (n / 100.0).clamp(0.0, 1.0));
        // Not the slash inside `rgb(1 2 3 / 50%)`, which is that colour's own.
        let (name, alpha) = match text.rsplit_once('/').filter(|(_, a)| !a.contains(')')) {
            Some((name, a)) => match percent(a) {
                Some(a) => (name.trim(), a),
                None => return self.wrong(form, "expected a percentage after the /"),
            },
            None => (text.trim(), 1.0),
        };
        if let Some([r, g, b, a]) = colour(name) {
            return Ok(Ink::rgba([r, g, b, a * alpha]));
        }
        let (name, strength) = match name.rsplit_once(' ') {
            Some((n, s)) if percent(s).is_some() => (n.trim(), percent(s).unwrap_or(1.0)),
            _ => (name, 1.0),
        };
        let own = zemacs_paint::ink::NAMES.iter().find(|n| n.0 == name).map(|n| n.1);
        match own.or_else(|| HlKind::from_name(name).map(HlKind::face_id)) {
            Some(face) => Ok(Ink::Face { face, strength: strength.into(), alpha: alpha.into() }),
            None => self.wrong(form, "no such colour"),
        }
    }

    fn stops(&self, form: &Form, args: &[&Form]) -> Read<Vec<Stop>> {
        let mut out = Vec::new();
        for a in args {
            let moving = matches!(a.is, Is::List(_)) && self.head(a).is_ok_and(|h| h.0 == "animate");
            out.push(match &a.is {
                Is::List(items) if !moving => match &items[..] {
                    [ink, at] => (self.ink(ink)?, Some(self.share(at)?)),
                    _ => return self.wrong(a, "expected (COLOUR PERCENT)"),
                },
                _ => (self.ink(a)?, None),
            });
        }
        if out.is_empty() {
            return self.wrong(form, "a gradient needs a colour");
        }
        // The ones that do not say are spread between the ones that do.
        let n = out.len();
        out[0].1.get_or_insert(0.0.into());
        if n > 1 {
            out[n - 1].1.get_or_insert(1.0.into());
        }
        for i in 0..n {
            if out[i].1.is_none() {
                let next = (i..n).find(|&j| out[j].1.is_some()).unwrap_or(n - 1);
                let v = |j: usize| out[j].1.as_ref().map_or(0.0, Num::v);
                let (a, b) = (v(i - 1), v(next));
                out[i].1 = Some((a + (b - a) / (next - i + 1) as f32).into());
            }
        }
        Ok(out.into_iter().map(|(ink, at)| Stop { at: at.unwrap_or_default(), ink }).collect())
    }

    fn paint(&self, form: &Form) -> Read<Paint> {
        let (head, rest) = match &form.is {
            Is::List(_) => self.head(form)?,
            _ => return Ok(Paint::Solid(self.ink(form)?)),
        };
        if head == "animate" {
            return Ok(Paint::Solid(self.ink(form)?));
        }
        let (args, keys) = self.split(rest)?;
        let key = |name: &str| keys.iter().rev().find(|(k, _)| *k == name).map(|(_, f)| *f);
        let known = |names: &[&str]| match keys.iter().find(|(k, _)| !names.contains(k)) {
            Some((k, f)) => self.wrong::<()>(f, &format!("({head} ...) has no `:{k}`")),
            None => Ok(()),
        };
        let spread = || match key("spread") {
            Some(f) => self.one_of(f, &[("pad", Spread::Pad), ("repeat", Spread::Repeat), ("reflect", Spread::Reflect)]),
            None => Ok(Spread::Pad),
        };
        let print = || -> Read<Print> {
            let size = |f: &Form| -> Read<F> { Ok(self.num(f)?.v().max(0.0).into()) };
            Ok(match (key("dither"), key("halftone")) {
                (Some(f), _) => Print::Dither(size(f)?),
                (None, Some(f)) => Print::Halftone(size(f)?),
                (None, None) => Print::Smooth,
            })
        };
        let middle = |name: &str| key(name).map_or(Ok([0.5.into(), 0.5.into()]), |f| self.shares(f));
        match head {
            "linear" => {
                known(&["from", "to", "spread", "dither", "halftone"])?;
                // Down, unless it says: which is CSS's.
                let turns = args.first().is_some_and(|a| self.num(a).is_ok());
                let angle = if turns { self.num(args[0])? } else { 180.0.into() };
                let line = match (key("from"), key("to")) {
                    (Some(a), Some(b)) => Some([self.shares(a)?, self.shares(b)?]),
                    (None, None) => None,
                    _ => return self.wrong(form, "a line needs both :from and :to"),
                };
                Ok(Paint::Linear { angle, line, stops: self.stops(form, &args[usize::from(turns)..])?, spread: spread()?, print: print()? })
            }
            "radial" => {
                known(&["at", "radius", "fit", "spread", "dither", "halftone"])?;
                let radius = key("radius").map_or(Ok(1.0.into()), |f| self.share(f))?;
                let fit = key("fit").map_or(Ok(false), |f| self.flag(f))?;
                Ok(Paint::Radial { at: middle("at")?, radius, fit, stops: self.stops(form, &args)?, spread: spread()?, print: print()? })
            }
            "conic" => {
                known(&["at", "from", "spread", "dither", "halftone"])?;
                let from = key("from").map_or(Ok(0.0.into()), |f| self.num(f))?;
                Ok(Paint::Conic { at: middle("at")?, from, stops: self.stops(form, &args)?, spread: spread()?, print: print()? })
            }
            "image" => {
                known(&["fit", "opacity"])?;
                let [id] = args[..] else { return self.wrong(form, "(image ID) takes one image") };
                let fit = match key("fit") {
                    None => Fit::Cover,
                    Some(f) => match self.head(f) {
                        Ok(("tile", [n])) => Fit::Tile(self.num(n)?),
                        _ => match self.word(f)? {
                            "cover" => Fit::Cover,
                            "contain" => Fit::Contain,
                            "stretch" => Fit::Stretch,
                            _ => return self.wrong(f, "expected cover, contain, stretch or (tile WIDTH)"),
                        },
                    },
                };
                let opacity = key("opacity").map_or(Ok(1.0.into()), |f| self.num(f))?;
                Ok(Paint::Image { image: self.image(id)?, fit, opacity })
            }
            "shader" => {
                known(&["source", "args", "inks", "fps", "speed", "detail", "else"])?;
                let source = match (key("source"), &args[..]) {
                    (Some(f), []) => Source::Text(self.word(f)?.into()),
                    (None, [name]) => match shader_file(self.word(name)?) {
                        Some(path) => Source::File(path),
                        None => return self.wrong(name, "no such shader"),
                    },
                    _ => return self.wrong(form, "(shader NAME) or (shader :source TEXT)"),
                };
                let each = |name: &str| key(name).map_or(Ok(&[][..]), |f| self.list(f));
                Ok(Paint::Shader(Shader {
                    source,
                    args: each("args")?.iter().map(|f| self.num(f)).collect::<Read<_>>()?,
                    inks: each("inks")?.iter().map(|f| self.ink(f)).collect::<Read<_>>()?,
                    fps: key("fps").map_or(Ok(30.0), |f| self.plain(f))?.clamp(0.0, 120.0) as u8,
                    detail: key("detail").map_or(Ok(100.0), |f| self.plain(f))?.clamp(5.0, 100.0) as u8,
                    speed: key("speed").map_or(Ok(1.0.into()), |f| self.num(f))?,
                    fallback: Box::new(key("else").map_or(Ok(Paint::default()), |f| self.paint(f))?),
                }))
            }
            _ => self.wrong(form, "expected a colour, linear, radial, conic, image or shader"),
        }
    }

    fn image(&self, form: &Form) -> Read<ImageId> {
        // Printed in full and read back as the number it is: an id is a hash, and
        // has more digits than an `f32` keeps.
        let text = &self.src[form.at.0..form.at.1];
        text.parse().map_or_else(|_| self.wrong(form, "expected the number of an image"), Ok)
    }

    fn paints(&self, form: &Form) -> Read<Vec<Paint>> {
        match &form.is {
            Is::Sym(s) if s == "nil" => Ok(Vec::new()),
            Is::List(_) if self.head(form)?.0 == "layers" => self.head(form)?.1.iter().map(|f| self.paint(f)).collect(),
            _ => Ok(vec![self.paint(form)?]),
        }
    }

    // --- what an item and a box have in common -----------------------------------

    fn radii(&self, form: &Form) -> Read<Radii> {
        match &form.is {
            Is::List(items) if items.len() == 4 => {
                Ok([self.num(&items[0])?, self.num(&items[1])?, self.num(&items[2])?, self.num(&items[3])?])
            }
            _ => self.num(form).map(|n| [n.clone(), n.clone(), n.clone(), n]),
        }
    }

    /// `(X Y BLUR COLOUR)`, `(X Y BLUR SPREAD COLOUR)`, either with `:inset t`.
    fn shadow(&self, form: &Form) -> Read<Shadow> {
        let (args, keys) = self.split(self.list(form)?)?;
        let mut s = Shadow::default();
        for (key, f) in keys {
            match key {
                "inset" => s.inset = self.flag(f)?,
                _ => return self.wrong(f, &format!("a shadow has no `:{key}`")),
            }
        }
        let (places, ink) = match args[..] {
            [x, y, blur, ink] => ([Some(x), Some(y), Some(blur), None], ink),
            [x, y, blur, spread, ink] => ([Some(x), Some(y), Some(blur), Some(spread)], ink),
            _ => return self.wrong(form, "expected (X Y BLUR COLOUR) or (X Y BLUR SPREAD COLOUR)"),
        };
        for (to, from) in [&mut s.x, &mut s.y, &mut s.blur, &mut s.spread].into_iter().zip(places) {
            *to = from.map_or(Ok(0.0.into()), |f| self.num(f))?;
        }
        s.ink = self.ink(ink)?;
        Ok(s)
    }

    fn filters(&self, form: &Form) -> Read<Vec<Filter>> {
        let one = |f: &Form| -> Read<Filter> {
            let (head, rest) = self.head(f)?;
            let [n] = rest else { return self.wrong(f, "a filter takes one number") };
            let n = self.num(n)?;
            Ok(match head {
                "blur" => Filter::Blur(n),
                "brightness" => Filter::Brightness(n),
                "contrast" => Filter::Contrast(n),
                "saturate" => Filter::Saturate(n),
                "hue" => Filter::Hue(n),
                "grayscale" => Filter::Grayscale(n),
                "invert" => Filter::Invert(n),
                _ => return self.wrong(f, "expected blur, brightness, contrast, saturate, hue, grayscale or invert"),
            })
        };
        match self.list(form)? {
            [] => Ok(Vec::new()),
            // One by itself needs no list round it.
            [Form { is: Is::Sym(_), .. }, ..] => Ok(vec![one(form)?]),
            many => many.iter().map(one).collect(),
        }
    }

    /// A keyword that says how something looks. False for one that does not.
    fn look(&self, key: &str, form: &Form, fill: &mut Vec<Paint>, line: &mut Option<Stroke>, fx: &mut Fx) -> Read<bool> {
        let turns = |fx: &mut Fx, n: usize, t: Turn| {
            // In CSS's order whichever is written first: moved, turned, stretched.
            if fx.transform.turns.len() != 4 {
                fx.transform.turns = flat_turns();
            }
            fx.transform.turns[n] = t;
        };
        match key {
            "fill" => *fill = self.paints(form)?,
            "stroke" if matches!(&form.is, Is::Sym(s) if s == "nil") => *line = None,
            "stroke" => line.get_or_insert_default().paint = self.paint(form)?,
            "stroke-width" | "border-width" => line.get_or_insert_default().width = self.num(form)?,
            "cap" => line.get_or_insert_default().cap = self.one_of(form, &[("butt", Cap::Butt), ("round", Cap::Round), ("square", Cap::Square)])?,
            "join" => line.get_or_insert_default().join = self.one_of(form, &[("miter", Join::Miter), ("round", Join::Round), ("bevel", Join::Bevel)])?,
            "side" => line.get_or_insert_default().side = self.one_of(form, &[("middle", Side::Middle), ("inside", Side::Inside), ("outside", Side::Outside)])?,
            "dash" => line.get_or_insert_default().dashes = self.list(form)?.iter().map(|f| self.num(f)).collect::<Read<_>>()?,
            "dash-offset" => line.get_or_insert_default().offset = self.num(form)?,
            "trim" => line.get_or_insert_default().trim = self.shares(form)?,
            "shadow" => {
                let items = self.list(form)?;
                let many = items.first().is_some_and(|f| matches!(&f.is, Is::List(_)) && self.head(f).is_err());
                let shadows: Vec<Shadow> = match (items, many) {
                    ([], _) => Vec::new(),
                    (_, true) => items.iter().map(|f| self.shadow(f)).collect::<Read<_>>()?,
                    _ => vec![self.shadow(form)?],
                };
                // A glow is one of them, and stays whichever is written first.
                fx.shadows.retain(is_glow);
                fx.shadows.splice(0..0, shadows);
            }
            "glow" => {
                fx.shadows.retain(|s| !is_glow(s));
                match self.list(form)? {
                    [] => {}
                    [blur, ink] => fx.shadows.push(Shadow { blur: self.num(blur)?, ink: self.ink(ink)?, ..Shadow::default() }),
                    _ => return self.wrong(form, "expected (BLUR COLOUR)"),
                }
            }
            "opacity" => fx.opacity = self.num(form)?,
            "blend" => {
                let w = self.word(form)?;
                fx.blend = Blend::named(w).map_or_else(|| self.wrong(form, "no such blend"), Ok)?;
            }
            "move" => {
                let [x, y] = self.pair(form)?;
                turns(fx, 0, Turn::Move(x, y));
            }
            "rotate" => turns(fx, 1, Turn::Rotate(self.num(form)?)),
            "scale" => {
                let [x, y] = self.both(form)?;
                turns(fx, 2, Turn::Scale(x, y));
            }
            "skew" => {
                let [x, y] = self.pair(form)?;
                turns(fx, 3, Turn::Skew(x, y));
            }
            "origin" => fx.transform.origin = self.shares(form)?,
            "filter" => fx.filters = self.filters(form)?,
            "backdrop" => fx.backdrop = self.filters(form)?,
            "clip" => {
                fx.clip = match &form.is {
                    Is::Sym(s) if s == "nil" => None,
                    _ => match self.item(form)?.kind {
                        Kind::Shape(s) => Some(s),
                        _ => return self.wrong(form, "only a shape can clip"),
                    },
                }
            }
            "mask" => fx.mask = Some(Arc::new(self.item(form)?)),
            "transition" => fx.transition = self.timing(form)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// What `read` makes of `keys`, and what it makes of them with those of `:hover`
    /// and of `:enter` after them.
    #[allow(clippy::type_complexity)]
    fn states<'f, T>(&self, keys: &Keys<'f>, read: impl Fn(&[(&'f str, &'f Form)]) -> Read<T>) -> Read<(T, Option<T>, Option<T>)> {
        let own: Keys = keys.iter().filter(|(k, _)| !matches!(*k, "hover" | "enter")).copied().collect();
        let with = |name: &str| -> Read<Option<T>> {
            let Some((_, form)) = keys.iter().rev().find(|(k, _)| *k == name) else { return Ok(None) };
            let (args, more) = self.split(self.list(form)?)?;
            if let Some(a) = args.first() {
                return self.wrong(a, &format!(":{name} is keywords and their values"));
            }
            let all: Keys = own.iter().copied().chain(more).collect();
            read(&all).map(Some)
        };
        Ok((read(&own)?, with("hover")?, with("enter")?))
    }

    // --- items ------------------------------------------------------------------

    fn item(&self, form: &Form) -> Read<Item> {
        match self.left.get() {
            0 => return Err(format!("more than {MAX_ITEMS} things in one drawing")),
            n => self.left.set(n - 1),
        }
        let (head, rest) = self.head(form)?;
        let (args, keys) = self.split(rest)?;
        let (mut it, over, enter) = self.states(&keys, |keys| self.one(form, head, &args, keys))?;
        let has = |k: &str| keys.iter().any(|(key, _)| *key == k);
        let mut all: Vec<Item> = over.into_iter().chain(enter).collect();
        // Twice, so that what the second needs the first has too.
        for _ in 0..all.len() {
            for o in &mut all {
                alike(&mut it.fill, &mut o.fill, &mut it.stroke, &mut o.stroke, &mut it.fx, &mut o.fx);
            }
        }
        let mut all = all.into_iter().map(Arc::new);
        it.over = has("hover").then(|| all.next()).flatten();
        it.enter = has("enter").then(|| all.next()).flatten();
        // Something that is one way under the pointer and another without it goes
        // between the two, as nothing on a page jumps.
        if it.fx.transition.is_none() && !has("transition") && (it.over.is_some() || it.enter.is_some()) {
            it.fx.transition = Some(Timing::default());
        }
        Ok(it)
    }

    fn one(&self, form: &Form, head: &str, args: &[&Form], keys: &[(&str, &Form)]) -> Read<Item> {
        // The keywords that are part of what it is and not of how it looks.
        let mut own: &[&str] = &[];
        let key = |name: &str| keys.iter().rev().find(|(k, _)| *k == name).map(|(_, f)| *f);
        let flag = |name: &str| key(name).map_or(Ok(false), |f| self.flag(f));
        let n = |i: usize| self.num(args[i]);
        let count = |want: usize, what: &str| if args.len() == want { Ok(()) } else { self.wrong(form, what) };
        // Drawn as a line when nothing says how.
        let mut line = false;
        let kind = match head {
            "rect" => {
                own = &["radius"];
                count(4, "(rect X Y W H)")?;
                let radii = key("radius").map_or(Ok(Radii::default()), |f| self.radii(f))?;
                Kind::Shape(Shape::Rect { x: n(0)?, y: n(1)?, w: n(2)?, h: n(3)?, radii })
            }
            "circle" => {
                count(3, "(circle X Y RADIUS)")?;
                Kind::Shape(Shape::Ellipse { cx: n(0)?, cy: n(1)?, rx: n(2)?, ry: n(2)? })
            }
            "ellipse" => {
                count(4, "(ellipse X Y RX RY)")?;
                Kind::Shape(Shape::Ellipse { cx: n(0)?, cy: n(1)?, rx: n(2)?, ry: n(3)? })
            }
            "arc" => {
                own = &["pie"];
                count(5, "(arc X Y RADIUS FROM SWEEP)")?;
                let [rx, ry] = self.both(args[2])?;
                let pie = flag("pie")?;
                line = !pie;
                Kind::Shape(Shape::Arc { cx: n(0)?, cy: n(1)?, rx, ry, from: n(3)?, sweep: n(4)?, pie })
            }
            "line" => {
                count(4, "(line X1 Y1 X2 Y2)")?;
                line = true;
                Kind::Shape(Shape::Line { points: vec![[n(0)?, n(1)?], [n(2)?, n(3)?]], closed: false, smooth: false })
            }
            "polyline" | "polygon" => {
                own = &["smooth", "closed"];
                let closed = head == "polygon" || flag("closed")?;
                line = !closed;
                // `(polyline (X Y) (X Y))`, or one list of them all.
                let all: Vec<&Form> = match args {
                    [one] if self.list(one)?.first().is_some_and(|f| matches!(f.is, Is::List(_))) => self.list(one)?.iter().collect(),
                    _ => args.to_vec(),
                };
                let points = all.iter().map(|f| self.pair(f)).collect::<Read<_>>()?;
                Kind::Shape(Shape::Line { points, closed, smooth: flag("smooth")? })
            }
            "path" => {
                let [Form { is: Is::Str(d), .. }] = args[..] else { return self.wrong(form, "(path \"M 0 0 L ...\")") };
                match Path::parse(d) {
                    Ok(p) => Kind::Shape(Shape::Path(p)),
                    Err(at) => return self.wrong(form, &format!("the path is wrong at letter {}", at + 1)),
                }
            }
            "text" => {
                own = &["size", "family", "bold", "italic", "spacing", "anchor", "sits"];
                let [Form { is: Is::Str(text), .. }, x, y] = args[..] else { return self.wrong(form, "(text \"WORDS\" X Y)") };
                Kind::Text(Text {
                    text: text.clone(),
                    at: [self.num(x)?, self.num(y)?],
                    size: key("size").map_or(Ok(14.into()), |f| self.num(f))?,
                    face: key("family").map_or(Ok(Face::Ui), |f| self.one_of(f, &[("ui", Face::Ui), ("mono", Face::Mono), ("prose", Face::Prose)]))?,
                    bold: flag("bold")?,
                    italic: flag("italic")?,
                    spacing: key("spacing").map_or(Ok(0.into()), |f| self.num(f))?,
                    anchor: key("anchor").map_or(Ok(Anchor::Start), |f| {
                        self.one_of(f, &[("start", Anchor::Start), ("middle", Anchor::Middle), ("end", Anchor::End)])
                    })?,
                    sits: key("sits").map_or(Ok(Sits::Baseline), |f| {
                        self.one_of(f, &[("baseline", Sits::Baseline), ("top", Sits::Top), ("middle", Sits::Middle), ("bottom", Sits::Bottom)])
                    })?,
                })
            }
            "image" => {
                count(5, "(image ID X Y W H)")?;
                Kind::Image { image: self.image(args[0])?, x: n(1)?, y: n(2)?, w: n(3)?, h: n(4)? }
            }
            "group" => Kind::Group(args.iter().map(|f| self.item(f)).collect::<Read<_>>()?),
            _ => return self.wrong(form, "expected rect, circle, ellipse, arc, line, polyline, polygon, path, text, image or group"),
        };
        let mut it = Item::new(kind);
        let mut painted = matches!(it.kind, Kind::Image { .. } | Kind::Group(_));
        for (k, f) in keys {
            painted |= matches!(*k, "fill" | "stroke");
            match *k {
                k if own.contains(&k) => {}
                "tag" => it.tag = self.tag(f)?,
                "key" => it.key = self.key(f)?,
                k => {
                    if !self.look(k, f, &mut it.fill, &mut it.stroke, &mut it.fx)? {
                        return self.wrong(f, &format!("({head} ...) has no `:{k}`"));
                    }
                }
            }
        }
        if !painted {
            let ink = Paint::Solid(Ink::face(zemacs_paint::ink::TEXT));
            match line {
                true => it.stroke.get_or_insert_default().paint = ink,
                false => it.fill = vec![ink],
            }
        }
        Ok(it)
    }
}

fn is_glow(s: &Shadow) -> bool {
    !s.inset && [&s.x, &s.y, &s.spread].iter().all(|n| **n == 0.into())
}

/// Moved nowhere, not turned, and as large as it is.
fn flat_turns() -> Vec<Turn> {
    vec![Turn::Move(0.into(), 0.into()), Turn::Rotate(0.into()), Turn::Scale(1.into(), 1.into()), Turn::Skew(0.into(), 0.into())]
}

/// Give two states of one thing the same parts, so that there is a way from one to
/// the other: a shadow that only one of them has is, in the other, one that cannot be
/// seen.
fn alike(fill: &mut Vec<Paint>, fill2: &mut Vec<Paint>, line: &mut Option<Stroke>, line2: &mut Option<Stroke>, fx: &mut Fx, fx2: &mut Fx) {
    const CLEAR: Ink = Ink::Rgba([F(0.0); 4]);
    fn pad<T: Clone>(a: &mut Vec<T>, b: &mut Vec<T>, none: impl Fn(&T) -> T) {
        for i in a.len()..b.len() {
            a.push(none(&b[i]));
        }
        for i in b.len()..a.len() {
            b.push(none(&a[i]));
        }
    }
    fn cleared(p: &Paint) -> Paint {
        let mut p = p.clone();
        match &mut p {
            Paint::Linear { stops, .. } | Paint::Radial { stops, .. } | Paint::Conic { stops, .. } => stops.iter_mut().for_each(|s| s.ink = CLEAR),
            Paint::Image { opacity, .. } => *opacity = 0.into(),
            _ => p = Paint::Solid(CLEAR),
        }
        p
    }
    /// One colour is a gradient that goes nowhere.
    fn meet(a: &mut Paint, b: &mut Paint) {
        for (one, other) in [(true, false), (false, true)] {
            let (a, b) = if one && !other { (&mut *a, &*b) } else { (&mut *b, &*a) };
            if let (Paint::Solid(ink), Paint::Linear { .. } | Paint::Radial { .. } | Paint::Conic { .. }) = (&*a, b) {
                let ink = ink.clone();
                let mut p = b.clone();
                if let Paint::Linear { stops, .. } | Paint::Radial { stops, .. } | Paint::Conic { stops, .. } = &mut p {
                    stops.iter_mut().for_each(|s| s.ink = ink.clone());
                }
                *a = p;
            }
        }
    }
    pad(fill, fill2, cleared);
    fill.iter_mut().zip(fill2.iter_mut()).for_each(|(a, b)| meet(a, b));
    match (&mut *line, &mut *line2) {
        (Some(a), Some(b)) => meet(&mut a.paint, &mut b.paint),
        (Some(a), None) => *line2 = Some(Stroke { paint: cleared(&a.paint), ..a.clone() }),
        (None, Some(b)) => *line = Some(Stroke { paint: cleared(&b.paint), ..b.clone() }),
        (None, None) => {}
    }
    pad(&mut fx.shadows, &mut fx2.shadows, |s| Shadow { ink: CLEAR, ..s.clone() });
    if fx.transform.turns.len() != fx2.transform.turns.len() {
        for t in [&mut fx.transform.turns, &mut fx2.transform.turns] {
            if t.is_empty() {
                *t = flat_turns();
            }
        }
    }
    let none = |f: &Filter| match f {
        Filter::Blur(_) => Filter::Blur(0.into()),
        Filter::Brightness(_) => Filter::Brightness(1.into()),
        Filter::Contrast(_) => Filter::Contrast(1.into()),
        Filter::Saturate(_) => Filter::Saturate(1.into()),
        Filter::Hue(_) => Filter::Hue(0.into()),
        Filter::Grayscale(_) => Filter::Grayscale(0.into()),
        Filter::Invert(_) => Filter::Invert(0.into()),
    };
    pad(&mut fx.filters, &mut fx2.filters, none);
    pad(&mut fx.backdrop, &mut fx2.backdrop, none);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only(src: &str) -> Item {
        let mut c = canvas(&format!("(canvas {src})")).unwrap();
        assert_eq!(c.items.len(), 1);
        c.items.remove(0)
    }

    #[test]
    fn a_drawing_is_its_shapes_in_order_with_what_they_look_like() {
        let c = canvas("(CANVAS :UNITS (100 40) :ON-DRAG 7 (rect 0 0.5 100 40 :radius 6 :fill \"#f00\") (circle 20 20 5 :tag 3))").unwrap();
        assert_eq!((c.units, c.drag, c.hover), (Some([F(100.0), F(40.0)]), Some(7), None));
        assert_eq!(c.items[0].fill, [Paint::Solid(Ink::rgba([1.0, 0.0, 0.0, 1.0]))]);
        assert_eq!(c.items[0].kind, Kind::Shape(Shape::Rect { x: 0.into(), y: 0.5.into(), w: 100.into(), h: 40.into(), radii: [6, 6, 6, 6].map(Num::from) }));
        // One that says nothing is in the colour of the text, and a line is a line.
        assert_eq!((c.items[1].tag, &c.items[1].fill[..]), (Some(3), &[Paint::Solid(Ink::face(200))][..]));
        let l = only("(line 0 0 5 5)");
        assert!(l.fill.is_empty() && l.stroke.is_some());
    }

    #[test]
    fn a_colour_is_written_out_or_the_themes_with_a_strength() {
        let ink = |s: &str| match only(&format!("(circle 0 0 1 :fill \"{s}\")")).fill.remove(0) {
            Paint::Solid(i) => i,
            other => panic!("{other:?}"),
        };
        let accent = zemacs_paint::ink::ACCENT;
        assert_eq!(ink("accent"), Ink::face(accent));
        assert_eq!(ink("accent 20%"), Ink::Face { face: accent, strength: F(0.2), alpha: F(1.0) });
        assert_eq!(ink("accent / 50%"), Ink::Face { face: accent, strength: F(1.0), alpha: F(0.5) });
        assert_eq!(ink("keyword 40% / 50%"), Ink::Face { face: HlKind::Keyword.face_id(), strength: F(0.4), alpha: F(0.5) });
        assert_eq!(ink("#ff000080 / 50%").v()[0], 1.0);
        assert!((ink("rgb(0 0 0 / 50%)").v()[3] - 0.5).abs() < 0.01);
        assert!(canvas("(canvas (circle 0 0 1 :fill \"acent\"))").unwrap_err().contains("no such colour"));
    }

    #[test]
    fn the_stops_that_do_not_say_where_are_spread_between_those_that_do() {
        let Paint::Linear { angle, stops, .. } = only("(circle 0 0 1 :fill (linear 90 \"#000\" (\"#111\" 40) \"#222\" \"#333\"))").fill.remove(0) else { panic!() };
        assert_eq!(angle, 90.into());
        let at: Vec<f32> = stops.iter().map(|s| (s.at.v() * 100.0).round()).collect();
        assert_eq!(at, [0.0, 40.0, 70.0, 100.0]);
        let Paint::Linear { angle, .. } = only("(circle 0 0 1 :fill (linear \"#000\" \"#111\"))").fill.remove(0) else { panic!() };
        assert_eq!(angle, 180.into());
    }

    #[test]
    fn what_moves_says_how() {
        let Kind::Shape(Shape::Ellipse { rx: Num::Moves(t), .. }) = only("(circle 0 0 (animate 1 (at 30 5) 2 :ms 900 :repeat t :direction alternate :ease (spring 200 20)))").kind else { panic!() };
        assert_eq!(t.keys.iter().map(|k| (k.0 .0, k.1.v())).collect::<Vec<_>>(), [(0.0, 1.0), (0.3, 5.0), (1.0, 2.0)]);
        assert_eq!((t.timing.ms, t.timing.repeat, t.timing.direction), (900, Repeat::Forever, Direction::Alternate));
        assert_eq!(t.timing.ease, Ease::Spring { stiffness: F(200.0), damping: F(20.0) });
    }

    #[test]
    fn a_thing_under_the_pointer_can_be_reached_from_the_same_thing_without_it() {
        struct Count(usize);
        impl Visit for Count {
            fn num(&mut self, _: &mut Num) {
                self.0 += 1;
            }
            fn ink(&mut self, _: &mut Ink) {
                self.0 += 1;
            }
        }
        let count = |i: &Item| {
            let mut n = Count(0);
            i.clone().parts(&mut n);
            n.0
        };
        let it = only("(rect 0 0 9 9 :fill \"card\" :hover (:scale 1.1 :shadow (0 4 9 \"shade\") :fill (linear \"accent\" \"text\")) :enter (:opacity 0 :move (0 9) :filter (blur 4)))");
        let (over, enter) = (it.over.as_ref().unwrap(), it.enter.as_ref().unwrap());
        assert_eq!(count(&it), count(over));
        assert_eq!(count(&it), count(enter));
        assert_eq!((it.fx.opacity.v(), enter.fx.opacity.v()), (1.0, 0.0));
        assert_eq!(it.fx.shadows[0].ink.v()[3], 0.0, "there, and not to be seen");
        assert!(it.fx.transition.is_some());
        let s = style("(:fill \"card\" :hover (:glow (12 \"accent\")))").unwrap();
        assert_eq!((s.fx.shadows.len(), s.over.unwrap().fx.shadows.len()), (1, 1));
    }

    #[test]
    fn a_style_is_a_boxs_ground_edge_and_shadows() {
        let s = style("(:radius (4 4 0 0) :fill (layers \"card\" (radial (\"accent / 20%\" 0) (\"accent / 0%\" 100) :at (0 0))) :border \"line\" :border-width 2 :shadow ((0 1 2 \"shade / 30%\") (0 8 24 -4 \"shade / 40%\") (0 1 0 \"text\" :inset t)) :backdrop ((blur 20) (saturate 1.4)))").unwrap();
        assert_eq!((s.fill.len(), s.fx.shadows.len(), s.fx.backdrop.len()), (2, 3, 2));
        assert_eq!(s.border.as_ref().map(|b| (b.width.v(), b.side)), Some((2.0, Side::Inside)));
        assert_eq!((s.fx.shadows[1].spread.v(), s.fx.shadows[2].inset), (-4.0, true));
        assert!(!s.holds());
        assert!(style("(:opacity 0.5)").unwrap().holds());
    }

    #[test]
    fn a_gradient_can_be_printed_in_squares_or_in_dots() {
        let fill = |s: &str| match style(&format!("(:fill {s})")).unwrap().fill.pop() {
            Some(Paint::Linear { print, .. } | Paint::Radial { print, .. } | Paint::Conic { print, .. }) => print,
            other => panic!("{s} is {other:?}"),
        };
        assert!(matches!(fill("(linear accent page)"), Print::Smooth));
        assert!(matches!(fill("(linear 90 accent page :dither 2)"), Print::Dither(n) if n == F::from(2.0)));
        assert!(matches!(fill("(radial accent page :at (30 30) :halftone 6)"), Print::Halftone(n) if n == F::from(6.0)));
        assert!(matches!(fill("(conic accent page :dither -3)"), Print::Dither(n) if n == F::from(0.0)), "never less than nothing");
        assert!(style("(:fill (linear accent page :dither \"red\"))").is_err());
    }

    #[test]
    fn what_is_wrong_is_said_with_what_it_is_wrong_with() {
        let e = |s: &str| canvas(s).unwrap_err();
        assert!(e("(canvas (rect 1 2 3))").contains("(rect X Y W H): (rect 1 2 3)"));
        assert!(e("(canvas (rect 1 2 3 4 :colour \"red\"))").contains("has no `:colour`"));
        assert!(e("(canvas (rect 1 2 3 4)").contains("never closed"));
        assert!(e("(canvas (path \"M 0 0 L 5\"))").contains("path is wrong"));
        assert!(e("(canvas (rect nan 2 3 4))").contains("expected a number"));
        assert!(e(&"(".repeat(5000)).contains("deeper"));
        assert!(canvas("(canvas)").is_ok_and(|c| c.items.is_empty()));
    }

    /// Whatever it is given it answers, and in good time.
    #[test]
    fn nothing_it_can_be_given_makes_it_panic() {
        let good = "(canvas :units (10 10) (group (rect 0 0 (animate 1 2 :ms 5) 4 :fill (linear 9 \"#fff\" (\"accent 5% / 9%\" 4)) :shadow ((1 2 3 \"text\"))) (text \"a\\\"b\" 1 2 :size 9)) (path \"M0 0L9 9Z\" :trim (0 50)))";
        assert!(canvas(good).is_ok(), "{:?}", canvas(good));
        for cut in 0..good.len() {
            let _ = canvas(&good[..cut]);
            let _ = style(&good[cut..]);
            let mut other = good.to_string();
            other.replace_range(cut..cut + 1, ")");
            let _ = canvas(&other);
            other.replace_range(cut..cut + 1, "(");
            let _ = canvas(&other);
        }
    }
}
