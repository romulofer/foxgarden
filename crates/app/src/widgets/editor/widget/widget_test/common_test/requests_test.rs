//! Frames in which a menu asks the editor for something.

use crate::widgets::editor::widget::*;

/// Like `focused_frame`, but exposes the `generate_request`/`last_error`
/// parameters `Tools > Generate Getters/Setters` and `Ctrl+Shift+G`
/// feed `show`, returning whatever ends up in `last_error` — used to
/// verify every non-applicable case (wrong file type, no fields)
/// surfaces visible feedback instead of a silent no-op, which is easy
/// to mistake for "the shortcut doesn't work."
pub fn focused_frame_with_generate_request(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    generate_request: Option<AccessorKind>,
    generate_dialog: &mut Option<GenerateAccessorsDialog>,
    events: Vec<egui::Event>,
) -> Option<String> {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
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
    let mut last_error = None;
    let _ = ctx.run_ui(raw_input, |ui| {
        let id = egui::Id::new(doc.path.to_string_lossy().into_owned());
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
            generate_request,
            generate_dialog,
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
            &mut last_error,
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
    });
    last_error
}

/// Like `focused_frame_with_selection`, but also lets the caller drive
/// `case_conversion_request` (the Tools menu path) and reads back
/// `last_error` — needed because case conversion, like Ctrl+/, reads
/// the *persisted* selection (see `show`'s comment on that
/// interception), so it needs the same warm-up-frame treatment
/// `focused_frame_with_selection` already gives wrap-selection/Tab.
pub fn focused_frame_with_selection_and_case_request(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    selection: std::ops::Range<usize>,
    case_conversion_request: Option<CaseConversion>,
    events: Vec<egui::Event>,
) -> Option<String> {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let id = egui::Id::new(doc.path.to_string_lossy().into_owned());

    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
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
    });

    text_area::set_caret(
        &ctx,
        id,
        Caret {
            primary: selection.end,
            anchor: selection.start,
        },
    );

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
    let mut last_error = None;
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
            None,
            false,
            &mut None,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests {
                case_conversion: case_conversion_request,
                ..EditorRequests::default()
            },
            &mut last_error,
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
    });
    last_error
}

/// Like `focused_frame_with_selection_and_case_request`, but for
/// `sort_lines_request`/`unique_lines_request` — same two-phase shape
/// (a warm-up frame to persist the selection, then a second frame that
/// actually drives the request), since sort/unique lines reads the
/// *persisted* selection the same way case conversion does.
pub fn focused_frame_with_selection_and_line_op_request(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    selection: std::ops::Range<usize>,
    sort_lines_request: bool,
    unique_lines_request: bool,
) {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let id = egui::Id::new(doc.path.to_string_lossy().into_owned());

    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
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
    });

    text_area::set_caret(
        &ctx,
        id,
        Caret {
            primary: selection.end,
            anchor: selection.start,
        },
    );

    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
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
            None,
            false,
            &mut None,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests {
                sort_lines: sort_lines_request,
                unique_lines: unique_lines_request,
                ..EditorRequests::default()
            },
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
    });
}

/// Like `focused_frame_with_generate_request`, but for
/// `generate_method_request`/`generate_method_dialog` (Constructor/
/// toString/equals+hashCode) instead of `generate_request`/
/// `generate_dialog` (Getters/Setters).
pub fn focused_frame_with_generate_method_request(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    generate_method_request: Option<GenerateMethodKind>,
    generate_method_dialog: &mut Option<GenerateMethodDialog>,
) -> Option<String> {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let mut last_error = None;
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        let id = egui::Id::new(doc.path.to_string_lossy().into_owned());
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
            generate_method_request,
            generate_method_dialog,
            None,
            false,
            &mut None,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests::default(),
            &mut last_error,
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
    });
    last_error
}
