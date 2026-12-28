
use std::str::FromStr;

use fg_core::Document;

use super::*;

fn edit(start_line: u32, start_char: u32, end_line: u32, end_char: u32, new_text: &str) -> lsp_types::TextEdit {
    lsp_types::TextEdit {
        range: lsp_types::Range {
            start: lsp_types::Position {
                line: start_line,
                character: start_char,
            },
            end: lsp_types::Position {
                line: end_line,
                character: end_char,
            },
        },
        new_text: new_text.to_string(),
    }
}

#[test]
fn apply_text_edits_replaces_a_single_occurrence() {
    let text = "int oldName = 1;";
    let edits = vec![edit(0, 4, 0, 11, "newName")];
    assert_eq!(apply_text_edits(text, &edits).unwrap(), "int newName = 1;");
}

#[test]
fn apply_text_edits_applies_multiple_edits_without_shifting_earlier_offsets() {
    let text = "oldName + oldName";
    let edits = vec![edit(0, 0, 0, 7, "newName"), edit(0, 10, 0, 17, "newName")];
    assert_eq!(apply_text_edits(text, &edits).unwrap(), "newName + newName");
}

#[test]
fn apply_text_edits_handles_a_rename_that_spans_multiple_lines() {
    let text = "oldName\n.field";
    let edits = vec![edit(0, 0, 0, 7, "newName")];
    assert_eq!(apply_text_edits(text, &edits).unwrap(), "newName\n.field");
}

#[test]
fn apply_text_edits_errors_on_a_range_outside_the_text() {
    let text = "short";
    let edits = vec![edit(5, 0, 5, 3, "x")];
    assert!(apply_text_edits(text, &edits).is_err());
}

#[test]
fn edits_by_file_prefers_document_changes_over_changes() {
    let uri = lsp_types::Uri::from_str("file:///a/Foo.java").unwrap();
    let document_edit = lsp_types::TextDocumentEdit {
        text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
            uri: uri.clone(),
            version: None,
        },
        edits: vec![lsp_types::OneOf::Left(edit(0, 0, 0, 3, "new"))],
    };
    let workspace_edit = lsp_types::WorkspaceEdit {
        changes: None,
        document_changes: Some(lsp_types::DocumentChanges::Edits(vec![document_edit])),
        change_annotations: None,
    };
    let result = edits_by_file(&workspace_edit);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].1.len(), 1);
}

fn document_edit(path: &Path, edits: Vec<lsp_types::TextEdit>) -> lsp_types::TextDocumentEdit {
    let uri = crate::lsp_state::file_uri(path).unwrap();
    lsp_types::TextDocumentEdit {
        text_document: lsp_types::OptionalVersionedTextDocumentIdentifier { uri, version: None },
        edits: edits.into_iter().map(lsp_types::OneOf::Left).collect(),
    }
}

fn changes(document_changes: lsp_types::DocumentChanges) -> lsp_types::WorkspaceEdit {
    lsp_types::WorkspaceEdit { document_changes: Some(document_changes), ..Default::default() }
}

fn apply_to_closed_files(edit: lsp_types::WorkspaceEdit) -> Result<usize, String> {
    apply(&egui::Context::default(), edit, &mut test_support::editor_state(), &mut [])
}

#[test]
fn text_edits_among_operations_are_applied_and_file_operations_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "old").unwrap();
    let text = lsp_types::DocumentChangeOperation::Edit(document_edit(&path, vec![edit(0, 0, 0, 3, "new")]));
    let delete = lsp_types::DocumentChangeOperation::Op(lsp_types::ResourceOp::Delete(lsp_types::DeleteFile {
        uri: crate::lsp_state::file_uri(&path).unwrap(),
        options: None,
    }));

    let with_delete = changes(lsp_types::DocumentChanges::Operations(vec![text.clone(), delete]));
    assert_eq!(apply_to_closed_files(with_delete), Err(t().errors.edit_moves_files.to_string()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");

    assert_eq!(apply_to_closed_files(changes(lsp_types::DocumentChanges::Operations(vec![text]))), Ok(1));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
}

#[test]
fn an_edit_that_does_not_fit_one_file_changes_none_and_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
    std::fs::write(&first, "old").unwrap();
    std::fs::write(&second, "old").unwrap();
    let edits = vec![
        document_edit(&first, vec![edit(0, 0, 0, 3, "new")]),
        document_edit(&second, vec![edit(9, 0, 9, 3, "new")]),
    ];
    let err = apply_to_closed_files(changes(lsp_types::DocumentChanges::Edits(edits))).unwrap_err();
    assert!(err.contains("b.txt"), "{err}");
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "old");
}

