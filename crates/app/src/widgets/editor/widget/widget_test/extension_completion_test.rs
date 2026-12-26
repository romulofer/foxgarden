//! Completions an installed extension offers from its own process, in a file no
//! language server serves.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use super::super::*;
use super::common_test::*;
use super::completion_test::visible_labels;

const MANIFEST: &str = r#"
id = "widget-words"
name = "Words"
version = "0.1.0"
schema_version = 1
capabilities = ["process_exec"]

[process]
command = "run.sh"
persistent = true
completions = ["widgetwords"]

[[languages]]
id = "widgetwords"
display_name = "Words"
file_extensions = ["widgetwords"]
"#;

/// Offers two words and says how many it was asked for by now.
const PROGRAM: &str = r#"#!/bin/sh
n=0
while read -r line; do
  n=$((n+1))
  echo "{\"result\":[{\"label\":\"spin\",\"kind\":\"function\"},{\"label\":\"sparkle\",\"insert\":\"sparkle!\"},{\"label\":\"spam$n\"},{\"label\":\"other\"}]}"
done
"#;

struct Editor {
    _dir: tempfile::TempDir,
    doc: Document,
    completion: Option<CompletionState>,
    caret: usize,
}

impl Editor {
    fn frames(&mut self, frames: Vec<Vec<egui::Event>>) {
        let before = self.doc.buffer.len_bytes();
        typing_session(
            &mut self.doc,
            &mut None,
            None,
            &mut self.completion,
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut crate::lsp_state::LspState::default(),
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            self.caret,
            frames,
        );
        self.caret = self.caret + self.doc.buffer.len_bytes() - before;
    }

    /// What is listed for `text`, typed, once the extension has answered.
    fn listed_for(&mut self, text: &str) -> Vec<String> {
        self.frames(typed_frames(text));
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.completion.as_ref().is_some_and(CompletionState::has_pending_lsp) {
            assert!(Instant::now() < deadline, "no answer came");
            std::thread::sleep(Duration::from_millis(5));
            self.frames(vec![vec![]]);
        }
        let state = self.completion.as_ref();
        state.map(|state| visible_labels(state, &self.doc.buffer.to_string(), self.caret)).unwrap_or_default()
    }
}

#[test]
fn a_word_is_completed_by_an_extensions_own_process() {
    let installed = test_support::tempdir();
    let extension = installed.path().join("widget-words");
    test_support::write_file(&extension, "extension.toml", MANIFEST);
    let program = test_support::write_file(&extension, "run.sh", PROGRAM);
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut registry = fg_extension::Registry::new();
    let problems = fg_languages::register_installed(&mut registry, installed.path(), &[]);
    assert!(problems.is_empty(), "{problems:?}");
    syntax::install_extension_providers(&registry);

    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "a.widgetwords", "");
    let doc = Document::open(path, &registry).unwrap();
    let mut editor = Editor { _dir: dir, doc, completion: None, caret: 0 };

    // `other` does not match, and the letters after the second ask nothing anew.
    assert_eq!(editor.listed_for("sp"), ["spam1", "sparkle", "spin"]);
    assert_eq!(editor.listed_for("a"), ["spam1", "sparkle"]);
    assert_eq!(editor.listed_for("r"), ["sparkle"]);
    editor.frames(vec![vec![key_event(egui::Key::Tab)]]);
    assert_eq!(editor.doc.buffer.to_string(), "sparkle!");

    // The next word is asked of the same process.
    assert_eq!(editor.listed_for(" spa"), ["spam2", "sparkle"]);
}
