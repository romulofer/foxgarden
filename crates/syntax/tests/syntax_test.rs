use fg_core::Language;
use syntax::{IncrementalParser, InputEdit, Scope, byte_to_point, highlight_spans, highlight_spans_in, painted_spans, syntax_errors};

/// A parser for `language`, with this build's shipped grammars installed
/// first.
///
/// Since `PLAN.md` Track 24 Phase 3 a grammar reaches the editor through
/// the extension registry rather than being linked into `syntax`, so a test
/// binary that never installs one parses nothing. The library's own unit
/// tests get this for free (`grammars::store` installs for them); an
/// integration test lives in its own crate and has to ask, which is what
/// this helper is. Installing is idempotent, so every test may call it.
fn parser(language: Language) -> IncrementalParser {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let registry = fg_languages::builtin_registry();
        syntax::install_extension_providers(&registry);
        let errors = syntax::install_grammars(&registry);
        assert!(errors.is_empty(), "shipped grammars must install: {errors:?}");
    });
    IncrementalParser::new(language).expect("an installed grammar must load")
}

const VALID_JAVA: &str = include_str!("fixtures/valid.java");
const VALID_KOTLIN: &str = include_str!("fixtures/valid.kt");
const UNCLOSED_BRACE_JAVA: &str = include_str!("fixtures/unclosed_brace.java");
const MALFORMED_CLASS_KOTLIN: &str = include_str!("fixtures/malformed_class.kt");
const VALID_PROPERTIES: &str = include_str!("fixtures/valid.properties");
const VALID_YAML: &str = include_str!("fixtures/valid.yml");
const VALID_XML: &str = include_str!("fixtures/valid.xml");
const VALID_DOCKERFILE: &str = include_str!("fixtures/Dockerfile");

#[test]
fn valid_java_has_no_syntax_errors() {
    let mut parser = parser(Language::Java);
    let tree = parser.parse(VALID_JAVA);
    assert_eq!(syntax_errors(tree), vec![]);
}

#[test]
fn valid_kotlin_has_no_syntax_errors() {
    let mut parser = parser(Language::Kotlin);
    let tree = parser.parse(VALID_KOTLIN);
    assert_eq!(syntax_errors(tree), vec![]);
}

/// `tree-sitter-kotlin-ng` by itself wants a `;` or a line break after `1`.
#[test]
fn a_kotlin_class_on_one_line_has_no_syntax_errors() {
    let mut parser = parser(Language::Kotlin);
    let tree = parser.parse("class Own { val stock = 1 }\n\nclass Shop {\n    companion object { const val LIMIT = 3 }\n}\n");
    assert_eq!(syntax_errors(tree), vec![]);
}

/// An error deep inside sits under as many `has_error` levels, and the error
/// walk used to recurse once per level until the stack overflowed
/// (`TECHNICAL_DEBT.md` #31).
#[test]
fn a_syntax_error_nested_far_deeper_than_the_stack_allows_is_still_reported() {
    let depth = 200_000;
    let source = format!("{}1 2{}", "[".repeat(depth), "]".repeat(depth));
    let mut parser = parser(Language::new("json"));
    let errors = syntax_errors(parser.parse(&source));

    assert!(!errors.is_empty(), "the missing comma deep inside is reported");
    assert!(errors.iter().all(|e| e.range.start >= depth), "{errors:?}");
}

#[test]
fn unclosed_brace_reports_diagnostic_at_expected_span() {
    let mut parser = parser(Language::Java);
    let tree = parser.parse(UNCLOSED_BRACE_JAVA);
    let diagnostics = syntax_errors(tree);

    assert!(!diagnostics.is_empty());
    // The parser recovers by inserting a zero-width MISSING `}` right before
    // the file's trailing newline.
    let expected_pos = UNCLOSED_BRACE_JAVA.len() - 1;
    assert!(
        diagnostics
            .iter()
            .any(|d| d.range.start == expected_pos && d.range.end == expected_pos)
    );
}

#[test]
fn malformed_class_decl_reports_diagnostic_at_expected_span() {
    let mut parser = parser(Language::Kotlin);
    let tree = parser.parse(MALFORMED_CLASS_KOTLIN);
    let diagnostics = syntax_errors(tree);

    assert!(!diagnostics.is_empty());
    // The grammar wraps the malformed `class` declaration (missing name) in
    // an ERROR node spanning the `class` keyword itself.
    let class_start = MALFORMED_CLASS_KOTLIN.find("class").unwrap();
    let class_end = class_start + "class".len();
    assert!(
        diagnostics
            .iter()
            .any(|d| d.range.start == class_start && d.range.end == class_end)
    );
}

#[test]
fn incremental_reparse_matches_full_reparse() {
    let original = VALID_JAVA;
    let insertion = "    // inserted line\n";
    let insert_at = original.find("private String name;").unwrap();
    let mut edited = original.to_string();
    edited.insert_str(insert_at, insertion);

    // Full reparse from scratch on the edited text.
    let mut full_parser = parser(Language::Java);
    let full_tree_errors = syntax_errors(full_parser.parse(&edited));
    let full_tree_highlights = highlight_spans(full_parser.tree().unwrap(), &edited, Language::Java);

    // Incremental: parse original, then edit + reparse.
    let mut incremental_parser = parser(Language::Java);
    incremental_parser.parse(original);

    let start_byte = insert_at;
    let old_end_byte = insert_at;
    let new_end_byte = insert_at + insertion.len();
    let edit = InputEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_position: byte_to_point(original, start_byte),
        old_end_position: byte_to_point(original, old_end_byte),
        new_end_position: byte_to_point(&edited, new_end_byte),
    };
    let incremental_tree_errors = syntax_errors(incremental_parser.reparse(&edited, edit));
    let incremental_tree_highlights = highlight_spans(incremental_parser.tree().unwrap(), &edited, Language::Java);

    assert_eq!(full_tree_errors, incremental_tree_errors);
    assert_eq!(full_tree_highlights, incremental_tree_highlights);
}

