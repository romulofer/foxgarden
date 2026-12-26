
use super::*;

#[test]
fn diagnostic_on_line_finds_a_diagnostic_starting_on_that_line() {
    let (_dir, mut doc) = test_support::temp_document("Foo.java", "class Foo {\n  int x;\n}");
    doc.lsp_diagnostics = vec![fg_core::Diagnostic {
        range: 14..19, // "int x" on line 1
        severity: fg_core::Severity::Warning,
        message: "unused variable".to_string(),
        server: None,
    }];
    let found = diagnostic_on_line(&doc, 1).expect("a diagnostic starts on line 1");
    assert_eq!(found.message, "unused variable");
}

#[test]
fn diagnostic_on_line_is_none_when_no_diagnostic_starts_there() {
    let (_dir, mut doc) = test_support::temp_document("Foo.java", "class Foo {\n  int x;\n}");
    doc.lsp_diagnostics = vec![fg_core::Diagnostic {
        range: 14..19,
        severity: fg_core::Severity::Warning,
        message: "unused variable".to_string(),
        server: None,
    }];
    assert!(diagnostic_on_line(&doc, 0).is_none());
}

#[test]
fn offers_from_response_keeps_only_actions_with_a_real_edit() {
    let value = serde_json::json!([
        { "title": "Organize imports", "kind": "source.organizeImports" },
        {
            "title": "Remove unused import",
            "kind": "quickfix",
            "edit": {
                "changes": {
                    "file:///a/Foo.java": [
                        { "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 1, "character": 0 } }, "newText": "" }
                    ]
                }
            }
        }
    ]);
    let offers = offers_from_response(value);
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].title, "Remove unused import");
}

#[test]
fn offers_from_response_a_null_result_is_empty() {
    assert!(offers_from_response(serde_json::Value::Null).is_empty());
}

fn tracked_with_offers(offers: Vec<Offer>) -> CodeActionGutter {
    CodeActionGutter {
        tracked: Some(Tracked {
            doc_path: PathBuf::from("/a/Main.java"),
            line: 0,
            version: 0,
            pending: None,
            lint_fixes: Vec::new(),
            offers,
            held_back: Vec::new(),
            open: false,
            selected: 0,
            name: None,
            is_looking: false,
            searching: None,
            notice: None,
        }),
        confirmed: None,
    }
}

fn dummy_offer() -> Offer {
    Offer {
        title: "Organize imports".to_string(),
        fix: QuickFix::Edit(lsp_types::WorkspaceEdit::default()),
    }
}

#[test]
fn open_picker_opens_the_popup_when_the_caret_line_has_an_offer() {
    let mut gutter = tracked_with_offers(vec![dummy_offer()]);
    assert!(gutter.open_picker());
    assert!(gutter.tracked.as_ref().unwrap().open);
}

#[test]
fn open_picker_is_a_no_op_with_no_offer_to_show() {
    let mut gutter = tracked_with_offers(Vec::new());
    assert!(!gutter.open_picker());
    assert!(!gutter.tracked.as_ref().unwrap().open);

    let mut empty = CodeActionGutter::default();
    assert!(!empty.open_picker());
    assert!(empty.tracked.is_none());
}

/// Real captured jdtls 1.60.0 reply (trimmed), live-verifying this
/// checkpoint's own example (an unused import): every offer it sent —
/// "Organize imports" among them — came back as a bare `Command`
/// named `java.apply.workspaceEdit` whose single argument *is* the
/// edit, not a `CodeAction` literal with its own `edit` field. Without
/// `offer_from_item`'s special case for this exact shape, this whole
/// reply parsed to zero offers — a real gap this test pins down.
#[test]
fn offers_from_response_reads_jdtls_own_java_apply_workspace_edit_command() {
    test_support::install_grammars();
    let value = serde_json::json!([
        {
            "title": "Organize imports",
            "command": "java.apply.workspaceEdit",
            "arguments": [{
                "changes": {
                    "file:///a/Main.java": [
                        { "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 1, "character": 0 } }, "newText": "" }
                    ]
                }
            }]
        },
        { "title": "Some other server-side command", "command": "java.some.other.command" }
    ]);
    let offers = offers_from_response(value);
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].title, "Organize imports");
}

