use super::*;
use test_support::write_file;

#[test]
fn a_file_with_the_name_in_some_case_is_read() {
    for text in ["class SomeClass {}", "a.someClass()", "SOME_CLASS", "some_classes", "xSomeClassY"] {
        assert!(holds(text.as_bytes(), "SomeClass"), "{text}");
    }
    assert!(holds(b"all categories", "Category"));
    for text in ["", "some class", "SomeOther", "SomeCla"] {
        assert!(!holds(text.as_bytes(), "SomeClass"), "{text}");
    }
}

fn read_at(path: PathBuf, language: Option<&'static str>) -> Result<Option<ProjectSource>, String> {
    read(File { path, language, open: None }, "SomeClass", "Other")
}

#[test]
fn a_file_that_cannot_be_read_as_text_stops_the_rename_only_where_it_counts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A.java");
    std::fs::write(&path, b"class A { SomeClass a; } // \xe9").unwrap();
    assert!(read_at(path.clone(), Some("java")).unwrap_err().contains("A.java"));
    assert!(read_at(path.clone(), None).unwrap().is_none(), "no source");
    std::fs::write(&path, b"class A { } // \xe9").unwrap();
    assert!(read_at(path, Some("java")).unwrap().is_none());
}

#[test]
fn a_tabs_text_goes_before_the_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(dir.path(), "A.java", "class A { }");
    let open = Some(ropey::Rope::from_str("class A { SomeClass a; }"));
    let source = read(File { path, language: Some("java"), open }, "SomeClass", "Other").unwrap().unwrap();
    assert_eq!(source.text, "class A { SomeClass a; }");
}

fn planned() -> Planned {
    let edit = |start: usize, end: usize, text: &str| SaveEdit { start, end, text: text.to_string() };
    let path = PathBuf::from("A.java");
    let variables = fg_extension::RenamedVariables {
        old_name: "one".into(),
        new_name: "two".into(),
        count: 1,
        edits: vec![(path.clone(), vec![edit(4, 7, "two")])],
    };
    let rename = TypeRename { old_name: "One".into(), edits: vec![(path.clone(), vec![edit(0, 3, "Two")])], variables: vec![variables], ..Default::default() };
    Planned { rename, new_name: "Two".into(), texts: BTreeMap::from([(path, "One one;".to_string())]) }
}

#[test]
fn only_the_chosen_variables_follow() {
    let new = |renamed: &[&str]| planned().changes(&renamed.iter().map(|name| name.to_string()).collect()).unwrap().remove(0).new;
    assert_eq!(new(&["one"]), "Two two;");
    assert_eq!(new(&[]), "Two one;");
}