#[test]
fn highlight_spans_cover_expected_keyword_string_comment_ranges() {
    let mut parser = parser(Language::Java);
    let tree = parser.parse(VALID_JAVA);
    let spans = highlight_spans(tree, VALID_JAVA, Language::Java);

    let has_scope_over = |needle: &str, scope: Scope| {
        let start = VALID_JAVA.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .any(|(range, s)| *s == scope && range.start <= start && range.end >= end)
    };

    assert!(has_scope_over("class", Scope::Keyword));
    assert!(has_scope_over("public", Scope::Keyword));
    assert!(has_scope_over("// A friendly greeting", Scope::Comment));
    assert!(has_scope_over("\"Hello, \"", Scope::String));

    // Regression coverage for the bundled query's `@attribute` /
    // `@variable.builtin` / `@constant.builtin` captures, which the fixed
    // theme has no `Scope` for and which therefore rendered uncolored
    // before highlights_java.scm remapped them (see that file's header).
    assert!(has_scope_over("SuppressWarnings", Scope::Type));
    assert!(has_scope_over("this", Scope::Keyword));
    assert!(has_scope_over("true", Scope::Keyword));
    assert!(has_scope_over("println", Scope::Function));

    // Regression coverage for gaps found by diffing against Zed's own Java
    // extension (`../references/java`, same tree-sitter-java grammar): record
    // and custom-annotation declaration names weren't captured as `@type` at
    // all, `"@interface"` wasn't a keyword, and binary integer literals
    // weren't in the `@number` literal list.
    assert!(has_scope_over("Point", Scope::Type));
    assert!(has_scope_over("Marker", Scope::Type));
    assert!(has_scope_over("@interface", Scope::Keyword));
    assert!(has_scope_over("record", Scope::Keyword));

    // Regression coverage for TECHNICAL_DEBT.md #2: the `@constant` capture
    // in highlights_java.scm (ALL-CAPS identifiers) had no matching `Scope`
    // in `scope_for_capture` and rendered as plain text.
    assert!(has_scope_over("MAX_LENGTH", Scope::Constant));

    // First richer-highlighting increment: fields get their own
    // `Scope::Property` (both at their declaration site and at an
    // `object.field`-style access), distinct from a local variable or
    // parameter, which stay plain `@variable`/`Scope`-less.
    assert!(
        has_scope_over("mask", Scope::Property),
        "a field's own declaration site should be Scope::Property"
    );
    assert!(
        has_scope_over("loud", Scope::Property),
        "`this.loud`'s field access should be Scope::Property"
    );
    // `MAX_LENGTH` is *also* a field declarator, but it must still resolve
    // to Constant, not Property — Constants is the later (and so, per
    // `highlight_spans`' own same-range-conflict rule, winning) pattern in
    // the query file specifically so an ALL-CAPS field keeps reading as a
    // constant rather than just "a field."
    assert!(!has_scope_over("MAX_LENGTH", Scope::Property));

    // An enum constant that doesn't follow the ALL_CAPS convention still
    // resolves to Constant via the explicit `enum_constant` capture, not
    // just the regex heuristic (same treatment TECHNICAL_DEBT.md #3 already
    // gave Kotlin's enum entries).
    assert!(has_scope_over("Hearts", Scope::Constant));
    assert!(has_scope_over("Spades", Scope::Constant));

    // PLAN.md Track 2: parameters, operators, labels, and doc
    // comments each get their own Scope. `formatLength`'s own `length`
    // parameter — its first occurrence in the file is the declaration site
    // itself, not one of its later plain reads in the method body, which
    // stay unhighlighted `@variable` same as any local.
    assert!(
        has_scope_over("length", Scope::Parameter),
        "a formal parameter's own declaration site should be Scope::Parameter"
    );
    assert!(
        has_scope_over("<", Scope::Operator),
        "binary_expression's operator field"
    );
    assert!(
        has_scope_over("==", Scope::Operator),
        "binary_expression's operator field"
    );
    assert!(
        has_scope_over("++", Scope::Operator),
        "update_expression's literal token"
    );
    assert!(
        has_scope_over("outer", Scope::Label),
        "labeled_statement's own label identifier"
    );
    assert!(
        has_scope_over("Formats a value for display.", Scope::DocComment),
        "a /** ... */ block comment should be Scope::DocComment"
    );
    // A plain `/* */`-less line comment must still resolve to the ordinary
    // Comment scope, not DocComment — regression coverage against the doc-
    // comment regex over-matching.
    assert!(has_scope_over("// A friendly greeting", Scope::Comment));
    assert!(!has_scope_over("// A friendly greeting", Scope::DocComment));
}

