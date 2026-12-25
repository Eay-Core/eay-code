//! Finds out what each piece of code is, for its colour.

use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use eayui_components::CodeTokenKind as Kind;
use tree_sitter::{
    InputEdit, Node, Parser, Point, Query, QueryCursor, StreamingIterator, TextProvider, Tree,
};

use super::text::Change;

/// More than this has no colours, so that the window stays fast.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINE: usize = 5_000;

macro_rules! languages {
    ($($name:ident: $grammar:expr, [$($query:expr),+], [$($file:literal),+];)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Language { $($name),+ }

        impl Language {
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$name),+];

            /// By the ending of the name, or the whole name.
            pub fn of(path: &Path) -> Option<Self> {
                let name = path.file_name()?.to_string_lossy().to_lowercase();
                let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
                $(if [$($file),+].iter().any(|file| *file == if file.contains('.') { &name } else { ending }) {
                    return Some(Self::$name);
                })+
                None
            }

            fn rules(self) -> &'static Rules {
                match self {
                    $(Self::$name => {
                        static RULES: OnceLock<Rules> = OnceLock::new();
                        RULES.get_or_init(|| Rules::new($grammar.into(), &[$($query),+]))
                    })+
                }
            }
        }
    };
}

languages! {
    Bash: tree_sitter_bash::LANGUAGE, [tree_sitter_bash::HIGHLIGHT_QUERY],
        ["sh", "bash", "zsh", ".bashrc", ".zshrc", ".profile"];
    C: tree_sitter_c::LANGUAGE, [tree_sitter_c::HIGHLIGHT_QUERY], ["c"];
    Cpp: tree_sitter_cpp::LANGUAGE,
        [tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY],
        ["cpp", "cc", "cxx", "h", "hpp", "hh", "hxx", "ino"];
    Css: tree_sitter_css::LANGUAGE, [tree_sitter_css::HIGHLIGHTS_QUERY], ["css"];
    Dart: tree_sitter_dart::LANGUAGE, [tree_sitter_dart::HIGHLIGHTS_QUERY], ["dart"];
    Go: tree_sitter_go::LANGUAGE, [tree_sitter_go::HIGHLIGHTS_QUERY], ["go"];
    Html: tree_sitter_html::LANGUAGE, [tree_sitter_html::HIGHLIGHTS_QUERY],
        ["html", "htm", "xhtml", "vue", "svelte", "xml", "svg"];
    Java: tree_sitter_java::LANGUAGE, [tree_sitter_java::HIGHLIGHTS_QUERY], ["java"];
    JavaScript: tree_sitter_javascript::LANGUAGE,
        [tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY],
        ["js", "mjs", "cjs", "jsx"];
    Json: tree_sitter_json::LANGUAGE, [tree_sitter_json::HIGHLIGHTS_QUERY],
        ["json", "jsonc", "webmanifest"];
    Markdown: tree_sitter_md::LANGUAGE, [tree_sitter_md::HIGHLIGHT_QUERY_BLOCK],
        ["md", "markdown"];
    Php: tree_sitter_php::LANGUAGE_PHP, [tree_sitter_php::HIGHLIGHTS_QUERY], ["php", "phtml"];
    Python: tree_sitter_python::LANGUAGE, [tree_sitter_python::HIGHLIGHTS_QUERY],
        ["py", "pyi", "pyw"];
    Rust: tree_sitter_rust::LANGUAGE, [tree_sitter_rust::HIGHLIGHTS_QUERY], ["rs"];
    Toml: tree_sitter_toml_ng::LANGUAGE, [tree_sitter_toml_ng::HIGHLIGHTS_QUERY],
        ["toml", "cargo.lock"];
    TypeScript: tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
        [tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_typescript::HIGHLIGHTS_QUERY],
        ["ts", "mts", "cts"];
    Tsx: tree_sitter_typescript::LANGUAGE_TSX,
        [
            tree_sitter_javascript::HIGHLIGHT_QUERY,
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            tree_sitter_typescript::HIGHLIGHTS_QUERY
        ],
        ["tsx"];
    Yaml: tree_sitter_yaml::LANGUAGE, [tree_sitter_yaml::HIGHLIGHTS_QUERY], ["yaml", "yml"];
}

struct Rules {
    grammar: tree_sitter::Language,
    query: Option<Query>,
    /// What each capture of the query means, and how much that counts.
    kinds: Vec<Option<(u8, Kind)>>,
}

