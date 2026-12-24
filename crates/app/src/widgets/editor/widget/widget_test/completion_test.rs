//! Dot-completion tests: candidate resolution (`dot_completion_candidates`,
//! answered by the extension that models each language) called directly, plus (below) real multi-frame trigger tests via
//! `typing_session` that catch bugs in *when* `show` decides to call that
//! resolution, which direct calls can't.

use super::super::*;
use super::common_test::*;
use fg_core::Language;

fn tree_of(source: &str) -> Tree {
    // A parser needs the shipped grammars installed (Track 24
    // Phase 3); this test builds one by hand rather than through a
    // fixture that would have installed them already.
    test_support::install_grammars();
    let mut parser = IncrementalParser::new(Language::Java).expect("an installed grammar must load");
    parser.parse(source).clone()
}

fn labels(items: &[CompletionItem]) -> Vec<String> {
    let mut out: Vec<String> = items.iter().map(|i| i.label.clone()).collect();
    out.sort_unstable();
    out
}

/// Without a library: what the project's own files tell.
fn dot_completion_candidates(
    language: Language,
    tree: &Tree,
    source: &str,
    cursor_byte: usize,
    receiver: &str,
    project: Option<&fg_core::Project>,
) -> Option<Vec<CompletionItem>> {
    super::super::dot_completion_candidates(language, tree, source, cursor_byte, receiver, known(project, None))
}

/// Without what the project's files declare outside of any type.
fn known<'a>(project: Option<&'a fg_core::Project>, library: Option<&'a dyn fg_extension::TypeLibrary>) -> KnownTypes<'a> {
    static NONE: std::sync::LazyLock<FreeMembers> = std::sync::LazyLock::new(FreeMembers::default);
    KnownTypes { project, library, free_members: &NONE, path: Path::new("") }
}

#[test]
fn this_dot_offers_every_member_of_the_enclosing_class_unfiltered() {
    let source = "class Foo {\n    private int x;\n    private static final int MAX = 1;\n    private void helper() {\n    }\n    public void run() {\n    }\n}\n";
    let tree = tree_of(source);
    let cursor = source.find("helper").unwrap();

    let items = dot_completion_candidates(Language::Java, &tree, source, cursor, "this", None)
        .expect("this. should resolve inside its own class");

    assert_eq!(labels(&items), vec!["MAX", "helper", "run", "x"]);
}

#[test]
fn super_dot_offers_the_superclasss_members_from_the_project_tree() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.java"),
        "public class Base {\n    protected int baseField;\n    private int secret;\n    public void run() {\n    }\n}\n",
    )
    .unwrap();
    let foo_source = "public class Foo extends Base {\n    public void go() {\n    }\n}\n";
    let tree = tree_of(foo_source);
    let cursor = foo_source.find("go").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let items = dot_completion_candidates(Language::Java, &tree, foo_source, cursor, "super", Some(&project))
        .expect("super. should find Base.java in the project tree");

    assert_eq!(labels(&items), vec!["baseField", "run"]);
}

#[test]
fn super_dot_reports_none_when_the_superclass_has_no_project_file() {
    let dir = tempfile::tempdir().unwrap();
    let foo_source = "public class Foo extends SomeJdkThing {\n    public void go() {\n    }\n}\n";
    let tree = tree_of(foo_source);
    let cursor = foo_source.find("go").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    assert!(dot_completion_candidates(Language::Java, &tree, foo_source, cursor, "super", Some(&project)).is_none());
}

#[test]
fn a_local_variable_typed_as_another_project_class_offers_that_classs_public_members() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Bar.java"),
        "public class Bar {\n    public void baz() {\n    }\n    private void secret() {\n    }\n}\n",
    )
    .unwrap();
    let foo_source = "class Foo {\n    void run() {\n        Bar b = new Bar();\n        int x = 0;\n    }\n}\n";
    let tree = tree_of(foo_source);
    let cursor = foo_source.find("int x").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let items = dot_completion_candidates(Language::Java, &tree, foo_source, cursor, "b", Some(&project))
        .expect("a local typed as an in-project class should resolve");

    // `secret` is private on `Bar` — an external receiver gets
    // `MemberView::Outside`'s visibility filtering, unlike `this.`/
    // `super.`'s unfiltered `Inside` listing.
    assert_eq!(labels(&items), vec!["baz"]);
}

#[test]
fn an_external_receivers_supertype_is_included() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Baz.java"),
        "public class Baz {\n    public void inherited() {\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("Bar.java"),
        "public class Bar extends Baz {\n    public void baz() {\n    }\n}\n",
    )
    .unwrap();
    let foo_source = "class Foo {\n    void run() {\n        Bar b = new Bar();\n        int x = 0;\n    }\n}\n";
    let tree = tree_of(foo_source);
    let cursor = foo_source.find("int x").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let items = dot_completion_candidates(Language::Java, &tree, foo_source, cursor, "b", Some(&project))
        .expect("a local typed as an in-project class should resolve");

    assert_eq!(labels(&items), vec!["baz", "inherited"]);
}

#[test]
fn a_jdk_typed_local_produces_no_candidates() {
    let foo_source = "class Foo {\n    void run() {\n        String s = \"hi\";\n        int x = 0;\n    }\n}\n";
    let tree = tree_of(foo_source);
    let cursor = foo_source.find("int x").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    assert!(dot_completion_candidates(Language::Java, &tree, foo_source, cursor, "s", Some(&project)).is_none());
}

#[test]
fn an_undeclared_receiver_produces_no_candidates() {
    let foo_source = "class Foo {\n    void run() {\n        int x = 0;\n    }\n}\n";
    let tree = tree_of(foo_source);
    let cursor = foo_source.find("int x").unwrap();

    assert!(dot_completion_candidates(Language::Java, &tree, foo_source, cursor, "neverDeclared", None).is_none());
}

#[test]
fn this_dot_reports_none_outside_any_class() {
    let source = "// just a comment\n";
    let tree = tree_of(source);
    assert!(dot_completion_candidates(Language::Java, &tree, source, 0, "this", None).is_none());
}

#[test]
fn java_resolves_through_the_extension_that_models_it() {
    let source = "class Foo {\n    private void helper() {\n    }\n    void run() {\n        int x = 0;\n    }\n}\n";
    let tree = tree_of(source);
    let cursor = source.find("int x").unwrap();

    let items = dot_completion_candidates(Language::Java, &tree, source, cursor, "this", None)
        .expect("the shipped extension models Java");
    assert_eq!(labels(&items), vec!["helper", "run"]);
}

fn kotlin_tree_of(source: &str) -> Tree {
    // A parser needs the shipped grammars installed (Track 24
    // Phase 3); this test builds one by hand rather than through a
    // fixture that would have installed them already.
    test_support::install_grammars();
    let mut parser = IncrementalParser::new(Language::Kotlin).expect("an installed grammar must load");
    parser.parse(source).clone()
}

#[test]
fn kotlin_this_dot_offers_every_member_of_the_enclosing_class_unfiltered() {
    let source = "class Foo {\n    val x: Int = 0\n    private fun helper() {\n    }\n    fun run() {\n    }\n}\n";
    let tree = kotlin_tree_of(source);
    let cursor = source.find("helper").unwrap();

    let items = dot_completion_candidates(Language::Kotlin, &tree, source, cursor, "this", None)
        .expect("this. should resolve inside its own class");

    assert_eq!(labels(&items), vec!["helper", "run", "x"]);
}

#[test]
fn kotlin_super_dot_offers_the_superclasss_members_from_the_project_tree() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.kt"),
        "open class Base {\n    val baseField: Int = 0\n    fun run() {\n    }\n}\n",
    )
    .unwrap();
    let foo_source = "class Foo : Base() {\n    fun go() {\n    }\n}\n";
    let tree = kotlin_tree_of(foo_source);
    let cursor = foo_source.find("go").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let items = dot_completion_candidates(Language::Kotlin, &tree, foo_source, cursor, "super", Some(&project))
        .expect("super. should find Base.kt in the project tree");

    assert_eq!(labels(&items), vec!["baseField", "run"]);
}

#[test]
fn kotlin_super_dot_reports_none_when_the_superclass_has_no_project_file() {
    let dir = tempfile::tempdir().unwrap();
    let foo_source = "class Foo : SomeStdlibThing() {\n    fun go() {\n    }\n}\n";
    let tree = kotlin_tree_of(foo_source);
    let cursor = foo_source.find("go").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    assert!(dot_completion_candidates(Language::Kotlin, &tree, foo_source, cursor, "super", Some(&project)).is_none());
}

#[test]
fn kotlin_a_local_variable_typed_as_another_project_class_offers_that_classs_public_members() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Bar.kt"),
        "class Bar {\n    fun baz() {\n    }\n    private fun secret() {\n    }\n}\n",
    )
    .unwrap();
    let foo_source = "class Foo {\n    fun run() {\n        val b: Bar = Bar()\n        val x = 0\n    }\n}\n";
    let tree = kotlin_tree_of(foo_source);
    let cursor = foo_source.find("val x").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let items = dot_completion_candidates(Language::Kotlin, &tree, foo_source, cursor, "b", Some(&project))
        .expect("a local typed as an in-project class should resolve");

    // `secret` is private on `Bar` — an external receiver keeps
    // `kotlin_functions_in_type`'s existing visibility filtering, unlike
    // `this.`/`super.`'s unfiltered listing.
    assert_eq!(labels(&items), vec!["baz"]);
}

#[test]
fn kotlin_an_external_receivers_one_level_supertype_is_included() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Baz.kt"),
        "open class Baz {\n    fun inherited() {\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("Bar.kt"),
        "class Bar : Baz() {\n    fun baz() {\n    }\n}\n",
    )
    .unwrap();
    let foo_source = "class Foo {\n    fun run() {\n        val b: Bar = Bar()\n        val x = 0\n    }\n}\n";
    let tree = kotlin_tree_of(foo_source);
    let cursor = foo_source.find("val x").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let items = dot_completion_candidates(Language::Kotlin, &tree, foo_source, cursor, "b", Some(&project))
        .expect("a local typed as an in-project class should resolve");

    assert_eq!(labels(&items), vec!["baz", "inherited"]);
}

#[test]
fn kotlin_a_constructor_promoted_property_is_offered_via_this() {
    let source = "class Foo(val x: Int) {\n    fun run() {\n    }\n}\n";
    let tree = kotlin_tree_of(source);
    let cursor = source.find("run").unwrap();

    let items = dot_completion_candidates(Language::Kotlin, &tree, source, cursor, "this", None)
        .expect("this. should resolve inside its own class");

    assert_eq!(labels(&items), vec!["run", "x"]);
}

#[test]
fn kotlin_a_stdlib_typed_local_produces_no_candidates() {
    let foo_source = "class Foo {\n    fun run() {\n        val s: String = \"hi\"\n        val x = 0\n    }\n}\n";
    let tree = kotlin_tree_of(foo_source);
    let cursor = foo_source.find("val x").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    assert!(dot_completion_candidates(Language::Kotlin, &tree, foo_source, cursor, "s", Some(&project)).is_none());
}

#[test]
fn kotlin_a_non_constructor_call_inferred_local_produces_no_candidates() {
    let foo_source = "class Foo {\n    fun run() {\n        val b = someFunction()\n        val x = 0\n    }\n}\n";
    let tree = kotlin_tree_of(foo_source);
    let cursor = foo_source.find("val x").unwrap();

    assert!(dot_completion_candidates(Language::Kotlin, &tree, foo_source, cursor, "b", None).is_none());
}

#[test]
fn kotlin_an_undeclared_receiver_produces_no_candidates() {
    let source = "class Foo {\n    fun run() {\n        val x = 0\n    }\n}\n";
    let tree = kotlin_tree_of(source);
    let cursor = source.find("val x").unwrap();

    assert!(dot_completion_candidates(Language::Kotlin, &tree, source, cursor, "neverDeclared", None).is_none());
}

#[test]
fn kotlin_this_dot_reports_none_outside_any_class() {
    let source = "// just a comment\n";
    let tree = kotlin_tree_of(source);
    assert!(dot_completion_candidates(Language::Kotlin, &tree, source, 0, "this", None).is_none());
}

#[test]
fn kotlin_resolves_through_the_extension_that_models_it() {
    let source = "class Foo {\n    private fun helper() {\n    }\n    fun run() {\n        val x = 0\n    }\n}\n";
    let tree = kotlin_tree_of(source);
    let cursor = source.find("val x").unwrap();

    let items = dot_completion_candidates(Language::Kotlin, &tree, source, cursor, "this", None)
        .expect("the shipped extension models Kotlin");
    assert_eq!(labels(&items), vec!["helper", "run"]);
}

#[test]
fn a_language_no_extension_models_offers_nothing() {
    test_support::install_grammars();
    let source = "this: value\n";
    let mut parser = IncrementalParser::new(Language::Yaml).expect("an installed grammar must load");
    let tree = parser.parse(source).clone();
    assert!(dot_completion_candidates(Language::Yaml, &tree, source, 4, "this", None).is_none());
}

// `visible_labels` assumes ASCII fixture text, so a char offset doubles
// as a byte offset without needing `char_to_byte`.

pub(super) fn visible_labels(state: &CompletionState, text: &str, cursor_byte: usize) -> Vec<String> {
    let mut labels: Vec<String> = state
        .visible(text, cursor_byte)
        .iter()
        .map(|i| i.label.clone())
        .collect();
    labels.sort_unstable();
    labels
}

