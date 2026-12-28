use fg_core::{Language, Project};
use syntax::IncrementalParser;

use super::*;
use crate::free_members::FreeMembers;

/// All that every type extends.
struct Objects;

impl fg_extension::TypeLibrary for Objects {
    fn has_type(&self, type_name: &str) -> bool {
        type_name == "java.lang.Object"
    }

    fn members(&self, _: &str, _: &str, _: syntax::MemberView) -> Option<Vec<syntax::TypeMember>> {
        None
    }

    fn member_type(&self, _: &str, _: &str, _: &syntax::MemberStep) -> Option<(String, syntax::MemberView)> {
        None
    }
}

/// What is marked in `text`, a Java file next to `others`.
fn marked(text: &str, others: &[(&str, &str)]) -> Vec<String> {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in others {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    let free_members = FreeMembers::of_project(Language::Java, &project);
    let mut parser = IncrementalParser::new(Language::Java).unwrap();
    let path = dir.path().join("Edited.java");
    let types = TypesByName::new(Language::Java, parser.parse(text), text, Some(&Objects), &free_members, &path);
    marks(&types).into_iter().map(|mark| text[mark.range].to_string()).collect()
}

#[test]
fn what_a_static_method_names_of_a_value_is_marked() {
    for (text, expected) in [
        ("class TwoSum { public static void main(String[] a) { twoSum(a); } int[] twoSum(String[] a) { return null; } }", vec!["twoSum"]),
        ("class A { int count; static int all; static void main() { count = all; } }", vec!["count"]),
        ("class A { static void main() { go(); new A().run(); } static void go() { } void run() { go(); } }", vec![]),
        // Told apart by kind, and one of two is enough.
        ("class A { int size; static int size() { return 1; } static void main() { size(); } }", vec![]),
        ("class A { static void main() { go(); } void go() { } static void go(int a) { } }", vec![]),
        // Of nothing here: imported, or a mistake of another kind.
        ("import static java.util.Arrays.asList;\nclass A { static void main() { asList(); } }", vec![]),
        ("class A { void go() { } static class B { void run() { go(); } } }", vec!["go"]),
        ("class A { void go() { } static class B { void go() { } void run() { go(); } } }", vec![]),
    ] {
        assert_eq!(marked(text, &[]), expected, "{text}");
    }
}

#[test]
fn what_a_type_inherits_counts() {
    let base = [("Base.java", "class Base { void go() { } static void stay() { } }")];
    assert_eq!(marked("class A extends Base { static void main() { go(); stay(); } }", &base), ["go"]);
    // It may have a static one.
    assert_eq!(marked("class A extends Unknown { void go() { } static void main() { go(); } }", &base), Vec::<String>::new());
}

#[test]
fn the_message_names_the_type() {
    test_support::install_grammars();
    let text = "class A { static class B { void go() { } static void main() { go(); } } }";
    let mut parser = IncrementalParser::new(Language::Java).unwrap();
    let free_members = FreeMembers::default();
    let types = TypesByName::new(Language::Java, parser.parse(text), text, Some(&Objects), &free_members, std::path::Path::new("A.java"));
    let [mark] = marks(&types).try_into().unwrap();
    assert_eq!(mark.message, msg::not_static_here("go", "B"));
}