/// A Maven project without Lombok, and a tab importing it whose one
/// diagnostic, of `severity`, is the unresolved import.
fn document_missing_lombok(severity: fg_core::Severity) -> (tempfile::TempDir, Document) {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    test_support::write_file(dir.path(), "pom.xml", "<project>\n  <artifactId>app</artifactId>\n</project>\n");
    let source = "import lombok.Data;\n@Data\nclass Task {}\n";
    let path = test_support::write_file(dir.path(), "Task.java", source);
    let mut doc = Document::open(path, test_support::languages()).unwrap();
    doc.project_root = Some(dir.path().to_path_buf());
    doc.lsp_diagnostics = vec![fg_core::Diagnostic {
        range: 7..13,
        severity,
        message: "The import lombok cannot be resolved".to_string(),
        server: None,
    }];
    (dir, doc)
}

#[test]
fn an_unresolved_import_offers_to_add_its_dependency_before_the_server_answers() {
    let (dir, mut doc) = document_missing_lombok(fg_core::Severity::Error);
    let mut gutter = CodeActionGutter::default();
    gutter.update(&mut doc, 0, &mut LspState::default());

    let tracked = gutter.tracked.as_mut().unwrap();
    assert_eq!(tracked.offers.len(), 1);
    assert!(tracked.offers[0].title.contains("lombok"), "{}", tracked.offers[0].title);
    assert!(matches!(&tracked.offers[0].fix, QuickFix::Project { fix, .. } if fix.file == Some(dir.path().join("pom.xml"))));

    let (tx, rx) = std::sync::mpsc::channel();
    tracked.pending = Some(rx);
    tx.send(Ok(serde_json::json!([{ "title": "Remove import", "edit": { "changes": {} } }]))).unwrap();
    gutter.update(&mut doc, 0, &mut LspState::default());
    let titles: Vec<&str> = gutter.tracked.as_ref().unwrap().offers.iter().map(|offer| offer.title.as_str()).collect();
    assert_eq!(titles.len(), 2, "the server's offers join it: {titles:?}");
    assert_eq!(titles[1], "Remove import");
}

#[test]
fn a_warning_on_an_import_offers_no_dependency() {
    let (_dir, mut doc) = document_missing_lombok(fg_core::Severity::Warning);
    let mut gutter = CodeActionGutter::default();
    gutter.update(&mut doc, 0, &mut LspState::default());
    assert!(gutter.tracked.unwrap().offers.is_empty());
}

/// `document_missing_lombok` with `@Data` alone, and a gutter whose request
/// for it is still in flight.
fn gutter_waiting_with_an_import() -> (tempfile::TempDir, Document, CodeActionGutter, ReplySender) {
    let (dir, mut doc) = document_missing_lombok(fg_core::Severity::Error);
    doc.buffer.replace(ropey::Rope::from_str("@Data\nclass Task {}\n"));
    doc.lsp_diagnostics[0].range = 1..5;
    let mut gutter = CodeActionGutter::default();
    gutter.update(&mut doc, 0, &mut LspState::default());
    let tracked = gutter.tracked.as_mut().unwrap();
    assert_eq!(tracked.offers.len(), 1, "without a server to ask it is offered at once");
    assert_eq!(tracked.offers[0].imported_name(), Some("lombok.Data"));

    tracked.held_back = std::mem::take(&mut tracked.offers);
    let (tx, rx) = std::sync::mpsc::channel();
    tracked.pending = Some(rx);
    (dir, doc, gutter, tx)
}

type ReplySender = std::sync::mpsc::Sender<Result<serde_json::Value, ResponseError>>;

