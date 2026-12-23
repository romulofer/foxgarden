//! Annotations offered after an `@`, and the import each gets, with no
//! language server running.

use super::super::*;
use super::common_test::*;
use super::completion_test::{type_in, type_in_foo_java, visible_labels};

const SOURCE: &str = "package a;\n\n|\nclass Foo {}\n";

/// The file after typing `typed` above its class.
fn typed(typed: &str) -> String {
    typed_in(SOURCE, typed)
}

fn typed_in(source: &str, typed: &str) -> String {
    type_in_foo_java(source, typed, &[], None).0
}

/// `SOURCE` with `import` added and `above` written above its class.
fn with_import(import: &str, above: &str) -> String {
    format!("package a;\n\nimport {import};\n\n{above}\nclass Foo {{}}\n")
}

/// The qualified names the popup shows once `typed` is typed above the class,
/// in its order.
fn offered(typed: &str) -> Vec<String> {
    let (text, completion) = type_in_foo_java(SOURCE, typed, &[], None);
    let caret = text.find(typed).unwrap() + typed.len();
    let state = completion.expect("the popup is open");
    state.visible(&text, caret).iter().filter_map(|item| item.detail.clone()).collect()
}

/// The text after typing `typed` in `source`, then Escape, then Enter.
fn typed_dismissed_and_new_line(source: &str, typed: &str) -> String {
    let caret = source.find('|').unwrap();
    let source = source.replace('|', "");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut frames = typed_frames(typed);
    frames.push(vec![key_event(egui::Key::Escape)]);
    frames.extend(typed_frames("\nx"));
    typing_session(
        &mut doc,
        &mut parsed(Language::Java, &source),
        None,
        &mut None,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        caret,
        frames,
    );
    doc.buffer.to_string()
}

const LOMBOK: [&str; 18] = [
    "lombok.Data",
    "lombok.Getter",
    "lombok.Setter",
    "lombok.ToString",
    "lombok.EqualsAndHashCode",
    "lombok.NoArgsConstructor",
    "lombok.RequiredArgsConstructor",
    "lombok.AllArgsConstructor",
    "lombok.Builder",
    "lombok.With",
    "lombok.NonNull",
    "lombok.SneakyThrows",
    "lombok.extern.slf4j.Slf4j",
    "lombok.extern.log4j.Log4j2",
    "lombok.experimental.SuperBuilder",
    "lombok.experimental.Accessors",
    "lombok.experimental.FieldDefaults",
    "lombok.experimental.UtilityClass",
];

const SPRING_VALUE: &str = "org.springframework.beans.factory.annotation.Value";

#[test]
fn accepting_a_lombok_annotation_imports_it_without_a_server() {
    assert_eq!(typed("@Da\n"), with_import("lombok.Data", "@Data"));
    for path in LOMBOK {
        let name = path.rsplit('.').next().unwrap();
        assert_eq!(typed(&format!("@{name}\n")), with_import(path, &format!("@{name}")), "{path}");
    }
}

#[test]
fn a_lombok_annotation_typed_to_its_end_is_imported() {
    for path in LOMBOK {
        let name = path.rsplit('.').next().unwrap();
        assert_eq!(typed(&format!("@{name} ")), with_import(path, &format!("@{name} ")), "{path}");
    }
}

/// With the popup dismissed, Enter starts a line instead of accepting. The
/// `x` typed after it shows that the caret moved along with the import.
#[test]
fn an_annotation_followed_by_a_new_line_is_imported() {
    for path in LOMBOK {
        let name = path.rsplit('.').next().unwrap();
        let text = typed_dismissed_and_new_line(SOURCE, &format!("@{name}"));
        assert_eq!(text, with_import(path, &format!("@{name}\nx")), "{path}");
    }
    let text = typed_dismissed_and_new_line("package a;\n\nclass Foo {\n    |\n    int a;\n}\n", "@Getter");
    assert_eq!(text, "package a;\n\nimport lombok.Getter;\n\nclass Foo {\n    @Getter\n    x\n    int a;\n}\n");
}

#[test]
fn both_value_annotations_are_offered_with_their_package() {
    let values = |typed| -> Vec<String> { offered(typed).into_iter().filter(|path| path.ends_with(".Value")).collect() };
    assert_eq!(values("@Val"), [SPRING_VALUE, "lombok.Value"]);
    assert_eq!(values("@Value"), [SPRING_VALUE, "lombok.Value"]);
}

#[test]
fn accepting_a_value_annotation_imports_the_one_selected() {
    assert_eq!(typed("@Value\n"), with_import(SPRING_VALUE, "@Value"));

    let source = SOURCE.replace('|', "");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut frames = typed_frames("@Value");
    frames.push(vec![key_event(egui::Key::ArrowDown)]);
    frames.extend(typed_frames("\n"));
    typing_session(
        &mut doc,
        &mut parsed(Language::Java, &source),
        None,
        &mut None,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        SOURCE.find('|').unwrap(),
        frames,
    );
    assert_eq!(doc.buffer.to_string(), with_import("lombok.Value", "@Value"));
}

#[test]
fn a_value_annotation_typed_to_its_end_imports_the_one_it_is_written_like() {
    let field = "package a;\n\nclass Foo {\n    |\n    int a;\n}\n";
    let text = typed_in(field, "@Value(\"${x}\")");
    assert!(text.contains(&format!("import {SPRING_VALUE};")), "{text}");
    assert!(text.contains("    @Value(\"${x}\")\n"), "{text}");
    assert!(!text.contains("lombok"), "{text}");

    assert_eq!(typed("@Value "), with_import("lombok.Value", "@Value "));
}

#[test]
fn an_annotation_already_imported_is_not_imported_again() {
    for import in ["lombok.Data", "lombok.*"] {
        let source = format!("package a;\n\nimport {import};\n\n|\nclass Foo {{}}\n");
        assert_eq!(typed_in(&source, "@Da\n"), source.replace('|', "@Data"), "{import}");
        assert_eq!(typed_in(&source, "@Data "), source.replace('|', "@Data "), "{import}");
        assert_eq!(typed_dismissed_and_new_line(&source, "@Data"), source.replace('|', "@Data\nx"), "{import}");
    }
    // The wildcard of a package says nothing of the packages below it.
    let source = "package a;\n\nimport lombok.*;\n\n|\nclass Foo {}\n";
    assert!(typed_in(source, "@Slf4j ").contains("import lombok.extern.slf4j.Slf4j;"));
}

#[test]
fn a_kotlin_file_is_offered_springs_annotations_only() {
    let kotlin = |typed: &str| type_in("Foo.kt", Language::Kotlin, "package a\n\n|\nclass Foo\n", typed, &[], None);

    assert_eq!(kotlin("@Data ").0, "package a\n\n@Data \nclass Foo\n");
    let (text, completion) = kotlin("@Da");
    let caret = text.find("@Da").unwrap() + "@Da".len();
    let labels = completion.map(|state| visible_labels(&state, &text, caret)).unwrap_or_default();
    assert!(!labels.iter().any(|label| label == "Data"), "{labels:?}");

    let (text, _) = kotlin("@Value(");
    assert!(text.starts_with(&format!("package a\n\nimport {SPRING_VALUE}\n")), "{text}");
}
