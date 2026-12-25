use super::*;
use crate::IncrementalParser;

fn parsed(source: &str) -> Tree {
    let mut parser = IncrementalParser::new(Language::Java).expect("a bundled grammar must load");
    parser.parse(source).clone()
}

fn hidden<'a>(source: &'a str, r: &FoldRange) -> &'a str {
    &source[r.start_byte..r.end_byte]
}

#[test]
fn folds_a_class_body_and_its_multi_line_methods() {
    let source = "\
class Foo {
    void a() {
        step();
    }
    void b() {
        step();
    }
}
";
    let tree = parsed(source);
    let ranges = foldable_ranges(&tree, source, Language::Java);

    // One fold for the class body, one for each multi-line method body.
    assert_eq!(ranges.len(), 3, "class body + two method bodies");

    // Marker lines are the opening lines: `class Foo {` (0), `void a() {`
    // (1), `void b() {` (4).
    assert_eq!(ranges.iter().map(|r| r.marker_line).collect::<Vec<_>>(), vec![0, 1, 4]);

    // The class-body fold hides everything through the final `}`.
    assert!(hidden(source, &ranges[0]).contains("void a()"));
    assert!(hidden(source, &ranges[0]).trim_end().ends_with('}'));
    // A method-body fold hides just that method's statements.
    assert!(hidden(source, &ranges[1]).contains("step();"));
    assert!(!hidden(source, &ranges[1]).contains("void b()"));
}

#[test]
fn a_one_line_body_is_not_foldable() {
    let source = "class Foo {\n    void a() { step(); }\n}\n";
    let tree = parsed(source);
    let ranges = foldable_ranges(&tree, source, Language::Java);

    // Only the (multi-line) class body folds; the single-line method body
    // has nothing below its opening line to hide.
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].marker_line, 0);
}

#[test]
fn folds_a_multi_line_block_comment() {
    let source = "\
/*
 * docs
 */
class Foo {}
";
    let tree = parsed(source);
    let ranges = foldable_ranges(&tree, source, Language::Java);
    // The block comment folds; `class Foo {}` is one line, so it doesn't.
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].marker_line, 0);
    assert!(hidden(source, &ranges[0]).contains("docs"));
}

#[test]
fn hidden_span_never_includes_the_marker_line() {
    let source = "class Foo {\n    int x;\n}\n";
    let tree = parsed(source);
    let ranges = foldable_ranges(&tree, source, Language::Java);
    assert_eq!(ranges.len(), 1);
    // Nothing before the first newline (the end of `class Foo {`) is
    // hidden — the marker line stays fully visible.
    assert!(!hidden(source, &ranges[0]).contains("class Foo"));
    assert!(hidden(source, &ranges[0]).contains("int x;"));
}

#[test]
fn a_language_without_a_foldable_vocabulary_returns_empty() {
    let source = "class Foo {\n    void a() {\n        step();\n    }\n}\n";
    let tree = parsed(source);
    assert!(foldable_ranges(&tree, source, Language::Properties).is_empty());
}

#[test]
fn folds_a_run_of_two_or_more_consecutive_imports_but_not_a_lone_one() {
    // Mirrors the real-world shape reported: one lone import, a blank
    // line, then two separate multi-import blocks separated by another
    // blank line.
    let source = "\
package com.example;

import static org.springframework.http.MediaType.APPLICATION_PDF;

import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.http.HttpStatus;
import org.springframework.web.bind.annotation.RestController;

import com.example.app.config.security.UserPrincipal;
import com.example.app.module.Resources;

class Foo {}
";
    let tree = parsed(source);
    let ranges = foldable_ranges(&tree, source, Language::Java);

    // Only the two multi-import blocks fold — the lone
    // `import static ...` line gets no marker.
    assert_eq!(ranges.len(), 2);

    assert!(hidden(source, &ranges[0]).contains("HttpStatus"));
    assert!(hidden(source, &ranges[0]).contains("RestController"));
    assert!(
        !hidden(source, &ranges[0]).contains("Autowired"),
        "marker line itself stays visible"
    );
    assert!(
        !hidden(source, &ranges[0]).contains("UserPrincipal"),
        "must not swallow the next block"
    );

    assert!(hidden(source, &ranges[1]).contains("Resources"));
    assert!(
        !hidden(source, &ranges[1]).contains("UserPrincipal"),
        "marker line itself stays visible"
    );
}