#[test]
fn kotlin_highlight_query_compiles_and_covers_expected_ranges() {
    // Regression test: the Kotlin highlight query previously listed "break"
    // and "continue" (still excluded today) and "reified" (now covered via
    // `(reification_modifier)` instead — see `highlights_kotlin.scm`) as
    // literal keyword tokens, which panicked at `Query::new` time (they
    // don't survive as matchable node types in this grammar crate's
    // compiled parser, despite appearing in its grammar.js source). This
    // test exercises the exact call path the editor widget uses on every
    // Kotlin file, so a bad query fails a test instead of panicking the
    // first time a user opens a .kt file.
    let mut parser = parser(Language::Kotlin);
    let tree = parser.parse(VALID_KOTLIN);
    let spans = highlight_spans(tree, VALID_KOTLIN, Language::Kotlin);

    let has_scope_over = |needle: &str, scope: Scope| {
        let start = VALID_KOTLIN.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .any(|(range, s)| *s == scope && range.start <= start && range.end >= end)
    };

    assert!(has_scope_over("class", Scope::Keyword));
    assert!(has_scope_over("fun", Scope::Keyword));
    assert!(has_scope_over("// A friendly greeting", Scope::Comment));
    assert!(has_scope_over("\"world\"", Scope::String));

    // Regression coverage for the additions beyond the checkpoint-1 minimum:
    // call expressions, `true`/`false`/`null` (not distinct node types in
    // this grammar — matched by text), character literals, and a companion
    // object's name.
    assert!(has_scope_over("println", Scope::Function));
    assert!(has_scope_over("'w'", Scope::String));
    assert!(has_scope_over("true", Scope::Keyword));
    assert!(has_scope_over("Defaults", Scope::Type));

    // Regression coverage for TECHNICAL_DEBT.md #3: enum entries ported from
    // Zed's reference Kotlin query, adapted to this grammar's `identifier`
    // (not `simple_identifier`) node shape for `enum_entry`'s name child.
    assert!(has_scope_over("LOW", Scope::Constant));
    assert!(has_scope_over("MEDIUM", Scope::Constant));
    assert!(has_scope_over("HIGH", Scope::Constant));

    // Regression coverage for TECHNICAL_DEBT.md #3's "richer modifier-keyword
    // coverage" candidate: `"reified" @keyword` as a bare literal doesn't
    // compile (see this test's own opening comment for why), but
    // `(reification_modifier)` — the node grammar.js wraps it in — does, and
    // covers the same token.
    assert!(has_scope_over("reified", Scope::Keyword));

    // PLAN.md Track 2's "richer modifier-keyword coverage"
    // candidate turned out to already be complete: every modifier
    // grammar.js actually defines (`suspend`, `inline`, `tailrec`,
    // `crossinline`, `noinline`, `vararg`, `lateinit`, `expect`, `actual`,
    // ...) was already in this file's own keyword list before this pass —
    // verified by diffing grammar.js's modifier rules against it directly,
    // not assumed from the plan's (stale) framing. `suspend` here is
    // regression coverage for that finding, not a new addition.
    assert!(has_scope_over("suspend", Scope::Keyword));

    // `it` (the implicit lambda parameter) and `field` (a custom
    // accessor's own backing-field reference) reuse Scope::Keyword, same
    // treatment as `this`/`super`/`true`/`false`/`null` above.
    // `has_scope_over`'s own substring search would false-match "it" inside
    // "initial" earlier in this fixture, so this locates the implicit
    // lambda parameter's own 2-char span directly via its surrounding
    // spaces instead of reusing that helper.
    let it_start = VALID_KOTLIN.find(" it ").unwrap() + 1;
    let it_end = it_start + "it".len();
    assert!(
        spans
            .iter()
            .any(|(range, s)| *s == Scope::Keyword && range.start <= it_start && range.end >= it_end)
    );
    assert!(has_scope_over("field", Scope::Keyword));
}

#[test]
fn kotlin_kdoc_is_a_doc_comment_and_a_plain_block_comment_is_not() {
    let source = "/** Greets. */\nfun a() {}\n/* plain */\nfun b() {}\n";
    let mut parser = parser(Language::Kotlin);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, Language::Kotlin);
    let scopes_over = |needle: &str| {
        let start = source.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .filter(|(range, _)| range.start <= start && range.end >= end)
            .map(|(_, scope)| *scope)
            .collect::<Vec<_>>()
    };

    assert!(scopes_over("/** Greets. */").contains(&Scope::DocComment));
    assert!(scopes_over("/* plain */").contains(&Scope::Comment));
    assert!(!scopes_over("/* plain */").contains(&Scope::DocComment));
}

#[test]
fn kotlin_parameters_operators_and_labels_have_their_own_scopes() {
    let source = "class C(val size: Int)\nfun f(count: Int) {\n    var x = count + 1\n    x += 2\n    loop@ for (i in 0..x) { if (!true) break@loop }\n}\n";
    let mut parser = parser(Language::Kotlin);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, Language::Kotlin);
    let scopes_at = |needle: &str, nth: usize| {
        let start = source.match_indices(needle).nth(nth).unwrap().0;
        let end = start + needle.len();
        spans
            .iter()
            .filter(|(range, _)| range.start <= start && range.end >= end)
            .map(|(_, scope)| *scope)
            .collect::<Vec<_>>()
    };

    assert!(scopes_at("count", 0).contains(&Scope::Parameter), "a function parameter");
    assert!(scopes_at("size", 0).contains(&Scope::Parameter), "a class parameter");
    assert!(!scopes_at("Int", 0).contains(&Scope::Parameter), "a parameter's type is not the parameter");
    assert!(!scopes_at("count", 1).contains(&Scope::Parameter), "a use of it is not a declaration");
    assert!(scopes_at("+", 0).contains(&Scope::Operator), "a binary operator");
    assert!(scopes_at("+=", 0).contains(&Scope::Operator), "an assignment operator");
    assert!(scopes_at("!", 0).contains(&Scope::Operator), "a unary operator");
    assert!(scopes_at("loop@", 0).contains(&Scope::Label), "a label");
}

#[test]
fn kotlin_member_properties_are_properties_and_locals_are_not() {
    let source = "class C {\n    val name: String = \"a\"\n    fun f() {\n        val local = 1\n    }\n}\n";
    let mut parser = parser(Language::Kotlin);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, Language::Kotlin);
    let has_property = |needle: &str| {
        let start = source.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .any(|(range, scope)| *scope == Scope::Property && range.start <= start && range.end >= end)
    };

    assert!(has_property("name"));
    assert!(!has_property("local"));
}

#[test]
fn valid_properties_has_no_syntax_errors() {
    let mut parser = parser(Language::Properties);
    let tree = parser.parse(VALID_PROPERTIES);
    assert_eq!(syntax_errors(tree), vec![]);
}