/// The folder of the second file takes no new file, which an atomic write needs.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_written_leaves_the_others_as_they_were() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let locked = dir.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    let (first, second) = (dir.path().join("a.txt"), locked.join("b.txt"));
    std::fs::write(&first, "old").unwrap();
    std::fs::write(&second, "old").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let edits = [&first, &second].map(|path| document_edit(path, vec![edit(0, 0, 0, 3, "new")]));
    let result = apply_to_closed_files(changes(lsp_types::DocumentChanges::Edits(edits.to_vec())));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.unwrap_err().contains("b.txt"));
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "old");
}

#[test]
fn a_closed_file_keeps_its_line_endings() {
    let dir = tempfile::tempdir().unwrap();
    let (windows, mixed) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
    std::fs::write(&windows, "one\r\ntwo\r\n").unwrap();
    std::fs::write(&mixed, "one\r\ntwo\n").unwrap();
    let edits = [&windows, &mixed].map(|path| document_edit(path, vec![edit(1, 0, 1, 0, "x\n")]));
    assert_eq!(apply_to_closed_files(changes(lsp_types::DocumentChanges::Edits(edits.to_vec()))), Ok(2));
    assert_eq!(std::fs::read_to_string(&windows).unwrap(), "one\r\nx\r\ntwo\r\n");
    assert_eq!(std::fs::read_to_string(&mixed).unwrap(), "one\r\nx\ntwo\n");
}

/// Two inserts at one position appear in the order the server listed them.
#[test]
fn apply_text_edits_keeps_same_position_inserts_in_array_order() {
    let text = "package a;\n\nclass A {}\n";
    let edits = [edit(2, 0, 2, 0, "import a.A;\n"), edit(2, 0, 2, 0, "import b.B;\n")];
    assert_eq!(
        apply_text_edits(text, &edits).unwrap(),
        "package a;\n\nimport a.A;\nimport b.B;\nclass A {}\n"
    );
}

const POM: &str = "<project>\n  <artifactId>app</artifactId>\n</project>\n";

/// A project whose `Task.java` imports a Lombok its `pom.xml` lacks, and the
/// fix offered for it.
fn missing_lombok() -> (tempfile::TempDir, PathBuf, syntax::ProjectFix) {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    let pom = test_support::write_file(dir.path(), "pom.xml", POM);
    let source = "import lombok.Data;\n";
    let file = test_support::write_file(dir.path(), "Task.java", source);
    let language = Document::open(file.clone(), test_support::languages()).unwrap().language.unwrap();
    let fix = syntax::project_fixes(language, dir.path(), &file, source, 7).remove(0);
    (dir, pom, fix)
}

fn fix_project(state: &mut EditorState, parsers: &mut [Option<IncrementalParser>], fix: &syntax::ProjectFix) -> ProjectFixOutcome {
    let mut last_error = None;
    let outcome =
        apply_project_fix(&egui::Context::default(), fix, state, parsers, &mut last_error, &Default::default()).unwrap();
    assert_eq!(last_error, None);
    outcome
}

#[test]
fn a_project_fix_writes_a_closed_file_once() {
    let (_dir, pom, fix) = missing_lombok();
    let mut state = EditorState::default();
    assert_eq!(fix_project(&mut state, &mut [], &fix), ProjectFixOutcome::Saved);
    let fixed = std::fs::read_to_string(&pom).unwrap();
    assert!(fixed.contains("<artifactId>lombok</artifactId>"), "{fixed}");
    assert_eq!(fix_project(&mut state, &mut [], &fix), ProjectFixOutcome::Unchanged);
    assert_eq!(std::fs::read_to_string(&pom).unwrap(), fixed);
}

#[test]
fn a_project_fix_rewrites_every_file_it_names() {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    let build = test_support::write_file(dir.path(), "build.gradle.kts", "dependencies {\n    implementation(libs.a)\n}\n");
    std::fs::create_dir_all(dir.path().join("gradle")).unwrap();
    let catalog = test_support::write_file(dir.path(), "gradle/libs.versions.toml", "[libraries]\na = \"g:a:1\"\n");
    let source = "import lombok.Data;\n";
    let file = test_support::write_file(dir.path(), "Task.java", source);
    let language = Document::open(file.clone(), test_support::languages()).unwrap().language.unwrap();
    let fix = syntax::project_fixes(language, dir.path(), &file, source, 7).remove(0);

    assert_eq!(fix_project(&mut EditorState::default(), &mut [], &fix), ProjectFixOutcome::Saved);

    assert!(std::fs::read_to_string(catalog).unwrap().contains("lombok = { module = \"org.projectlombok:lombok\""));
    assert!(std::fs::read_to_string(build).unwrap().contains("compileOnly(libs.lombok)"));
}