#[test]
fn java_typing_super_dot_one_character_at_a_time_opens_dot_completion_immediately() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.java"),
        "public class Base {\n    public void run() {\n    }\n}\n",
    )
    .unwrap();
    let before = "public class Foo extends Base {\n    void go() {\n        ";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames: Vec<Vec<egui::Event>> = "super."
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect(
        "typing \"super.\" one character at a time, with nothing else in between, should leave dot-completion open",
    );
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + "super.".len();
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["run"]);
}

#[test]
fn kotlin_typing_super_dot_one_character_at_a_time_opens_dot_completion_immediately() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.kt"),
        "open class Base {\n    fun run() {\n    }\n}\n",
    )
    .unwrap();
    let before = "class Foo : Base() {\n    fun go() {\n        ";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.kt");
    let mut parser = parsed(Language::Kotlin, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames: Vec<Vec<egui::Event>> = "super."
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect(
        "typing \"super.\" one character at a time, with nothing else in between, should leave dot-completion open",
    );
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + "super.".len();
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["run"]);
}

#[test]
fn kotlin_typing_a_single_char_receiver_then_dot_opens_dot_completion() {
    // `b` is one character, so word-completion's own 2+-char trigger
    // never opens while typing it — isolates whether a bare `b.` needs
    // the same fix as `super.` above, or fails for an unrelated reason.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Bar.kt"), "class Bar {\n    fun baz() {\n    }\n}\n").unwrap();
    let before = "class Foo {\n    fun go() {\n        val b: Bar = Bar()\n        b";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.kt");
    let mut parser = parsed(Language::Kotlin, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames = vec![vec![egui::Event::Text(".".to_string())]];

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect("typing \".\" right after an already-present \"b\" should open dot-completion");
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + 1;
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["baz"]);
}

#[test]
fn java_typing_a_single_char_receiver_then_dot_opens_dot_completion() {
    // Java counterpart of the Kotlin test above.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Bar.java"),
        "public class Bar {\n    public void baz() {\n    }\n}\n",
    )
    .unwrap();
    let before = "class Foo {\n    void go() {\n        Bar b = new Bar();\n        b";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames = vec![vec![egui::Event::Text(".".to_string())]];

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect("typing \".\" right after an already-present \"b\" should open dot-completion");
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + 1;
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["baz"]);
}

fn spring_prop(name: &str) -> fg_core::ConfigProperty {
    fg_core::ConfigProperty {
        name: name.to_string(),
        type_name: None,
        description: None,
        default_value: None,
    }
}

#[test]
fn typing_a_partial_key_in_application_properties_opens_config_completion() {
    let (_dir, mut doc) = open_fixture("", "application.properties");
    let mut parser = parsed(Language::Properties, "");
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::with_properties(vec![
        spring_prop("server.port"),
        spring_prop("server.address"),
        spring_prop("spring.application.name"),
    ]);

    let initial_caret = 0;
    let frames: Vec<Vec<egui::Event>> = "server.po"
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state =
        completion.expect("typing a partial dotted key in a .properties file should open Config completion");
    let text = doc.buffer.to_string();
    let cursor_byte = "server.po".len();
    assert_eq!(
        visible_labels(&state, &text, cursor_byte),
        vec!["server.port"],
        "filtered against the whole typed line, offering the full dotted name"
    );
}

#[test]
fn typing_past_the_equals_sign_in_application_properties_does_not_open_completion() {
    let (_dir, mut doc) = open_fixture("server.port=", "application.properties");
    let mut parser = parsed(Language::Properties, "server.port=");
    let mut completion = None;
    let mut config_properties =
        crate::panels::config_properties::ConfigPropertiesState::with_properties(vec![spring_prop("server.port")]);

    let initial_caret = "server.port=".len();
    let frames = vec![
        vec![egui::Event::Text("8".to_string())],
        vec![egui::Event::Text("0".to_string())],
    ];

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    assert!(
        completion.is_none(),
        "typing a value after '=' must not open key completion"
    );
}

#[test]
fn typing_a_nested_key_in_a_yaml_file_offers_the_next_segment_under_its_ancestor() {
    let before = "server:\n  ";
    let (_dir, mut doc) = open_fixture(before, "application.yml");
    let mut parser = parsed(Language::Yaml, before);
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::with_properties(vec![
        spring_prop("server.port"),
        spring_prop("server.servlet.jsp.class-name"),
        spring_prop("spring.application.name"),
    ]);

    let initial_caret = before.len();
    let frames: Vec<Vec<egui::Event>> = "po".chars().map(|c| vec![egui::Event::Text(c.to_string())]).collect();

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect("typing a partial key nested under server: in a .yml file should open completion");
    let text = doc.buffer.to_string();
    let cursor_byte = before.len() + "po".len();
    assert_eq!(
        visible_labels(&state, &text, cursor_byte),
        vec!["port"],
        "only the next segment under the reconstructed server. ancestor, not the full dotted name"
    );
}

#[test]
fn accepting_a_spring_annotation_inserts_it_and_adds_the_import_alphabetically() {
    let before = "package com.example;\n\nimport java.util.List;\n\nclass Foo {\n    ";
    let after = "\n}\n";
    let source = format!("{before}{after}");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::default();

    let initial_caret = before.len();
    let mut frames: Vec<Vec<egui::Event>> = "@Compo"
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();
    frames.push(vec![key_event(egui::Key::Enter)]);

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    assert!(completion.is_none(), "accepting the completion should close the popup");
    let text = doc.buffer.to_string();
    assert_eq!(
        text,
        "package com.example;\n\nimport java.util.List;\nimport org.springframework.stereotype.Component;\n\nclass Foo {\n    @Component\n}\n"
    );
}

#[test]
fn accepting_a_spring_annotation_already_imported_does_not_duplicate_the_import() {
    let before =
        "package com.example;\n\nimport org.springframework.stereotype.Component;\n\n@Component\nclass Foo {\n    ";
    let after = "\n}\n";
    let source = format!("{before}{after}");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::default();

    let initial_caret = before.len();
    let mut frames: Vec<Vec<egui::Event>> = "@Compo"
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();
    frames.push(vec![key_event(egui::Key::Enter)]);

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let text = doc.buffer.to_string();
    assert_eq!(
        text.matches("import org.springframework.stereotype.Component;").count(),
        1
    );
}

#[test]
fn accepting_a_server_type_completion_also_inserts_its_import() {
    let before = "package com.example;\n\nclass Foo {\n    void run() {\n        Arr";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::default();

    let anchor = before.len() - "Arr".len();
    let mut state = CompletionState::open(anchor, Vec::new());
    let (tx, rx) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx, before.len());
    tx.send(Ok(serde_json::json!({
        "isIncomplete": false,
        "items": [{
            "label": "ArrayList - java.util",
            "kind": 7,
            "detail": "java.util.ArrayList",
            "additionalTextEdits": [{
                "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } },
                "newText": "\nimport java.util.ArrayList;\n"
            }]
        }]
    })))
    .unwrap();
    state.poll_lsp();
    let mut completion = Some(state);

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        before.len(),
        vec![vec![key_event(egui::Key::Enter)]],
    );

    assert!(completion.is_none(), "accepting closes the popup");
    assert_eq!(
        doc.buffer.to_string(),
        "package com.example;\n\nimport java.util.ArrayList;\n\nclass Foo {\n    void run() {\n        ArrayList\n    }\n}\n"
    );
}

/// The item as jdt.ls 1.60 sends it for a method of one of its favorite
/// static classes: the import replaces the blank lines after `package`.
#[test]
fn accepting_a_static_method_inserts_its_call_and_its_static_import() {
    let before = "package com.example;\n\nclass HomeTest {\n    void home() {\n        mvc.perform(ge";
    let source = format!("{before});\n    }}\n}}\n");
    let (_dir, mut doc) = open_fixture(&source, "HomeTest.java");
    let mut parser = parsed(Language::Java, &source);

    let mut state = CompletionState::open(before.len() - "ge".len(), Vec::new());
    let (tx, rx) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx, before.len());
    tx.send(Ok(serde_json::json!([{
        "label": "get(String uriTemplate, Object... uriVariables) : MockHttpServletRequestBuilder",
        "kind": 2,
        "detail": "org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get(String uriTemplate, Object... uriVariables) : MockHttpServletRequestBuilder",
        "insertText": "get",
        "textEdit": {
            "range": { "start": { "line": 4, "character": 20 }, "end": { "line": 4, "character": 22 } },
            "newText": "get"
        },
        "additionalTextEdits": [{
            "range": { "start": { "line": 0, "character": 20 }, "end": { "line": 2, "character": 0 } },
            "newText": "\n\nimport static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;\n\n"
        }]
    }])))
    .unwrap();
    state.poll_lsp();

    // The character typed next shows where the caret was left.
    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut Some(state),
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        before.len(),
        vec![vec![key_event(egui::Key::Enter)], vec![egui::Event::Text("1".to_string())]],
    );

    assert_eq!(
        doc.buffer.to_string(),
        "package com.example;\n\nimport static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;\n\nclass HomeTest {\n    void home() {\n        mvc.perform(get(1));\n    }\n}\n"
    );
}

/// The reply lands while the user is still typing: the import goes in above
/// and the next character lands after the last one, not where it used to be.
#[test]
fn an_import_resolved_after_accepting_goes_in_without_moving_the_caret_off_its_text() {
    let before = "const a = 1;\n\n";
    let source = format!("{before}getTasks(1);\n");
    let (_dir, mut doc) = open_fixture(&source, "main.ts");
    let mut parser: Option<IncrementalParser> = None;
    let (tx, rx) = std::sync::mpsc::channel();
    let mut lsp = crate::lsp_state::LspState::default();
    lsp.push_pending_resolve(crate::completion_resolve::PendingResolve::new(&doc.path, before, rx));
    let start = serde_json::json!({ "line": 0, "character": 0 });
    let mut reply = Some(serde_json::json!({
        "label": "getTasks",
        "additionalTextEdits": [{ "range": { "start": start, "end": start }, "newText": "import { getTasks } from './api';\n" }]
    }));

    typing_session_with(
        &mut doc,
        &mut parser,
        None,
        &mut None,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut lsp,
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        source.find("1)").unwrap() + 1,
        ["0", "2", "3"].map(|typed| vec![egui::Event::Text(typed.to_string())]).to_vec(),
        |frame| {
            if frame == 1 {
                tx.send(Ok(reply.take().unwrap())).unwrap();
            }
        },
    );

    assert_eq!(doc.buffer.to_string(), format!("import {{ getTasks }} from './api';\n{before}getTasks(1023);\n"));
}

/// Types `typed` (see `typed_frames`) into `Foo.java`, where `|` is in
/// `source`, and returns the file's text and what is left of `completion`.
pub(super) fn type_in_foo_java(
    source: &str,
    typed: &str,
    beside: &[&str],
    completion: Option<CompletionState>,
) -> (String, Option<CompletionState>) {
    type_in("Foo.java", Language::Java, source, typed, beside, completion)
}

pub(super) fn type_in(
    filename: &str,
    language: Language,
    source: &str,
    typed: &str,
    beside: &[&str],
    mut completion: Option<CompletionState>,
) -> (String, Option<CompletionState>) {
    let caret = source.find('|').expect("the source marks the caret");
    let source = source.replace('|', "");
    let (dir, mut doc) = open_fixture(&source, filename);
    for name in beside {
        test_support::write_file(dir.path(), name, "");
    }
    let mut parser = parsed(language, &source);
    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        caret,
        typed_frames(typed),
    );
    (doc.buffer.to_string(), completion)
}

const REQUEST_MAPPING: &str = "import org.springframework.web.bind.annotation.RequestMapping;";

/// Typing the whole name leaves the popup nothing to do, and `(` or a space
/// goes on without accepting it.
#[test]
fn an_annotation_typed_to_its_end_gets_its_import() {
    let source = "package a;\n\n|\nclass Foo {}\n";

    let (text, _) = type_in_foo_java(source, "@RequestMapping(1", &[], None);
    assert_eq!(text, format!("package a;\n\n{REQUEST_MAPPING}\n\n@RequestMapping(1)\nclass Foo {{}}\n"));

    let (text, _) = type_in_foo_java("package a;\n\nclass Foo {\n    void a(|) {}\n}\n", "@RequestBody B", &[], None);
    assert!(text.contains("import org.springframework.web.bind.annotation.RequestBody;"), "{text}");
    assert!(text.contains("void a(@RequestBody B)"), "the caret moves along with the text: {text}");
}

#[test]
fn an_annotation_typed_to_its_end_is_imported_only_when_it_is_the_one_meant() {
    let source = "package a;\n\n|\nclass Foo {}\n";
    let unchanged = |source: &str, typed: &str, beside: &[&str]| {
        let (text, _) = type_in_foo_java(source, typed, beside, None);
        assert!(!text.contains("import org.springframework.web.bind.annotation.RequestMapping;"), "{text}");
    };

    unchanged(source, "@RequestMappin(", &[]);
    unchanged(source, "RequestMapping(", &[]);
    unchanged(source, "// @RequestMapping (", &[]);
    unchanged(source, "@RequestMapping(", &["RequestMapping.java"]);
    unchanged("import org.springframework.web.bind.annotation.*;\n\n|\nclass Foo {}\n", "@RequestMapping(", &[]);
    unchanged("import b.RequestMapping;\n\n|\nclass Foo {}\n", "@RequestMapping(", &[]);
}

