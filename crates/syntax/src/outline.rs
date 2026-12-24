//! What a file defines: its functions, classes and namespaces, with where each
//! begins and ends. The outline beside the text, the name of the function you are
//! in and the test at point are all read off this one list.
//!
//! From the tree the colours were just taken from, so it costs a walk and no
//! parse, and the walk goes only where a definition can be: down through classes,
//! namespaces and `#ifdef`, and not into the body of a function. A language not
//! listed here has no definitions, and everything built on them is then absent
//! rather than wrong.

use ropey::Rope;
use tree_sitter::{Node, Tree};
use zemacs_core::{DefKind, Definition};

/// Deeper than this and something generated the file.
const DEEPEST: usize = 40;

struct Walk<'a> {
    text: &'a str,
    rope: &'a Rope,
    out: Vec<Definition>,
}

/// Every definition in `tree`, outermost first and down the file.
pub(crate) fn definitions(tree: &Tree, text: &str, rope: &Rope) -> Vec<Definition> {
    let mut walk = Walk { text, rope, out: Vec::new() };
    walk.children(tree.root_node(), 0, 0);
    walk.out
}

impl Walk<'_> {
    fn children(&mut self, node: Node, depth: u8, nested: usize) {
        if nested > DEEPEST {
            return;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.one(child, child, depth, nested + 1);
        }
    }

    /// `whole` is `node` with what is written in front of it: a decorator, a
    /// `template <...>`, an `export`.
    fn one(&mut self, node: Node, whole: Node, depth: u8, nested: usize) {
        use DefKind::*;
        let field = |name| node.child_by_field_name(name);
        let kind = match node.kind() {
            // Something in front of a definition, which is the last thing in it.
            "decorated_definition" | "template_declaration" | "export_statement" => {
                let mut cursor = node.walk();
                if let Some(inner) = node.named_children(&mut cursor).last() {
                    self.one(inner, whole, depth, nested + 1);
                }
                return;
            }
            // Where definitions are found without being part of one.
            "if_statement" | "else_clause" | "try_statement" | "except_clause" | "block"
            | "declaration_list" | "linkage_specification" | "preproc_if" | "preproc_ifdef"
            | "preproc_else" | "preproc_elif" => return self.children(node, depth, nested),
            "class_definition" | "class_declaration" | "class_specifier" | "struct_specifier"
            | "union_specifier" | "enum_specifier" | "struct_item" | "enum_item" | "union_item"
            | "trait_item" | "impl_item" => Class,
            "namespace_definition" | "mod_item" => Namespace,
            "function_definition" | "function_item" | "function_signature_item"
            | "function_declaration" | "method_definition" => Function,
            // `class A { ... } a;`, and a function that is only declared here.
            "declaration" | "field_declaration" | "type_definition" => {
                if let Some(t) = field("type").filter(|t| t.child_by_field_name("body").is_some()) {
                    return self.one(t, whole, depth, nested + 1);
                }
                match field("declarator").filter(|d| declares_function(*d)) {
                    Some(_) => Function,
                    None => return,
                }
            }
            _ => return,
        };
        let body = field("body");
        // `struct A;` and `class A* a` only mention one.
        if kind == Class && body.is_none() && node.kind().ends_with("_specifier") {
            return;
        }
        let name = match (field("name"), field("declarator"), field("type")) {
            (Some(n), ..) | (_, Some(n), _) | (.., Some(n)) => n,
            _ => return,
        };
        let name = innermost(name);
        let at = self.rope.byte_to_char(name.start_byte());
        self.out.push(Definition {
            name: self.name(node, name),
            kind,
            start: self.rope.byte_to_char(whole.start_byte()),
            at,
            end: self.rope.byte_to_char(whole.end_byte()),
            depth,
        });
        if let (Class | Namespace, Some(body)) = (kind, body) {
            self.children(body, depth + 1, nested + 1);
        }
    }

    fn name(&self, node: Node, name: Node) -> String {
        let text = |n: Node| self.text.get(n.byte_range()).unwrap_or("").to_string();
        // `TEST(Suite, Case) { ... }` parses as a function called TEST, of which a
        // file has forty. GoogleTest's own name for one is `Suite.Case`.
        let bare = text(name);
        if ["TEST", "TEST_F", "TEST_P", "TYPED_TEST"].contains(&bare.as_str()) {
            if let Some(args) = node
                .child_by_field_name("declarator")
                .and_then(|d| d.child_by_field_name("parameters"))
            {
                let args = text(args);
                let of = |c: char| c == '(' || c == ')' || c.is_whitespace();
                return args.trim_matches(of).replace(", ", ".").replace(',', ".");
            }
        }
        // Not over two lines, whatever the macro in the middle of it.
        bare.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// The name in a C declarator, which is written inside out: `*(*f)(int)`.
fn innermost(mut node: Node) -> Node {
    for _ in 0..DEEPEST {
        match node.child_by_field_name("declarator") {
            Some(inner) => node = inner,
            None if node.kind() == "reference_declarator" => match node.named_child(0) {
                Some(inner) => node = inner,
                None => break,
            },
            None => break,
        }
    }
    node
}

/// Whether what a declarator declares is a function rather than a variable: `int
/// f(int)` and `T *f()`, and neither `int x` nor the pointer in `int (*f)(int)`.
fn declares_function(mut node: Node) -> bool {
    for _ in 0..DEEPEST {
        if node.kind() == "function_declarator" {
            let held = node.child_by_field_name("declarator");
            return held.is_some_and(|d| d.kind() != "parenthesized_declarator");
        }
        let inner = node.child_by_field_name("declarator").or_else(|| {
            (node.kind() == "reference_declarator").then(|| node.named_child(0)).flatten()
        });
        match inner {
            Some(inner) => node = inner,
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use ropey::Rope;
    use zemacs_core::DefKind;

    fn outline(lang: &str, text: &str) -> Vec<String> {
        let mut s = Session::new();
        s.highlight(Some(1), lang, text, None);
        let rope = Rope::from_str(text);
        s.definitions(1, &rope)
            .into_iter()
            .map(|d| {
                let line = |at: usize| rope.char_to_line(at) + 1;
                let mark = match d.kind {
                    DefKind::Function => "",
                    DefKind::Class => "class ",
                    DefKind::Namespace => "in ",
                };
                let (from, to) = (line(d.start), line(d.end));
                format!("{}{mark}{} {from}-{to}", " ".repeat(d.depth.into()), d.name)
            })
            .collect()
    }

    #[test]
    fn python_methods_are_under_their_class_and_a_decorator_is_part_of_what_it_decorates() {
        let text = "import é\n\n@dec\ndef f():\n    def g():\n        pass\n    return g\n\n\
                    class A(B):\n    x = 1\n\n    @property\n    def p(self):\n        return 1\n\n\
                    if True:\n    def h(): pass\n";
        assert_eq!(outline("python", text), ["f 3-7", "class A 9-14", " p 12-14", "h 17-17"]);
    }

    #[test]
    fn a_c_plus_plus_file_and_its_header_both_have_one() {
        let text = "namespace n {\ntemplate <class T>\nstruct S {\n  S();\n  ~S();\n  int *get(int) const;\n  int x;\n};\n\
                    }\n#ifdef X\nint n::S::get(int a) const {\n  return a;\n}\n#endif\nstatic int (*cb)(int);\n\
                    struct Later;\nint main(int argc, char **argv);\nTEST(Suite, Case) {\n}\n";
        let want = [
            "in n 1-9", " class S 2-8", "  S 4-4", "  ~S 5-5", "  get 6-6", "n::S::get 11-13",
            "main 17-17", "Suite.Case 18-19",
        ];
        assert_eq!(outline("cpp", text), want);
    }

    #[test]
    fn rust_and_javascript_have_one_and_json_has_none() {
        let rust = "mod m {\n    impl T for S {\n        fn f() {}\n    }\n}\n";
        assert_eq!(outline("rust", rust), ["in m 1-5", " class S 2-4", "  f 3-3"]);
        let js = "export class A {\n  m() {}\n}\nfunction f() {}\n";
        assert_eq!(outline("javascript", js), ["class A 1-3", " m 2-2", "f 4-4"]);
        assert!(outline("json", "{\"a\": 1}").is_empty());
    }
}
