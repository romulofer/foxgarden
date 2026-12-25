//! The members listed after a dot, asked for directly.

use fg_core::Language;
use syntax::{IncrementalParser, Tree};

use super::{dot_completion_candidates, labels, tree_of};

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

pub(super) fn kotlin_tree_of(source: &str) -> Tree {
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