/// The popup of a word already finished, still waiting for the server, used
/// to keep the `@` one from opening until the reply landed.
#[test]
fn an_at_sign_opens_its_popup_over_one_still_waiting_for_the_server() {
    let source = "package a;\n\nclass Foo {\n    int abc;|\n}\n";
    let mut waiting = CompletionState::open(source.find("abc").unwrap(), Vec::new());
    let (_tx, rx) = std::sync::mpsc::channel();
    waiting.set_pending_lsp(rx, source.find(';').unwrap());

    let (text, completion) = type_in_foo_java(source, " @RequestMapp", &[], Some(waiting));

    let state = completion.expect("the annotation popup is open");
    let caret = text.find("@RequestMapp").unwrap() + "@RequestMapp".len();
    assert_eq!(visible_labels(&state, &text, caret), ["RequestMapping"]);
}

/// The same for a `.` typed right after a word, before the reply its own
/// popup asked for.
#[test]
fn a_dot_opens_its_popup_over_one_still_waiting_for_the_server() {
    let source = "class Foo {\n    int count;\n    void a() {\n        this|;\n    }\n}\n";
    let caret = source.find('|').unwrap();
    let mut waiting = CompletionState::open(caret - "this".len(), Vec::new());
    let (_tx, rx) = std::sync::mpsc::channel();
    waiting.set_pending_lsp(rx, caret);

    let (text, completion) = type_in_foo_java(source, ".", &[], Some(waiting));

    let state = completion.expect("the member popup is open");
    assert!(visible_labels(&state, &text, caret + 1).iter().any(|label| label == "count"));
}

/// A `.` with nothing after it yet breaks the parse, up to the whole class
/// when a `}` follows. The members are offered all the same.
#[test]
fn a_dot_offers_the_members_whatever_follows_it() {
    for body in [
        "this|",
        "this|\n",
        "this|\n        count = 1;",
        "this|\n        int b = 1;",
        "this|\n        run();",
        "this|\n        return;",
        "this|\n        if (true) {}",
        "run(this|);",
        "run(this|, 1);",
        "if (this|) {}",
        "int b = this|",
        "for (int i = 0; i < this|; i++) {}",
        "Runnable r = () -> { this| };",
    ] {
        let source = format!("class Foo {{\n    int count;\n    void a() {{\n        {body}\n    }}\n    void run() {{}}\n}}\n");
        let caret = source.find('|').unwrap();

        let (text, completion) = type_in_foo_java(&source, ".", &[], None);

        let labels = completion.map(|state| visible_labels(&state, &text, caret + 1)).unwrap_or_default();
        for member in ["count", "a", "run"] {
            assert!(labels.iter().any(|label| label == member), "{member} is missing after {body:?}: {labels:?}");
        }
    }
}

#[test]
fn a_kotlin_dot_offers_the_members_right_before_a_closing_brace() {
    let source = "class Foo {\n    val count: Int = 1\n    fun a() {\n        this.\n    }\n    fun run() {}\n}\n";
    let byte = source.find("this.").unwrap() + "this.".len();
    let mut parser = parsed(Language::Kotlin, source).unwrap();

    let (tree, completed) = with_a_member_named(&mut parser, source, byte);
    let items = dot_completion_candidates(Language::Kotlin, &tree, &completed, byte - 1, "this", None)
        .expect("this. should resolve inside its own class");

    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["count", "a", "run"]);
}

/// Kotlin need not write a property's type: it is listed all the same, with
/// the type its literal tells or none.
#[test]
fn kotlin_members_without_a_declared_type_are_offered() {
    let source = "class Foo {\n    val count = 1\n    val name = find()\n    fun run() = find()\n}\n";
    let tree = kotlin_tree_of(source);

    let items = dot_completion_candidates(Language::Kotlin, &tree, source, source.find("run").unwrap(), "this", None)
        .expect("this. should resolve inside its own class");

    let shown: Vec<_> = items.iter().map(|item| (item.label.as_str(), item.detail.as_deref())).collect();
    assert_eq!(shown, [("count", Some("Int")), ("name", None), ("run", None)]);
}

/// `this` is the innermost type, one without a name included.
#[test]
fn a_kotlin_dot_in_an_object_without_a_name_offers_that_objects_members() {
    let body = "        val count: Int = 1\n        fun a() {\n            this.\n        }\n    }\n";
    for opening in ["companion object {", "val listener = object : Listener {"] {
        let source = format!("class Foo {{\n    fun run() {{}}\n    {opening}\n{body}}}\n");
        let byte = source.find("this.").unwrap() + "this.".len();
        let mut parser = parsed(Language::Kotlin, &source).unwrap();

        let (tree, completed) = with_a_member_named(&mut parser, &source, byte);
        let items = dot_completion_candidates(Language::Kotlin, &tree, &completed, byte - 1, "this", None)
            .expect("this. should resolve inside the object");

        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["count", "a"], "{opening}");
    }
}

/// Up through the same file and the project's, an overridden member once and a
/// private one not at all.
#[test]
fn this_dot_offers_what_every_supertype_hands_down() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Root.java"),
        "public class Root {\n    protected int top;\n    private int secret;\n    void run() {}\n    void run(int times) {}\n}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("Base.java"), "public class Base extends Root {\n}\n").unwrap();
    let source = "class Outer {\n    static class Near extends Base { final void locked() {} }\n    static class Foo extends Near { void run() { } }\n}\n";
    let tree = tree_of(source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |receiver: &str| {
        let cursor = source.find("run").unwrap();
        labels(&dot_completion_candidates(Language::Java, &tree, source, cursor, receiver, Some(&project)).unwrap())
    };

    assert_eq!(offered("this"), ["locked", "run", "run", "top"], "`run()` once, and `run(int)`");
    assert_eq!(offered("super"), ["locked", "run", "run", "top"]);
}

#[test]
fn a_type_that_extends_itself_is_listed_once() {
    let source = "class A extends B { int a; void run() { } }\nclass B extends A { int b; }\n";
    let tree = tree_of(source);
    let items = dot_completion_candidates(Language::Java, &tree, source, source.find("run").unwrap(), "this", None).unwrap();
    assert_eq!(labels(&items), ["a", "b", "run"]);
}

/// Every type on the way is in a file of its own, one member comes from a
/// supertype, and an overload is told apart by its arguments.
#[test]
fn a_dot_after_a_chain_offers_the_last_types_members() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Base", "class Base {\n    protected Shop shop;\n}\n"),
        ("Shop", "class Shop extends Store {\n    Color color;\n}\n"),
        ("Store", "class Store {\n    Clerk clerk(int id) { return null; }\n    Shop clerk() { return null; }\n}\n"),
        ("Clerk", "class Clerk {\n    String badge;\n}\n"),
        ("Color", "enum Color {\n    RED;\n    int shade;\n}\n"),
    ] {
        std::fs::write(dir.path().join(format!("{name}.java")), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |receiver: &str| {
        let source = format!("class Till extends Base {{\n    void run() {{\n        {receiver}.x;\n    }}\n}}\n");
        let word: String = receiver.chars().rev().take_while(|c| c.is_alphanumeric()).collect();
        let word: String = word.chars().rev().collect();
        let end = source.find(".x;").unwrap();
        let items = dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, &word, Some(&project));
        items.map(|items| labels(&items).into_iter().collect::<Vec<String>>())
    };
    let some = |labels: &[&str]| Some(labels.iter().map(|label| label.to_string()).collect::<Vec<_>>());

    assert_eq!(offered("shop"), some(&["clerk", "clerk", "color"]), "a field of the superclass");
    assert_eq!(offered("shop.color"), some(&["shade"]));
    assert_eq!(offered("this.shop.clerk(1)"), some(&["badge"]));
    assert_eq!(offered("shop.clerk().color"), some(&["shade"]));
    assert_eq!(offered("Color.RED"), some(&["shade"]));
    assert_eq!(offered("new Clerk()"), some(&["badge"]));
    assert_eq!(offered("shop.clerk(1).badge"), None, "the JDK's String is in no project file");
    assert_eq!(offered("shop.nothing"), None);
}

#[test]
fn a_dot_asks_for_members_after_whatever_can_have_them() {
    for before in ["foo", "foo()", "foo[0]", "\"text\"", "foo?", "foo!!", "map { }", "foo()\n        ", "}\n    "] {
        assert!(ends_a_receiver(before), "{before:?}");
    }
    for before in ["", "  ", "foo ", "1.", "(", "f(a, ", "a +\n    "] {
        assert!(!ends_a_receiver(before), "{before:?}");
    }
}

/// The property's type is told by another file, and so is that one's.
#[test]
fn a_dot_after_a_variable_set_to_a_chain_offers_its_members() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Store", "class Store(val clerk: Clerk) {\n    val first = clerk.color\n    val left = Loop().right\n}\n"),
        ("Loop", "class Loop(val store: Store) {\n    val right = store.left\n}\n"),
        ("Clerk", "class Clerk(val color: Color)\n"),
        ("Color", "class Color(val shade: Int)\n"),
    ] {
        std::fs::write(dir.path().join(format!("{name}.kt")), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |value: &str| {
        let source = format!("class Shop(val store: Store) {{\n    fun run() {{\n        val it = {value}\n        it.x\n    }}\n}}\n");
        let tree = IncrementalParser::new(Language::Kotlin).unwrap().parse(&source).clone();
        let end = source.find(".x\n").unwrap();
        dot_completion_candidates(Language::Kotlin, &tree, &source, end, "it", Some(&project)).map(|items| labels(&items))
    };

    assert_eq!(offered("store.clerk"), Some(vec!["color".to_string()]));
    assert_eq!(offered("store.first"), Some(vec!["shade".to_string()]));
    assert_eq!(offered("store.left"), None, "each of the two is the other");
}

/// What the collection holds is told by another file, whose own names count:
/// `Order` there, a repository's entity here.
#[test]
fn a_dot_after_a_loop_or_lambda_variable_offers_what_the_collection_holds() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Store.java", "import java.util.List;\nclass Store {\n    List<Line> lines() { return null; }\n    static class Line { int amount; }\n}\n"),
        ("Orders.java", "interface Orders extends Named { }\n"),
        ("Named.java", "import org.springframework.data.jpa.repository.JpaRepository;\ninterface Named extends JpaRepository<Order, Long> { }\n"),
        ("Order.java", "class Order {\n    int total;\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    // As typed: nothing after the `.` yet.
    let offered = |body: &str| {
        let source = format!("class Shop {{\n    Store store;\n    Orders orders;\n    void run() {{\n        {body}\n    }}\n}}\n");
        let dot = source.find("x.").unwrap() + 2;
        let mut parser = IncrementalParser::new(Language::Java).unwrap();
        parser.parse(&source);
        let (tree, completed) = with_a_member_named(&mut parser, &source, dot);
        dot_completion_candidates(Language::Java, &tree, &completed, dot - 1, "x", Some(&project)).map(|items| labels(&items))
    };

    let amount = Some(vec!["amount".to_string()]);
    let total = Some(vec!["total".to_string()]);
    assert_eq!(offered("for (var x : store.lines()) { x. }"), amount);
    assert_eq!(offered("store.lines().forEach(x -> x.)"), amount);
    assert_eq!(offered("store.lines().stream().filter(x -> x.);"), amount);
    assert_eq!(offered("orders.findById(1L).ifPresent(x -> x.);"), total);
    assert_eq!(offered("var x = orders.findAll().get(0); x."), total);
    assert_eq!(offered("store.unknown().forEach(x -> x.);"), None);
}

/// What the `.` after the `@` in `body`, put in place of `BODY` in `shop`,
/// offers when it was just typed: nothing follows it yet.
fn offered_after(language: Language, shop: &str, body: &str, project: &fg_core::Project) -> Option<Vec<String>> {
    offered_with(language, shop, body, known(Some(project), None))
}

fn offered_with(language: Language, shop: &str, body: &str, known: KnownTypes) -> Option<Vec<String>> {
    test_support::install_grammars();
    let source = shop.replace("BODY", body);
    let dot = source.find("@.").unwrap() + 1;
    let source = source.replacen("@.", ".", 1);
    let receiver = source[..dot - 1].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
    let mut parser = IncrementalParser::new(language).unwrap();
    parser.parse(&source);
    let (tree, completed) = with_a_member_named(&mut parser, &source, dot);
    let items = super::super::dot_completion_candidates(language, &tree, &completed, dot - 1, &receiver, known)?;
    Some(labels(&items))
}

/// `Reply<Order>` and `Service<Order, Line>` are read in files that do not know
/// the types they are given.
#[test]
fn a_dot_goes_through_the_projects_own_generic_types() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Reply.java", "package api;\nimport java.util.List;\nclass Reply<T> {\n    T data;\n    List<T> all;\n    Reply<List<T>> asList() { return null; }\n}\n"),
        ("Service.java", "package api;\nabstract class Service<E extends Entity, L> extends Reader<E> {\n    protected E entity;\n    Reply<L> line() { return null; }\n    void run() {\n        entity.\n    }\n}\n"),
        ("Reader.java", "package api;\ninterface Reader<R> {\n    R read(int id);\n}\n"),
        ("Entity.java", "package shop;\nclass Entity {\n    int id;\n}\n"),
        ("Order.java", "package shop;\nclass Order {\n    int total;\n}\n"),
        ("Till.java", "package shop;\nclass Till {\n    static class Line { int old; }\n}\n"),
        ("Cell.kt", "package api\nclass Cell<T>(val value: T, val next: Cell<T>?) {\n    val last = next!!.value\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let free_members = FreeMembers::default();
    let offered = |language: Language, shop: &str, body: &str| {
        test_support::install_grammars();
        let source = shop.replace("BODY", &format!("{body}.x;"));
        let end = source.find(".x;").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
        let mut parser = IncrementalParser::new(language).unwrap();
        // The file is open, with more in it than on disk.
        let path = dir.path().join("Till.java");
        let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
        let items = super::super::dot_completion_candidates(language, parser.parse(&source), &source, end, &receiver, known);
        labels(&items.unwrap_or_default())
    };
    let till = "package shop;\nclass Till extends Service<Order, Till.Line> {\n    static class Line { int count; }\n    void run(Reply<Order> reply, Reply<Reply<Line>> deep, Cell<Order> cell) {\n        BODY\n    }\n}\n";
    let java = |body: &str| offered(Language::Java, till, body);
    assert_eq!(java("reply.data"), ["total"]);
    assert_eq!(java("reply.all.get(0)"), ["total"]);
    assert_eq!(java("reply.asList().data.get(0)"), ["total"]);
    assert_eq!(java("deep.data.data"), ["count"], "the edited text, not the file");
    assert_eq!(java("entity"), ["total"]);
    assert_eq!(java("line().data"), ["count"]);
    assert_eq!(java("read(1)"), ["total"], "through two supertypes");
    assert_eq!(java("cell.getNext().getValue()"), ["total"]);
    let service = "package api;\nabstract class Service<E extends Entity> {\n    protected E entity;\n    void run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Java, service, "entity"), ["id"], "what its bound has");

    let shop = "package shop\nclass Shop(val reply: Reply<Order>, val cell: Cell<Reply<Order>>) {\n    fun run() {\n        BODY\n    }\n}\n";
    let kotlin = |body: &str| offered(Language::Kotlin, shop, body);
    assert_eq!(kotlin("reply.data"), ["total"]);
    assert_eq!(kotlin("cell.next.value.asList()"), ["all", "asList", "data"]);
    assert_eq!(kotlin("cell.last.data"), ["total"], "told by its value");
}

/// `T` is an `Order` where the `Cell` is used, and its value is named so.
#[test]
fn the_parameters_of_a_lambda_are_named_by_what_the_type_holds() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Cell.kt", "package api\nclass Cell<T> {\n    fun each(by: (at: Int, T) -> Unit) { }\n    fun put(at: Int, by: () -> T) { }\n}\n"),
        ("Held.java", "package api;\nclass Held<T> {\n    void visit(java.util.function.BiConsumer<T, T> by) { }\n}\n"),
        ("Order.java", "package shop;\nclass Order { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let accepted = |body: &str| {
        let source = format!("package shop\nclass Shop(val cell: Cell<Order>, val held: Held<Order>) {{\n    fun run() {{\n        {body}.x\n    }}\n}}\n");
        let dot = source.find(".x").unwrap();
        let tree = kotlin_tree_of(&source);
        let items = super::super::dot_completion_candidates(Language::Kotlin, &tree, &source, dot, body, known(Some(&project), None));
        items.unwrap_or_default().iter().map(|item| insert_completion("", 0, 0, item).0).collect::<Vec<_>>()
    };
    assert_eq!(accepted("cell"), ["each { at, order ->  }", "put() { }"]);
    assert_eq!(accepted("held"), ["visit { order1, order2 ->  }"]);
}

