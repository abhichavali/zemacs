//! Search, its highlighting and its regex cache, the vim regex dialect,
//! substitution, and ex lines.

use super::*;

#[test]
fn search_moves_to_match() {
    let mut ed = fresh("alpha\nbeta\ngamma");
    feed(&mut ed, &[Key::Char('/')]);
    feed(&mut ed, &keys("gam"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.cursor_line_col().0, 2);
}

/// The face `HlKind::Match` was reserved for and left undrawn. What is
/// asserted here is the arithmetic behind it — the renderer's own machinery
/// turns a char range into cells, and the selection has been proving that
/// path works for as long as there has been one.
#[test]
fn a_search_lights_up_every_hit_on_screen() {
    let mut ed = fresh("fn alpha() {}\nlet alpha = alpha + 1;\nfn beta() {}\n");
    // Nothing searched for, nothing lit.
    assert!(ed.search_hits(&ed.buffer, 0, 10).is_empty());

    ed.last_search = "alpha".into();
    let hits = ed.search_hits(&ed.buffer, 0, 10);
    assert_eq!(hits.len(), 3, "{hits:?}");
    // Char ranges into the buffer, which is what the cell conversion wants.
    assert_eq!(&ed.buffer.slice_string(hits[0].0, hits[0].1), "alpha");
    assert_eq!(hits[0], (3, 8));

    // Bounded by the window it was asked about: a pane showing one line is
    // not made to scan the file. The third hit is on line 1, the first two
    // on lines 0 and 1 — so line 0 alone holds exactly one.
    assert_eq!(ed.search_hits(&ed.buffer, 0, 1).len(), 1);
    assert_eq!(ed.search_hits(&ed.buffer, 1, 2).len(), 2);
    // ...and a window past the end is empty rather than a panic.
    assert!(ed.search_hits(&ed.buffer, 99, 120).is_empty());

    // `:noh` is the way out, which is what its arm has always claimed to be.
    ed.ex_command("noh");
    assert!(ed.search_hits(&ed.buffer, 0, 10).is_empty());
}

/// Esc puts the hits away once there is nothing else for it to unwind, and
/// leaves the pattern: `n` goes on from there and lights them again.
#[test]
fn escape_puts_the_hits_away_and_n_brings_them_back() {
    let mut ed = fresh("one two\none two\none two\n");
    let lit = |ed: &Editor| !ed.search_hits(&ed.buffer, 0, 10).is_empty();
    feed(&mut ed, &[Key::Char('/'), Key::Char('t'), Key::Char('w'), Key::Char('o'), Key::Enter]);
    assert!(lit(&ed) && ed.buffer.cursor == 4);

    feed(&mut ed, &[Key::Char('v'), Key::Esc]);
    assert!(lit(&ed), "that one left Visual");
    feed(&mut ed, &[Key::Char('d'), Key::Esc]);
    assert!(lit(&ed), "that one took the `d` back");
    feed(&mut ed, &[Key::Esc]);
    assert!(!lit(&ed));

    feed(&mut ed, &[Key::Char('n')]);
    assert!(lit(&ed) && ed.buffer.cursor == 12, "still searching: {}", ed.buffer.cursor);

    // A prompt that is given up does not bring back what was put away...
    feed(&mut ed, &[Key::Esc, Key::Char('/'), Key::Char('o'), Key::Esc]);
    assert!(!lit(&ed));
    // ...and one that is not, or `*`, does.
    feed(&mut ed, &[Key::Char('*')]);
    assert!(lit(&ed));
}

/// While `/` is open the hits follow what is being *typed*, which is the
/// half of incremental search that was missing: the cursor moved to the
/// first match and nothing showed you how much the pattern caught.
#[test]
fn an_open_search_prompt_lights_up_what_it_would_find() {
    let mut ed = fresh("one two one\n");
    ed.last_search = "two".into();
    ed.handle_key(Key::Char('/'));
    assert_eq!(ed.prompt.as_ref().map(|p| p.kind), Some(PromptKind::Search));
    for c in "one".chars() {
        ed.handle_key(Key::Char(c));
    }
    // The prompt's text, not the pattern `n` would repeat.
    let hits = ed.search_hits(&ed.buffer, 0, 10);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(&ed.buffer.slice_string(hits[0].0, hits[0].1), "one");
}

/// Offsets are characters everywhere in this editor, and a regex answers in
/// bytes. The buffer below is the one where the two disagree.
#[test]
fn hits_are_character_offsets_through_multibyte_text() {
    let mut ed = fresh("héllo wörld héllo\n");
    ed.last_search = "héllo".into();
    let hits = ed.search_hits(&ed.buffer, 0, 10);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[0], (0, 5));
    // 12 and not 14: `é` and `ö` are two bytes each and one character each.
    assert_eq!(hits[1], (12, 17));
    assert_eq!(&ed.buffer.slice_string(hits[1].0, hits[1].1), "héllo");
}