impl Rules {
    fn new(grammar: tree_sitter::Language, queries: &[&str]) -> Self {
        // A query that does not fit its grammar means no colours, not a crash.
        let query = Query::new(&grammar, &queries.join("\n")).ok();
        let names = query.iter().flat_map(|query| query.capture_names());
        Self {
            kinds: names.map(|name| kind_of(name)).collect(),
            grammar,
            query,
        }
    }
}

/// Grammars name every identifier a variable first or last, so that counts the least.
fn kind_of(capture: &str) -> Option<(u8, Kind)> {
    let first = capture.split('.').next().unwrap_or(capture);
    Some(match first {
        _ if capture == "variable.builtin" => (2, Kind::Keyword),
        _ if capture == "string.special.key" => (2, Kind::Attribute),
        _ if capture == "text.title" => (2, Kind::Keyword),
        _ if capture == "text.uri" || capture == "text.reference" => (2, Kind::Function),
        _ if capture == "text.literal" => (2, Kind::String),
        "keyword" | "tag" | "conditional" | "repeat" | "include" | "exception" => {
            (2, Kind::Keyword)
        }
        "type" | "constructor" | "module" | "namespace" => (2, Kind::Type),
        "function" | "method" => (2, Kind::Function),
        "attribute" | "label" => (2, Kind::Attribute),
        "property" | "field" => (1, Kind::Attribute),
        "string" | "escape" | "character" => (2, Kind::String),
        "comment" => (2, Kind::Comment),
        "number" | "float" | "boolean" | "constant" => (2, Kind::Number),
        "punctuation" | "operator" | "delimiter" => (2, Kind::Punct),
        "variable" | "parameter" | "none" => (0, Kind::Plain),
        _ => return None,
    })
}

/// The parsed code of one file. A clone is cheap, it shares the tree.
#[derive(Clone)]
pub struct Syntax {
    language: Language,
    tree: Tree,
    /// Code of another language inside, such as a script in a page.
    inside: Vec<(Language, Tree)>,
}

impl Syntax {
    pub fn parse(language: Language, lines: &[String]) -> Option<Self> {
        let bytes: usize = lines.iter().map(|line| line.len() + 1).sum();
        if bytes > MAX_BYTES {
            return None;
        }
        let tree = parse(language, lines, None, &[])?;
        Some(Self {
            inside: inside(language, &tree, lines),
            language,
            tree,
        })
    }

    /// Moves the colours along with the text, without looking at what is new.
    pub fn shift(&mut self, changes: &[Change]) {
        let point = |pos: super::text::Pos| Point::new(pos.line, pos.byte);
        let inside = self.inside.iter_mut().map(|(_, tree)| tree);
        for tree in std::iter::once(&mut self.tree).chain(inside) {
            for change in changes {
                tree.edit(&InputEdit {
                    start_byte: change.start_byte,
                    old_end_byte: change.old_end_byte,
                    new_end_byte: change.new_end_byte,
                    start_position: point(change.start),
                    old_end_position: point(change.old_end),
                    new_end_position: point(change.new_end),
                });
            }
        }
    }

    /// Parses again after [`Self::shift`], and reuses what did not change. In a long file with
    /// a mistake in it this can take a while, so it does not belong on the window's thread.
    pub fn parse_again(&self, lines: &[String]) -> Option<Self> {
        let tree = parse(self.language, lines, Some(&self.tree), &[])?;
        Some(Self {
            inside: inside(self.language, &tree, lines),
            language: self.language,
            tree,
        })
    }

    /// The kind of each byte in `range` of the lines. The rest of the file is not looked at.
    pub fn kinds(&self, lines: &[String], range: Range<usize>) -> Vec<Vec<Kind>> {
        let mut kinds: Vec<Vec<Kind>> = lines[range.clone()]
            .iter()
            .map(|line| vec![Kind::Plain; line.len()])
            .collect();
        let inside = self.inside.iter().map(|(language, tree)| (*language, tree));
        for (language, tree) in std::iter::once((self.language, &self.tree)).chain(inside) {
            paint(language, tree, lines, &range, &mut kinds);
        }
        kinds
    }
}

