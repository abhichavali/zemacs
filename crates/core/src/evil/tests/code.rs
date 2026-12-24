//! Typing Python and C++: what Enter, brackets, quotes, `:`, Tab and Backspace
//! leave behind, and `gc`/`⌘/`. Each case is the buffer before, the keys, and
//! the buffer after, with `|` for the cursor.

use super::*;

fn typed(lang: &str, before: &str, keys: &[Key]) -> String {
    let mut ed = fresh("");
    ed.settings.tab_width = if lang == "cpp" { 2 } else { 4 };
    let at = before.find('|').map(|b| before[..b].chars().count()).expect("a cursor");
    ed.apply(EditorCommand::InsertText(before.replacen('|', "", 1)));
    ed.apply(EditorCommand::SetLanguage(Some(lang.into())));
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    ed.apply(EditorCommand::MoveTo(at));
    feed(&mut ed, keys);
    let mut text = ed.buffer.text.to_string();
    let b = text.char_indices().nth(ed.buffer.cursor).map_or(text.len(), |(b, _)| b);
    text.insert(b, '|');
    text
}

#[track_caller]
fn py(before: &str, keys: &[Key], after: &str) {
    assert_eq!(typed("python", before, keys), after, "\nfrom:\n{before}");
}

#[track_caller]
fn cpp(before: &str, keys: &[Key], after: &str) {
    assert_eq!(typed("cpp", before, keys), after, "\nfrom:\n{before}");
}

const RET: &[Key] = &[Key::Enter];

#[test]
fn enter_inside_a_comment_starts_another_comment_line() {
    py("    # one two| three", RET, "    # one two\n    # |three");
    py("# one |two", RET, "# one\n# |two");
    py("# one two|", RET, "# one two\n|");
    py("x = 1  # one| two", RET, "x = 1  # one\n# |two");
    cpp("  // one| two", RET, "  // one\n  // |two");
    cpp("/// Docs go on|", RET, "/// Docs go on\n/// |");
    cpp("/**|", RET, "/**\n * |\n */");
    cpp("/**\n * one|\n */", RET, "/**\n * one\n * |\n */");
    // Not a comment: a `#` in a string.
    py("x = '# one| two'", RET, "x = ('# one'\n     '| two')");
}

#[test]
fn enter_indents_the_way_the_statement_asks() {
    py("def f():|", RET, "def f():\n    |");
    py("if x:  # why|", RET, "if x:  # why\n    |");
    py("def f():\n    return 1|", RET, "def f():\n    return 1\n|");
    py("def f(a,|", RET, "def f(a,\n      |");
    py("def f(|", RET, "def f(\n        |");
    py("x = g(|", RET, "x = g(\n    |");
    py("x = g(|)", RET, "x = g(\n    |\n)");
    py("x = {'a': 1,\n     'b': 2}|", RET, "x = {'a': 1,\n     'b': 2}\n|");
    py("def f(a,\n      b):|", RET, "def f(a,\n      b):\n    |");
    py("x = [\n    1,|\n]", RET, "x = [\n    1,\n    |\n]");
    cpp("int main() {|}", RET, "int main() {\n  |\n}");
    cpp("struct P {|}", RET, "struct P {\n  |\n};");
    cpp("namespace a {|}", RET, "namespace a {\n|\n}");
    cpp("if (x)|", RET, "if (x)\n  |");
    cpp("if (x)\n  y();|", RET, "if (x)\n  y();\n|");
    cpp("int x =|", RET, "int x =\n  |");
    cpp("void f(int a,|", RET, "void f(int a,\n       |");
}

#[test]
fn enter_leaves_no_trailing_whitespace() {
    py("def f():\n    |", RET, "def f():\n\n    |");
    py("x = 1   |", RET, "x = 1\n|");
}

#[test]
fn enter_inside_a_string_makes_two_that_are_still_one() {
    py("print('one |two')", RET, "print('one '\n      '|two')");
    py("x = f'one {a|b} two'", RET, "x = (f'one '\n     f'|{ab} two')");
    cpp("puts(\"one |two\");", RET, "puts(\"one \"\n     \"|two\");");
    py("def f():\n    \"\"\"|\"\"\"", RET, "def f():\n    \"\"\"\n    |\n    \"\"\"");
}

/// What came back must read the same to Python and fit.
#[track_caller]
fn splits(lang: &str, line: &str, after: &str) {
    let got = typed(lang, &format!("{line}|"), RET);
    assert_eq!(got, after);
    let wide = got.lines().map(|l| l.replace('|', "").chars().count()).max().unwrap();
    assert!(wide <= 79, "{wide} columns:\n{got}");
}

#[test]
fn enter_at_the_end_of_a_long_line_splits_it() {
    splits(
        "python",
        "    result = some_function(first_argument, second_argument, third_argument, fourth)",
        "    result = some_function(first_argument, second_argument, third_argument,\n                           fourth)\n    |",
    );
    splits(
        "python",
        "total = first_quantity_measured + second_quantity_measured + third_quantity_measured",
        "total = (first_quantity_measured + second_quantity_measured\n         + third_quantity_measured)\n|",
    );
    splits(
        "python",
        "if first_condition_is_true and second_condition_is_true and third_condition_is_true:",
        "if (first_condition_is_true and second_condition_is_true\n        and third_condition_is_true):\n    |",
    );
    splits(
        "python",
        "from package.module import first_name, second_name, third_name, fourth_name, fifth",
        "from package.module import (first_name, second_name, third_name, fourth_name,\n                            fifth)\n|",
    );
    splits(
        "python",
        "message = 'a string that goes on for rather a long way, past the column it may not pass'",
        "message = ('a string that goes on for rather a long way, past the column it '\n           'may not pass')\n|",
    );
    splits(
        "python",
        "# a comment that goes on for rather a long way, past the column that it may not pass",
        "# a comment that goes on for rather a long way, past the column that it may not\n# pass\n|",
    );
    splits(
        "python",
        "value = compute(argument)  # why it is computed here and not in the place you would look",
        "# why it is computed here and not in the place you would look\nvalue = compute(argument)\n|",
    );
    splits(
        "cpp",
        "  auto result = some_function(first_argument, second_argument, third_argument, four);",
        "  auto result = some_function(first_argument, second_argument, third_argument,\n                              four);\n  |",
    );
    splits(
        "cpp",
        "  std::cout << \"the first thing to say\" << first_value << \"the second\" << second_value;",
        "  std::cout << \"the first thing to say\" << first_value << \"the second\"\n    << second_value;\n  |",
    );
}