fn import_action(name: &str) -> serde_json::Value {
    let start = serde_json::json!({ "line": 0, "character": 0 });
    serde_json::json!([{
        "title": "Import it",
        "edit": { "changes": { "file:///a/Task.java": [
            { "range": { "start": start, "end": start }, "newText": format!("import {name};\n\n") }
        ] } }
    }])
}

#[test]
fn a_dependency_with_an_import_is_offered_once_the_server_has_no_such_import() {
    for reply in [import_action("lombok.DataSource"), serde_json::Value::Null] {
        let (_dir, mut doc, mut gutter, tx) = gutter_waiting_with_an_import();
        gutter.update(&mut doc, 0, &mut LspState::default());
        assert!(gutter.tracked.as_ref().unwrap().offers.is_empty(), "nothing before the reply");
        tx.send(Ok(reply)).unwrap();
        gutter.update(&mut doc, 0, &mut LspState::default());
        assert!(matches!(gutter.tracked.as_ref().unwrap().offers[0].fix, QuickFix::Project { .. }));
    }

    let (_dir, mut doc, mut gutter, tx) = gutter_waiting_with_an_import();
    drop(tx);
    gutter.update(&mut doc, 0, &mut LspState::default());
    assert_eq!(gutter.tracked.unwrap().offers.len(), 1, "a server that went away answers nothing");
}

#[test]
fn a_dependency_whose_name_the_server_can_import_is_not_offered() {
    let (_dir, mut doc, mut gutter, tx) = gutter_waiting_with_an_import();
    tx.send(Ok(import_action("lombok.Data"))).unwrap();
    gutter.update(&mut doc, 0, &mut LspState::default());
    let titles: Vec<&str> = gutter.tracked.as_ref().unwrap().offers.iter().map(|offer| offer.title.as_str()).collect();
    assert_eq!(titles, ["Import it"]);
}

#[test]
fn a_dependency_comes_after_the_servers_import_of_a_namesake() {
    let (_dir, mut doc, mut gutter, tx) = gutter_waiting_with_an_import();
    tx.send(Ok(import_action("com.acme.Data"))).unwrap();
    gutter.update(&mut doc, 0, &mut LspState::default());
    let offers = &gutter.tracked.as_ref().unwrap().offers;
    assert_eq!(offers.len(), 2);
    assert_eq!(offers[0].title, "Import it");
    assert!(matches!(offers[1].fix, QuickFix::Project { .. }));
}

fn picked_import(gutter: &mut CodeActionGutter) -> Option<String> {
    match gutter.take_confirmed()? {
        QuickFix::Project { fix, .. } => fix.import,
        QuickFix::Edit(_) | QuickFix::Text { .. } | QuickFix::AllOfLinter { .. } | QuickFix::Search(_) => None,
    }
}

#[test]
fn the_picker_is_worked_by_the_arrows_and_enter() {
    let (_dir, doc) = test_support::temp_document("Foo.java", "class Foo { Order x; }");
    let mut gutter = CodeActionGutter::default();
    gutter.look_for_imports(&doc, 0, 12..17);
    assert!(!gutter.is_picking(), "nothing found yet");
    assert_eq!(gutter.looked_for(), Some(12..17));
    gutter.press(egui::Key::Enter);
    assert!(picked_import(&mut gutter).is_none());

    let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    gutter.set_imports(&doc, names(&["a.Order", "b.Order"]), false);
    assert!(gutter.is_picking());
    for key in [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowDown] {
        gutter.press(key);
    }
    // One found later leaves the selected one selected.
    gutter.set_imports(&doc, names(&["a.Order", "aa.Order", "b.Order"]), true);
    assert_eq!(gutter.looked_for(), None);
    gutter.press(egui::Key::Enter);
    assert_eq!(picked_import(&mut gutter).as_deref(), Some("b.Order"));
    assert!(!gutter.is_picking());
}

