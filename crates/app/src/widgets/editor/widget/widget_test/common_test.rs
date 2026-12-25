//! Shared test fixtures/event-builders for every `widget::widget_test::*` topic
//! module below — `open_fixture`/`parsed`/the `focused_frame*` family/the
//! `*_event` builders are all reused across more than one topic, so they
//! live here once rather than being copy-pasted per file. `pub(super)` on
//! each one keeps them visible to every sibling test module without making
//! them part of `widget`'s own public surface.

mod keys_test;
mod requests_test;
mod selections_test;

use super::super::*;
use fg_core::Language;

pub(super) use keys_test::*;
pub(super) use requests_test::*;
pub(super) use selections_test::*;

/// `test_support::temp_document` takes `(name, contents)`; every one of
/// this module's ~50 call sites was already written the other way
/// around (`(contents, filename)`, matching how the fixture text reads
/// as the "main" argument in a test body), so this keeps that order
/// rather than touching all of them.
pub(super) fn open_fixture(contents: &str, filename: &str) -> (tempfile::TempDir, Document) {
    test_support::temp_document(filename, contents)
}

/// Builds a freshly parsed `Some(IncrementalParser)`, matching what
/// `panels::tabs::open_parser_for` produces for any file with a
/// recognized language — `show`'s tests always exercise the "has a
/// language" path unless a test says otherwise.
pub(super) fn parsed(language: Language, source: &str) -> Option<IncrementalParser> {
    // A parser needs the shipped grammars installed (Track 24
    // Phase 3); this test builds one by hand rather than through a
    // fixture that would have installed them already.
    test_support::install_grammars();
    let mut parser = IncrementalParser::new(language).expect("an installed grammar must load");
    parser.parse(source);
    Some(parser)
}

// The tests below drive `show` through a real, reused `egui::Context`
// (rather than the fire-and-forget `egui::__run_test_ui` used above),
// since they need to simulate focused keyboard events: `show`'s
// multi-cursor branches only run once `output.cursor_range` is `Some`,
// which egui only produces for a widget that currently has keyboard
// focus. `show`'s `.id_salt(doc.path...)` makes the widget's id
// reproducible outside of `show` itself, so a test can request focus on
// exactly that id before calling `show`.
pub(super) fn focused_frame(doc: &mut Document, parser: &mut Option<IncrementalParser>, events: Vec<egui::Event>) {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    // `RawInput::modifiers` ("which modifier keys are down at the start
    // of the frame") is a separate top-level field from each
    // `Event::Key`'s own `modifiers` — it's what `ui.input(|i|
    // i.modifiers)` actually reads (e.g. `Ctrl+J`'s `modifiers.command`
    // check), not the per-event field. Left at its `..Default::default()`
    // value (`NONE`), a simulated `Ctrl+<key>` event would carry the
    // right modifiers on the event itself but still read as unmodified —
    // so derive it from whichever `Key` event carries it.
    let modifiers = events
        .iter()
        .find_map(|e| match e {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    let raw_input = egui::RawInput {
        events,
        modifiers,
        ..Default::default()
    };
    let _ = ctx.run_ui(raw_input, |ui| {
        // `show` sets the widget's id via `.id(egui::Id::new(id_salt))`
        // — a pure hash of the path string, independent of which `Ui`
        // ends up calling `.show()` — so replicate that exact
        // computation here or the id won't match and `request_focus`
        // will target nothing.
        let id = egui::Id::new(doc.path.to_string_lossy().into_owned());
        ui.memory_mut(|mem| mem.request_focus(id));
        show_with_defaults(ui, doc, parser);
    });
}

/// Drives `show` across a sequence of frames on one shared, focused
/// `egui::Context` — needed to reproduce a real multi-keystroke typing
/// session, where `completion`'s state from one frame affects the next
/// frame's triggers, unlike `focused_frame`'s one-shot use. A warm-up
/// frame establishes focus and lets the caret be placed via
/// `text_area::set_caret` (same shape `focused_frame_with_selection`
/// above uses); each of `frames_events` then gets its own real frame.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors `show`'s own parameter list, which carries the same allowance for the same reason — a test driver that bundled them would stop matching the call it exists to exercise"
)]
pub(super) fn typing_session(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    project: Option<&fg_core::Project>,
    completion: &mut Option<CompletionState>,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    lsp: &mut crate::lsp_state::LspState,
    find_references: &mut FindReferencesState,
    rename_box: &mut RenameBox,
    code_action_gutter: &mut CodeActionGutter,
    initial_caret: usize,
    frames_events: Vec<Vec<egui::Event>>,
) {
    typing_session_with(doc, parser, project, completion, config_properties, lsp, find_references, rename_box, code_action_gutter, initial_caret, frames_events, |_| {});
}

