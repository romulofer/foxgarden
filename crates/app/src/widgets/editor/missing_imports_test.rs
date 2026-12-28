use std::path::PathBuf;
use std::time::{Duration, Instant};

use fg_extension::{FreeMember, MemberKind, MemberStep, MemberView, TypeMember, Visibility};
use syntax::diff_edit;

use super::*;

const LIBRARY: &[&str] = &[
    "java.lang.Object", "java.lang.String", "kotlin.Any", "java.util.List", "java.util.Map", "java.util.Map.Entry", "org.lib.Base", "org.lib.Base.Part", "org.other.Part",
    "org.other.Order",
];

struct Library;

impl TypeLibrary for Library {
    fn has_type(&self, type_name: &str) -> bool {
        LIBRARY.contains(&type_name)
    }

    fn has_package(&self, name: &str) -> bool {
        name.starts_with("kotlin") || LIBRARY.iter().any(|known| syntax::split_name(known).0 == name)
    }

    fn members(&self, _language_id: &str, _type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        None
    }

    fn member_type(&self, _language_id: &str, _type_name: &str, _step: &MemberStep) -> Option<(String, MemberView)> {
        None
    }

    fn names(&self, _language_id: &str, prefix: &str, _limit: usize) -> Vec<FreeMember> {
        let called = LIBRARY.iter().filter(|known| syntax::split_name(known).1.starts_with(prefix));
        let member = |name: &str| TypeMember {
            name: name.to_string(),
            kind: MemberKind::Type,
            type_text: String::new(),
            params: Vec::new(),
            read_only: true,
            is_common: false,
            lambda: None,
        };
        let free = |known: &&str| FreeMember {
            member: member(syntax::split_name(known).1),
            extends: Vec::new(),
            receiver: String::new(),
            type_parameters: Vec::new(),
            qualified_name: known.to_string(),
            visibility: Visibility::Everywhere,
            holder: None,
        };
        called.map(free).collect()
    }
}

fn project() -> (tempfile::TempDir, Project) {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("Order.java", "package shop.data;\npublic class Order {}\n"),
        ("Near.java", "package shop;\nclass Near {}\n"),
        ("Till.java", "package shop.data;\npublic class Till {\n    public static class Drawer {}\n}\n"),
        ("Drawer.java", "package shop.api;\npublic class Drawer {}\n"),
        ("Mappers.kt", "package shop.mappers\n\nfun Order() = 1\n"),
    ];
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    (dir, project)
}

fn all_names(language: Language, project: &Project) -> AllNames {
    AllNames { library: Arc::new(Library), free_members: Arc::new(FreeMembers::of_project(language, project)), is_complete: true, has_all_libraries: true }
}

