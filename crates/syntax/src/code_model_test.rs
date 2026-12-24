use super::*;
use crate::IncrementalParser;
use fg_extension::MemberKind;

fn parsed(language: Language, source: &str) -> Tree {
    let mut parser = IncrementalParser::new(language).expect("a bundled grammar must load");
    parser.parse(source).clone()
}

#[test]
fn the_shipped_extension_answers_for_java() {
    let source = "class Foo extends Base {\n    private int x;\n    void run(Bar bar) {\n        int here = 0;\n    }\n}\n";
    let tree = parsed(Language::Java, source);
    let byte = source.find("int here").unwrap();

    assert_eq!(enclosing_type(&tree, source, Language::Java, byte).unwrap().name, "Foo");
    assert_eq!(supertype(&tree, source, Language::Java, "Foo").as_deref(), Some("Base"));
    assert_eq!(receiver_type(&tree, source, Language::Java, byte, "bar").unwrap().type_name, "Bar");

    let members = type_members(&tree, source, Language::Java, "Foo", MemberView::Inside, Language::Java);
    let kinds: Vec<(&str, MemberKind)> = members.iter().map(|m| (m.name.as_str(), m.kind)).collect();
    assert_eq!(kinds, [("x", MemberKind::Field), ("run", MemberKind::Method)]);
}

#[test]
fn a_type_is_told_in_the_words_of_the_language_that_reads_it() {
    assert_eq!(languages_read_by(Language::Java), [Language::Kotlin]);
    assert_eq!(languages_read_by(Language::Kotlin), [Language::Java]);
    assert!(languages_read_by(Language::Yaml).is_empty());

    let source = "class Foo {\n    public Bar getBar() { return null; }\n}\n";
    let tree = parsed(Language::Java, source);
    let named = |reader| type_members(&tree, source, Language::Java, "Foo", MemberView::Outside, reader)[0].name.clone();
    assert_eq!((named(Language::Java), named(Language::Kotlin)), ("getBar".to_string(), "bar".to_string()));
    let step = MemberStep { name: "bar".to_string(), arguments: None, returns: None, given: Vec::new(), is_unqualified: false, type_arguments: Vec::new(), kind: Default::default() };
    let told = |reader| member_type(&tree, source, Language::Java, "Foo", &step, reader).map(|found| found.type_name);
    assert_eq!((told(Language::Java), told(Language::Kotlin)), (None, Some("Bar".to_string())));
}

#[test]
fn code_generation_goes_to_the_extension_that_offers_it() {
    assert!(generates_code(Language::Java));
    assert!(!generates_code(Language::Kotlin));
    assert!(!generates_code(Language::Yaml));

    let source = "class Foo {\n    private int x;\n}\n";
    let tree = parsed(Language::Java, source);
    let types = types_with_fields(&tree, source, Language::Java);
    assert_eq!(types.len(), 1);

    let generated = generate_code(
        Language::Java,
        CodeGeneration::Accessors {
            fields: &types[0].fields,
            getters: true,
            setters: false,
        },
        "    ",
    )
    .unwrap();
    assert!(generated.contains("getX()"));
    assert_eq!(
        generate_code(Language::Yaml, CodeGeneration::Overrides { methods: &[] }, "    "),
        None
    );
}

#[test]
fn a_language_nobody_models_gets_no_answers() {
    let source = "key: value\n";
    let tree = parsed(Language::Yaml, source);
    assert_eq!(enclosing_type(&tree, source, Language::Yaml, 0), None);
    assert_eq!(receiver_type(&tree, source, Language::Yaml, 0, "this"), None);
    assert!(type_members(&tree, source, Language::Yaml, "key", MemberView::Inside, Language::Yaml).is_empty());
}

#[test]
fn source_file_extensions_come_from_the_registered_language() {
    assert_eq!(source_file_extensions(Language::Java), ["java"]);
    assert_eq!(source_file_extensions(Language::Kotlin), ["kt"]);
    assert!(source_file_extensions(Language::new("never-registered")).is_empty());
}

#[test]
fn the_shipped_extension_supplies_snippets_and_keywords_per_language() {
    let java = language_snippets(Language::Java);
    let kotlin = language_snippets(Language::Kotlin);
    let sout = |snippets: &[fg_extension::Snippet]| snippets.iter().find(|s| s.trigger == "sout").map(|s| s.body.clone());
    assert_eq!(sout(&java).as_deref(), Some("System.out.println(${cursor});"));
    assert_eq!(sout(&kotlin).as_deref(), Some("println(${cursor})"));

    assert!(language_keywords(Language::Java).iter().any(|k| k == "synchronized"));
    assert!(language_keywords(Language::Kotlin).iter().any(|k| k == "when"));
    assert!(language_snippets(Language::Yaml).is_empty());
    assert!(language_keywords(Language::Yaml).is_empty());
}

/// Java's debugger runs Kotlin too, but reads only Java: a language without a
/// debugger gets no breakpoint gutter.
#[test]
fn java_and_kotlin_are_debuggable_and_only_java_is_read_by_the_debugger() {
    assert!(is_debuggable(Language::Java) && is_read_by_debugger(Language::Java));
    assert!(is_debuggable(Language::Kotlin) && !is_read_by_debugger(Language::Kotlin));
    assert!(!is_debuggable(Language::Yaml));
}

#[test]
fn workspace_edit_commands_come_from_the_installed_extensions() {
    assert!(is_workspace_edit_command("java.apply.workspaceEdit"));
    assert!(!is_workspace_edit_command("java.edit.organizeImports"));
}

#[test]
fn source_root_dirs_come_from_the_installed_extensions() {
    assert!(is_source_root_dir("java"));
    assert!(is_source_root_dir("kotlin"));
    assert!(!is_source_root_dir("src"));
}