#[test]
fn a_single_import_with_no_neighbors_is_not_foldable() {
    let source = "import java.util.List;\n\nclass Foo {}\n";
    let tree = parsed(source);
    assert!(foldable_ranges(&tree, source, Language::Java).is_empty());
}

#[test]
fn exactly_two_consecutive_imports_is_the_minimum_foldable_block() {
    let source = "import java.util.List;\nimport java.util.Map;\n\nclass Foo {}\n";
    let tree = parsed(source);
    let ranges = foldable_ranges(&tree, source, Language::Java);
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].marker_line, 0);
    assert!(hidden(source, &ranges[0]).contains("Map"));
}

#[test]
fn a_comment_between_two_imports_breaks_the_run() {
    let source = "\
import java.util.List;
// why this next one exists
import java.util.Map;

class Foo {}
";
    let tree = parsed(source);
    // Neither import has an unbroken run of 2+ with the comment between
    // them, so nothing folds.
    assert!(foldable_ranges(&tree, source, Language::Java).is_empty());
}

#[test]
fn kotlin_folds_a_run_of_consecutive_imports() {
    let mut parser = IncrementalParser::new(fg_core::Language::Kotlin).expect("a bundled grammar must load");
    // `class Foo {}` is a single-line (empty) body, same "not foldable on
    // its own" convention the Java import-run tests use above — keeps
    // this test focused on import-block folding, not class-body folding
    // (covered separately by `kotlin_folds_a_class_body_a_method_body_
    // and_a_control_flow_block` below).
    let source = "\
package com.example

import org.springframework.web.bind.annotation.GetMapping
import org.springframework.web.bind.annotation.PostMapping

class Foo {}
";
    let tree = parser.parse(source).clone();
    let ranges = foldable_ranges(&tree, source, fg_core::Language::Kotlin);
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].marker_line, 2);
    assert!(hidden(source, &ranges[0]).contains("PostMapping"));
}

#[test]
fn kotlin_a_lone_import_is_not_foldable() {
    let mut parser = IncrementalParser::new(fg_core::Language::Kotlin).expect("a bundled grammar must load");
    let source = "import org.springframework.web.bind.annotation.GetMapping\n\nclass Foo {}\n";
    let tree = parser.parse(source).clone();
    assert!(foldable_ranges(&tree, source, fg_core::Language::Kotlin).is_empty());
}

#[test]
fn kotlin_folds_a_class_body_a_method_body_and_a_control_flow_block() {
    let mut parser = IncrementalParser::new(fg_core::Language::Kotlin).expect("a bundled grammar must load");
    let source = "\
class Foo {
    fun bar(): Int {
        if (true) {
            return 1
        }
        return 0
    }
}
";
    let tree = parser.parse(source).clone();
    let ranges = foldable_ranges(&tree, source, fg_core::Language::Kotlin);

    // class body (0), method body (1), if-block (2) — three nested folds.
    assert_eq!(ranges.iter().map(|r| r.marker_line).collect::<Vec<_>>(), vec![0, 1, 2]);
    assert!(hidden(source, &ranges[0]).contains("fun bar"));
    assert!(hidden(source, &ranges[1]).contains("if (true)"));
    assert!(hidden(source, &ranges[2]).contains("return 1"));
    assert!(!hidden(source, &ranges[2]).contains("return 0"));
}

#[test]
fn kotlin_folds_an_enum_class_body() {
    let mut parser = IncrementalParser::new(fg_core::Language::Kotlin).expect("a bundled grammar must load");
    let source = "enum class Color {\n    RED, GREEN\n}\n";
    let tree = parser.parse(source).clone();
    let ranges = foldable_ranges(&tree, source, fg_core::Language::Kotlin);
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].marker_line, 0);
    assert!(hidden(source, &ranges[0]).contains("RED"));
}

#[test]
fn kotlin_folds_a_multi_line_block_comment() {
    let mut parser = IncrementalParser::new(fg_core::Language::Kotlin).expect("a bundled grammar must load");
    let source = "/*\n * docs\n */\nclass Foo {}\n";
    let tree = parser.parse(source).clone();
    let ranges = foldable_ranges(&tree, source, fg_core::Language::Kotlin);
    // The block comment folds; `class Foo {}` is one line, so it doesn't.
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].marker_line, 0);
    assert!(hidden(source, &ranges[0]).contains("docs"));
}

