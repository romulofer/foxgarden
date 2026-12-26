//! Undo of edits made to an open document from outside the editor widget.

use super::super::*;
use super::common_test::*;

use ropey::Rope;

fn frame(ctx: &egui::Context, doc: &mut Document, parser: &mut Option<IncrementalParser>, events: Vec<egui::Event>) {
    let id = editor_id(&doc.path, 0);
    let modifiers = events
        .iter()
        .find_map(|e| match e {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    let _ = ctx.run_ui(
        egui::RawInput {
            events,
            modifiers,
            ..Default::default()
        },
        |ui| {
            ui.memory_mut(|mem| mem.request_focus(id));
            show_with_defaults(ui, doc, parser);
        },
    );
}

/// A rename or quick fix from a language server writes the buffer directly;
/// `record_undo_step` is what lets Ctrl+Z in the editor put it back.
#[test]
fn an_edit_recorded_for_a_path_is_undone_in_its_editor() {
    let (_dir, mut doc) = open_fixture("int count = 1;", "Notes.java");
    let mut parser = parsed(Language::Java, "int count = 1;");
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    frame(&ctx, &mut doc, &mut parser, Vec::new());

    record_undo_step(&ctx, &doc.path, "int count = 1;");
    doc.buffer.replace(Rope::from_str("int total = 1;"));
    frame(&ctx, &mut doc, &mut parser, Vec::new());

    frame(&ctx, &mut doc, &mut parser, vec![command_key_event(egui::Key::Z)]);
    assert_eq!(doc.buffer.to_string(), "int count = 1;");
}

/// The second pane of an unsplit window never showed the file, so it gets
/// no history of its own to hold a copy of the text in.
#[test]
fn a_pane_that_never_showed_the_path_records_nothing() {
    let (_dir, mut doc) = open_fixture("a", "Notes.java");
    let mut parser = parsed(Language::Java, "a");
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    frame(&ctx, &mut doc, &mut parser, Vec::new());

    record_undo_step(&ctx, &doc.path, "a");

    assert!(text_area::peek_caret(&ctx, editor_id(&doc.path, 0)).is_some());
    assert!(text_area::peek_caret(&ctx, editor_id(&doc.path, 1)).is_none());
}

/// Formatting changes how the file is indented, and undoing it changes that
/// back: the next Tab has to fit the code there is.
#[test]
fn an_undo_brings_the_indentation_back() {
    let wide = "class A {\n    int x;\n    int y;\n}\n";
    let narrow = "class A {\n  int x;\n  int y;\n}\n";
    let (_dir, mut doc) = open_fixture(wide, "A.java");
    let mut parser = parsed(Language::Java, wide);
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    frame(&ctx, &mut doc, &mut parser, Vec::new());
    record_undo_step(&ctx, &doc.path, wide);
    doc.buffer.replace(Rope::from_str(narrow));
    doc.detected_indent = fg_core::detect_indent(narrow);
    frame(&ctx, &mut doc, &mut parser, Vec::new());
    assert_eq!(doc.detected_indent.map(|indent| indent.width), Some(2));

    frame(&ctx, &mut doc, &mut parser, vec![command_key_event(egui::Key::Z)]);
    assert_eq!(doc.buffer.to_string(), wide);
    assert_eq!(doc.detected_indent.map(|indent| indent.width), Some(4));
}
