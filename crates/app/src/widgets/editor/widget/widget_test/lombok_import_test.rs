//! A Lombok import typed by hand, completed by a real jdt.ls.

use std::time::{Duration, Instant};

use super::common_test::*;
use super::completion_test::visible_labels;
use crate::lsp_state::lsp_state_test::lombok_project_test::LombokProject;

use fg_core::{Document, Language};

use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::completion::CompletionState;
use crate::widgets::editor::references::FindReferencesState;
use crate::widgets::editor::rename::RenameBox;

const SOURCE: &str = "package com.example;\n\nimport |\n\npublic class Board {}\n";

fn frames(project: &mut LombokProject, doc: &mut Document, completion: &mut Option<CompletionState>, caret: usize, frames: Vec<Vec<egui::Event>>) {
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    typing_session(
        doc,
        &mut parser,
        None,
        completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut project.lsp,
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        caret,
        frames,
    );
}

/// Types `typed` after `import `, waits for the popup to offer `Data` without
/// another key, accepts it and gives the file back.
fn complete_import(project: &mut LombokProject, doc: &mut Document, typed: &str) -> String {
    let mut completion = None;
    let start = SOURCE.find('|').unwrap();
    frames(project, doc, &mut completion, start, typed_frames(typed));

    let caret = start + typed.len();
    let deadline = Instant::now() + Duration::from_secs(240);
    let position = loop {
        project.sync(doc);
        frames(project, doc, &mut completion, caret, vec![vec![]]);
        let text = doc.buffer.to_string();
        let state = completion.as_ref().expect("the popup stays open until the server answers");
        let position = state.visible(&text, caret).iter().position(|item| item.detail.as_deref() == Some("lombok.Data"));
        if let Some(position) = position {
            break position;
        }
        assert!(Instant::now() < deadline, "never offered after {typed:?}: {:?}", visible_labels(state, &text, caret));
        std::thread::sleep(Duration::from_millis(20));
    };

    let mut keys = vec![vec![key_event(egui::Key::ArrowDown)]; position];
    keys.extend(typed_frames("\n"));
    frames(project, doc, &mut completion, caret, keys);
    doc.buffer.to_string()
}

/// The first import is typed before the server has even started.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21 and lombok 1.18.48 in ~/.m2; run with --ignored"]
fn a_lombok_import_is_completed_by_a_real_server_before_and_after_it_is_ready() {
    let source = SOURCE.replace('|', "");
    let imported = SOURCE.replace('|', "lombok.Data;");
    let (mut project, mut doc) = LombokProject::with_board(&source);
    project.sync(&mut doc);
    assert!(!project.lsp.serves(&doc), "it is still starting");

    for typed in ["lombok.Da", "lombok.", "lombok.Da"] {
        assert_eq!(complete_import(&mut project, &mut doc, typed), imported, "{typed}");
        doc.buffer.replace(ropey::Rope::from_str(&source));
        doc.lsp_sync_pending = true;
        doc.lsp_version += 1;
    }
}