#[test]
fn properties_highlight_query_covers_key_value_and_comment() {
    let mut parser = parser(Language::Properties);
    let tree = parser.parse(VALID_PROPERTIES);
    let spans = highlight_spans(tree, VALID_PROPERTIES, Language::Properties);

    let has_scope_over = |needle: &str, scope: Scope| {
        let start = VALID_PROPERTIES.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .any(|(range, s)| *s == scope && range.start <= start && range.end >= end)
    };

    // The key is the most prominent token in a `.properties` file — this is
    // exactly the case `Scope::Property` was added for (see highlight.rs).
    assert!(has_scope_over("greeting.message", Scope::Property));
    assert!(has_scope_over("Hello, world!", Scope::String));
    assert!(has_scope_over("# A friendly greeting", Scope::Comment));
}

#[test]
fn valid_yaml_has_no_syntax_errors() {
    let mut parser = parser(Language::Yaml);
    let tree = parser.parse(VALID_YAML);
    assert_eq!(syntax_errors(tree), vec![]);
}

#[test]
fn yaml_highlight_query_covers_mapping_key_string_and_comment() {
    let mut parser = parser(Language::Yaml);
    let tree = parser.parse(VALID_YAML);
    let spans = highlight_spans(tree, VALID_YAML, Language::Yaml);

    let has_scope_over = |needle: &str, scope: Scope| {
        let start = VALID_YAML.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .any(|(range, s)| *s == scope && range.start <= start && range.end >= end)
    };

    // Mapping keys ("greeting", "message") are the most prominent token in
    // a YAML file — same `Scope::Property` case as `.properties` keys.
    assert!(has_scope_over("greeting", Scope::Property));
    assert!(has_scope_over("message", Scope::Property));
    assert!(has_scope_over("\"Hello, world!\"", Scope::String));
    assert!(has_scope_over("# A friendly note", Scope::Comment));

    // Regression guard: the bundled query also matches every plain-scalar
    // key generically as `@string` (the same rule that colors *values*),
    // in addition to the more specific `@property` capture that applies
    // only to keys. Both captures cover the identical byte range, so
    // `highlight_spans` must resolve that down to exactly one scope —
    // `Property`, since the more specific pattern is declared later in the
    // query file — not silently return (and let a caller mis-paint) both.
    assert!(
        !has_scope_over("greeting", Scope::String),
        "a mapping key must not carry both Property and String for the same range"
    );
    let key_start = VALID_YAML.find("greeting").unwrap();
    let key_end = key_start + "greeting".len();
    let spans_over_key: Vec<_> = spans
        .iter()
        .filter(|(range, _)| range.start == key_start && range.end == key_end)
        .collect();
    assert_eq!(
        spans_over_key.len(),
        1,
        "expected exactly one span for the key's exact range, got {spans_over_key:?}"
    );
}

#[test]
fn valid_xml_has_no_syntax_errors() {
    let mut parser = parser(Language::Xml);
    let tree = parser.parse(VALID_XML);
    assert_eq!(syntax_errors(tree), vec![]);
}

#[test]
fn valid_dockerfile_has_no_syntax_errors() {
    let mut parser = parser(Language::Dockerfile);
    let tree = parser.parse(VALID_DOCKERFILE);
    assert_eq!(syntax_errors(tree), vec![]);
}

#[test]
fn dockerfile_highlight_query_covers_instructions_strings_and_comments() {
    let mut parser = parser(Language::Dockerfile);
    let tree = parser.parse(VALID_DOCKERFILE);
    let spans = highlight_spans(tree, VALID_DOCKERFILE, Language::Dockerfile);

    let has_scope_over = |needle: &str, scope: Scope| {
        let start = VALID_DOCKERFILE.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .any(|(range, s)| *s == scope && range.start <= start && range.end >= end)
    };

    assert!(has_scope_over("FROM", Scope::Keyword));
    assert!(has_scope_over("ENTRYPOINT", Scope::Keyword));
    assert!(has_scope_over("# A friendly comment", Scope::Comment));
    assert!(has_scope_over("\"java\"", Scope::String));

    // `ARG`/`ENV` keys are this format's closest equivalent to a YAML/
    // properties mapping key — same `Scope::Property` treatment.
    assert!(has_scope_over("APP_VERSION", Scope::Property));
    assert!(has_scope_over("APP_HOME", Scope::Property));
}

#[test]
fn xml_highlight_query_covers_tag_names_and_comment() {
    let mut parser = parser(Language::Xml);
    let tree = parser.parse(VALID_XML);
    let spans = highlight_spans(tree, VALID_XML, Language::Xml);

    let has_scope_over = |needle: &str, scope: Scope| {
        let start = VALID_XML.find(needle).unwrap();
        let end = start + needle.len();
        spans
            .iter()
            .any(|(range, s)| *s == scope && range.start <= start && range.end >= end)
    };

    // Element names are the most prominent token in an XML file — tag
    // captures map onto their own `Scope::Tag`, visually distinct from
    // YAML/properties keys' `Scope::Property` (see TECHNICAL_DEBT.md's
    // now-resolved entry on this conflation).
    assert!(has_scope_over("greeting", Scope::Tag));
    assert!(has_scope_over("message", Scope::Tag));
    assert!(
        !has_scope_over("greeting", Scope::Property),
        "an XML tag name must not carry Scope::Property"
    );
    assert!(has_scope_over("A friendly note", Scope::Comment));
}