/// `T` of the function is told by the type it is called on.
#[test]
fn a_function_that_extends_a_type_names_what_the_type_holds() {
    test_support::install_grammars();
    let (dir, project) = project_with_free_members();
    let source = "package shop\nclass Shop {\n    fun run(orders: List<Order>) {\n        orders.x\n    }\n}\n";
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: Some(&Lists), free_members: &free_members, path: &path };
    let end = source.find(".x").unwrap();
    let items = super::super::dot_completion_candidates(Language::Kotlin, &kotlin_tree_of(source), source, end, "orders", known);
    let each = items.unwrap().into_iter().find(|item| item.label == "eachAt").unwrap();
    assert_eq!(each.lambda.unwrap().names, ["at", "order"]);
}

/// Files whose types stand for functions, none named after its type.
fn project_with_function_types() -> (tempfile::TempDir, fg_core::Project) {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Rules.kt", "package shop\nfun interface Rule { fun check(order: Order, line: Line): Boolean }\ninterface Plain { fun check(order: Order) }\ntypealias Edit = Order.() -> Unit\ntypealias Visit<T> = (T, at: Int) -> Unit\ntypealias Lines = List<Line>\ntypealias Bill = Order\n"),
        ("Models.kt", "package shop\nclass Order(val total: Int, val lines: Lines)\nclass Line(val amount: Int)\n"),
        ("Sort.java", "package shop;\npublic interface Sort<T> {\n    int NONE = 0;\n    int compare(T first, T second);\n    default void turn() { }\n    static void none() { }\n}\n"),
        ("Two.java", "package shop;\npublic interface Two { void first(); void second(); }\n"),
        ("Till.kt", "package shop\nclass Till(val bill: Bill, val lines: Lines) {\n    fun ruled(by: Rule) { }\n    fun plain(by: Plain) { }\n    fun edit(by: Edit) { }\n    fun visit(from: Int, by: Visit<Line>) { }\n    fun sort(by: Sort<Line>) { }\n    fun two(by: Two) { }\n    fun sell(order: Order) { }\n    fun own(by: Own) { }\n}\nfun opened(by: Edit) { }\n"),
        ("Desk.java", "package shop;\npublic class Desk {\n    public void ruled(Rule by) { }\n    public void sell(Order order) { }\n    public void sort(Sort<Order> by) { }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    (dir, project)
}

/// A `typealias`, a `fun interface` and Java's with one method, all declared in
/// other files.
#[test]
fn a_type_of_the_project_tells_which_function_is_given() {
    test_support::install_grammars();
    let (dir, project) = project_with_function_types();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
    let source = "package shop\ntypealias Own = (Order, Line) -> Unit\nclass Shop {\n    fun run(till: Till, desk: Desk) {\n        till.x\n        desk.x\n        op\n    }\n}\n";
    let tree = kotlin_tree_of(source);
    let given = |receiver: &str| {
        let end = source.find(&format!("{receiver}.x")).unwrap() + receiver.len();
        let items = super::super::dot_completion_candidates(Language::Kotlin, &tree, source, end, receiver, known).unwrap();
        let shown = items.into_iter().filter(|item| item.has_params).map(|item| match item.lambda {
            Some(lambda) => format!("{} {{{}}}", item.label, lambda.names.join(", ")),
            None => item.label,
        });
        shown.collect::<Vec<_>>()
    };
    assert_eq!(given("till"), ["ruled {order, line}", "plain", "edit {}", "visit {line, at}", "sort {first, second}", "two", "sell", "own {order, line}"]);
    assert_eq!(given("desk"), ["ruled {order, line}", "sell", "sort {first, second}"]);
    // A function of no type.
    let names = super::super::super::name_completion::Names { free_members: &free_members, library: None, path: &path };
    let fitting = names.fitting("op", &tree, source, Language::Kotlin, source.find(" op\n").unwrap() + 1);
    assert!(fitting.iter().any(|item| item.label == "opened" && item.lambda.is_some()));
}

/// What those types say of `this` and the parameters, and what a `typealias`
/// of another type has.
#[test]
fn a_dot_goes_through_the_types_an_alias_names() {
    let (dir, project) = project_with_function_types();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: Some(&Lists), free_members: &free_members, path: &path };
    let shop = "package shop\nclass Shop(val stock: Int) {\n    fun run(till: Till, desk: Desk) {\n        BODY\n    }\n}\n";
    for (body, expected) in [
        ("till.bill@.", "total"),
        ("till.lines.first()@.", "amount"),
        ("till.bill.lines.first()@.", "amount"),
        ("till.ruled { order, line -> line@. }", "amount"),
        ("till.edit { this@. }", "total"),
        ("till.edit { lines.first()@. }", "amount"),
        ("till.visit(1) { line, at -> line@. }", "amount"),
        ("till.sort { a, b -> b@. }", "amount"),
        ("desk.sort { a, b -> b@. }", "total"),
        ("opened { this@. }", "total"),
        ("till.plain { this@. }", "stock"),
    ] {
        let offered = offered_with(Language::Kotlin, shop, body, known).unwrap_or_default();
        assert!(offered.iter().any(|name| name == expected), "{body}: {offered:?}");
    }
}

/// `fun String.nest()` of a type is only there for a string where `this` is one
/// of that type.
#[test]
fn a_dot_offers_what_this_has_for_the_type() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Router.kt"),
        "package web\nopen class Paths { fun String.root() = this\n    private fun String.kept() = 1 }\nclass Router : Paths() {\n    fun String.nest(by: Nested.() -> Unit): Order = Order()\n    fun Order.route(): Int = 1\n    fun <T> List<T>.all(): T = first()\n}\nclass Nested { fun String.leaf(by: Router.() -> Unit) = 1\n    val depth = 1 }\nclass Order { val total = 1 }\nfun router(by: Router.() -> Unit) { }\n",
    )
    .unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
    let shop = "package web\nclass Shop(val name: String, val orders: List<Order>) {\n    private fun String.mine() = Order()\n    fun run(order: Order) {\n        BODY\n    }\n}\n";
    let offered = |body: &str| offered_with(Language::Kotlin, shop, body, known).unwrap_or_default();

    assert_eq!(offered("name@."), ["mine"]);
    assert_eq!(offered("router { name@. }"), ["mine", "nest", "root"]);
    assert_eq!(offered("order@."), ["total"]);
    assert_eq!(offered("router { order@. }"), ["route", "total"]);
    // The chain goes through them, and `this` in what they are given is told.
    assert_eq!(offered("name.mine()@."), ["total"]);
    assert_eq!(offered("router { name.nest { }@. }"), ["route", "total"]);
    assert_eq!(offered("router { orders.all()@. }"), ["route", "total"]);
    assert_eq!(offered("router { name.nest { this@. } }"), ["depth"]);
    assert_eq!(offered("router { name.nest { name.leaf { this@. } } }"), [""; 0]);
    assert_eq!(offered("router { name.nest { name@. } }"), ["leaf", "mine", "nest", "root"]);
    assert_eq!(offered("name.nest { }@."), [""; 0]);
}

/// The type arguments of `Reply` are nowhere written: what it is given tells
/// them, which can be of a type of another file.
#[test]
fn a_dot_after_a_generic_call_goes_by_the_values_it_is_given() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Reply.java", "package api;\nimport java.util.function.Function;\nclass Reply<T> {\n    T data;\n    Reply(T data) { }\n    static <T> Reply<T> ok(T data) { return null; }\n    static <T> Reply<T> empty() { return null; }\n    <R> Reply<R> turned(Function<T, R> by) { return null; }\n}\n"),
        ("Cell.kt", "package api\nclass Cell<T>(val value: T, val note: String = \"\")\n"),
        ("Shelf.kt", "package shop\nclass Shelf(order: Order) {\n    val cell = Cell(order.customer)\n    fun made() = Reply(cell)\n}\n"),
        ("Order.java", "package shop;\nclass Order {\n    Customer customer;\n    Customer owner() { return null; }\n}\n"),
        ("Customer.java", "package shop;\nclass Customer {\n    int age;\n}\n"),
        ("Plain.java", "package shop;\nclass Plain {\n    int count;\n    Plain(Order order) { }\n}\n"),
        ("Named.java", "package api;\ninterface Named<T> {\n    static <E> Reply<E> of(Named<E> named) { return null; }\n}\n"),
        ("Sorted.java", "package api;\nabstract class Sorted<K, V> implements Named<V> {\n}\n"),
        ("Box.java", "package shop;\nclass Box<T> extends Sorted<String, T> {\n    Box(T data) { }\n}\n"),
        ("Tin.kt", "package shop\nclass Tin<T>(val it: T) : Named<T>\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, shop: &str, body: &str| {
        let source = shop.replace("BODY", &format!("{body}.x;"));
        let end = source.find(".x;").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
        let mut parser = IncrementalParser::new(language).unwrap();
        let items = super::super::dot_completion_candidates(language, parser.parse(&source), &source, end, &receiver, known(Some(&project), None));
        labels(&items.unwrap_or_default())
    };

    let till = "package shop;\nclass Till {\n    void run(Order order) {\n        BODY\n    }\n}\n";
    let java = |body: &str| offered(Language::Java, till, body);
    for body in [
        "new Reply<>(order).data.customer",
        "new Reply<>(order.customer).data",
        "var reply = new Reply<>(order.owner());\n        reply.data",
        "Reply.ok(order).data.owner()",
        "Reply.ok(Reply.ok(order).data).data.customer",
        "Reply.<Customer>empty().data",
        "Reply.ok(order).turned(o -> order.customer).data",
        "new Cell<>(order.customer).getValue()",
        "Named.of(new Box<>(order.customer)).data",
    ] {
        assert_eq!(java(body), ["age"], "{body}");
    }
    assert_eq!(java("new Plain(order)"), ["count"]);
    assert_eq!(java("new Reply<>(nothing)"), ["data", "turned"], "its members all the same");
    assert_eq!(java("Reply.ok(nothing).data"), [""; 0]);

    let shop = "package shop\nclass Shop(val order: Order) {\n    fun run() {\n        BODY\n    }\n}\n";
    let kotlin = |body: &str| offered(Language::Kotlin, shop, body);
    for body in [
        "Reply(order).data.customer",
        "Cell(order.customer).value",
        "Cell(note = \"a\", value = order.customer).value",
        "val cell = Cell(order.customer)\n        cell.value",
        "Shelf(order).cell.value",
        "Shelf(order).made().data.value",
        "Reply.ok(order).data.customer",
        "Reply.empty<Customer>().data",
        "Named.of(Box(order.customer)).data",
        "Named.of(Tin(order.customer)).data",
    ] {
        assert_eq!(kotlin(body), ["age"], "{body}");
    }
    assert_eq!(kotlin("Plain(order)"), ["count"]);

    // `this` of a generic type, and a lambda's before the class around it.
    let own = "package shop;\nclass Own<T> {\n    Customer kept;\n    void run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Java, own, "new Reply<>(this).data.kept"), ["age"]);
    let own = "package shop\nclass Own<T> {\n    val kept: Customer = make()\n    fun run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Kotlin, own, "Reply(this).data.kept"), ["age"]);
    let own = "package shop\nclass Own(val customer: Plain) {\n    fun on(by: Order.() -> Unit) { }\n    fun run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Kotlin, own, "on { customer"), ["age"]);
}

