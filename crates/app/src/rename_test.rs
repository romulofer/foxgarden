use std::path::Path;

use super::*;

/// A project with `Order.java` open in a tab and `Shop.java` closed, both
/// naming `Order`, and the reply that renames it to `Sale` in both.
struct Renaming {
    dir: tempfile::TempDir,
    state: EditorState,
    parsers: Vec<Option<IncrementalParser>>,
    tx: std::sync::mpsc::Sender<Result<serde_json::Value, ResponseError>>,
    rename: RenameState,
}

fn renaming() -> Renaming {
    renaming_opened_as(|dir| dir.to_path_buf())
}

/// `opened_as` tells the path the project's folder was opened by.
fn renaming_opened_as(opened_as: impl FnOnce(&Path) -> PathBuf) -> Renaming {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Order.java"), "class Order {}\n").unwrap();
    std::fs::write(dir.path().join("Shop.java"), "class Shop { Order order; }\n").unwrap();
    let mut state = test_support::editor_state();
    let index = state.open_tab(opened_as(dir.path()).join("Order.java")).unwrap();
    let parsers = vec![crate::panels::tabs::open_parser_for(&mut state.open_tabs[index])];
    let versions = state.open_tabs.iter().map(|doc| (doc.path.clone(), doc.lsp_version)).collect();
    let (tx, rx) = std::sync::mpsc::channel();
    let rename = RenameState { asked: Some(Asked { rx: Some(rx), versions }) };
    Renaming { dir, state, parsers, tx, rename }
}

fn edit_at(character: u32) -> serde_json::Value {
    serde_json::json!([{
        "range": { "start": { "line": 0, "character": character }, "end": { "line": 0, "character": character + 5 } },
        "newText": "Sale",
    }])
}

fn reply(dir: &Path) -> serde_json::Value {
    let uri = |name: &str| crate::lsp_state::file_uri(&dir.join(name)).unwrap().to_string();
    serde_json::json!({ "changes": { uri("Order.java"): edit_at(6), uri("Shop.java"): edit_at(13) } })
}

impl Renaming {
    fn poll(&mut self) -> Option<Result<usize, String>> {
        self.rename.poll(&egui::Context::default(), &mut self.state, &mut self.parsers)
    }

    fn closed_file(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("Shop.java")).unwrap()
    }
}

#[test]
fn a_reply_changes_the_open_tab_and_the_closed_file() {
    let mut renaming = renaming();
    assert_eq!(renaming.poll(), None, "no reply yet");
    renaming.tx.send(Ok(reply(renaming.dir.path()))).unwrap();
    assert_eq!(renaming.poll(), Some(Ok(2)));
    assert_eq!(renaming.state.open_tabs[0].buffer.to_string(), "class Sale {}\n");
    assert_eq!(renaming.closed_file(), "class Shop { Sale order; }\n");
    assert!(!renaming.rename.wants_repaint());
}

#[test]
fn a_reply_about_text_edited_since_changes_nothing_and_says_so() {
    let mut renaming = renaming();
    let doc = &mut renaming.state.open_tabs[0];
    doc.buffer.insert(0, "// typed meanwhile\n");
    doc.lsp_version += 1;
    renaming.tx.send(Ok(reply(renaming.dir.path()))).unwrap();
    assert_eq!(renaming.poll(), Some(Err(t().errors.rename_text_changed.to_string())));
    assert_eq!(renaming.state.open_tabs[0].buffer.to_string(), "// typed meanwhile\nclass Order {}\n");
    assert_eq!(renaming.closed_file(), "class Shop { Order order; }\n");
}

/// A server names files by their real paths.
#[cfg(unix)]
#[test]
fn a_tab_opened_through_a_link_is_changed_as_a_tab() {
    let mut renaming = renaming_opened_as(|dir| {
        let link = dir.join("link");
        std::os::unix::fs::symlink(dir, &link).unwrap();
        link
    });
    renaming.tx.send(Ok(reply(renaming.dir.path()))).unwrap();
    assert_eq!(renaming.poll(), Some(Ok(2)));
    assert_eq!(renaming.state.open_tabs[0].buffer.to_string(), "class Sale {}\n");
    assert!(renaming.state.open_tabs[0].is_dirty(), "the tab was changed, not the file under it");
}

#[test]
fn a_refused_an_empty_and_a_lost_reply_are_told() {
    let mut refused = renaming();
    refused.tx.send(Err(ResponseError { code: -32803, message: "not a symbol".into() })).unwrap();
    assert_eq!(refused.poll(), Some(Err("not a symbol".into())));

    let mut empty = renaming();
    empty.tx.send(Ok(serde_json::Value::Null)).unwrap();
    assert_eq!(empty.poll(), Some(Err(t().errors.rename_nothing.to_string())));

    let mut lost = renaming();
    lost.tx = std::sync::mpsc::channel().0;
    assert_eq!(lost.poll(), Some(Err(t().errors.rename_no_server.to_string())));
    assert_eq!(lost.poll(), None, "told once");
}
