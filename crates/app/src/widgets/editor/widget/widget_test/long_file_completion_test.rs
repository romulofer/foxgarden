//! The popup of a word in a file so long that a thread gathers its list.

use std::time::{Duration, Instant};

use fg_core::Language;

use super::common_test::{open_fixture, parsed};
use crate::lsp_state::{CompletionServer, LspState};
use crate::panels::config_properties::ConfigPropertiesState;
use crate::widgets::editor::templates::UserTemplates;
use crate::widgets::editor::widget::completion_sources::open_word_popup;

/// What the popup of `ha` lists in a class of `methods` methods, when it opens
/// and once it is there.
fn listed(methods: usize) -> (Vec<String>, Vec<String>) {
    let body: String = (0..methods).map(|i| format!("    public String handleOrder{i}(String name) {{ return name; }}\n")).collect();
    let source = format!("class Service {{\n    void run() {{\n        ha\n    }}\n{body}}}\n");
    let word = source.find("ha\n").unwrap();
    let (_dir, doc) = open_fixture(&source, "Service.java");
    let parser = parsed(Language::Java, &source);
    let mut popup = open_word_popup(
        &egui::Context::default(),
        &doc,
        &parser,
        None,
        &LspState::default(),
        &ConfigPropertiesState::default(),
        &source,
        None,
        word,
        word + 2,
        &UserTemplates::default(),
    );
    let labels = |popup: &crate::widgets::editor::completion::CompletionState| {
        popup.visible(&source, word + 2).into_iter().map(|item| format!("{} {}", item.label, item.detail.as_deref().unwrap_or_default())).collect()
    };
    let at_first: Vec<String> = labels(&popup);
    if popup.is_gathering() {
        assert!(popup.may_still_fill(&source, word + 2, CompletionServer::Absent), "it would be closed");
        assert!(!popup.is_only_waiting(&source, word + 2), "the next letter would begin again");
        assert!(!popup.may_still_fill(&source, word + 3, CompletionServer::Absent), "the word has ended");
    }
    let start = Instant::now();
    while popup.is_gathering() && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(5));
        popup.poll_gathered();
    }
    (at_first, labels(&popup))
}

#[test]
fn the_popup_of_a_long_file_opens_empty_and_then_lists_what_a_short_ones_does() {
    test_support::install_grammars();
    let (at_once, later) = listed(20);
    assert_eq!(at_once, later);
    assert_eq!(at_once.len(), 20, "{at_once:?}");

    let (at_first, later) = listed(8_000);
    assert!(at_first.is_empty());
    assert_eq!(later.len(), 8_000);
    assert!(at_once.iter().all(|label| later.contains(label)), "{at_once:?}");
}