/// `typing_session` that calls `before_frame` with the index of each of
/// `frames_events` right ahead of its frame, for something that happens
/// while the user types (a server's reply landing).
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors `show`'s own parameter list, which carries the same allowance for the same reason — a test driver that bundled them would stop matching the call it exists to exercise"
)]
pub(super) fn typing_session_with(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    project: Option<&fg_core::Project>,
    completion: &mut Option<CompletionState>,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    lsp: &mut crate::lsp_state::LspState,
    find_references: &mut FindReferencesState,
    rename_box: &mut RenameBox,
    code_action_gutter: &mut CodeActionGutter,
    initial_caret: usize,
    frames_events: Vec<Vec<egui::Event>>,
    mut before_frame: impl FnMut(usize),
) {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let id = egui::Id::new(doc.path.to_string_lossy().into_owned());

    let mut run_frame = |ctx: &egui::Context, raw_input: egui::RawInput| {
        let _ = ctx.run_ui(raw_input, |ui| {
            ui.memory_mut(|mem| mem.request_focus(id));
            show(
                ui,
                doc,
                parser,
                0, // pane (Track 11)
                EditorFont::Default,
                14.0,
                IndentSettings::default(),
                ViewSettings::default(),
                None,
                &mut None,
                None,
                &mut None,
                project,
                false,
                &mut None,
                completion,
                &mut HoverState::default(),
                &mut ParameterInfoState::default(),
                &mut GotoDefinitionState::default(),
                &mut PeekState::default(),
                EditorRequests::default(),
                &mut None,
                &mut Vec::new(),
                &mut None,
                &UserTemplates::default(),
                config_properties,
                lsp,
                find_references,
                rename_box,
                code_action_gutter,
                &crate::debug_state::DebugState::default(),
                &fg_core::SaveOptions::default(),
                &mut None,
                &mut None,
            );
        });
    };

    run_frame(&ctx, egui::RawInput::default());
    text_area::set_caret(&ctx, id, Caret::at(initial_caret));

    for (index, events) in frames_events.into_iter().enumerate() {
        before_frame(index);
        let modifiers = events
            .iter()
            .find_map(|e| match e {
                egui::Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        run_frame(
            &ctx,
            egui::RawInput {
                events,
                modifiers,
                ..Default::default()
            },
        );
    }
}

/// `typed` one character a frame, a `\n` as the Enter key.
pub(super) fn typed_frames(typed: &str) -> Vec<Vec<egui::Event>> {
    let event = |c| if c == '\n' { key_event(egui::Key::Enter) } else { egui::Event::Text(String::from(c)) };
    typed.chars().map(|c| vec![event(c)]).collect()
}

/// `show` with every optional collaborator at its default — what a test
/// that only cares about the document and its keyboard input passes.
pub(super) fn show_with_defaults(ui: &mut egui::Ui, doc: &mut Document, parser: &mut Option<IncrementalParser>) {
    show(
        ui,
        doc,
        parser,
        0, // pane (Track 11)
        EditorFont::Default,
        14.0,
        IndentSettings::default(),
        ViewSettings::default(),
        None,
        &mut None,
        None,
        &mut None,
        None,
        false,
        &mut None,
        &mut None,
        &mut HoverState::default(),
        &mut ParameterInfoState::default(),
        &mut GotoDefinitionState::default(),
        &mut PeekState::default(),
        EditorRequests::default(),
        &mut None,
        &mut Vec::new(),
        &mut None,
        &UserTemplates::default(),
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        &crate::debug_state::DebugState::default(),
        &fg_core::SaveOptions::default(),
        &mut None,
        &mut None,
    );
}