#[test]
fn a_project_fix_saves_an_open_tab_only_when_it_had_no_other_edits() {
    for edited in [false, true] {
        let (_dir, pom, fix) = missing_lombok();
        let mut doc = Document::open(pom.clone(), test_support::languages()).unwrap();
        if edited {
            doc.buffer.insert(0, "<!-- mine -->\n");
        }
        let mut parsers = vec![tabs::open_parser_for(&mut doc)];
        let mut state = EditorState::default();
        state.open_tabs.push(doc);

        let outcome = fix_project(&mut state, &mut parsers, &fix);

        let buffer = state.open_tabs[0].buffer.to_string();
        assert!(buffer.contains("<artifactId>lombok</artifactId>"), "{buffer}");
        let on_disk = std::fs::read_to_string(&pom).unwrap();
        if edited {
            assert_eq!(outcome, ProjectFixOutcome::LeftUnsaved);
            assert!(buffer.starts_with("<!-- mine -->"));
            assert_eq!(on_disk, POM);
        } else {
            assert_eq!(outcome, ProjectFixOutcome::Saved);
            assert_eq!(on_disk, buffer);
        }
    }
}

#[test]
fn a_project_fix_with_an_import_adds_it_to_the_file_with_the_problem() {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    test_support::write_file(dir.path(), "pom.xml", POM);
    let source = "package a;\n\n@Data\nclass Task {}\n";
    let file = test_support::write_file(dir.path(), "Task.java", source);
    let mut doc = Document::open(file.clone(), test_support::languages()).unwrap();
    let at = source.find("Data").unwrap();
    let fix = syntax::project_fixes(doc.language.unwrap(), dir.path(), &file, source, at).remove(0);
    let mut parsers = vec![tabs::open_parser_for(&mut doc)];
    let mut state = EditorState::default();
    state.open_tabs.push(doc);

    assert_eq!(fix_project(&mut state, &mut parsers, &fix), ProjectFixOutcome::Saved);
    let imported = "package a;\n\nimport lombok.Data;\n\n@Data\nclass Task {}\n";
    for _ in 0..2 {
        add_import_of(&egui::Context::default(), &fix, &file, &mut state, &mut parsers).unwrap();
        assert_eq!(state.open_tabs[0].buffer.to_string(), imported);
    }
    assert!(state.open_tabs[0].is_dirty(), "the source file is the user's to save");
}

/// The library is there already: only the import is missing.
#[test]
fn a_project_fix_without_a_file_only_imports() {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    let pom_text = POM.replacen("</project>", "<dependencies><dependency><groupId>org.mockito</groupId><artifactId>mockito-core</artifactId></dependency></dependencies></project>", 1);
    let pom = test_support::write_file(dir.path(), "pom.xml", &pom_text);
    let source = "package a;\n\nclass TaskTest {\n    void a() {\n        verify(b);\n    }\n}\n";
    let test_dir = dir.path().join("src/test/java/a");
    std::fs::create_dir_all(&test_dir).unwrap();
    let file = test_support::write_file(&test_dir, "TaskTest.java", source);
    let mut doc = Document::open(file.clone(), test_support::languages()).unwrap();
    let at = source.find("verify").unwrap();
    let fix = syntax::project_fixes(doc.language.unwrap(), dir.path(), &file, source, at).remove(0);
    let mut parsers = vec![tabs::open_parser_for(&mut doc)];
    let mut state = EditorState::default();
    state.open_tabs.push(doc);

    assert_eq!(fix_project(&mut state, &mut parsers, &fix), ProjectFixOutcome::Unchanged);
    add_import_of(&egui::Context::default(), &fix, &file, &mut state, &mut parsers).unwrap();

    let expected = source.replacen("package a;\n\n", "package a;\n\nimport static org.mockito.Mockito.verify;\n\n", 1);
    assert_eq!(state.open_tabs[0].buffer.to_string(), expected);
    assert_eq!(std::fs::read_to_string(&pom).unwrap(), pom_text);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), source, "the source file is the user's to save");
}