fn parse(
    language: Language,
    lines: &[String],
    old: Option<&Tree>,
    ranges: &[tree_sitter::Range],
) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&language.rules().grammar).ok()?;
    parser.set_included_ranges(ranges).ok()?;
    let mut read = |_: usize, at: Point| -> &[u8] {
        let Some(line) = lines.get(at.row) else {
            return b"";
        };
        match line.as_bytes().get(at.column..) {
            Some(rest) if !rest.is_empty() => rest,
            _ if at.row + 1 < lines.len() => b"\n",
            _ => b"",
        }
    };
    parser.parse_with_options(&mut read, old, None)
}

fn inside(language: Language, tree: &Tree, lines: &[String]) -> Vec<(Language, Tree)> {
    let mut found: Vec<(Language, Vec<tree_sitter::Range>)> = Vec::new();
    let mut add = |language: Language, node: Node| {
        if node.byte_range().is_empty() {
            return;
        }
        match found.iter_mut().find(|(known, _)| *known == language) {
            Some((_, ranges)) => ranges.push(node.range()),
            None => found.push((language, vec![node.range()])),
        }
    };
    if !matches!(language, Language::Html | Language::Php) {
        return Vec::new();
    }
    let mut left = vec![tree.root_node()];
    while let Some(node) = left.pop() {
        match (language, node.kind()) {
            (Language::Html, "raw_text") => match node.parent().map(|parent| parent.kind()) {
                Some("script_element") => add(Language::JavaScript, node),
                Some("style_element") => add(Language::Css, node),
                _ => {}
            },
            (Language::Php, "text") => add(Language::Html, node),
            _ => {
                let mut cursor = node.walk();
                left.extend(node.children(&mut cursor));
            }
        }
    }
    let trees = found.into_iter().filter_map(|(language, mut ranges)| {
        ranges.sort_by_key(|range| range.start_byte);
        Some((language, parse(language, lines, None, &ranges)?))
    });
    trees.collect()
}

struct Source<'a>(&'a [String]);

impl<'a> TextProvider<&'a [u8]> for Source<'a> {
    type I = std::vec::IntoIter<&'a [u8]>;

    fn text(&mut self, node: Node) -> Self::I {
        let (start, end) = (node.start_position(), node.end_position());
        let mut parts: Vec<&[u8]> = Vec::new();
        for row in start.row..=end.row {
            let Some(line) = self.0.get(row).map(|line| line.as_bytes()) else {
                break;
            };
            let from = if row == start.row { start.column } else { 0 };
            let to = if row == end.row {
                end.column
            } else {
                line.len()
            };
            parts.push(line.get(from..to.min(line.len())).unwrap_or_default());
            if row < end.row {
                parts.push(b"\n");
            }
        }
        parts.into_iter()
    }
}

