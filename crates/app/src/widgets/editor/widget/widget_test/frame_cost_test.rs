//! What one editor frame costs as the file grows, idle and while typing.
//! Not an assertion: it prints a table to decide from.
//!
//! `cargo test --release -p foxgarden frame_cost -- --ignored --nocapture`

use super::super::*;
use super::common_test::{open_fixture, parsed};
use fg_core::Language;
use std::time::{Duration, Instant};

use ropey::Rope;

use crate::widgets::editor::widget::completion_sources::word_completion_candidates;

use crate::widgets::editor::auto_edit::{apply_auto_indent, apply_auto_pair, apply_auto_pair_delete};
use crate::widgets::editor::text_offset::byte_to_char;

const SAMPLES: usize = 40;

/// A Java class of about `lines` lines, shaped like ordinary service code.
fn java_class(lines: usize) -> String {
    let mut source = String::from("package com.example;\n\npublic class Service {\n");
    for i in 0..lines / 8 {
        source.push_str(&format!(
            "    /** Handles order number {i}. */\n    public String handleOrder{i}(String name, int count) {{\n        \
             int total = count * {i};\n        if (total > 10) {{\n            return name + \"-\" + total;\n        \
             }}\n        return \"order{i}\";\n    }}\n"
        ));
    }
    source.push_str("}\n");
    source
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times[times.len() / 2]
}

fn timed<T>(mut work: impl FnMut() -> T) -> Duration {
    median(
        (0..SAMPLES)
            .map(|_| {
                let start = Instant::now();
                std::hint::black_box(work());
                start.elapsed()
            })
            .collect(),
    )
}

/// The median idle frame, that of typing one character and that of the letter
/// that opens a word's popup, which looks up what it may name, with
/// the caret in the middle of the file and a window of ordinary size.
fn frame_costs(source: &str, view: ViewSettings) -> (Duration, Duration, Duration) {
    let (_dir, mut doc) = open_fixture(source, "Service.java");
    let mut parser = parsed(Language::Java, source);
    let id = egui::Id::new(doc.path.to_string_lossy().into_owned());
    let ctx = egui::Context::default();
    // Real fonts: without any, rows have no height, so the whole file counts as
    // visible and gets highlighted.
    crate::style::fonts::install(&ctx);
    let mut completion = None;
    let mut lsp = crate::lsp_state::LspState::default();
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::default();

    let mut run_frame = |events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let start = Instant::now();
        let _ = ctx.run_ui(input, |ui| {
            ui.memory_mut(|mem| mem.request_focus(id));
            let strip = view.show_minimap.then(|| minimap::take_strip(ui)).flatten();
            egui::ScrollArea::both().show(ui, |ui| {
                show(
                    ui,
                    &mut doc,
                    &mut parser,
                    0,
                    EditorFont::Default,
                    14.0,
                    IndentSettings::default(),
                    view,
                    None,
                    &mut None,
                    None,
                    &mut None,
                    None,
                    false,
                    &mut None,
                    &mut completion,
                    &mut HoverState::default(),
                    &mut ParameterInfoState::default(),
                    &mut GotoDefinitionState::default(),
                    &mut PeekState::default(),
                    EditorRequests::default(),
                    &mut None,
                    &mut Vec::new(),
                    &mut None,
                    &UserTemplates::default(),
                    &mut config_properties,
                    &mut lsp,
                    &mut FindReferencesState::default(),
                    &mut RenameBox::default(),
                    &mut CodeActionGutter::default(),
                    &crate::debug_state::DebugState::default(),
                    &fg_core::SaveOptions::default(),
                    &mut None,
                    &mut None,
                );
            });
            if let Some(strip) = strip {
                minimap::show(ui, strip, &doc, parser.as_ref(), 0, 0);
            }
        });
        start.elapsed()
    };

    run_frame(Vec::new());
    // The start of a statement line in the middle of the file.
    let line = source[..source.len() / 2].rfind("        int total").expect("a statement");
    text_area::set_caret(&ctx, id, Caret::at(line + 8));
    for _ in 0..5 {
        run_frame(Vec::new());
    }
    let idle = median((0..SAMPLES).map(|_| run_frame(Vec::new())).collect());
    // `ha;ha;ha;`: each starts a statement, which the methods of the class fit.
    let opening = median(
        (0..SAMPLES)
            .map(|_| {
                run_frame(vec![egui::Event::Text("h".to_string())]);
                let cost = run_frame(vec![egui::Event::Text("a".to_string())]);
                run_frame(vec![egui::Event::Text(";".to_string())]);
                cost
            })
            .collect(),
    );
    // Digits after a letter: a word is being typed, without the completion
    // popup (its candidates are measured on their own).
    let typing = median(
        (0..SAMPLES)
            .map(|i| run_frame(vec![egui::Event::Text(char::from(b'0' + (i % 10) as u8).to_string())]))
            .collect(),
    );
    (idle, typing, opening)
}