fn parsed_as(language: Language, source: &str) -> Tree {
    let mut parser = IncrementalParser::new(language).expect("a shipped grammar must load");
    parser.parse(source).clone()
}

/// The first line of every fold, so a test reads as the lines a user sees
/// the markers on.
fn marker_lines(source: &str, language: Language) -> Vec<&str> {
    let tree = parsed_as(language, source);
    foldable_ranges(&tree, source, language)
        .iter()
        .map(|r| source.lines().nth(r.marker_line).unwrap().trim())
        .collect()
}

#[test]
fn yaml_folds_a_key_with_nested_lines_and_a_multi_line_list_item() {
    let source = "\
server:
  port: 8080
  ssl:
    enabled: true
items:
  - name: a
    size: 1
  - b
";
    assert_eq!(marker_lines(source, Language::Yaml), vec!["server:", "ssl:", "items:", "- name: a"]);
}

#[test]
fn json_folds_multi_line_objects_and_arrays_but_not_one_line_ones() {
    let source = "{\n  \"a\": {\n    \"b\": 1\n  },\n  \"c\": [1, 2],\n  \"d\": [\n    3\n  ]\n}\n";
    assert_eq!(marker_lines(source, Language::new("json")), vec!["{", "\"a\": {", "\"d\": ["]);
}

#[test]
fn toml_folds_each_table_and_a_multi_line_array() {
    let source = "[package]\nname = \"x\"\nversion = \"1\"\n\n[dependencies]\nserde = [\n  \"derive\",\n]\n";
    assert_eq!(marker_lines(source, Language::new("toml")), vec!["[package]", "[dependencies]", "serde = ["]);
}

#[test]
fn xml_folds_multi_line_elements_and_comments() {
    let source = "<project>\n  <!-- a\n       note -->\n  <dependencies>\n    <dependency/>\n  </dependencies>\n  <name>x</name>\n</project>\n";
    assert_eq!(
        marker_lines(source, Language::Xml),
        vec!["<project>", "<!-- a", "<dependencies>"]
    );
}

/// tree-sitter parses deep nesting on its own heap stack; the fold walk used
/// to recurse once per level and abort the editor with a stack overflow
/// (`TECHNICAL_DEBT.md` #31).
#[test]
fn a_file_nested_far_deeper_than_the_stack_allows_still_folds() {
    let depth = 200_000;
    let source = format!("{}1{}", "[\n".repeat(depth), "]".repeat(depth));
    let mut parser = IncrementalParser::new(Language::new("json")).expect("a bundled grammar must load");
    let tree = parser.parse(&source).clone();

    let ranges = foldable_ranges(&tree, &source, Language::new("json"));

    assert_eq!(ranges.first().map(|r| r.marker_line), Some(0));
    assert!(ranges.len() > depth / 2, "the inner arrays fold too ({} folds)", ranges.len());
}

#[test]
fn a_multi_line_body_folds_next_to_one_line_ones() {
    let source = "\
class Foo { int a; void one() { step(); } void two() {
        step();
    }
    void three() { step(); }
    void four() {
        step();
    }
}
";
    let ranges = foldable_ranges(&parsed(source), source, Language::Java);
    assert_eq!(ranges.iter().map(|r| r.marker_line).collect::<Vec<_>>(), vec![0, 4]);
}

/// Whatever lines are asked for, the answer is what the whole file's folds say
/// of them.
#[test]
fn the_folds_of_some_lines_are_those_of_the_file_that_open_there() {
    let source = "\
import a.B;
import a.C;

import a.D;
import a.E;

/**
 * Doc.
 */
class Foo {
    void a() {
        if (x) {
            step();
        }
    }
    void b() { one(); }
    void c() {
        step();
    }
}
";
    let tree = parsed(source);
    let all = foldable_ranges(&tree, source, Language::Java);
    let starts: Vec<usize> = std::iter::once(0).chain(source.match_indices('\n').map(|(at, _)| at + 1)).collect();
    assert_eq!(all.len(), 7, "{all:?}");
    for first in 0..starts.len() {
        for end in first + 1..=starts.len() {
            let bytes = starts[first]..starts.get(end).copied().unwrap_or(source.len());
            let expected: Vec<_> = all.iter().filter(|fold| (first..end).contains(&fold.marker_line)).cloned().collect();
            assert_eq!(foldable_ranges_in(&tree, source, Language::Java, first..end, bytes), expected, "{first}..{end}");
        }
    }
}
