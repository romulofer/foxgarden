use fg_core::Project;
use fg_extension::{FreeMember, MemberStep, MemberView, TypeMember, Visibility};

use super::*;

/// Has `java.lang.IllegalStateException` and a function, for names that start
/// with an `I` alone, as a real one does.
struct Library;

impl TypeLibrary for Library {
    fn has_type(&self, _: &str) -> bool {
        false
    }
    fn members(&self, _: &str, _: &str, _: MemberView) -> Option<Vec<TypeMember>> {
        None
    }
    fn member_type(&self, _: &str, _: &str, _: &MemberStep) -> Option<(String, MemberView)> {
        None
    }
    fn names(&self, _: &str, typed: &str, _: usize) -> Vec<FreeMember> {
        let found = [("java.lang.IllegalStateException", MemberKind::Type), ("a.Util.IllegalState", MemberKind::Method)];
        found.into_iter().filter(|_| typed.starts_with('I')).map(|(name, kind)| named(name, kind)).collect()
    }
}

fn named(qualified_name: &str, kind: MemberKind) -> FreeMember {
    let name = qualified_name.rsplit('.').next().unwrap().to_string();
    FreeMember {
        member: TypeMember { name, kind, type_text: String::new(), params: Vec::new(), read_only: true, is_common: false, lambda: None },
        extends: Vec::new(),
        receiver: String::new(),
        type_parameters: Vec::new(),
        qualified_name: qualified_name.to_string(),
        visibility: Visibility::Everywhere,
        holder: None,
    }
}

#[test]
fn names_come_from_the_project_and_its_libraries_by_the_start_of_either_part() {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    let orders = "package shop;\n\npublic class Orders {\n    static class IllegalOrder extends RuntimeException {\n    }\n}\n";
    test_support::write_file(dir.path(), "Orders.java", orders);
    test_support::write_file(dir.path(), "Lost.kt", "package shop\n\nclass IllegalLine : RuntimeException()\n");
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    let of_project = FreeMembers::of_project(Language::Java, &project);
    let names = |typed: &str| names_for(typed, Language::Java, &of_project, Some(&Library));

    assert_eq!(names("Illegal"), ["shop.IllegalLine", "shop.Orders.IllegalOrder", "java.lang.IllegalStateException"]);
    assert_eq!(names("illegalst"), ["java.lang.IllegalStateException"]);
    assert_eq!(names("java.lang.Illegal"), ["java.lang.IllegalStateException"]);
    assert_eq!(names("Orders.Illegal"), ["shop.Orders.IllegalOrder"]);
    assert!(names("rders.Illegal").is_empty());
    assert!(names("java.").is_empty());
    assert!(names("").is_empty());
}

#[test]
fn one_that_is_not_known_has_to_be_named_in_full() {
    for full in ["shop.Lost", "shop.Orders$Lost", "shop.Orders.Lost"] {
        assert!(is_full_name(full), "{full}");
    }
    for other in ["Lost", "shop.", ".Lost", "shop..Lost", "shop.Lost ex", "shop.*", "shop.1"] {
        assert!(!is_full_name(other), "{other}");
    }
}