/// The editor highlights only what it's about to paint (`widget::
/// highlight_window`), so a restricted query must return exactly the
/// captures inside its own window — no more (paying for off-screen text)
/// and no fewer (leaving visible text uncolored).
#[test]
fn highlight_spans_in_returns_only_captures_inside_the_requested_range() {
    let source = "class A {\n    // first\n}\nclass B {\n    // second\n}\n";
    let mut parser = parser(Language::Java);
    let tree = parser.parse(source);

    let second_class_start = source.find("class B").unwrap();
    let windowed = highlight_spans_in(tree, source, Language::Java, second_class_start..source.len(), false);

    assert!(
        windowed.iter().all(|(range, _)| range.end > second_class_start),
        "a windowed query must not return captures before its own range"
    );
    let comment_in_window = windowed
        .iter()
        .any(|(range, scope)| *scope == Scope::Comment && source[range.clone()].contains("second"));
    assert!(comment_in_window, "captures inside the window must still be returned");

    // The unrestricted query is the union: everything the window found is
    // also found by a whole-document run.
    let full = highlight_spans(tree, source, Language::Java);
    for span in &windowed {
        assert!(
            full.contains(span),
            "windowed span {span:?} must agree with the full-document query"
        );
    }
}

fn scopes_over(spans: &[(std::ops::Range<usize>, Scope)], source: &str, needle: &str) -> Vec<Scope> {
    let start = source.find(needle).unwrap();
    let end = start + needle.len();
    spans
        .iter()
        .filter(|(range, _)| range.start <= start && range.end >= end)
        .map(|(_, scope)| *scope)
        .collect()
}

const SVELTE_COMPONENT: &str = "<script lang=\"ts\">\n  let count: number = 0;\n</script>\n\n<button class=\"big\" on:click={() => count++}>{count}</button>\n\n<style>\n  button { color: red; }\n</style>\n";

#[test]
fn a_svelte_scripts_typescript_and_styles_css_are_highlighted_as_such() {
    let svelte = Language::new("svelte");
    let mut parser = parser(svelte);
    let tree = parser.parse(SVELTE_COMPONENT);
    let spans = highlight_spans(tree, SVELTE_COMPONENT, svelte);

    // TypeScript inside `<script lang="ts">`: the type annotation is a type.
    assert!(scopes_over(&spans, SVELTE_COMPONENT, "number").contains(&Scope::Type), "{spans:?}");
    // CSS inside `<style>`.
    assert!(scopes_over(&spans, SVELTE_COMPONENT, "color").contains(&Scope::Property), "{spans:?}");
    // The component's own markup is still the host language's.
    assert!(scopes_over(&spans, SVELTE_COMPONENT, "button").contains(&Scope::Tag), "{spans:?}");
}

#[test]
fn a_svelte_style_with_lang_scss_is_highlighted_as_scss() {
    let source = "<p>hi</p>\n\n<style lang=\"scss\">\n  $accent: red;\n  p {\n    @include card;\n    color: $accent;\n  }\n</style>\n";
    let svelte = Language::new("svelte");
    let mut parser = parser(svelte);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, svelte);

    // `@include` is SCSS's own keyword, which CSS's grammar does not know.
    assert!(scopes_over(&spans, source, "@include").contains(&Scope::Keyword), "{spans:?}");
    assert!(scopes_over(&spans, source, "color").contains(&Scope::Property), "{spans:?}");
}

#[test]
fn an_scss_file_highlights_its_mixins_and_nested_rules() {
    let source = "@mixin card($pad) {\n  padding: $pad;\n}\n\n.card {\n  @include card(4px);\n  &:hover {\n    color: blue;\n  }\n}\n";
    let scss = Language::new("scss");
    let mut parser = parser(scss);
    let tree = parser.parse(source);
    assert!(syntax::syntax_errors(tree).is_empty(), "nesting and mixins are valid SCSS");
    let spans = highlight_spans(tree, source, scss);

    assert!(scopes_over(&spans, source, "@mixin").contains(&Scope::Keyword), "{spans:?}");
    assert!(scopes_over(&spans, source, "padding").contains(&Scope::Property), "{spans:?}");
    assert!(scopes_over(&spans, source, "color").contains(&Scope::Property), "{spans:?}");
}

#[test]
fn a_script_without_a_lang_attribute_is_javascript_and_a_svelte_expression_too() {
    let source = "<script>\n  const total = 1;\n</script>\n\n<p>{items.map((item) => item.name)}</p>\n";
    let svelte = Language::new("svelte");
    let mut parser = parser(svelte);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, svelte);

    assert!(scopes_over(&spans, source, "const").contains(&Scope::Keyword), "{spans:?}");
    assert!(scopes_over(&spans, source, "map").contains(&Scope::Function) || scopes_over(&spans, source, "map").contains(&Scope::Property), "{spans:?}");
}

#[test]
fn an_html_pages_script_and_style_are_highlighted() {
    let source = "<html>\n<style>\n  p { color: red; }\n</style>\n<script>\n  function greet() { return \"hi\"; }\n</script>\n</html>\n";
    let html = Language::new("html");
    let mut parser = parser(html);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, html);

    assert!(scopes_over(&spans, source, "color").contains(&Scope::Property), "{spans:?}");
    assert!(scopes_over(&spans, source, "function").contains(&Scope::Keyword), "{spans:?}");
    assert!(scopes_over(&spans, source, "\"hi\"").contains(&Scope::String), "{spans:?}");
}

#[test]
fn only_embedded_text_in_the_requested_window_is_highlighted() {
    let svelte = Language::new("svelte");
    let mut parser = parser(svelte);
    let tree = parser.parse(SVELTE_COMPONENT);
    let style_start = SVELTE_COMPONENT.find("<style>").unwrap();
    let spans = highlight_spans_in(tree, SVELTE_COMPONENT, svelte, style_start..SVELTE_COMPONENT.len(), false);

    assert!(scopes_over(&spans, SVELTE_COMPONENT, "color").contains(&Scope::Property));
    assert!(spans.iter().all(|(range, _)| range.end > style_start), "a span from before the window: {spans:?}");
}

const SVELTE_WITH_FUNCTION: &str = "<script lang=\"ts\">\n  function bump(step: number) {\n    count += step;\n    log(count);\n  }\n</script>\n\n<p>{count}</p>\n";

