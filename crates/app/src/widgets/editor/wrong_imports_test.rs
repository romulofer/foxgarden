use std::sync::Arc;

use fg_core::Project;
use fg_extension::{MemberView, MemberStep, TypeLibrary, TypeMember};
use syntax::{IncrementalParser, MemberKind};

use super::*;
use crate::free_members::FreeMembers;

const TYPES: &[&str] = &["java.lang.Object", "java.util.List", "java.util.Map", "java.util.Map.Entry", "java.util.Arrays"];

/// `Arrays` has a static `asList` and, as every type here, `equals` of a value.
struct Library;

impl TypeLibrary for Library {
    fn has_type(&self, type_name: &str) -> bool {
        TYPES.contains(&type_name)
    }

    fn has_package(&self, name: &str) -> bool {
        matches!(name, "java.lang" | "java.util" | "kotlin.math")
    }

    fn has_all_of(&self, owner: &str) -> bool {
        owner == "java.util"
    }

    fn members(&self, _: &str, type_name: &str, view: MemberView) -> Option<Vec<TypeMember>> {
        let member = |name: &str| TypeMember {
            name: name.to_string(),
            kind: MemberKind::Method,
            type_text: String::new(),
            params: Vec::new(),
            read_only: true,
            is_common: false,
            lambda: None,
        };
        let is_by_name = matches!(view, MemberView::Static | MemberView::StaticInside | MemberView::InheritedStatic);
        let statics = (type_name == "java.util.Arrays").then(|| member("asList"));
        Some(statics.into_iter().chain((!is_by_name).then(|| member("equals"))).collect())
    }

    fn member_type(&self, _: &str, _: &str, _: &MemberStep) -> Option<(String, MemberView)> {
        None
    }

    fn has_function(&self, _: &str, name: &str) -> bool {
        name == "kotlin.math.max"
    }
}

const FILES: &[(&str, &str)] = &[
    ("Order.java", "package shop.data;\npublic class Order {\n    public static int MAX = 1;\n    public int id;\n    public static Order of() { return null; }\n    public void pay() { }\n    public enum Status { OPEN }\n}\n"),
    ("Special.java", "package shop.data;\npublic class Special extends Order {\n}\n"),
    ("Odd.java", "package shop.data;\npublic class Odd extends Unknown {\n}\n"),
    ("Mappers.kt", "package shop.mappers\n\nfun toDto() = 1\n\nobject Keys {\n    const val NAME = \"\"\n    fun make() = 1\n}\n"),
];

/// What is wrong with the one import `written`, and what its quick fix makes of
/// it.
fn told_of(language: Language, package: &str, written: &str, has_all_libraries: bool) -> Option<(String, Option<String>)> {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in FILES {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    let names = AllNames { library: Arc::new(Library), free_members: Arc::new(FreeMembers::of_project(language, &project)), is_complete: true, has_all_libraries };
    let is_java = language == Language::Java;
    let path = dir.path().join(if is_java { "Edited.java" } else { "Edited.kt" });
    let end = if is_java { ";" } else { "" };
    let text = format!("package {package}{end}\nimport {written}{end}\nclass Edited {{ }}\n");
    let mut parser = IncrementalParser::new(language).unwrap();
    let types = TypesByName::new(language, parser.parse(&text), &text, Some(&*names.library), &names.free_members, &path);
    let mut found = wrong_imports(&types, &path, &names);
    assert!(found.marks.len() <= 1);
    let mark = found.marks.pop()?;
    let named = written.trim_start_matches("static ").trim_end_matches(".*");
    assert_eq!(&text[mark.range.clone()], named);
    let fixed = found.fixes.pop().map(|fix| {
        assert_eq!(fix.at, mark.range);
        let fixed = fg_extension::apply_save_edits(&text, &fix.edits).unwrap();
        fixed.lines().nth(1).unwrap().trim_start_matches("import ").trim_end_matches(';').to_string()
    });
    Some((mark.message, fixed))
}

fn java(written: &str) -> Option<(String, Option<String>)> {
    told_of(Language::Java, "shop", written, true)
}

#[test]
fn imports_of_what_there_is_are_right() {
    for written in [
        "java.util.List", "java.util.*", "java.util.Map.Entry", "java.util.Map.*", "static java.util.Map.Entry", "static java.util.Arrays.asList",
        "static java.util.Arrays.*", "shop.data.Order", "shop.data.*", "shop.data.Order.Status", "static shop.data.Order.MAX", "static shop.data.Order.of",
        "static shop.data.Order.Status.OPEN", "static shop.data.Order.Status.valueOf", "static shop.data.Special.of", "static shop.mappers.Keys.NAME",
        "static shop.mappers.MappersKt.toDto",
        // Its supertype may have it.
        "static shop.data.Odd.of",
        // Libraries' members with a `$` are not listed.
        "static java.util.Arrays.$",
        "shop.R",
    ] {
        assert_eq!(java(written), None, "{written}");
    }
}

#[test]
fn a_member_that_is_not_static_cannot_be_imported() {
    for (written, name, type_name) in [
        ("static shop.data.Order.pay", "pay", "Order"),
        ("static shop.data.Order.id", "id", "Order"),
        ("static shop.data.Special.pay", "pay", "Special"),
        ("static java.util.List.equals", "equals", "List"),
        ("static shop.mappers.Keys.make", "make", "Keys"),
    ] {
        assert_eq!(java(written), Some((msg::import_is_not_static(name, type_name), None)), "{written}");
    }
    assert_eq!(java("static shop.data.Order.nothing"), Some((msg::import_has_no_member("nothing", "Order"), None)));
}

#[test]
fn a_type_and_a_static_member_are_imported_each_in_its_way() {
    let fixed = |text: &str| Some(text.to_string());
    assert_eq!(java("static java.util.List"), Some((msg::import_is_a_type("List"), fixed("java.util.List"))));
    assert_eq!(java("static java.util.*"), Some((msg::import_is_a_package("java.util"), fixed("java.util.*"))));
    assert_eq!(java("java.util.Arrays.asList"), Some((msg::import_is_a_static_member("asList", "Arrays"), fixed("static java.util.Arrays.asList"))));
}

#[test]
fn what_is_nowhere_is_marked_where_all_libraries_are_known() {
    for has_all_libraries in [true, false] {
        let told = told_of(Language::Java, "shop", "java.util.Lisst", has_all_libraries);
        assert_eq!(told, Some((msg::import_not_found("java.util.Lisst"), None)), "no library may have it");
    }
    for written in ["org.lib.Order", "org.lib.*", "static org.lib.Order.of", "java.util.List.nothing"] {
        let named = written.trim_start_matches("static ").trim_end_matches(".*");
        assert_eq!(java(written), Some((msg::import_not_found(named), None)), "{written}");
        assert_eq!(told_of(Language::Java, "shop", written, false), None, "{written}");
    }
}

#[test]
fn a_kotlin_import_is_wrong_where_a_known_package_lacks_it() {
    let kotlin = |written: &str| told_of(Language::Kotlin, "shop", written, true).map(|(message, _)| message);
    for written in ["kotlin.math.max", "shop.mappers.toDto", "shop.mappers.Keys.make", "shop.data.Order", "platform.UIKit.UIView", "java.util.*"] {
        assert_eq!(kotlin(written), None, "{written}");
    }
    assert_eq!(kotlin("kotlin.math.maxx"), Some(msg::import_not_found("kotlin.math.maxx")));
    assert_eq!(kotlin("shop.data.Ordr"), Some(msg::import_not_found("shop.data.Ordr")));
}