#[test]
#[ignore = "prints timings; run with --release --ignored --nocapture"]
fn frame_cost_by_file_size() {
    test_support::install_grammars();
    for lines in [1_000, 10_000, 50_000] {
        let source = java_class(lines);
        let (idle, typing, opening) = frame_costs(&source, ViewSettings::default());
        let with_minimap = ViewSettings { show_minimap: true, ..ViewSettings::default() };
        let (idle_with, typing_with, _) = frame_costs(&source, with_minimap);
        let colored = ViewSettings { color_punctuation: true, ..ViewSettings::default() };
        let (idle_colored, typing_colored, opening_colored) = frame_costs(&source, colored);

        let middle = source[..source.len() / 2].rfind("int total").expect("a statement");
        let mut edited = source.clone();
        edited.insert(middle, 'x');
        let caret = Some(byte_to_char(&edited, middle + 1));
        let rope = Rope::from_str(&source);
        let mut parser = parsed(Language::Java, &source).expect("parser");
        let tree = parser.tree().expect("parsed").clone();
        let window = middle.saturating_sub(15_000)..(middle + 15_000).min(source.len());

        eprintln!("\n{lines} lines, {} KB", source.len() / 1024);
        eprintln!("  frame, idle           {idle:?}");
        eprintln!("  frame, typing         {typing:?}");
        eprintln!("  frame, popup opens    {opening:?}");
        eprintln!("  with minimap          {idle_with:?} idle, {typing_with:?} typing");
        eprintln!("  with punctuation      {idle_colored:?} idle, {typing_colored:?} typing, {opening_colored:?} popup");
        eprintln!("  rope to_string        {:?}", timed(|| rope.to_string()));
        eprintln!("  Rope::from_str        {:?}", timed(|| Rope::from_str(&source)));
        eprintln!(
            "  auto-indent           {:?}",
            timed(|| apply_auto_indent(&source, &edited, caret, IndentSettings::default()).1)
        );
        eprintln!("  auto-pair             {:?}", timed(|| apply_auto_pair(&source, &edited, caret)));
        eprintln!(
            "  auto-pair delete      {:?}",
            timed(|| apply_auto_pair_delete(&source, &edited, caret))
        );
        eprintln!("  diff_edit             {:?}", timed(|| syntax::diff_edit(&source, &edited)));
        let (there, back) = (syntax::diff_edit(&source, &edited), syntax::diff_edit(&edited, &source));
        eprintln!(
            "  reparse, two edits    {:?}",
            timed(|| {
                parser.reparse(&edited, there);
                parser.reparse(&source, back);
            })
        );
        eprintln!("  syntax_errors         {:?}", timed(|| syntax::syntax_errors(&tree)));
        eprintln!(
            "  highlight window      {:?}",
            timed(|| syntax::highlight_spans_in(&tree, &source, Language::Java, window.clone(), false))
        );
        eprintln!(
            "  foldable ranges       {:?}",
            timed(|| syntax::foldable_ranges(&tree, &source, Language::Java))
        );
        eprintln!(
            "  word candidates       {:?}",
            timed(|| word_completion_candidates(&source, "to", Some(Language::Java), &UserTemplates::default()))
        );
    }
}