#[test]
fn a_function_body_inside_a_svelte_script_folds() {
    let svelte = Language::new("svelte");
    let mut parser = parser(svelte);
    let tree = parser.parse(SVELTE_WITH_FUNCTION);
    let folds = syntax::foldable_ranges(tree, SVELTE_WITH_FUNCTION, svelte);

    // Line 1 is `function bump(...) {`; its body (lines 2-4) hides under it.
    let fold = folds.iter().find(|fold| fold.marker_line == 1).unwrap_or_else(|| panic!("{folds:?}"));
    let hidden = &SVELTE_WITH_FUNCTION[fold.start_byte..fold.end_byte];
    assert!(hidden.contains("count += step;") && hidden.contains("log(count);"), "{hidden:?}");
    // Of its line alone, it is as long.
    let start = SVELTE_WITH_FUNCTION.find("  function").unwrap();
    let of_line = syntax::foldable_ranges_in(tree, SVELTE_WITH_FUNCTION, svelte, 1..2, start..start + 1);
    assert_eq!(of_line, std::slice::from_ref(fold));
}

#[test]
fn a_bracket_inside_a_svelte_script_matches_its_partner() {
    let svelte = Language::new("svelte");
    let mut parser = parser(svelte);
    let tree = parser.parse(SVELTE_WITH_FUNCTION);
    let open = SVELTE_WITH_FUNCTION.find("(step").unwrap();
    let close = SVELTE_WITH_FUNCTION.find(") {").unwrap();

    let (a, b) = syntax::bracket_match(tree, SVELTE_WITH_FUNCTION, svelte, open + 1).expect("a pair");
    assert_eq!((a, b), (open..open + 1, close..close + 1));
}

#[test]
fn a_svelte_scripts_function_pins_as_a_sticky_header() {
    let svelte = Language::new("svelte");
    let mut parser = parser(svelte);
    let tree = parser.parse(SVELTE_WITH_FUNCTION);
    let inside = SVELTE_WITH_FUNCTION.find("log(").unwrap();

    let starts = syntax::enclosing_scope_starts_in(tree, SVELTE_WITH_FUNCTION, inside, svelte);
    assert_eq!(starts, vec![SVELTE_WITH_FUNCTION.find("function bump").unwrap()]);
}

#[test]
fn css_in_a_styled_components_template_is_highlighted() {
    let source = "const Button = styled.button`\n  color: red;\n`;\nconst a = css`margin: 0;`;\nconst Wrapped = styled(Button)`padding: 1px;`;\n";
    for id in ["javascript", "typescript"] {
        let language = Language::new(id);
        let mut parser = parser(language);
        let tree = parser.parse(source);
        let spans = highlight_spans(tree, source, language);

        for needle in ["color", "margin", "padding"] {
            assert!(scopes_over(&spans, source, needle).contains(&Scope::Property), "{id} {needle}: {spans:?}");
        }
    }
}

#[test]
fn css_in_a_jsx_style_element_and_html_in_an_html_template_are_highlighted() {
    let source = "const a = <style>{`p { color: red; }`}</style>;\nconst b = html`<section>hi</section>`;\n";
    let language = Language::new("typescriptreact");
    let mut parser = parser(language);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, language);

    assert!(scopes_over(&spans, source, "color").contains(&Scope::Property), "{spans:?}");
    assert!(scopes_over(&spans, source, "section").contains(&Scope::Tag), "{spans:?}");
}

#[test]
fn an_ordinary_template_literal_is_not_embedded() {
    let source = "const a = `color: red`;\nconst b = tag`color: red`;\n";
    let language = Language::new("typescript");
    let mut parser = parser(language);
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, language);

    assert!(!scopes_over(&spans, source, "color").contains(&Scope::Property), "{spans:?}");
}

/// The scope over exactly `needle`'s first occurrence; `None` if no span
/// covers exactly that range.
fn exact_scopes(spans: &[(std::ops::Range<usize>, Scope)], source: &str, needle: &str) -> Vec<Scope> {
    let start = source.find(needle).unwrap();
    let end = start + needle.len();
    spans.iter().filter(|(r, _)| r.start == start && r.end == end).map(|(_, s)| *s).collect()
}

#[test]
fn json_keys_are_properties_and_values_keep_their_own_colors() {
    let source = "{\n  \"name\": \"fox\",\n  \"port\": 8080,\n  \"debug\": true,\n  \"extra\": null\n}\n";
    let language = Language::new("json");
    let mut parser = parser(language);
    let tree = parser.parse(source);
    assert_eq!(syntax_errors(tree), vec![]);
    let spans = highlight_spans(tree, source, language);

    assert_eq!(exact_scopes(&spans, source, "\"name\""), vec![Scope::Property], "a key is only a property");
    assert_eq!(exact_scopes(&spans, source, "\"fox\""), vec![Scope::String]);
    assert_eq!(exact_scopes(&spans, source, "8080"), vec![Scope::Constant]);
    assert_eq!(exact_scopes(&spans, source, "true"), vec![Scope::Constant]);
    assert_eq!(exact_scopes(&spans, source, "null"), vec![Scope::Constant]);
}

#[test]
fn jsonc_parses_and_highlights_comments() {
    let source = "{\n  // editor settings\n  \"tabSize\": 4\n}\n";
    let language = Language::new("jsonc");
    let mut parser = parser(language);
    let tree = parser.parse(source);
    assert_eq!(syntax_errors(tree), vec![]);
    let spans = highlight_spans(tree, source, language);
    assert_eq!(exact_scopes(&spans, source, "// editor settings"), vec![Scope::Comment]);
    assert_eq!(exact_scopes(&spans, source, "\"tabSize\""), vec![Scope::Property]);
}