/// The names marked in `text`.
fn marked(language: Language, text: &str) -> String {
    let (dir, project) = project();
    let mut parser = IncrementalParser::new(language).unwrap();
    let path = dir.path().join(if language == Language::Java { "Edited.java" } else { "Edited.kt" });
    let found = missing(parser.parse(text), text, language, &path, &all_names(language, &project));
    found.into_iter().map(|mark| text[mark.range].to_string()).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_type_that_only_other_packages_have_is_marked() {
    for (text, expected) in [
        ("package shop;\nclass A { Order a; List<Order> b; Near c; String d; Unknown e; }", "Order List Order"),
        ("package shop;\nimport shop.data.Order;\nimport java.util.*;\nclass A { Order a; List<Order> b; Map.Entry c; Entry d; }", "Entry"),
        ("package shop.data;\nclass A { Order a; Map.Entry b; }", "Map"),
        ("package shop;\nclass A { java.util.List<Order> a; class Order {} <List> List b() { return null; } }", ""),
        // Any name may come from there.
        ("package shop;\nimport org.unknown.*;\nclass A { Order a; }", ""),
        ("package shop;\nimport static shop.data.Till.*;\nclass A { Drawer a; List b; }", "List"),
    ] {
        assert_eq!(marked(Language::Java, text), expected, "{text}");
    }
    for (text, expected) in [
        ("package shop\nclass A(val a: Order, val b: Near) { val c = Order.d }", "Order Order"),
        ("package shop\nimport org.other.Order as Part\nval a: Part? = null", ""),
        // A function has that name too.
        ("package shop\nimport shop.mappers.*\nval a = Order()", ""),
    ] {
        assert_eq!(marked(Language::Kotlin, text), expected, "{text}");
    }
}

#[test]
fn a_type_declared_inside_of_what_a_type_extends_is_not_marked() {
    for (text, expected) in [
        ("package shop;\nimport org.lib.Base;\nclass A extends Base { Part a; Order b; }", "Order"),
        ("package shop;\nimport shop.data.Till;\nclass A extends Till { Drawer a; Order b; }", "Order"),
        ("package shop;\nclass A { Part a; Drawer b; }", "Part Drawer"),
        // Not found, so it may have any. What comes before the body is not its.
        ("package shop;\n@Order class A extends Unknown { Order a; }", "Order"),
    ] {
        assert_eq!(marked(Language::Java, text), expected, "{text}");
    }
}

/// Updates the marks of `doc` until they are done.
fn update(marks: &mut MissingImports, doc: &mut Document, names: &AllNames) {
    let ctx = egui::Context::default();
    let text = doc.buffer.to_string();
    let mut parser = IncrementalParser::new(Language::Java).unwrap();
    parser.parse(&text);
    let start = Instant::now();
    loop {
        marks.update(&ctx, doc, parser.tree(), &text, Some(names.clone()));
        if marks.imports.is_done(&doc.path) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn marks_of(doc: &Document) -> Vec<String> {
    let text = doc.buffer.to_string();
    doc.analyzer_diagnostics.get(MARKS).into_iter().flatten().map(|mark| text[mark.range.clone()].to_string()).collect()
}

#[test]
fn marks_follow_the_text_and_go_with_what_they_are_on() {
    let (dir, project) = project();
    let names = all_names(Language::Java, &project);
    let path = dir.path().join("Edited.java");
    std::fs::write(&path, "package shop;\nclass A { Order a; List b; }\n").unwrap();
    let mut doc = Document::open(path, &fg_languages::builtin_registry()).unwrap();
    let mut marks = MissingImports::default();
    let rewrite = |doc: &mut Document, new: &str| {
        let old = doc.buffer.to_string();
        move_marks(doc, &diff_edit(&old, new));
        doc.buffer.replace(ropey::Rope::from_str(new));
    };
    update(&mut marks, &mut doc, &names);
    assert_eq!(marks_of(&doc), ["Order", "List"]);

    // At once, before the file is looked at again.
    rewrite(&mut doc, "package shop;\n\n// é\nclass A { Order a; List b; }\n");
    assert_eq!(marks_of(&doc), ["Order", "List"]);
    rewrite(&mut doc, "package shop;\n\n// é\nclass A { Orders a; List b; }\n");
    assert_eq!(marks_of(&doc), ["List"]);
    rewrite(&mut doc, "package shop;\n\nimport java.util.List;\nclass A { Order a; List b; }\n");
    update(&mut marks, &mut doc, &names);
    assert_eq!(marks_of(&doc), ["Order"]);

    marks.forget(&mut doc);
    assert!(doc.analyzer_diagnostics.is_empty());
}

#[test]
fn a_file_is_marked_once_all_names_are_known() {
    let (dir, project) = project();
    let path = dir.path().join("Edited.java");
    std::fs::write(&path, "package shop;\nclass A { Order a; }\n").unwrap();
    let mut doc = Document::open(path, &fg_languages::builtin_registry()).unwrap();
    let text = doc.buffer.to_string();
    let mut parser = IncrementalParser::new(Language::Java).unwrap();
    parser.parse(&text);
    let (ctx, lsp, mut known) = (egui::Context::default(), LspState::default(), ConfigPropertiesState::default());
    known.free_members.observe(Some(&project.root));

    // Nothing was edited, so nothing was opened.
    mark(&ctx, &mut doc, Some(&parser), Some(&project), &lsp, &mut known, &text);
    assert!(!known.free_members.reading() && known.missing_imports.imports.is_empty());

    known.type_library.set_library(Arc::new(Library));
    let start = Instant::now();
    while marks_of(&doc).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
        mark(&ctx, &mut doc, Some(&parser), Some(&project), &lsp, &mut known, &text);
    }
    assert_eq!(marks_of(&doc), ["Order"]);
}

#[test]
fn before_an_edit_only_wrong_imports_of_the_languages_own_types_are_marked() {
    let (dir, project) = project();
    let path = dir.path().join("Edited.java");
    std::fs::write(&path, "package shop;\nimport static java.util.List;\nimport org.unknown.Part;\nclass A { Order a; }\n").unwrap();
    let mut doc = Document::open(path, &fg_languages::builtin_registry()).unwrap();
    let text = doc.buffer.to_string();
    let mut parser = IncrementalParser::new(Language::Java).unwrap();
    parser.parse(&text);
    let (ctx, lsp, mut known) = (egui::Context::default(), LspState::default(), ConfigPropertiesState::default());
    known.free_members.observe(Some(&project.root));
    known.type_library.set_own_types(Arc::new(Library));
    let start = Instant::now();
    while marks_of(&doc).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
        mark(&ctx, &mut doc, Some(&parser), Some(&project), &lsp, &mut known, &text);
    }
    assert_eq!(marks_of(&doc), ["java.util.List"]);
    assert!(!known.free_members.reading(), "the project's files wait for an edit");
}

#[test]
fn the_fix_of_a_wrong_import_moves_with_it_and_goes_with_its_text() {
    let (dir, project) = project();
    let names = all_names(Language::Java, &project);
    let path = dir.path().join("Edited.java");
    std::fs::write(&path, "package shop;\nimport static java.util.List;\nclass A { }\n").unwrap();
    let mut doc = Document::open(path, &fg_languages::builtin_registry()).unwrap();
    let mut marks = MissingImports::default();
    update(&mut marks, &mut doc, &names);
    assert_eq!((marks_of(&doc), doc.import_fixes.len()), (vec!["java.util.List".to_string()], 1));
    let rewrite = |doc: &mut Document, new: &str| {
        let old = doc.buffer.to_string();
        move_marks(doc, &diff_edit(&old, new));
        doc.buffer.replace(ropey::Rope::from_str(new));
    };
    rewrite(&mut doc, "package shop;\n\n\nimport static java.util.List;\nclass A { }\n");
    let fixed = fg_extension::apply_save_edits(&doc.buffer.to_string(), &doc.import_fixes[0].edits);
    assert_eq!(fixed.as_deref(), Some("package shop;\n\n\nimport java.util.List;\nclass A { }\n"));
    rewrite(&mut doc, "package shop;\n\n\nimport java.util.List;\nclass A { }\n");
    assert!(doc.import_fixes.is_empty());
    update(&mut marks, &mut doc, &names);
    assert!(marks_of(&doc).is_empty());
}

#[test]
fn a_name_in_static_code_is_marked_without_the_projects_types() {
    let (dir, project) = project();
    let path = dir.path().join("TwoSum.java");
    std::fs::write(&path, "class TwoSum {\n    static void main() { twoSum(); }\n    void twoSum() { }\n}\n").unwrap();
    let registry = fg_languages::builtin_registry();
    let mut doc = Document::open(path, &registry).unwrap();
    let text = doc.buffer.to_string();
    let mut parser = IncrementalParser::new(Language::Java).unwrap();
    parser.parse(&text);
    let (ctx, lsp, mut known) = (egui::Context::default(), LspState::default(), ConfigPropertiesState::default());
    known.type_library.observe(&registry, Some(&project.root));
    // What opening the language's own types gives.
    known.type_library.set_library(Arc::new(Library));
    let start = Instant::now();
    while !doc.analyzer_diagnostics.contains_key(STATIC_USES) {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
        mark(&ctx, &mut doc, Some(&parser), Some(&project), &lsp, &mut known, &text);
    }
    let [mark] = doc.analyzer_diagnostics[STATIC_USES].as_slice() else { panic!("one is marked") };
    assert_eq!(&text[mark.range.clone()], "twoSum");
    known.missing_imports.forget(&mut doc);
    assert!(doc.analyzer_diagnostics.is_empty());
}

/// The first type `text` imports by its name, and `text` without that import.
fn without_an_import(text: &str) -> Option<(String, String)> {
    let import = text.lines().find(|line| {
        let name = line.strip_prefix("import ").and_then(|path| path.trim_end_matches(';').rsplit('.').next());
        name.is_some_and(|name| name.starts_with(char::is_uppercase) && name.chars().all(char::is_alphanumeric))
    })?;
    let name = import.trim_end_matches(';').rsplit('.').next()?;
    Some((name.to_string(), text.replacen(import, "", 1)))
}

/// Run with `--ignored --nocapture`, `FOXGARDEN_PROJECT` a folder of sources
/// that compile, `FOXGARDEN_JARS` all they are compiled with and
/// `FOXGARDEN_JDK`: whatever is marked there is a mistake. Each file is looked
/// at again without the first type it imports, for what of those is marked.
#[test]
#[ignore = "needs a project and its jars"]
fn nothing_is_marked_in_a_project_that_compiles() {
    test_support::install_grammars();
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let project = Project::open(PathBuf::from(var("FOXGARDEN_PROJECT"))).unwrap();
    let jars: Vec<PathBuf> = std::env::split_paths(&var("FOXGARDEN_JARS")).collect();
    let library = fg_languages::builtin_registry().handles().iter().find_map(|extension| extension.type_library(&project.root, &jars)).unwrap();
    let (mut files, mut found, mut taken, mut noticed) = (0, 0, 0, 0);
    let (mut looked_at, mut in_static_code) = (0, 0);
    let mut slowest = (Duration::ZERO, PathBuf::new());
    for language in [Language::Java, Language::Kotlin] {
        let free_members = Arc::new(FreeMembers::of_project(language, &project));
        let paths: Vec<PathBuf> = free_members.paths(language).map(Path::to_path_buf).collect();
        let names = AllNames { library: library.clone(), free_members, is_complete: true, has_all_libraries: true };
        for path in paths {
            let text = std::fs::read_to_string(&path).unwrap();
            let mut parser = IncrementalParser::new(language).unwrap();
            let tree = parser.parse(&text);
            let start = Instant::now();
            let types = TypesByName::new(language, tree, &text, Some(&*names.library), &names.free_members, &path);
            let mut marks = missing(tree, &text, language, &path, &names);
            marks.extend(wrong_imports(&types, &path, &names).marks);
            marks.extend(static_uses::marks(&types));
            looked_at += syntax::written_imports(tree, &text, language).len();
            in_static_code += syntax::uses_in_static_code(tree, &text, language).len();
            slowest = slowest.max((start.elapsed(), path.clone()));
            files += 1;
            if let Some((name, without)) = without_an_import(&text) {
                let tree = parser.parse(&without);
                let used = syntax::types_in_use(tree, &without, language).into_iter().any(|used| without[used.range] == name);
                let is_noticed = missing(tree, &without, language, &path, &names).iter().any(|mark| without[mark.range.clone()] == name);
                taken += usize::from(used);
                noticed += usize::from(is_noticed);
                if used && !is_noticed {
                    println!("@- {} {name}", path.display());
                }
            }
            for mark in marks {
                found += 1;
                let line = text[..mark.range.start].matches('\n').count() + 1;
                println!("@@ {}:{line} {} | {}", path.display(), &text[mark.range], mark.message);
            }
        }
    }
    println!("@@ {found} marks in {files} files, the slowest {slowest:?}; {noticed} of {taken} noticed; {looked_at} imports, {in_static_code} names in static code");
    assert_eq!(found, 0);
}