#[test]
fn a_long_line_nothing_can_be_done_about_is_left_alone() {
    let url = format!("# https://example.com/{}", "a".repeat(80));
    py(&format!("{url}|"), RET, &format!("{url}\n|"));
    let noqa = format!("import {}  # noqa: E501", "a".repeat(80));
    py(&format!("{noqa}|"), RET, &format!("{noqa}\n|"));
}

#[test]
fn brackets_and_quotes_close_themselves_and_are_typed_over() {
    let k = keys;
    py("print|", &k("("), "print(|)");
    py("print|", &k("()"), "print()|");
    py("|x", &k("("), "(|x");
    py("x = |", &k("'a'"), "x = 'a'|");
    py("x = f|", &k("\"a"), "x = f\"a|\"");
    py("|", &k("\"\"\""), "\"\"\"|\"\"\"");
    py("# don|t", &k("'"), "# don'|t");
    py("x = 'it|", &k("("), "x = 'it(|");
    py("f(|)", &[Key::Backspace], "f|");
    py("x = '|'", &[Key::Backspace], "x = |");
    cpp("char c = |", &k("'"), "char c = '|'");
}

#[test]
fn a_word_that_closes_a_block_goes_back_under_the_one_that_opened_it() {
    let k = keys;
    py("if x:\n    y\n    else|", &k(":"), "if x:\n    y\nelse:|");
    py("try:\n    y\n    except E|", &k(":"), "try:\n    y\nexcept E:|");
    py("for a in b:\n    if x:\n        y\n        else|", &k(":"), "for a in b:\n    if x:\n        y\n    else:|");
    // A dict key, not a branch.
    py("x = {\n    else|", &k(":"), "x = {\n    else:|");
    cpp("class A {\n  public|", &k(":"), "class A {\npublic:|");
    cpp("if (x) {\n  y();\n  |", &k("}"), "if (x) {\n  y();\n}|");
}

#[test]
fn tab_and_backspace_move_by_tab_stops() {
    py("  |", &[Key::Tab], "    |");
    py("        |x", &[Key::Backspace], "    |x");
    py("     |x", &[Key::Backspace], "    |x");
    py("    x|", &[Key::BackTab], "x|");
}

#[test]
fn smart_keys_can_be_turned_off_and_other_languages_never_had_them() {
    assert_eq!(typed("rust", "f|", &keys("(")), "f(|");
    let mut ed = fresh("");
    ed.apply(EditorCommand::SetLanguage(Some("python".into())));
    ed.settings.smart_keys = false;
    feed(&mut ed, &keys("i("));
    assert_eq!(ed.buffer.text.to_string(), "(");
}

#[test]
fn a_split_line_is_one_undo_away_from_the_line_you_typed() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::SetLanguage(Some("python".into())));
    let line = "x = f(aaaaaaaaaaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb, cccccccccccc, d";
    feed(&mut ed, &keys(&format!("i{line})")));
    feed(&mut ed, RET);
    assert!(ed.buffer.text.to_string().lines().count() > 1);
    feed(&mut ed, &[Key::Esc, Key::Char('u')]);
    assert_eq!(ed.buffer.text.to_string(), format!("{line})"));
}

#[test]
fn gc_comments_lines_out_and_back_in() {
    let mut ed = fresh("");
    let text = "def f():\n    a\n\n    b\n";
    ed.apply(EditorCommand::InsertText(text.into()));
    ed.apply(EditorCommand::SetLanguage(Some("python".into())));
    ed.apply(EditorCommand::MoveTo(9 + 4));
    feed(&mut ed, &keys("gcj"));
    feed(&mut ed, &keys("Vjjgc"));
    let once = ed.buffer.text.to_string();
    assert_eq!(once, "def f():\n    # # a\n\n    # b\n");
    feed(&mut ed, &keys("Vkkgc"));
    assert_eq!(ed.buffer.text.to_string(), "def f():\n    # a\n\n    b\n");
    feed(&mut ed, &[Key::Meta('/')]);
    assert_eq!(ed.buffer.text.to_string(), text, "a comment comes back in");
    assert_eq!(ed.buffer.cursor_line_col().0, 2, "and steps down a line");
}

#[test]
fn gq_keeps_a_comments_marker_on_every_line() {
    let mut ed = fresh("");
    ed.settings.fill_column = 20;
    ed.apply(EditorCommand::InsertText("  // one two three four\n  // five\n  //\n  // six".into()));
    ed.apply(EditorCommand::SetLanguage(Some("cpp".into())));
    feed(&mut ed, &keys("ggVGgq"));
    assert_eq!(
        ed.buffer.text.to_string(),
        "  // one two three\n  // four five\n  //\n  // six"
    );
}