#[test]
fn toml_tables_are_types_keys_are_properties_and_values_keep_their_colors() {
    let source = "# build\n[package]\nname = \"fox\"\nedition = 2024\n\n[profile.dev]\nopt-level = 2\nlto = false\n";
    let language = Language::new("toml");
    let mut parser = parser(language);
    let tree = parser.parse(source);
    assert_eq!(syntax_errors(tree), vec![]);
    let spans = highlight_spans(tree, source, language);

    assert_eq!(exact_scopes(&spans, source, "# build"), vec![Scope::Comment]);
    assert_eq!(exact_scopes(&spans, source, "package"), vec![Scope::Type]);
    assert_eq!(exact_scopes(&spans, source, "profile"), vec![Scope::Type]);
    assert_eq!(exact_scopes(&spans, source, "name"), vec![Scope::Property]);
    assert_eq!(exact_scopes(&spans, source, "opt-level"), vec![Scope::Property]);
    assert_eq!(exact_scopes(&spans, source, "\"fox\""), vec![Scope::String]);
    assert_eq!(exact_scopes(&spans, source, "2024"), vec![Scope::Constant]);
    assert_eq!(exact_scopes(&spans, source, "false"), vec![Scope::Constant]);
}

const LUA_MODULE: &str = "---@param name string\nlocal function greet(name)\n  -- say hi\n  print(\"hi \" .. name)\n  return MAX_GREETINGS\nend\n";

/// The scopes on exactly `needle`'s range: one node can match several
/// patterns, and only the last one should survive.
fn scopes_exactly(spans: &[(std::ops::Range<usize>, Scope)], source: &str, needle: &str) -> Vec<Scope> {
    let start = source.find(needle).unwrap();
    let range = start..start + needle.len();
    spans.iter().filter(|(r, _)| *r == range).map(|(_, scope)| *scope).collect()
}

#[test]
fn lua_highlight_query_covers_keywords_strings_comments_and_names() {
    let lua = Language::new("lua");
    let mut parser = parser(lua);
    let tree = parser.parse(LUA_MODULE);
    assert!(syntax_errors(tree).is_empty());
    let spans = highlight_spans(tree, LUA_MODULE, lua);

    assert_eq!(scopes_exactly(&spans, LUA_MODULE, "local"), [Scope::Keyword], "{spans:?}");
    assert_eq!(scopes_exactly(&spans, LUA_MODULE, "greet"), [Scope::Function], "{spans:?}");
    assert_eq!(scopes_exactly(&spans, LUA_MODULE, "print"), [Scope::Function], "{spans:?}");
    assert_eq!(scopes_exactly(&spans, LUA_MODULE, "\"hi \""), [Scope::String], "{spans:?}");
    assert_eq!(scopes_exactly(&spans, LUA_MODULE, "-- say hi"), [Scope::Comment], "{spans:?}");
    assert_eq!(scopes_exactly(&spans, LUA_MODULE, "---@param name string"), [Scope::DocComment], "{spans:?}");
    assert_eq!(scopes_exactly(&spans, LUA_MODULE, "MAX_GREETINGS"), [Scope::Constant], "{spans:?}");
    assert_eq!(scopes_exactly(&spans, LUA_MODULE, ".."), [Scope::Operator], "{spans:?}");
}

#[test]
fn env_file_names_values_comments_and_export_have_their_scopes() {
    let source = "# database\nDB_HOST=localhost\nexport API_KEY=\"abc 123\"\nPORT=5432 # inline\nURL=${DB_HOST}:5432\n";
    let language = Language::new("shellscript");
    let mut parser = parser(language);
    let tree = parser.parse(source);
    assert_eq!(syntax_errors(tree), vec![]);
    let spans = highlight_spans(tree, source, language);

    assert_eq!(scopes_exactly(&spans, source, "# database"), vec![Scope::Comment]);
    assert_eq!(scopes_exactly(&spans, source, "# inline"), vec![Scope::Comment]);
    assert_eq!(scopes_exactly(&spans, source, "DB_HOST"), vec![Scope::Property]);
    assert_eq!(scopes_exactly(&spans, source, "API_KEY"), vec![Scope::Property]);
    assert_eq!(scopes_exactly(&spans, source, "localhost"), vec![Scope::String]);
    assert_eq!(scopes_exactly(&spans, source, "\"abc 123\""), vec![Scope::String]);
    assert_eq!(scopes_exactly(&spans, source, "export"), vec![Scope::Keyword]);
    assert_eq!(scopes_exactly(&spans, source, "${DB_HOST}"), vec![Scope::Constant]);
    // The literal parts of a value built around an expansion.
    assert_eq!(scopes_exactly(&spans, source, ":5432"), vec![Scope::String]);
}

#[test]
fn shell_script_commands_keywords_and_flags_have_their_scopes() {
    let source = "#!/bin/sh\ndeploy() {\n  if [ -f out ]; then\n    rm -rf \"$DIR\"\n  fi\n}\n";
    let language = Language::new("shellscript");
    let mut parser = parser(language);
    let tree = parser.parse(source);
    assert_eq!(syntax_errors(tree), vec![]);
    let spans = highlight_spans(tree, source, language);

    assert_eq!(scopes_exactly(&spans, source, "deploy"), vec![Scope::Function]);
    assert_eq!(scopes_exactly(&spans, source, "rm"), vec![Scope::Function]);
    assert_eq!(scopes_exactly(&spans, source, "-rf"), vec![Scope::Constant]);
    assert_eq!(scopes_exactly(&spans, source, "if"), vec![Scope::Keyword]);
    assert_eq!(scopes_exactly(&spans, source, "fi"), vec![Scope::Keyword]);
}