/// What a method gives to the lambda it is called with is told by its
/// declaration, each type on the way in a file of its own.
#[test]
fn a_lambdas_parameter_is_what_the_projects_function_gives_it() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Reply.java", "package api;\nimport java.util.function.*;\nclass Reply<T> extends Base<T> {\n    T data;\n    static <T> Reply<T> ok(T data) { return null; }\n    <R> Reply<R> turned(Function<T, R> by) { return null; }\n    void ruled(Rule<T> rule) { }\n}\n"),
        ("Base.java", "package api;\nclass Base<B> {\n    void inherited(java.util.function.Consumer<B> by) { }\n}\n"),
        ("Rule.java", "package api;\ninterface Rule<V> {\n    boolean test(V value);\n}\n"),
        ("Order.java", "package shop;\nclass Order {\n    Customer customer;\n}\n"),
        ("Customer.java", "package shop;\nclass Customer {\n    int age;\n}\n"),
        ("Cell.kt", "package api\nclass Cell<T>(val value: T) {\n    fun each(by: (T) -> Unit) { }\n}\n"),
        ("Held.java", "package api;\nclass Held<T> {\n    Held(T first, java.util.function.Consumer<T> by) { }\n    static class Part { Part(java.util.function.Consumer<Customer> by) { } }\n}\n"),
        ("Page.kt", "package api\nclass Page<T>(val title: String = \"\", by: Page<T>.(T) -> Unit)\nfun interface Check { fun check(customer: Customer): Boolean }\n"),
        ("Tools.kt", "package shop\nfun <T> held(data: T): Cell<T> = Cell(data)\nfun Order.owner(by: (Customer) -> Unit) { }\nfun <T> T.logged(): T = this\nfun opened(by: (Order) -> Unit) { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let till = "package shop;\nclass Till {\n    void run(Order order, Reply<Customer> reply) {\n        BODY\n    }\n    void own(java.util.function.Consumer<Customer> by) { }\n}\n";
    for body in [
        "reply.turned(c -> c@.);",
        "reply.ruled(c -> c@.);",
        "reply.inherited(c -> { c@. });",
        "Reply.ok(order).turned(o -> o.customer).turned(c -> c@.);",
        "Reply.ok(order).turned(o -> o.customer).data@.",
        "own(c -> c@.);",
        "new Cell<>(order.customer).each(c -> c@.);",
        // Given to what creates a value.
        "new Held<>(order.customer, c -> c@.);",
        "new Held<Customer>(null, c -> { c@. });",
        "new Held.Part(c -> c@.);",
    ] {
        assert_eq!(offered_after(Language::Java, till, body, &project), Some(vec!["age".to_string()]), "{body}");
    }
    for source in [
        "class Mine extends Held<Customer> {\n    Mine() {\n        BODY\n    }\n}\n",
        "class Outer {\n    static class Mine extends Held<Customer> {\n        Mine() {\n            BODY\n        }\n    }\n}\n",
    ] {
        for body in ["super(null, c -> c@.);", "super(null, c -> c@.)", "super(null, c -> { c@. });"] {
            assert_eq!(offered_after(Language::Java, source, body, &project), Some(vec!["age".to_string()]), "{body} {source}");
        }
    }
    let sum = "enum Sum {\n    BODY\n    Sum(int at, java.util.function.Consumer<Customer> by) { }\n    Sum() { AFTER }\n}\n";
    for body in ["ADD(1, c -> c@.);", "ADD(1, c -> { c@. }), LESS(2, c -> { });"] {
        assert_eq!(offered_after(Language::Java, &sum.replace("AFTER", ""), body, &project), Some(vec!["age".to_string()]), "{body}");
    }
    let this = sum.replace("BODY", "ADD;").replace("AFTER", "BODY");
    assert_eq!(offered_after(Language::Java, &this, "this(1, c -> c@.);", &project), Some(vec!["age".to_string()]));

    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let shop = "package shop\nclass Shop(val order: Order, val cell: Cell<Customer>) {\n    fun run() {\n        BODY\n    }\n}\n";
    for body in [
        "cell.each { it@. }",
        "cell.each { c -> c@. }",
        "Cell(order.customer).each { it@. }",
        "held(order.customer).value@.",
        "held(order).value.customer@.",
        "held(order.customer).each { it@. }",
        "order.owner { it@. }",
        "order.customer.logged()@.",
        "opened { it.customer@. }",
        "Held(order.customer) { it@. }",
        "Page<Customer> { it@. }",
        "Page<Customer>(\"a\") { c -> c@. }",
        "Rule<Customer> { it@. }",
        "Held.Part { it@. }",
        "api.Page<Customer> { it@. }",
        "api.Page<Customer>(\"a\") { c -> c@. }",
        "val page = object : Page<Customer>(\"a\", { it@. }) { }",
        "val all: List<Customer> = order.all\n        all.sortedWith(compareBy { it@. })",
    ] {
        let offered = offered_with(Language::Kotlin, shop, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) }).unwrap_or_default();
        assert_eq!(offered.first().map(String::as_str), Some("age"), "{body}: {offered:?}");
    }
    for (source, body) in [
        ("BODY\n", "class Mine : Page<Customer>(\"a\", { it@. })"),
        ("BODY\n", "class Mine(val at: Int) : Page<Customer>(\"a\", { c -> c@. }) { }"),
        ("class Mine : Page<Customer> {\n    BODY\n}\n", "constructor() : super(\"a\", { it@. })"),
        ("class Mine(at: Int, by: (Customer) -> Unit) {\n    BODY\n}\n", "constructor() : this(1, { it@. })"),
        ("enum class Mine(at: Int, by: (Customer) -> Unit) {\n    BODY\n}\n", "ADD(1, { it@. }), LESS(2, { })"),
    ] {
        let offered = offered_with(Language::Kotlin, source, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) }).unwrap_or_default();
        assert_eq!(offered.first().map(String::as_str), Some("age"), "{body}: {offered:?}");
    }
}

/// A builder and what it builds, each in a file of its own.
#[test]
fn this_in_a_lambda_is_what_the_projects_function_makes_it() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Page.kt", "package page\nclass Page : Block() {\n    val title = Title()\n    fun head(by: Head.() -> Unit) { }\n    fun <T> table(rows: List<T>, by: Table<T>.() -> Unit) { }\n}\n"),
        ("Block.kt", "package page\nopen class Block {\n    fun block(by: Block.() -> Unit) { }\n    val depth = Depth()\n}\n"),
        ("Head.kt", "package page\nclass Head {\n    val meta = Title()\n}\n"),
        ("Table.kt", "package page\nclass Table<T> {\n    fun row(by: T.(Int) -> Unit) { }\n}\n"),
        ("Title.kt", "package page\nclass Title {\n    val text = 1\n}\n"),
        ("Depth.kt", "package page\nclass Depth {\n    val level = 1\n}\n"),
        ("Dsl.kt", "package page\nfun page(by: Page.() -> Unit) { }\nfun <T> T.change(by: T.() -> Unit): T = this\nfun title() = Depth()\nfun Page.foot(by: Title.() -> Unit) { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let is_offered = |offered: &Option<Vec<String>>, expected: Option<&str>| match (offered, expected) {
        (Some(names), Some(expected)) => names.iter().any(|name| name == expected),
        (offered, expected) => offered.is_none() && expected.is_none(),
    };
    let shop = "package page\nclass Shop(val titles: List<Title>, val own: Own) {\n    class Own(val stock: Int)\n    fun title() = Title()\n    fun run() {\n        BODY\n    }\n}\nfun Head.alone() {\n    AFTER\n}\n";
    for (body, expected) in [
        ("page { this@. }", Some("title")),
        ("page { title@. }", Some("text")),
        ("page { depth@. }", Some("level")),
        ("page { head { this@. } }", Some("meta")),
        ("page { head { meta@. } }", Some("text")),
        ("page { head { title@. } }", Some("text")),
        ("page { block { block { depth@. } } }", Some("level")),
        ("page { foot { this@. } }", Some("text")),
        ("page { own@. }", Some("stock")),
        // A member of the type around comes before a function of no type.
        ("page { title()@. }", Some("text")),
        ("page { table(titles) { row { this@. } } }", Some("text")),
        ("page { table(titles) { row { at -> text; this@. } } }", Some("text")),
        ("Head().change { meta@. }", Some("text")),
        ("page { titles.forEach { depth@. } }", Some("level")),
        ("page { nothing@. }", None),
    ] {
        let offered = offered_with(Language::Kotlin, shop, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) });
        assert!(is_offered(&offered, expected), "{body}: {offered:?}");
    }
    let alone = shop.replace("BODY", "").replace("AFTER", "BODY");
    for (body, expected) in [("meta@.", "text"), ("page { meta@. }", "text"), ("page { this@. }", "title"), ("title()@.", "level")] {
        let offered = offered_with(Language::Kotlin, &alone, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) });
        assert!(is_offered(&offered, Some(expected)), "{body}: {offered:?}");
    }
}

/// Each type on the way is in a file of its own.
#[test]
fn a_dot_after_a_java_lambda_offers_what_it_returns() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "import java.util.List;\nclass Order {\n    Customer customer;\n    List<Line> lines;\n    Customer getCustomer() { return customer; }\n    static class Line { int amount; }\n}\n"),
        ("Customer.java", "class Customer {\n    String name;\n    Order last;\n}\n"),
        ("Mapper.java", "class Mapper {\n    Dto toDto(Order order) { return null; }\n}\n"),
        ("Dto.java", "record Dto(int total) { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let shop = "import java.util.List;\nclass Shop {\n    List<Order> orders;\n    Mapper mapper;\n    void run() {\n        BODY\n    }\n}\n";
    // The first by name.
    let offered = |body: &str| offered_after(Language::Java, shop, body, &project).map(|names| names[0].clone());

    for (body, expected) in [
        ("orders.stream().map(o -> o.customer).findFirst().get()@.", Some("last")),
        ("orders.stream().map(Order::getCustomer).filter(c -> c@.)", Some("last")),
        ("orders.stream().map(o -> o.customer).map(c -> c.last).toList().get(0)@.", Some("customer")),
        ("orders.stream().flatMap(o -> o.lines.stream()).filter(l -> l@.)", Some("amount")),
        ("orders.stream().map(mapper::toDto).toList().get(0)@.", Some("total")),
        ("orders.stream().map(Dto::new).toList().get(0)@.", Some("total")),
        ("var byCustomer = orders.stream().collect(Collectors.groupingBy(Order::getCustomer)); byCustomer.forEach((c, all) -> c@.);", Some("last")),
        ("orders.stream().collect(Collectors.groupingBy(o -> o@.))", Some("customer")),
        ("orders.stream().map(o -> 1).findFirst().get()@.", None),
    ] {
        assert_eq!(offered(body).as_deref(), expected, "{body}");
    }
}

/// No file declares any of what is offered.
#[test]
fn a_dot_offers_what_lombok_adds_to_a_class() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Entity.java", "import lombok.Getter;\n@Getter\nclass Entity {\n    private Long id;\n}\n"),
        ("Order.java", "import lombok.*;\n@Data @Builder\nclass Order extends Entity {\n    private Customer customer;\n}\n"),
        ("Customer.java", "@lombok.Value\nclass Customer {\n    String name;\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let shop = "class Shop {\n    void run(Order order) {\n        BODY\n    }\n}\n";

    for (body, expected) in [
        ("order@.", &["getCustomer", "setCustomer", "getId"][..]),
        ("order.getCustomer()@.", &["getName"]),
        ("Order@.", &["builder", "OrderBuilder"]),
        ("Order.builder()@.", &["customer", "build"]),
        ("Order.builder().customer(null).build()@.", &["getCustomer", "setCustomer", "getId"]),
        ("Order.OrderBuilder builder = null; builder@.", &["customer", "build"]),
    ] {
        let mut offered = offered_after(Language::Java, shop, body, &project).unwrap_or_default();
        let mut expected = expected.to_vec();
        offered.sort();
        expected.sort();
        assert_eq!(offered, expected, "{body}");
    }
}