/// The whole point of the cache: `search_hits` runs once per pane per drawn
/// frame, so four panes lighting one pattern must reach the regex engine
/// once between them and not four times.
#[test]
fn four_panes_lighting_one_pattern_compile_it_once() {
    let mut ed = fresh("one two one two\n");
    ed.last_search = "one".into();

    let before = ed.vim.compiles.get();
    for _ in 0..4 {
        assert_eq!(ed.search_hits(&ed.buffer, 0, 10).len(), 2);
    }
    assert_eq!(ed.vim.compiles.get(), before + 1, "four panes, one compile");

    // A different pattern is a different regex, and the cache must not
    // answer for it — with the *hits* proving it, not only the counter.
    ed.last_search = "two".into();
    let hits = ed.search_hits(&ed.buffer, 0, 10);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(&ed.buffer.slice_string(hits[0].0, hits[0].1), "two");
    assert_eq!(ed.vim.compiles.get(), before + 2);
    assert_eq!(ed.search_hits(&ed.buffer, 0, 10).len(), 2);
    assert_eq!(ed.vim.compiles.get(), before + 2, "and then it is cached");

    // Typing into a `/` prompt changes the pattern every keystroke, which is
    // a miss every time and has to be: the file lights up as you type.
    ed.handle_key(Key::Char('/'));
    let typing = ed.vim.compiles.get();
    for c in "two".chars() {
        ed.handle_key(Key::Char(c));
        ed.search_hits(&ed.buffer, 0, 10);
    }
    assert_eq!(ed.vim.compiles.get(), typing + 3);
}

/// The bug a pattern-keyed cache would introduce, and it is silent: the same
/// pattern *text* compiles to two different regexes depending on the case
/// rule asked for, so `/alpha` followed by `:s//x/i` would be handed back a
/// case-sensitive regex for a fold that asked for neither.
#[test]
fn the_same_pattern_folded_and_not_are_two_different_regexes() {
    let ed = fresh("Alpha alpha\n");
    let hay = "Alpha alpha";
    let count = |pat: &str, fold: bool| {
        ed.vim.regex(pat, fold).map(|re| re.find_iter(hay).count())
    };

    assert_eq!(count("alpha", false), Some(1));
    let after = ed.vim.compiles.get();
    // A stale answer here would still say one.
    assert_eq!(count("alpha", true), Some(2));
    assert_eq!(ed.vim.compiles.get(), after + 1, "the flag is part of the key");
    // And back the other way, which is the same trap mirrored.
    assert_eq!(count("alpha", false), Some(1));

    // `\c` and `\C` ride inside the pattern text, so they need no key of
    // their own — the string is different, so the cache is already right.
    assert_eq!(count(r"\calpha", false), Some(2));
    assert_eq!(count(r"\Calpha", false), Some(1));
}

