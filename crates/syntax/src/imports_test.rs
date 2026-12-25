use super::*;
use crate::IncrementalParser;

fn parsed(language: Language, source: &str) -> Tree {
    let mut parser = IncrementalParser::new(language).expect("a bundled grammar must load");
    parser.parse(source).clone()
}

#[test]
fn the_shipped_extension_offers_annotations_for_java_and_kotlin_only() {
    assert!(annotation_candidates(Language::Java).iter().any(|c| c.name == "Component"));
    assert!(!annotation_candidates(Language::Kotlin).is_empty());
    assert!(annotation_candidates(Language::Yaml).is_empty());
}

#[test]
fn an_annotation_two_libraries_have_is_told_apart_by_the_extension() {
    let meant = |source, language| annotation_meant(source, language, 0).map(|c| c.qualified_name);
    assert_eq!(meant("@Value class A {}", Language::Java).as_deref(), Some("lombok.Value"));
    assert_eq!(
        meant("@Value(\"${port}\") int port;", Language::Java).as_deref(),
        Some("org.springframework.beans.factory.annotation.Value")
    );
    assert_eq!(meant("@Value class A {}", Language::Yaml), None);
}

#[test]
fn import_edit_comes_from_the_extension_that_owns_the_language() {
    let source = "package com.example;\n\nclass Foo {}\n";
    let tree = parsed(Language::Java, source);
    let edit = import_edit(&tree, source, Language::Java, "a.B").expect("an edit");
    assert_eq!(edit.byte, "package com.example;".len());
    assert_eq!(edit.text, "\n\nimport a.B;");

    assert!(import_edit(&tree, source, Language::Yaml, "a.B").is_none());
}

#[test]
fn module_path_site_comes_from_the_extension_that_owns_the_language() {
    let source = "import { Task } from '../models'\n";
    let tree = parsed(Language::new("typescript"), source);
    let caret = source.find("models").unwrap();
    let (site, language) = module_path_site(&tree, source, Language::new("typescript"), caret).expect("a path site");
    assert_eq!(&source[site.content], "../models");
    assert_eq!(language, Language::new("typescript"));

    let java = "import a.B;\n";
    let tree = parsed(Language::Java, java);
    assert!(module_path_site(&tree, java, Language::Java, 8).is_none());
}

#[test]
fn a_path_in_an_embedded_script_or_style_sheet_is_told_by_its_own_language() {
    let svelte = Language::new("svelte");
    let source = "<script lang=\"ts\">\n  import Card from '$lib/'\n</script>\n<p title='./a'>x</p>\n<style>\n  @import './b';\n</style>\n";
    let tree = parsed(svelte, source);
    let at = |text: &str| {
        let byte = source.find(text).unwrap() + text.len();
        module_path_site(&tree, source, svelte, byte).map(|(site, language)| (source[site.content].to_string(), language))
    };
    assert_eq!(at("$lib/"), Some(("$lib/".to_string(), Language::new("typescript"))));
    assert_eq!(at("./b"), Some(("./b".to_string(), Language::new("css"))));
    assert_eq!(at("./a"), None);
    assert_eq!(at("<script"), None);
}