/// Each type is in a file of its own, the builders' superclass included.
#[test]
fn a_dot_offers_what_lombok_takes_from_other_types() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Entity.java", "import lombok.experimental.SuperBuilder;\n@SuperBuilder\nabstract class Entity {\n    Long id;\n}\n"),
        ("Sale.java", "import lombok.experimental.SuperBuilder;\n@SuperBuilder\nclass Sale extends Entity {\n    int total;\n}\n"),
        ("Order.java", "import lombok.experimental.*;\n@SuperBuilder @FieldNameConstants\nclass Order extends Sale {\n    Customer customer;\n}\n"),
        ("Customer.java", "import lombok.experimental.Delegate;\nclass Customer {\n    @Delegate(excludes = Closed.class) private Address address;\n    String name;\n}\n"),
        ("Address.java", "class Address extends Place {\n    int number;\n    static void check() { }\n    Street street() { return null; }\n}\n"),
        ("Place.java", "class Place {\n    int floor;\n    int height(int above) { return 0; }\n    Street way() { return null; }\n    Street way(int from) { return null; }\n    Street wall() { return null; }\n}\n"),
        ("Closed.java", "interface Closed extends Walled {\n    Street way();\n}\n"),
        ("Walled.java", "interface Walled {\n    Street wall();\n}\n"),
        ("Street.java", "class Street {\n    String name;\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let shop = "class Shop {\n    void run(Order order, Customer customer) {\n        BODY\n    }\n}\n";
    let of_order = &["customer", "build", "total", "id"][..];

    for (body, expected) in [
        ("Order.builder()@.", of_order),
        ("Order.builder().id(1L)@.", of_order),
        ("Order.builder().id(1L).total(2).customer(null).id(3L)@.", of_order),
        ("Order.builder().id(1L).build()@.", &["customer", "total", "id"]),
        ("Sale.builder().id(1L)@.", &["total", "build", "id"]),
        ("Order.Fields@.", &["customer"]),
        // Neither its fields nor what is static.
        ("customer@.", &["name", "street", "height", "way"]),
        ("customer.way(1)@.", &["name"]),
        ("customer.way()@.", &[]),
        ("customer.street()@.", &["name"]),
        ("customer.number@.", &[]),
    ] {
        let mut offered = offered_after(Language::Java, shop, body, &project).unwrap_or_default();
        let mut expected = expected.to_vec();
        offered.sort();
        expected.sort();
        assert_eq!(offered, expected, "{body}");
    }
}

#[test]
fn a_dot_after_a_kotlin_lambda_offers_what_it_returns() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        // `Line` has no file of its own.
        ("Order.kt", "class Order(val customer: Customer, val lines: List<Line>) {\n    val names = lines.map { it.product }\n}\n\nclass Line(val product: Product)\n"),
        ("Customer.kt", "class Customer(val name: String, val last: Order)\n"),
        ("Product.kt", "class Product(val price: Int)\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    // Nor has `Dto`, which the edited file declares.
    let shop = "class Shop(val orders: List<Order>) {\n    fun run() {\n        BODY\n    }\n}\n\nclass Dto(val total: Int)\n";
    // The first by name.
    let offered = |body: &str| offered_after(Language::Kotlin, shop, body, &project).map(|names| names[0].clone());

    for (body, expected) in [
        ("orders.map { it.customer }.first()@.", Some("last")),
        ("orders.map(Order::customer).forEach { it@. }", Some("last")),
        ("orders.flatMap { it.lines }.forEach { it@. }", Some("product")),
        ("orders.first().lines.map { it.product }.forEach { it@. }", Some("price")),
        ("orders.first().names.first()@.", Some("price")),
        ("orders.map { Dto(1) }.first()@.", Some("total")),
        ("orders.first().customer.last.lines.map { Dto(1) }.first()@.", Some("total")),
        ("orders.groupBy { it.customer }.forEach { (customer, all) -> customer@. }", Some("last")),
        ("orders.first().let { it.customer }@.", Some("last")),
        ("orders.first().customer.apply { this@. }", Some("last")),
        ("orders.first().apply { customer@. }", Some("last")),
        ("with(orders.first().customer) { last@. }", Some("customer")),
        ("orders.map { it.customer }.map { it.last }.map { it.customer }.map { it.last }.map { it.customer }.first()@.", Some("last")),
        ("orders.map { it.nothing }.first()@.", None),
    ] {
        assert_eq!(offered(body).as_deref(), expected, "{body}");
    }
}

/// Knows `java.lang.String`, `java.lang.Object`, `java.util.List`,
/// `java.time.LocalDate` and `org.data.Repository`, whatever their arguments.
struct FakeLibrary;

impl FakeLibrary {
    fn told(type_name: &str) -> &'static [(&'static str, &'static str)] {
        match type_name.split('<').next().unwrap() {
            "java.lang.String" => &[("trim", "java.lang.String"), ("length", "int")],
            "java.lang.Object" => &[("hashCode", "int")],
            "java.util.List" => &[("size", "int"), ("reversed", "java.util.List<E>")],
            "java.time.LocalDate" => &[("getMonth", "java.time.Month"), ("atStartOfDay", "java.time.LocalDateTime")],
            "org.data.Repository" => &[("save", "E"), ("day", "java.time.LocalDate")],
            _ => &[],
        }
    }
}

impl fg_extension::TypeLibrary for FakeLibrary {
    fn has_type(&self, type_name: &str) -> bool {
        !Self::told(type_name).is_empty()
    }

    fn members(&self, _language_id: &str, type_name: &str, view: MemberView) -> Option<Vec<TypeMember>> {
        let told = Self::told(type_name).iter().filter(|_| view != MemberView::Static);
        let members = told.map(|(name, type_text)| TypeMember {
            name: name.to_string(),
            kind: MemberKind::Method,
            type_text: type_text.to_string(),
            params: Vec::new(),
            read_only: false,
            is_common: type_name == "java.lang.Object",
            lambda: None,
        });
        Some(members.collect())
    }

    fn member_type(&self, _language_id: &str, type_name: &str, step: &MemberStep) -> Option<(String, MemberView)> {
        let (_, type_text) = Self::told(type_name).iter().find(|(name, _)| *name == step.name)?;
        let argument = type_name.split_once('<').map_or("?", |(_, rest)| rest.trim_end_matches('>'));
        Some((type_text.replace('E', argument), MemberView::Outside))
    }
}

/// Each type on the way is the project's or a library's.
#[test]
fn a_dot_offers_the_members_of_a_librarys_type() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "import java.time.LocalDate;\nclass Order extends Entity {\n    String name;\n    LocalDate day;\n}\n"),
        ("Entity.java", "class Entity {\n    long id;\n    public int hashCode() { return 1; }\n}\n"),
        ("Orders.java", "import org.data.Repository;\ninterface Orders extends Marker, Repository<Order> {\n    int count();\n}\n"),
        ("Marker.java", "interface Marker {\n    int marked();\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |body: &str, library: Option<&dyn fg_extension::TypeLibrary>| {
        let source = format!("import java.util.List;\nclass Shop {{\n    List<Order> all;\n    void run(Order order, Orders orders) {{\n        {body}.x;\n    }}\n}}\n");
        let receiver = body.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let end = source.find(".x;").unwrap();
        let items = super::super::dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, receiver, known(Some(&project), library))?;
        let state = CompletionState::open(0, items);
        Some(state.visible("", 0).into_iter().map(|item| item.label.clone()).collect::<Vec<_>>())
    };

    for (body, expected) in [
        ("order", &["id", "day", "name", "hashCode"][..]),
        ("order.name", &["trim", "length"]),
        ("order.name.trim()", &["trim", "length"]),
        // `Shop` does not import it.
        ("order.day", &["getMonth", "atStartOfDay"]),
        ("all", &["size", "reversed"]),
        ("all.reversed().get(0)", &["id", "day", "name", "hashCode"]),
        ("orders", &["day", "save", "count", "marked", "hashCode"]),
        ("orders.save(order)", &["id", "day", "name", "hashCode"]),
        ("orders.day()", &["getMonth", "atStartOfDay"]),
        ("this", &["all", "run", "hashCode"]),
    ] {
        assert_eq!(offered(body, Some(&FakeLibrary)).unwrap_or_default(), expected, "{body}");
    }
    assert_eq!(offered("order.name.length()", Some(&FakeLibrary)), None);
    assert_eq!(offered("order.name", None), None);
}

/// Its functions `same` and `other` give the type of the value they are given;
/// it only asks for that of `same`.
struct Generic;

impl fg_extension::TypeLibrary for Generic {
    fn has_type(&self, type_name: &str) -> bool {
        type_name.contains("Samples")
    }

    fn members(&self, _language_id: &str, _type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        None
    }

    fn member_type(&self, _language_id: &str, _type_name: &str, step: &MemberStep) -> Option<(String, MemberView)> {
        let given = step.given.first()?.type_.as_ref()?;
        Some((given.type_name.clone(), MemberView::Outside))
    }

    fn depends_on_arguments(&self, _language_id: &str, _type_name: &str, step: &MemberStep) -> bool {
        step.name == "same"
    }
}

/// `Samples.same(order)` is an `Order` when the library says so.
#[test]
fn a_dot_after_a_call_follows_the_values_it_is_given() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "class Order {\n    Customer customer;\n}\n"),
        ("Customer.java", "class Customer {\n    String name;\n}\n"),
        ("Base.java", "class Base {\n    Customer same(Order order) { return null; }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |head: &str, body: &str| {
        let source = format!("import org.data.Samples;\nimport static org.data.Samples.*;\n{head} {{\n    void run(Order order) {{\n        {body}.x;\n    }}\n}}\n");
        let end = source.find(".x;").unwrap();
        let items = super::super::dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, "", known(Some(&project), Some(&Generic)))?;
        Some(labels(&items))
    };

    for (head, body, expected) in [
        ("class Shop", "Samples.same(order)", Some("customer")),
        ("class Shop", "Samples.same(order.customer)", Some("name")),
        ("class Shop", "Samples.same(Samples.same(order).customer)", Some("name")),
        ("class Shop", "Samples.same(() -> order)", Some("customer")),
        ("class Shop", "Samples.other(order)", None),
        ("class Shop", "Samples.same(nothing)", None),
        ("class Shop", "same(order)", Some("customer")),
        // What the class inherits hides what is imported.
        ("class Shop extends Base", "same(order)", Some("name")),
    ] {
        assert_eq!(offered(head, body), expected.map(|name| vec![name.to_string()]), "{head}: {body}");
    }
}

/// A project of both languages: each file's members in the words of the one
/// being edited, also through a type of the other language on the way.
#[test]
fn a_dot_goes_through_the_other_languages_files() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "Order.java",
            "import java.time.LocalDate;\nimport java.util.List;\npublic class Order extends Entity {\n    private Customer customer;\n    public Customer getCustomer() { return customer; }\n    public LocalDate getDay() { return null; }\n    public String getName() { return null; }\n    public List<Line> getLines() { return null; }\n    public static Order create() { return null; }\n}\n",
        ),
        ("Line.java", "public class Line {\n    public Order getOrder() { return null; }\n}\n"),
        ("Entity.kt", "open class Entity(val id: Long) {\n    var note: String = \"\"\n}\n"),
        (
            "Customer.kt",
            "class Customer(val last: Order) {\n    val untyped = last.customer\n    val seen = last.day\n    companion object {\n        fun nobody(): Customer = TODO()\n    }\n}\n",
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, source: String| {
        let mut parser = IncrementalParser::new(language).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let library: Option<&dyn fg_extension::TypeLibrary> = Some(&FakeLibrary);
        let items = super::super::dot_completion_candidates(language, &tree, &source, end, receiver, known(Some(&project), library))?;
        Some(labels(&items.into_iter().filter(|item| !item.is_common).collect::<Vec<_>>()))
    };
    let kotlin = |body: &str| offered(Language::Kotlin, format!("class Shop {{\n    fun run(order: Order, customer: Customer) {{\n        {body}.x\n    }}\n}}\n"));
    let java = |body: &str| offered(Language::Java, format!("class Shop {{\n    void run(Order order, Customer customer) {{\n        {body}.x;\n    }}\n}}\n"));

    let of_order: &[&str] = &["customer", "day", "id", "lines", "name", "note"];
    let of_customer: &[&str] = &["last", "seen", "untyped"];
    for (body, expected) in [
        ("order", of_order),
        ("order.customer", of_customer),
        ("order.getCustomer()", of_customer),
        ("order.customer.last", of_order),
        ("order.customer.untyped", of_customer),
        ("order.lines.first().order", of_order),
        ("order.lines.map { it.order }.first()", of_order),
        ("Order", &["create"]),
        ("Order.create()", of_order),
        // `Shop` does not import it.
        ("order.day", &["atStartOfDay", "getMonth"]),
    ] {
        assert_eq!(kotlin(body).unwrap_or_default(), expected, "{body}");
    }

    let of_order: &[&str] = &["getCustomer", "getDay", "getId", "getLines", "getName", "getNote", "setNote"];
    let of_customer: &[&str] = &["getLast", "getSeen", "getUntyped"];
    for (body, expected) in [
        ("customer", of_customer),
        ("customer.getLast()", of_order),
        // Its value is written in Kotlin.
        ("customer.getUntyped()", of_customer),
        ("customer.getSeen()", &["atStartOfDay", "getMonth"]),
        ("order.getNote()", &["length", "trim"]),
        ("Customer", &["Companion"]),
        ("Customer.Companion", &["nobody"]),
        ("Customer.Companion.nobody()", of_customer),
        ("customer.last", &[]),
    ] {
        assert_eq!(java(body).unwrap_or_default(), expected, "{body}");
    }
}