/// Half a regex is what a `/` prompt holds for every keystroke but the last,
/// so a pattern that does not compile is ordinary input: nothing lights up,
/// nothing is said, and the failure is remembered as a failure rather than
/// re-attempted once per pane.
#[test]
fn a_half_typed_pattern_lights_nothing_and_is_not_recompiled() {
    let mut ed = fresh("a b c\n");
    // A character class with nothing closing it yet. `(` would not do —
    // that one is literal text in vim's dialect and compiles fine.
    ed.last_search = "[ab".into();
    let before = ed.vim.compiles.get();
    for _ in 0..4 {
        assert!(ed.search_hits(&ed.buffer, 0, 10).is_empty());
    }
    assert_eq!(ed.vim.compiles.get(), before + 1);

    // ...and the next character finishing it is a hit, not a stale `None`.
    ed.last_search = "[ab]".into();
    assert_eq!(ed.search_hits(&ed.buffer, 0, 10).len(), 2);
}

/// A pattern that can match nothing matches *everywhere*, and a zero-width
/// band is a fill per character that draws no pixels.
#[test]
fn a_pattern_that_matches_nothing_paints_nothing() {
    let mut ed = fresh("aaa bbb\n");
    ed.last_search = "x*".into();
    assert!(ed.search_hits(&ed.buffer, 0, 10).is_empty());
    // ...but the same pattern where it does match is still a hit.
    ed.last_search = "a*".into();
    let hits = ed.search_hits(&ed.buffer, 0, 10);
    assert_eq!(hits, vec![(0, 3)]);
}

#[test]
fn ex_open_and_quit() {
    let mut ed = fresh("");
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("q"));
    feed(&mut ed, &[Key::Enter]);
    assert!(ed.should_quit);
}

/// `:!` is read before the verb split, or `:!wc -l` loses its argument —
/// and before `:s`, so a command line with slashes in it stays a command.
#[test]
fn a_bang_runs_a_shell_command_line_whole() {
    let mut ed = fresh("");
    assert_eq!(
        ed.ex_command("!sed s/a/b/ < in | wc -l"),
        vec![EditorCommand::Term("shell:sed s/a/b/ < in | wc -l".into())]
    );
    // A bare `:!` is a typo, not an empty command line typed at the shell.
    assert!(matches!(
        ed.ex_command("!  ").as_slice(),
        [EditorCommand::Message(_)]
    ));
}

// --- regex, :s and incremental search --------------------------------