#[test]
fn a_less_file_highlights_its_variables_and_mixins() {
    let source = "// colors\n@accent: #f00;\n.card(@size: 4px) { padding: @size; }\n.a {\n  color: @accent;\n  .card(8px);\n  &:hover { width: ~\"calc(1px + 2px)\"; }\n}\n";
    let less = Language::new("less");
    let mut parser = parser(less);
    let tree = parser.parse(source);
    assert!(syntax::errors_to_mark(tree, source, less).is_empty(), "its grammar does not know all of it");
    let spans = highlight_spans(tree, source, less);
    assert_eq!(scopes_over(&spans, source, "// colors"), [Scope::Comment]);
    assert!(scopes_over(&spans, source, "padding").contains(&Scope::Property), "{spans:?}");
}

#[test]
fn a_comment_names_the_language_of_a_template() {
    let source = "const a = /* css */ `color: red;`;\nconst b = /* js */ `const c = 1;`;\nconst d = /* note */ `const e = 1;`;\n";
    let mut parser = parser(Language::new("javascript"));
    let tree = parser.parse(source);
    let spans = highlight_spans(tree, source, Language::new("javascript"));
    let scope = |text: &str, from: &str| {
        let start = source.find(from).unwrap() + from.len();
        let at = start + source[start..].find(text).unwrap();
        spans.iter().find(|(range, _)| *range == (at..at + text.len())).map(|(_, scope)| *scope)
    };
    assert_eq!(scope("color", "css */ "), Some(Scope::Property));
    assert_eq!(scope("const", "js */ "), Some(Scope::Keyword));
    assert_eq!(scope("const", "note */ "), None);
}

/// What each part of `source` is painted as; the parts without a scope are left out.
fn painted<'a>(source: &'a str, language: &'static str) -> Vec<(&'a str, Scope)> {
    let language = Language::new(language);
    let mut parser = parser(language);
    let spans = painted_spans(highlight_spans(parser.parse(source), source, language));
    spans.into_iter().map(|(range, scope)| (&source[range], scope)).collect()
}

#[test]
fn what_a_string_holds_is_not_painted_as_the_string() {
    let has = |painted: &[(&str, Scope)], text: &str, scope: Scope| painted.iter().any(|(part, found)| part.contains(text) && *found == scope);

    let styled = painted("const a = /* css */ `\n  .row { color: red; }\n`;\n", "typescript");
    assert!(has(&styled, "color", Scope::Property), "{styled:?}");
    assert!(!has(&styled, "{", Scope::String), "{styled:?}");
    assert_eq!(styled.iter().filter(|(part, _)| *part == "`").count(), 2, "{styled:?}");

    for (source, language) in [
        ("const a = `one ${order.name} two ${price}`;\n", "typescript"),
        ("val a = \"one ${order.name} two $price\"\n", "kotlin"),
        ("a = f\"one {order.name} two {price}\"\n", "python"),
    ] {
        let painted = painted(source, language);
        assert!(has(&painted, "one", Scope::String) && has(&painted, " two ", Scope::String), "{painted:?}");
        assert!(!has(&painted, "order", Scope::String) && !has(&painted, "price", Scope::String), "{painted:?}");
    }
}

#[test]
fn markdown_is_colored_inside_its_paragraphs_and_its_fences() {
    let source = "---\ntitle: x\n---\n\n# A heading\n\nSome **bold** and `code` and [a link](to.md).\n\n```java\nclass A {}\n```\n\n```js\nconst a = 1;\n```\n\n```nothing\nclass B {}\n```\n\n- one\n";
    let markdown = Language::new("markdown");
    let mut parser = parser(markdown);
    let tree = parser.parse(source);
    assert!(syntax::syntax_errors(tree).is_empty());
    let spans = highlight_spans(tree, source, markdown);
    let has = |text: &str, scope: Scope| assert!(scopes_over(&spans, source, text).contains(&scope), "{text} in {spans:?}");
    has("title", Scope::Property);
    has("**bold**", Scope::Type);
    has("`code`", Scope::String);
    has("a link", Scope::Function);
    has("to.md", Scope::String);
    has("class", Scope::Keyword);
    has("const", Scope::Keyword);
    has("class B {}\n", Scope::String);
    assert!(spans.iter().any(|(range, scope)| source[range.clone()].starts_with("# A heading") && *scope == Scope::Keyword), "{spans:?}");
}

/// The punctuation of `source`, as text.
fn punctuation(source: &str, language: Language, range: std::ops::Range<usize>) -> Vec<&str> {
    let mut parser = parser(language);
    let spans = highlight_spans_in(parser.parse(source), source, language, range, true);
    spans.into_iter().filter(|(_, scope)| *scope == Scope::Punctuation).map(|(range, _)| &source[range]).collect()
}

#[test]
fn punctuation_is_told_in_any_language_only_when_asked_for() {
    let java = "class A { List<String> b(int a) { return c.d(a < 1, \";\"); } }";
    assert_eq!(
        punctuation(java, Language::Java, 0..java.len()),
        ["{", "<", ">", "(", ")", "{", ".", "(", ",", ")", ";", "}", "}"],
        "neither a comparison nor what a string holds"
    );
    let kotlin = "fun a(b: Int) = b.c";
    assert_eq!(punctuation(kotlin, Language::Kotlin, 0..kotlin.len()), ["(", ":", ")", "."]);
    let mut parser = parser(Language::Java);
    let without = highlight_spans(parser.parse(java), java, Language::Java);
    assert!(without.iter().all(|(_, scope)| *scope != Scope::Punctuation));
}

#[test]
fn punctuation_is_told_only_inside_the_range_and_in_embedded_code() {
    let java = "class A { void b() { } void c() { } }";
    let second = java.find("void c").unwrap();
    assert_eq!(punctuation(java, Language::Java, second..java.len()), ["(", ")", "{", "}", "}"]);

    let html = "<style>a { b: c; }</style>";
    let found = punctuation(html, Language::new("html"), 0..html.len());
    assert!(found.contains(&";") && found.contains(&"{"), "{found:?}");
}