/// A library that has `List` and what it extends.
struct Lists;

impl fg_extension::TypeLibrary for Lists {
    fn has_type(&self, type_name: &str) -> bool {
        type_name.starts_with("java.util.List<")
    }

    fn members(&self, _language_id: &str, _type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        None
    }

    fn member_type(&self, _language_id: &str, _type_name: &str, _step: &MemberStep) -> Option<(String, MemberView)> {
        None
    }

    fn type_and_supertypes(&self, _language_id: &str, type_name: &str) -> Vec<String> {
        vec![type_name.to_string(), type_name.replace("List", "Collection")]
    }
}

/// The project the tests of functions declared outside of any type read.
fn project_with_free_members() -> (tempfile::TempDir, fg_core::Project) {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.kt", "package shop\n\nopen class Order(val id: Long) : Entity() {\n    fun close() = Unit\n}\n"),
        ("Entity.kt", "package shop\n\nopen class Entity {\n    val version = 1\n}\n"),
        ("OrderDto.kt", "package shop.api\n\nclass OrderDto(val total: Int)\n"),
        (
            "Mappers.kt",
            "package shop.api\n\nimport shop.Order\n\nfun Order.toDto() = OrderDto(1)\nfun Order.close() = 1\nprivate fun Order.hidden() = 1\nfun List<Order>.toDtos(): List<OrderDto> = map { it.toDto() }\nfun Collection<Order>.oldest(): Order = first()\nfun <T> List<T>.eachAt(by: (at: Int, T) -> Unit) { }\nfun createOrder(id: Long): Order = Order(id)\nval defaultOrder = createOrder(1)\n",
        ),
        ("Entities.kt", "package shop\n\nfun Entity.reload(): Entity = this\nfun Any.describe(): String = toString()\n"),
        ("Shop.kt", "package shop\n\nfun Order.onlyOnDisk() = 1\n"),
        ("Legacy.java", "package shop;\n\npublic class Legacy {\n    public Order getOrder() { return null; }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    (dir, project)
}

/// What `.` after `body` in `Shop.kt` offers, each name with what it imports.
fn offered_with_imports(header: &str, body: &str) -> Vec<String> {
    test_support::install_grammars();
    let (dir, project) = project_with_free_members();
    let source = format!("package shop\n\n{header}\nclass Shop {{\n    fun run(order: Order, orders: List<Order>, legacy: Legacy) {{\n        {body}.x\n    }}\n}}\n");
    let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
    let tree = parser.parse(&source).clone();
    let end = source.find(".x\n").unwrap();
    let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: Some(&Lists), free_members: &free_members, path: &path };
    let items = super::super::dot_completion_candidates(Language::Kotlin, &tree, &source, end, receiver, known).unwrap_or_default();
    items.into_iter().map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect()
}

#[test]
fn a_dot_offers_the_projects_functions_that_extend_the_type() {
    let to_dto = "toDto (shop.api.toDto)";
    let of_order = ["id", "close", "version", "reload", "describe", to_dto];
    let sorted = |names: &[&str]| {
        let mut names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
        names.sort_unstable();
        names
    };
    let offered = |header: &str, body: &str| {
        let mut names = offered_with_imports(header, body);
        names.sort_unstable();
        names
    };
    // Not the `private` one, nor one the edited file no longer has.
    assert_eq!(offered("", "order"), sorted(&of_order));
    // Imported already, by itself or with its package.
    let imported = ["id", "close", "version", "reload", "describe", "toDto"];
    assert_eq!(offered("import shop.api.toDto", "order"), sorted(&imported));
    assert_eq!(offered("import shop.api.*", "order"), sorted(&imported));
    // By the name the import gives it.
    let renamed = ["id", "close", "version", "reload", "describe", "asDto"];
    assert_eq!(offered("import shop.api.toDto as asDto", "order"), sorted(&renamed));
    // Those the file declares itself, `private` too.
    let with_own = [&of_order[..], &["mine"]].concat();
    assert_eq!(offered("private fun Order.mine() = 1", "order"), sorted(&with_own));
    assert_eq!(offered("", "orders"), sorted(&["describe", "eachAt (shop.api.eachAt)", "oldest (shop.api.oldest)", "toDtos (shop.api.toDtos)"]));
    // `Order` has nothing without a value but its own.
    assert_eq!(offered("", "Order"), Vec::<String>::new());
}

#[test]
fn a_chain_goes_through_functions_declared_outside_of_any_type() {
    let has = |header: &str, body: &str, name: &str| {
        let names = offered_with_imports(header, body);
        assert!(names.iter().any(|offered| offered == name), "{header} {body}: {names:?}");
    };
    has("import shop.api.toDto", "order.toDto()", "total");
    // Also before its import is there.
    has("", "order.toDto()", "total");
    has("import shop.api.toDto as asDto", "order.asDto()", "total");
    has("import shop.api.toDto as asDto", "orders.oldest().asDto()", "total");
    has("import shop.api.OrderDto as Dto", "Dto(1)", "total");
    has("import shop.api.OrderDto as Dto\nval last: Dto? = null", "last", "total");
    has("import shop.api.createOrder as made", "made(1)", "id");
    has("", "order.reload()", "version");
    has("", "orders.toDtos().first()", "total");
    has("", "orders.oldest()", "id");
    has("", "orders.map { it.toDto() }.first()", "total");
    has("", "orders.map(Order::toDto).first()", "total");
    has("", "createOrder(1)", "id");
    has("", "createOrder(1).toDto()", "total");
    has("", "defaultOrder", "id");
    has("", "legacy.order.toDto()", "total");
    has("fun make() = Order(1)", "make()", "id");
    has("fun Order.copied() = createOrder(id)", "order.copied()", "id");
    // A value is not what a function without one is called on.
    assert_eq!(offered_with_imports("", "order.createOrder(1)"), Vec::<String>::new());
}

/// A project with functions outside of any type, or in an `object`, and what a
/// file in either language is offered of them.
#[test]
fn a_dot_finds_what_kotlin_declares_outside_of_a_class() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "package shop;\npublic class Order extends Entity {\n    public Line getLine() { return null; }\n}\n"),
        ("Entity.java", "package shop;\npublic class Entity {\n    public long id;\n}\n"),
        ("Line.java", "package shop;\npublic class Line {\n    public int amount;\n}\n"),
        (
            "Mappers.kt",
            "package shop\n\nfun Order.toLine(): Line = line\nfun <T> firstOf(all: List<T>): T = all[0]\nval lastLine: Line = TODO()\nfun List<Entity>.saved(): Line = TODO()\nfun MutableList<Entity>.filled(): Line = TODO()\n",
        ),
        ("Mapping.kt", "package shop\n\nobject Mapping {\n    fun Order.toText(): Line = line\n    fun make() = 1\n}\n"),
        ("Named.kt", "@file:JvmName(\"Lines\")\npackage shop\n\nfun find(): Line = TODO()\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, body: &str| -> Vec<String> {
        let (file, source) = match language {
            Language::Java => ("Shop.java", "package shop;\nimport java.util.List;\nclass Shop {\n    void run(Order order, List<Order> orders) { BODY.x; }\n}\n"),
            _ => ("Shop.kt", "package shop\nclass Shop {\n    fun run(order: Order, orders: List<Order>, all: MutableList<Order>) { BODY.x }\n}\n"),
        };
        let source = source.replace("BODY", body);
        let mut parser = IncrementalParser::new(language).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let free_members = FreeMembers::of_project(language, &project);
        let path = dir.path().join(file);
        let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
        let items = super::super::dot_completion_candidates(language, &tree, &source, end, receiver, known).unwrap_or_default();
        items.into_iter().map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect()
    };

    for (body, expected) in [
        ("MappersKt", &["toLine", "firstOf", "getLastLine", "saved", "filled"][..]),
        ("MappersKt.toLine(order)", &["amount"]),
        ("MappersKt.getLastLine()", &["amount"]),
        ("MappersKt.firstOf(orders)", &["getLine", "id"]),
        ("Lines.find()", &["amount"]),
        ("NamedKt", &[]),
    ] {
        assert_eq!(offered(Language::Java, body), expected, "{body}");
    }
    let has = |body: &str, name: &str| offered(Language::Kotlin, body).iter().any(|offered| offered == name);
    assert!(has("order", "toLine") && has("order", "toText (shop.Mapping.toText)"));
    assert!(has("order.toText()", "amount") && !has("order", "make"));
    // A list of orders is one of entities, but not one that takes them.
    assert!(has("orders", "saved") && has("orders.saved()", "amount"));
    assert!(!has("orders", "filled") && !has("all", "filled"));
    assert_eq!(offered(Language::Kotlin, "MappersKt"), Vec::<String>::new());
}

/// Run with `--release --ignored --nocapture`: how long the project's files
/// take to read, on a thread, and what a typed `.` then costs.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_a_large_projects_free_members() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    let body: String = (0..60).map(|at| format!("    fun member{at}(order: Type{at}): Int = order.id + {at}\n")).collect();
    for file in 0..3000 {
        let functions = format!("\nfun Type{file}.toDto(): Type1 = Type1()\nfun List<Type{file}>.total() = 1\nfun Any.of{file}() = 1\n");
        let functions = if file % 10 == 0 { functions.as_str() } else { "" };
        let source = format!("package shop.p{file}\n\nclass Type{file} {{\n{body}}}\n{functions}");
        std::fs::write(dir.path().join(format!("Type{file}.kt")), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut state = crate::free_members::FreeMembersState::default();
    for round in ["first", "again"] {
        state.tree_changed();
        let start = std::time::Instant::now();
        state.refresh(Language::Kotlin, &project, false);
        let on_the_ui_thread = start.elapsed();
        state.read_now(Language::Kotlin, &project);
        println!("read {round}: {on_the_ui_thread:?} on the UI thread, {:?} in all", start.elapsed());
    }
    let free_members = state.found();
    for body in ["order", "order.toDto()", "order.toDto().toDto().toDto()"] {
        let source = format!("package shop\n\nclass Shop {{\n    fun run(order: Type10) {{\n        {body}.x\n    }}\n}}\n");
        let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x\n").unwrap();
        let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: Path::new("") };
        let mut times: Vec<_> = (0..51)
            .map(|_| {
                let start = std::time::Instant::now();
                let items = super::super::dot_completion_candidates(Language::Kotlin, &tree, &source, end, "", known);
                (start.elapsed(), items.map_or(0, |items| items.len()))
            })
            .collect();
        times.sort_unstable();
        println!("{body}. : {:?}", times[25]);
    }
}

/// What the popup lists once `typed` is typed in a method of a file that names
/// `Order` and `orderId`.
fn offered_for_a_name(filename: &str, language: Language, typed: &str) -> Vec<String> {
    let source = "// Order orderId\nclass Foo {\n    // here\n    |\n}\n";
    let (text, completion) = type_in(filename, language, source, typed, &[], None);
    let caret = text.find("// here\n    ").unwrap() + "// here\n    ".len() + typed.len();
    let listed = |state: CompletionState| state.visible(&text, caret).iter().map(|item| item.label.clone()).collect();
    completion.map(listed).unwrap_or_default()
}

#[test]
fn a_keyword_the_file_has_already_is_offered_once() {
    let (text, completion) = type_in("Foo.java", Language::Java, "package shop;\nclass Foo {\n    // here\n    |\n}\n", "pack", &[], None);
    let caret = text.find("pack\n").unwrap() + "pack".len();
    let listed: Vec<String> = completion.unwrap().visible(&text, caret).iter().map(|item| item.label.clone()).collect();
    assert_eq!(listed, ["package"]);
}

#[test]
fn a_new_variable_is_offered_names_made_from_its_type() {
    let java = |typed: &str| offered_for_a_name("Foo.java", Language::Java, typed);
    assert_eq!(java("Order or"), ["order", "orderId"]);
    assert_eq!(java("List<Order> or"), ["orders", "orderId"]);
    assert_eq!(java("OrderService se"), ["service"], "and not `sealed`");
    assert_eq!(java("Integer in")[0], "integer", "before the keywords");
    assert_eq!(java("return or"), ["orderId", "Order"], "a value, not a name");
    assert!(java("Order so").is_empty(), "no template fits");

    assert_eq!(offered_for_a_name("Foo.kt", Language::Kotlin, "val or"), ["orderId"], "its type comes later");
}

#[test]
fn enter_after_a_name_typed_in_full_starts_a_new_line() {
    let typed_in = |body: &str, typed: &str| {
        let (text, _) = type_in_foo_java(&format!("class Foo {{\n    // Order amount\n    {body}|\n}}\n"), typed, &[], None);
        text
    };
    assert_eq!(typed_in("", "Order order\nx"), "class Foo {\n    // Order amount\n    Order order\n    x\n}\n");
    assert_eq!(typed_in("int a = ", "amount\nx"), "class Foo {\n    // Order amount\n    int a = amount\n    x\n}\n");
    assert_eq!(typed_in("", "Order ord\n x"), "class Foo {\n    // Order amount\n    Order order x\n}\n", "one not finished is accepted");
}

/// A library whose functions have to be imported: `invoke` and two `copy` of
/// its `Http`.
struct Dsl;

