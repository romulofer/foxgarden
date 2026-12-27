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
    let of_language = ["IllegalWord", "io.IllegalLine"].map(str::to_string);
    let names = |typed: &str| names_for(typed, Language::Java, Path::new(""), &of_project, &of_language, Some(&Library));

    let all = ["shop.IllegalLine", "shop.Orders.IllegalOrder", "IllegalWord", "io.IllegalLine", "java.lang.IllegalStateException"];
    assert_eq!(names("Illegal"), all);
    assert_eq!(names("illegalWord")[0], "IllegalWord");
    assert_eq!(names("IllegalLine")[..2], ["shop.IllegalLine", "io.IllegalLine"]);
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

#[test]
fn a_language_read_for_no_other_reason_has_its_types_read_for_the_names() {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    test_support::write_file(dir.path(), "orders.py", "class Missing(LookupError): ...\n");
    test_support::write_file(dir.path(), "net.py", "class KeyErrors(Exception): ...\n");
    // An interpreter that cannot be started, so that no library is there.
    for python in [".venv/bin/python", ".venv/Scripts/python.exe"] {
        test_support::write_file(dir.path(), python, "");
    }
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    let python = Language::new("python");
    let mut known = ConfigPropertiesState::default();
    known.free_members.refresh(python, &project, true);
    assert!(!known.free_members.reading(), "an edit needs none of them");
    known.free_members.refresh_types(python, &project);
    while known.free_members.reading() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        known.free_members.poll();
    }
    let adapter = test_support::languages().debug_adapter_of("python").unwrap();
    let names = |typed: &str| names_for(typed, python, Path::new(""), &known.free_members.found(), &adapter.known_exceptions, None);
    assert_eq!(names("Missi"), ["orders.Missing"]);
    assert_eq!(names("keyerr"), ["net.KeyErrors", "KeyError"]);
    assert_eq!(names("KeyError"), ["KeyError", "net.KeyErrors"], "the one of just that name");
}
