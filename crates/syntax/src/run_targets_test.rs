use std::path::Path;
use fg_core::Language;
use fg_extension::{
    Contributions, Extension, ExtensionManifest, LanguageContribution, Registry, RunKind, RunTarget, CURRENT_SCHEMA_VERSION,
};

use super::main_entries;
use crate::providers::install;
use crate::IncrementalParser;

/// An extension that calls every top-level node of its own invented
/// language a runnable entry point — nonsense as an analysis, which is the
/// point: what is under test is that the editor shows whatever the
/// *extension* says, not that it agrees with any language's real rules.
struct FakeRunner;

impl Extension for FakeRunner {
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "runner".to_string(),
            name: "runner".to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            languages: vec![LanguageContribution {
                id: "forge".to_string(),
                display_name: "Forge".to_string(),
                file_extensions: vec!["forge".to_string()],
                filename_patterns: Vec::new(),
                comments: Default::default(),
            }],
            ..Default::default()
        }
    }

    fn run_targets(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        _source: &str,
        file: &std::path::Path,
    ) -> Vec<RunTarget> {
        if language_id != "forge" {
            return Vec::new();
        }
        let mut cursor = tree.root_node().walk();
        tree.root_node()
            .children(&mut cursor)
            .map(|node| RunTarget {
                line: node.start_position().row,
                kind: RunKind::Main,
                entry_point: format!("{language_id}:{}", file.file_stem().unwrap().to_string_lossy()),
                label: node.kind().to_string(),
            })
            .collect()
    }
}

/// Only the fake one: installing adds to the process-wide set rather than
/// replacing it, so the shipped extensions keep answering beside it.
fn registry_with_fake_runner() -> Registry {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeRunner)).expect("fixture must register");
    registry
}

fn java_tree(source: &str) -> tree_sitter::Tree {
    let mut parser = IncrementalParser::new(Language::Java).expect("the shipped Java grammar");
    parser.parse(source).clone()
}

/// The shipped set is installed for this crate's tests (see `providers`),
/// so the real Java analysis answers whatever else a test installs.
#[test]
fn the_owning_extension_is_what_finds_a_files_entry_points() {
    let source = "public class App { public static void main(String[] args) { } }\n";
    let tree = java_tree(source);

    let entries = main_entries(&tree, source, Language::Java, Path::new("App.java"));
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].target.entry_point, "App");
    assert_eq!(entries[0].target.label, "App");
}

/// A language the editor has never heard of gets run markers purely because
/// its extension said so — no analysis in this crate is involved, and the
/// shipped languages keep answering as they did.
#[test]
fn an_extensions_own_language_gets_whatever_entry_points_it_reports() {
    let source = "public class App { public static void main(String[] args) { } }\n";
    let tree = java_tree(source);
    install(&registry_with_fake_runner());

    let invented = main_entries(&tree, source, Language::new("forge"), Path::new("App.forge"));
    assert_eq!(invented.len(), 1, "{invented:?}");
    assert_eq!(invented[0].target.entry_point, "forge:App");
    assert_eq!(invented[0].target.label, "class_declaration");
    assert_eq!(&*invented[0].extension_id, "runner", "a marker names who reported it");

    let java = main_entries(&tree, source, Language::Java, Path::new("App.java"));
    assert_eq!(java[0].target.entry_point, "App", "the shipped analysis still answers");
    assert_eq!(&*java[0].extension_id, "spring");
}

#[test]
fn a_language_no_extension_claims_has_no_run_markers() {
    let source = "key: value\n";
    let tree = java_tree(source);
    assert!(main_entries(&tree, source, Language::new("khuzdul"), Path::new("notes.kh")).is_empty());
}

/// Every app instance installs its registry at startup, and several share
/// one test process — a second install of the same extensions must not
/// double every marker.
#[test]
fn installing_the_same_extensions_twice_reports_each_entry_point_once() {
    let source = "public class App { public static void main(String[] args) { } }\n";
    let tree = java_tree(source);
    install(&fg_languages::builtin_registry());
    install(&fg_languages::builtin_registry());

    assert_eq!(main_entries(&tree, source, Language::Java, Path::new("App.java")).len(), 1);
}

/// Reports one test per top-level node of its invented language and covers a
/// file's tests with the file's stem, but only while the file has at most two.
struct FakeTests;

impl Extension for FakeTests {
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "tests".to_string(),
            name: "tests".to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            languages: vec![LanguageContribution {
                id: "quiz".to_string(),
                display_name: "Quiz".to_string(),
                file_extensions: vec!["quiz".to_string()],
                filename_patterns: Vec::new(),
                comments: Default::default(),
            }],
            ..Default::default()
        }
    }

    fn run_targets(&self, language_id: &str, tree: &tree_sitter::Tree, _source: &str, _file: &Path) -> Vec<RunTarget> {
        if language_id != "quiz" {
            return Vec::new();
        }
        let mut cursor = tree.root_node().walk();
        tree.root_node()
            .children(&mut cursor)
            .map(|node| RunTarget {
                line: node.start_position().row,
                kind: RunKind::SingleTest,
                entry_point: format!("t{}", node.start_position().row),
                label: "t".to_string(),
            })
            .collect()
    }

    fn file_test_filter(&self, file: &Path, targets: &[RunTarget]) -> Option<String> {
        (targets.len() <= 2).then(|| file.file_stem().unwrap().to_string_lossy().into_owned())
    }
}

#[test]
fn a_files_tests_run_through_the_filter_its_extension_gives() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeTests)).expect("fixture must register");
    install(&registry);
    let one = "class A {}\n";
    let marker = super::file_test_marker(&java_tree(one), one, Language::new("quiz"), Path::new("/p/calc.quiz")).unwrap();
    assert_eq!(&*marker.extension_id, "tests");
    assert_eq!(marker.target, RunTarget { line: 0, kind: RunKind::Test, entry_point: "calc".to_string(), label: "calc.quiz".to_string() });

    let three = "class A {}\nclass B {}\nclass C {}\n";
    assert_eq!(super::file_test_marker(&java_tree(three), three, Language::new("quiz"), Path::new("/p/calc.quiz")), None, "no one filter covers them");
}

#[test]
fn a_file_with_only_a_main_has_no_tests_to_run() {
    install(&registry_with_fake_runner());
    let source = "class A {}\n";
    assert_eq!(super::file_test_marker(&java_tree(source), source, Language::new("forge"), Path::new("/p/A.forge")), None);
}