impl Dsl {
    fn told(type_name: &str) -> &'static [(&'static str, &'static str)] {
        match type_name {
            "org.web.Http" => &[
                ("url", "org.web.Url"),
                ("org.web.invoke", "org.web.HttpDsl"),
                ("org.old.copy", "org.web.Url"),
                ("org.web.copy", "org.web.Http"),
                ("org.web.url", "org.web.Http"),
            ],
            "org.web.Paint" => &[("org.web.plus", "org.web.Paint"), ("org.web.getValue", "org.web.Url"), ("org.web.setValue", "org.web.Url")],
            "org.web.HttpDsl" => &[("csrf", "org.web.Url"), ("org.web.token", "org.web.Url")],
            "org.web.Url" => &[("host", "")],
            _ => &[],
        }
    }

    fn member(name: &str) -> TypeMember {
        TypeMember {
            name: name.to_string(),
            kind: MemberKind::Method,
            type_text: String::new(),
            params: Vec::new(),
            read_only: false,
            is_common: false,
            lambda: None,
        }
    }
}

impl fg_extension::TypeLibrary for Dsl {
    fn has_type(&self, type_name: &str) -> bool {
        !Self::told(type_name).is_empty()
    }

    fn members(&self, _language_id: &str, type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        Some(Self::told(type_name).iter().filter(|(name, _)| !name.contains('.')).map(|(name, _)| Self::member(name)).collect())
    }

    fn member_type(&self, _language_id: &str, type_name: &str, step: &MemberStep) -> Option<(String, MemberView)> {
        let (_, type_text) = Self::told(type_name).iter().find(|(name, _)| *name == step.name)?;
        Some((type_text.to_string(), MemberView::Outside))
    }

    fn extending(&self, _language_id: &str, type_name: &str, name: Option<&str>) -> Vec<FreeMember> {
        let told = Self::told(type_name).iter().filter_map(|(qualified_name, _)| {
            let (_, own) = qualified_name.rsplit_once('.')?;
            Some(FreeMember {
                member: Self::member(own),
                extends: vec![type_name.to_string()],
                receiver: String::new(),
                type_parameters: Vec::new(),
                qualified_name: qualified_name.to_string(),
                visibility: Visibility::Everywhere,
                holder: None,
            })
        });
        told.filter(|free| name.is_none_or(|name| free.member.name == name)).collect()
    }
}

#[test]
fn a_dot_goes_through_the_functions_a_library_has_to_import() {
    test_support::install_grammars();
    let offered = |imports: &str, body: &str| {
        let source = format!("package shop\n\nimport org.web.Http\n{imports}\nclass Shop {{\n    fun run(http: Http) {{\n        {body}\n    }}\n}}\n");
        let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let items = super::super::dot_completion_candidates(Language::Kotlin, &tree, &source, end, receiver, known(None, Some(&Dsl)));
        let items = items.unwrap_or_default().into_iter();
        items.map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect::<Vec<_>>()
    };

    // A member of the type's own is the one meant.
    let of_http = ["url", "invoke (org.web.invoke)", "copy (org.old.copy)", "copy (org.web.copy)"];
    assert_eq!(offered("", "http.x"), of_http);
    // One at hand hides the others of its name.
    assert_eq!(offered("import org.web.copy\n", "http.x"), ["url", "copy", "invoke (org.web.invoke)"]);
    assert_eq!(offered("import org.web.*\n", "http.x"), ["url", "invoke", "copy"]);
    for (imports, body, expected) in [
        ("import org.web.copy", "http.copy().x", &["url", "copy", "invoke (org.web.invoke)"][..]),
        ("import org.old.copy", "http.copy().x", &["host"]),
        ("import org.web.invoke", "http { this.x }", &["csrf", "token (org.web.token)"]),
        // Also before its import is there.
        ("", "http { this.x }", &["csrf", "token (org.web.token)"]),
        ("import org.web.invoke", "http { csrf().x }", &["host"]),
        ("import org.web.invoke", "http { token().x }", &["host"]),
        ("", "http.missing().x", &[]),
    ] {
        assert_eq!(offered(imports, body), expected, "{imports}: {body}");
    }
}

#[test]
fn a_function_that_extends_a_type_can_be_imported_where_it_is_called() {
    test_support::install_grammars();
    let offered = |imports: &str, body: &str| {
        let marked = format!("package shop\n\nimport org.web.Http\n{imports}\nclass Shop {{\n    fun run(http: Http, paint: org.web.Paint) {{\n        {body}\n    }}\n}}\n");
        let byte = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
        let tree = parser.parse(&source).clone();
        super::super::extension_imports(Language::Kotlin, &tree, &source, byte, known(None, Some(&Dsl)))
    };
    for (imports, body, expected) in [
        ("", "http.|copy()", &["org.old.copy", "org.web.copy"][..]),
        ("", "|http { csrf() }", &["org.web.invoke"]),
        ("import org.web.invoke", "http { |token() }", &["org.web.token"]),
        // It has one already.
        ("import org.web.copy", "http.|copy()", &[]),
        ("import org.web.invoke", "|http { csrf() }", &[]),
        ("", "http.|url", &[]),
        ("", "|http.copy()", &[]),
        ("", "missing.|copy()", &[]),
        ("", "paint |+ 1", &["org.web.plus"]),
        ("", "paint |- 1", &[]),
        ("", "var own |by paint", &["org.web.getValue", "org.web.setValue"]),
        ("import org.web.getValue", "var own |by paint", &["org.web.setValue"]),
        ("import org.web.getValue", "val own |by paint", &[]),
    ] {
        assert_eq!(offered(imports, body), expected, "{imports}: {body}");
    }
}

#[test]
fn a_word_alone_is_offered_what_each_this_around_it_has() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Store.java", "class Store {\n    protected Order last;\n    private int hidden;\n    static int COUNT;\n    Order findLast(int id) { return null; }\n    void close() { }\n}\n"),
        ("Order.java", "class Order {\n    int total;\n    void close(int by) { }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, source: String| {
        let mut parser = IncrementalParser::new(language).unwrap();
        let tree = parser.parse(&source).clone();
        let byte = source.find("xx").unwrap();
        let items = super::super::implicit_members(language, &tree, &source, byte, known(Some(&project), Some(&Dsl))).into_iter();
        items.map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect::<Vec<_>>()
    };

    let java = |member: &str| offered(Language::Java, format!("class Shop extends Store {{\n    int own;\n    {member}\n}}\n"));
    assert_eq!(java("void run() {\n        xx\n    }"), ["own", "run", "last", "COUNT", "findLast", "close"]);
    assert_eq!(java("void run(xx order) { }"), Vec::<String>::new());

    let kotlin = |body: &str| {
        offered(Language::Kotlin, format!("import org.web.Http\nimport org.web.invoke\n\nclass Till(val http: Http) : Store() {{\n    fun run(order: Order) {{\n        {body}\n    }}\n}}\n"))
    };
    // `COUNT` is no value's: it is told apart from what the store has.
    let of_till = ["http", "run", "last", "findLast", "close", "COUNT"];
    assert_eq!(kotlin("xx"), of_till);
    assert_eq!(kotlin("http { xx }"), [&["csrf", "token (org.web.token)"][..], &of_till].concat());
    // Without its import `http { }` is no call, so what is in it brings it.
    let without = offered(Language::Kotlin, "import org.web.Http\n\nclass Till(val http: Http) {\n    fun run() { http { xx } }\n}\n".to_string());
    assert_eq!(without, ["csrf (org.web.invoke)", "token (org.web.token)", "http", "run"]);
    // The nearest one's `close` is the one meant.
    assert_eq!(kotlin("order.apply { xx }"), [&["total", "close"][..], &of_till[..4], &["COUNT"]].concat());
}

/// `@Nested` tests, objects made in place and static methods: what the types
/// around have, and what those extend, is there too.
#[test]
fn a_word_in_a_nested_type_is_offered_what_the_types_around_it_have() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("WebTest.java", "class WebTest implements Limits {\n    protected Mvc mvc;\n    protected static int PORT;\n    static Mvc open() { return null; }\n    enum Mode { FAST }\n}\n"),
        ("Limits.java", "interface Limits {\n    int LOW = 1;\n    static void check() { }\n}\n"),
        ("Mvc.java", "class Mvc {\n    Mvc perform(int id) { return this; }\n}\n"),
        ("Page.kt", "open class Page {\n    val title = \"\"\n    companion object {\n        const val SIZE = 20\n        fun first(): Mvc = Mvc()\n    }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let parsed = |language: Language, source: &str| {
        let byte = source.find("xx").unwrap();
        (IncrementalParser::new(language).unwrap().parse(source).clone(), byte)
    };
    let alone = |language: Language, source: String| {
        let (tree, byte) = parsed(language, &source);
        let items = super::super::implicit_members(language, &tree, &source, byte, known(Some(&project), None)).into_iter();
        items.map(|item| item.label).collect::<Vec<_>>()
    };

    let java = |member: &str| alone(Language::Java, format!("class ShopTest extends WebTest {{\n    int own;\n    {member}\n}}\n"));
    let of_test = ["own", "mvc", "PORT", "open", "LOW", "Mode"];
    assert_eq!(java("class Paid { void run() { xx } }"), [&["run"][..], &of_test[..5], &["Paid", "Mode"]].concat());
    // Of a type without a value of the one around it.
    assert_eq!(java("static class Paid { void run() { xx } }"), ["run", "Paid", "PORT", "open", "Mode", "LOW"]);
    assert_eq!(java("static void run() { xx }"), ["run", "PORT", "open", "Mode", "LOW"]);

    // Only from inside the type can its `private` ones be named.
    assert_eq!(java("private static int kept; void run() { xx }")[..3], ["own", "kept", "run"]);
    assert_eq!(java("private static int kept; static void run() { xx }")[..2], ["kept", "run"]);
    assert_eq!(java("private static int kept; static class Paid { void run() { xx } }")[..2], ["run", "kept"]);

    let kotlin = |member: &str| alone(Language::Kotlin, format!("class Till : Page() {{\n    val own = 1\n    {member}\n}}\n"));
    assert_eq!(kotlin("fun run() { xx }"), ["own", "run", "title", "SIZE", "first"]);
    assert_eq!(kotlin("inner class Paid { fun pay() { xx } }"), ["pay", "own", "title", "Paid", "SIZE", "first"]);
    assert_eq!(kotlin("companion object { fun open() { xx } }"), ["open", "SIZE", "first"]);

    // After a dot, and in the parameters popup.
    let after_dot = |language: Language, source: String| {
        let (tree, byte) = parsed(language, &source);
        let line = &source[..byte - 1];
        let receiver = &line[line.rfind(|c: char| !c.is_alphanumeric()).map_or(0, |at| at + 1)..];
        let items = super::super::dot_completion_candidates(language, &tree, &source, byte - 1, receiver, known(Some(&project), None));
        items.unwrap_or_default().into_iter().filter(|item| !item.is_common).map(|item| item.label).collect::<Vec<_>>()
    };
    let java = |body: &str| after_dot(Language::Java, format!("class ShopTest extends WebTest {{\n    class Paid {{ void run() {{ {body} }} }}\n}}\n"));
    assert_eq!(java("mvc.xx"), ["perform"]);
    assert_eq!(java("open().perform(1).xx"), ["perform"]);
    assert_eq!(java("ShopTest.xx"), ["Paid", "PORT", "open", "Mode", "LOW"]);
    let kotlin = |body: &str| after_dot(Language::Kotlin, format!("class Till : Page() {{\n    inner class Paid {{ fun run() {{ {body} }} }}\n}}\n"));
    assert_eq!(kotlin("first().xx"), ["perform"]);
    // Kotlin does not hand down what a companion has.
    assert_eq!(kotlin("Till.xx"), ["Paid"]);
}

/// `T` of a type in another file is told by a name that only the edited file's
/// `import java.time.*` puts in a package.
#[test]
fn a_type_argument_of_a_whole_package_imported_is_found() {
    struct Dates;
    impl fg_extension::TypeLibrary for Dates {
        fn has_type(&self, type_name: &str) -> bool {
            type_name == "java.time.LocalDate"
        }
        fn members(&self, _: &str, type_name: &str, _: MemberView) -> Option<Vec<syntax::TypeMember>> {
            let day = syntax::TypeMember {
                name: "day".to_string(),
                kind: syntax::MemberKind::Field,
                type_text: "int".to_string(),
                params: Vec::new(),
                read_only: true,
                is_common: false,
                lambda: None,
            };
            self.has_type(type_name).then(|| vec![day])
        }
        fn member_type(&self, _: &str, _: &str, _: &fg_extension::MemberStep) -> Option<(String, MemberView)> {
            None
        }
    }
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Reply.java"), "package shop;\npublic class Reply<T> {\n    public T data;\n}\n").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let found = |import: &str| {
        let source = format!("package shop;\nimport {import};\nclass Till {{\n    void run(Reply<LocalDate> reply) {{\n        reply.data.x;\n    }}\n}}\n");
        let end = source.find(".x;").unwrap();
        let items = super::super::dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, "data", known(Some(&project), Some(&Dates)));
        labels(&items.unwrap_or_default())
    };
    assert_eq!(found("java.time.*"), ["day"]);
    assert_eq!(found("java.time.LocalDate"), ["day"]);
    assert_eq!(found("java.util.*"), Vec::<String>::new());
}