#[test]
fn search_is_a_regex_in_vims_dialect() {
    let mut ed = fresh("foo123\nbar(x)\nbaz");
    feed(&mut ed, &[Key::Char('/')]);
    feed(&mut ed, &keys("[0-9]\\+"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.cursor, 3);

    // `(` is literal at vim's magic level, so this finds text and not a group
    feed(&mut ed, &[Key::Char('/')]);
    feed(&mut ed, &keys("(x)"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.cursor_line_col(), (1, 3));

    // a pattern the engine cannot compile is refused, not silently literal
    feed(&mut ed, &[Key::Char('/')]);
    feed(&mut ed, &keys("[unclosed"));
    feed(&mut ed, &[Key::Enter]);
    assert!(ed.status.contains("bad pattern"), "{}", ed.status);
}

#[test]
fn the_vim_dialect_swaps_exactly_the_characters_that_disagree() {
    use super::{vim_regex, vim_replacement};
    // unescaped groupers are literal text in vim...
    assert_eq!(vim_regex("foo(1)").0, "foo\\(1\\)");
    // ...and the escaped ones are the operators.
    assert_eq!(vim_regex("\\(a\\|b\\)\\+").0, "(a|b)+");
    assert_eq!(vim_regex("\\<word\\>").0, "\\bword\\b");
    // everything both dialects already agree about passes through
    assert_eq!(vim_regex("^a.*\\.rs$").0, "^a.*\\.rs$");
    assert!(vim_regex("\\cFoo").1, "\\c asks for folding");

    assert_eq!(vim_replacement("[&]"), "[${0}]");
    assert_eq!(vim_replacement("\\2-\\1"), "${2}-${1}");
    assert_eq!(vim_replacement("$5"), "$$5", "a literal dollar stays one");
}

/// One `u` for the whole `:%s`, not one per match. The reason the
/// substitution is a single delete-and-insert over the affected lines.
#[test]
fn a_substitution_is_one_undo_step_however_many_matches() {
    let mut ed = fresh("foo foo\nfoo bar\nbaz foo\n");
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("%s/foo/X/g"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "X X\nX bar\nbaz X\n");

    feed(&mut ed, &keys("u"));
    assert_eq!(ed.buffer.text.to_string(), "foo foo\nfoo bar\nbaz foo\n");
    feed(&mut ed, &keys("u"));
    assert!(
        ed.status.contains("already at oldest"),
        "four matches, one undo step"
    );
}

#[test]
fn substitute_ranges_and_flags() {
    // no range is the current line, and no `g` is the first match on it
    let mut ed = fresh("aa aa\naa aa\n");
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("s/aa/Z/"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "Z aa\naa aa\n");

    // `i` folds case, and a capture comes back as `\1`
    let mut ed = fresh("Hello World\n");
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("s/\\(hello\\) \\(world\\)/\\2 \\1/i"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "World Hello\n");

    // a delimiter that is not `/`, so a path needs no escaping
    let mut ed = fresh("/usr/bin\n");
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("s#/usr#/opt#"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "/opt/bin\n");

    // no match changes nothing and says so
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("%s/nowhere/x/"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "/opt/bin\n");
    assert!(ed.status.contains("not found"));

    // and the ex commands that are not substitutes still parse
    let mut ed = fresh("");
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("q"));
    feed(&mut ed, &[Key::Enter]);
    assert!(ed.should_quit);
}

#[test]
fn colon_in_visual_mode_substitutes_over_the_selection() {
    let mut ed = fresh("foo\nfoo\nfoo\n");
    feed(&mut ed, &keys("Vj"));
    feed(&mut ed, &[Key::Char(':')]);
    assert_eq!(
        ed.prompt.as_ref().unwrap().text,
        "'<,'>",
        "vim types the range for you"
    );
    feed(&mut ed, &keys("s/foo/bar/"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "bar\nbar\nfoo\n");
    assert_eq!(ed.mode, Mode::Normal, "and the selection is done with");
}

/// `/` moves as you type; Escape puts you back where you started.
#[test]
fn incremental_search_moves_as_you_type_and_escape_comes_back() {
    let mut ed = fresh("alpha\nbeta\ngamma\ndelta");
    feed(&mut ed, &[Key::Char('/')]);
    feed(&mut ed, &keys("gam"));
    assert_eq!(ed.buffer.cursor_line_col().0, 2, "the cursor follows along");

    // a pattern that has stopped matching goes back to the origin, so
    // "no match" looks like no match
    feed(&mut ed, &keys("XYZ"));
    assert_eq!(ed.buffer.cursor, 0);
    feed(&mut ed, &[Key::Backspace, Key::Backspace, Key::Backspace]);
    assert_eq!(ed.buffer.cursor_line_col().0, 2, "and un-typing comes back");

    feed(&mut ed, &[Key::Esc]);
    assert_eq!(ed.buffer.cursor, 0, "escape restores the origin");
    assert!(ed.prompt.is_none());

    // RET commits where the preview was — not one match further on — and
    // leaves `n` and `N` walking from there.
    feed(&mut ed, &[Key::Char('/')]);
    feed(&mut ed, &keys("a"));
    assert_eq!(ed.buffer.cursor, 4);
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.cursor, 4);
    feed(&mut ed, &keys("n"));
    assert_eq!(ed.buffer.cursor, 9);
    feed(&mut ed, &keys("N"));
    assert_eq!(ed.buffer.cursor, 4);
}