fn paint(
    language: Language,
    tree: &Tree,
    lines: &[String],
    range: &Range<usize>,
    kinds: &mut [Vec<Kind>],
) {
    let rules = language.rules();
    let Some(query) = &rules.query else {
        return;
    };
    let mut cursor = QueryCursor::new();
    cursor.set_match_limit(4096);
    cursor.set_point_range(Point::new(range.start, 0)..Point::new(range.end, 0));
    let mut captures = cursor.captures(query, tree.root_node(), Source(lines));
    let mut found = Vec::new();
    while let Some((matched, index)) = captures.next() {
        let capture = matched.captures[*index];
        if let Some((weight, kind)) = rules.kinds[capture.index as usize] {
            let bytes = capture.node.byte_range();
            found.push((
                bytes.len(),
                weight,
                matched.pattern_index,
                kind,
                capture.node,
            ));
        }
    }
    // Small pieces go over the larger ones around them.
    found.sort_by_key(|(len, weight, pattern, ..)| (std::cmp::Reverse(*len), *weight, *pattern));
    for (_, _, _, kind, node) in found {
        let (start, end) = (node.start_position(), node.end_position());
        for row in start.row.max(range.start)..=end.row.min(range.end.saturating_sub(1)) {
            let line = &mut kinds[row - range.start];
            if line.len() > MAX_LINE {
                continue;
            }
            let from = if row == start.row { start.column } else { 0 };
            let to = if row == end.row {
                end.column
            } else {
                line.len()
            };
            let to = to.min(line.len());
            if from < to {
                line[from..to].fill(kind);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::text::{Pos, Text};

    fn lines(source: &str) -> Vec<String> {
        source.split('\n').map(str::to_string).collect()
    }

    /// The kind of the first place where `piece` is.
    fn kind(language: Language, source: &str, piece: &str) -> Kind {
        let lines = lines(source);
        let syntax = Syntax::parse(language, &lines).unwrap();
        let row = lines.iter().position(|line| line.contains(piece)).unwrap();
        let byte = lines[row].find(piece).unwrap();
        syntax.kinds(&lines, 0..lines.len())[row][byte]
    }

    #[test]
    fn every_grammar_has_working_rules() {
        for language in Language::ALL {
            let rules = language.rules();
            assert!(rules.query.is_some(), "{language:?}");
            assert!(rules.kinds.iter().any(Option::is_some), "{language:?}");
        }
    }

    #[test]
    fn code_has_the_expected_kinds() {
        use Language as L;
        for (language, source, piece, expected) in [
            (L::Rust, "fn main() { let x = 1; }", "fn", Kind::Keyword),
            (L::Rust, "fn main() { let x = 1; }", "main", Kind::Function),
            (
                L::Python,
                "def f():\n    return 'a'",
                "return",
                Kind::Keyword,
            ),
            (L::Python, "def f():\n    return 'a'", "'a'", Kind::String),
            (L::Go, "package a\nfunc f() { g() }", "func", Kind::Keyword),
            (L::Go, "package a\nfunc f() { g() }", "g()", Kind::Function),
            (L::Java, "class A { int b = 1; }", "class", Kind::Keyword),
            (L::Java, "class A { int b = 1; }", "A", Kind::Type),
            (L::Php, "<b>x</b>\n<?php echo 'a';", "echo", Kind::Keyword),
            (L::Php, "<b>x</b>\n<?php echo 'a';", "b>", Kind::Keyword),
            (L::Dart, "void main() { return; }", "return", Kind::Keyword),
            (L::C, "int main() { return 0; }", "return", Kind::Keyword),
            (
                L::Cpp,
                "class A { virtual void f(); };",
                "virtual",
                Kind::Keyword,
            ),
            (L::Html, "<p class=\"a\">x</p>", "p class", Kind::Keyword),
            (
                L::Html,
                "<style>a { color: red }</style>",
                "color",
                Kind::Attribute,
            ),
            (L::Html, "<script>let a = 1</script>", "let", Kind::Keyword),
            (L::Css, "a { color: red } /* b */", "/*", Kind::Comment),
            (
                L::TypeScript,
                "interface A { b: string }",
                "interface",
                Kind::Keyword,
            ),
            (L::Tsx, "const a = <div>x</div>;", "const", Kind::Keyword),
            (L::JavaScript, "// hello", "// hello", Kind::Comment),
            (L::Json, "{\"a\": 1}", "1", Kind::Number),
            (L::Toml, "[a]\nb = 'c'", "'c'", Kind::String),
            (L::Yaml, "a: 'b'", "'b'", Kind::String),
            (L::Bash, "if true; then echo a; fi", "if", Kind::Keyword),
            (L::Markdown, "# Title\ntext", "Title", Kind::Keyword),
        ] {
            assert_eq!(
                kind(language, source, piece),
                expected,
                "{language:?} {piece}"
            );
        }
    }

    #[test]
    fn edits_give_the_same_colours_as_parsing_again() {
        let mut text = Text::new(lines("fn a() {}\n\nfn b() { 1 }\n"));
        let mut syntax = Syntax::parse(Language::Rust, text.lines()).unwrap();
        for (start, end, new) in [
            (Pos::new(1, 0), Pos::new(1, 0), "/* open"),
            (Pos::new(2, 0), Pos::new(2, 2), "x */ struct\nS;"),
            (Pos::new(0, 3), Pos::new(1, 2), "日本() {}\nlet"),
        ] {
            text.replace(start, end, new);
            let changes = text.take_changes();
            syntax.shift(&changes);
            syntax = syntax.parse_again(text.lines()).unwrap();
            let fresh = Syntax::parse(Language::Rust, text.lines()).unwrap();
            let all = 0..text.lines().len();
            assert_eq!(
                syntax.kinds(text.lines(), all.clone()),
                fresh.kinds(text.lines(), all)
            );
        }
    }

    #[test]
    fn files_are_known_by_name() {
        let of = |name: &str| Language::of(Path::new(name));
        assert_eq!(of("src/Main.JAVA"), Some(Language::Java));
        assert_eq!(of("Cargo.lock"), Some(Language::Toml));
        assert_eq!(of("yarn.lock"), None);
        assert_eq!(of("rs"), None);
        assert_eq!(of(".bashrc"), Some(Language::Bash));
        assert_eq!(of("Makefile"), None);
    }
}