#[test]
fn the_picker_for_imports_goes_with_escape_an_edit_or_nothing_found() {
    let (_dir, mut doc) = test_support::temp_document("Foo.java", "class Foo { Order x; }");
    let mut lsp = LspState::default();
    let mut gutter = CodeActionGutter::default();
    let mut open = |gutter: &mut CodeActionGutter, doc: &mut Document, found: &[&str]| {
        gutter.look_for_imports(doc, 0, 12..17);
        gutter.set_imports(doc, found.iter().map(|name| name.to_string()).collect(), true);
        gutter.update(doc, 0, &mut lsp);
        gutter.is_picking()
    };
    assert!(open(&mut gutter, &mut doc, &["a.Order"]));
    gutter.press(egui::Key::Escape);
    assert!(!gutter.is_picking());
    assert!(!open(&mut gutter, &mut doc, &[]));
    assert!(gutter.tracked.is_none());

    assert!(open(&mut gutter, &mut doc, &["a.Order"]));
    doc.lsp_version += 1;
    gutter.update(&mut doc, 0, &mut LspState::default());
    assert!(!gutter.is_picking());
}

/// `document_missing_lombok`, importing a class no installed extension knows.
fn document_missing_jsoup() -> (tempfile::TempDir, Document) {
    let (dir, mut doc) = document_missing_lombok(fg_core::Severity::Error);
    doc.buffer.replace(ropey::Rope::from_str("import org.jsoup.Jsoup;\nclass Task {}\n"));
    (dir, doc)
}

/// Updates `gutter` until its search is over.
fn wait_for_search(gutter: &mut CodeActionGutter, doc: &mut Document) {
    let start = std::time::Instant::now();
    while gutter.tracked.as_ref().unwrap().searching.is_some() {
        assert!(start.elapsed().as_secs() < 10, "the search ends");
        std::thread::sleep(std::time::Duration::from_millis(2));
        gutter.update(doc, 0, &mut LspState::default());
    }
}

#[test]
fn a_library_is_searched_for_only_once_picked() {
    let (_dir, mut doc) = document_missing_jsoup();
    let mut gutter = CodeActionGutter::default();
    gutter.update(&mut doc, 0, &mut LspState::default());
    let tracked = gutter.tracked.as_mut().unwrap();
    assert_eq!(tracked.offers.len(), 1);
    assert!(matches!(tracked.offers[0].fix, QuickFix::Search(_)));
    assert!(tracked.searching.is_none());

    tracked.open = true;
    let picked = tracked.pick(0, |url| {
        let is_search = url.contains("solrsearch");
        let found = r#"{"response":{"docs":[{"g":"org.jsoup","a":"jsoup","v":"1.0"}]}}"#;
        Ok(if is_search { found } else { "<release>1.0</release>" }.to_string())
    });
    assert!(picked.is_none(), "nothing to apply yet");
    assert!(tracked.notice.is_some());
    assert!(gutter.wants_repaint());
    wait_for_search(&mut gutter, &mut doc);

    assert!(gutter.is_picking(), "it stays for what was found");
    gutter.press(egui::Key::Enter);
    let Some(QuickFix::Project { fix, .. }) = gutter.take_confirmed() else { panic!("a fix is picked") };
    assert!(fix.title[0].text.contains("org.jsoup:jsoup"));
}

#[test]
fn a_search_without_a_result_says_so_and_picks_nothing() {
    for fetch in [(|_| Ok(r#"{"response":{"docs":[]}}"#.to_string())) as Fetch, |_| Err("offline".to_string())] {
        let (_dir, mut doc) = document_missing_jsoup();
        let mut gutter = CodeActionGutter::default();
        gutter.update(&mut doc, 0, &mut LspState::default());
        gutter.tracked.as_mut().unwrap().open = true;
        gutter.tracked.as_mut().unwrap().pick(0, fetch);
        wait_for_search(&mut gutter, &mut doc);
        let notice = gutter.tracked.as_ref().unwrap().notice.clone().unwrap();
        assert!(notice.contains("org.jsoup.Jsoup") || notice.contains("offline"), "{notice}");
        gutter.press(egui::Key::Enter);
        assert!(gutter.take_confirmed().is_none());
    }
}
