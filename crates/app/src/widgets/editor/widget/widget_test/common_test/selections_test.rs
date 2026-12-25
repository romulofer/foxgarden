//! Frames that start with a selection or several carets, and what is selected
//! after them.

use crate::widgets::editor::widget::*;

/// Like `focused_frame`, but for exercising wrap-selection: `show`'s
/// interception reads the *persisted* selection from before its own
/// frame runs (see `show`'s wrap-selection block), so this pre-stores
/// one — as if some earlier, unmodeled frame were where the user
/// actually dragged/clicked to create it — before driving the frame
/// under test.
///
/// Runs one plain, unfocused-to-focused warm-up frame before injecting
/// the selection: a selection only ever set via `text_area::set_caret`
/// without the widget having actually lived through a real frame first
/// wouldn't match how a real drag-selection always happens on a frame
/// *after* the widget already has focus, so this just makes the test
/// match that.
pub fn focused_frame_with_selection(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    selection: std::ops::Range<usize>,
    events: Vec<egui::Event>,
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

    // Same derivation as `focused_frame`: `RawInput::modifiers` (what
    // `ui.input(|i| i.modifiers)` actually reads) is separate from each
    // `Event::Key`'s own `modifiers` field, so a simulated Shift+Tab
    // needs it pulled up to the top level or `show`'s
    // `ui.input(|i| i.modifiers.shift)` check would read unmodified.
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
}

/// Like `focused_frame_with_selection`, but returns the resulting
/// cursor/selection range — needed for a purely cursor-moving
/// interception like Home/Shift+Home, which leaves the buffer itself
/// unchanged, so `doc.buffer` alone can't confirm anything moved.
pub fn focused_frame_with_selection_returning_cursor(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    selection: std::ops::Range<usize>,
    events: Vec<egui::Event>,
) -> Caret {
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

    text_area::peek_caret(&ctx, id).expect("caret should be set after a focused frame")
}

/// Like `focused_frame`, but for exercising multi-cursor edits: `show`
/// reads the primary cursor's *persisted* `TextEditState` to apply a
/// multi-cursor edit before its own `TextEdit::show()` call runs (see
/// `show`'s multi-cursor block), so — same reasoning as
/// `focused_frame_with_selection` above — this runs one warm-up frame
/// first to establish that persisted state before driving the frame
/// under test. This isn't just a test-harness nicety: in real usage
/// `doc.extra_selections` can only ever become non-empty via an earlier
/// `Ctrl+D` frame, so a widget with multi-cursor active has necessarily
/// already lived through at least one prior frame — a single dry frame
/// with `extra_selections` pre-seeded, as `focused_frame` alone would
/// give it, is a scenario that can't happen outside a test.
pub fn focused_frame_with_extra_selections(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    extra_selections: Vec<std::ops::Range<usize>>,
    events: Vec<egui::Event>,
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

    doc.extra_selections = extra_selections;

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
}

/// Like `focused_frame`, but runs a warm-up frame first and lets the
/// caller choose `IndentSettings` — needed to exercise the plain-
/// Tab-with-no-selection interception, which (like wrap-selection and
/// multi-cursor) reads the *persisted* selection from before
/// `TextEdit::show()` runs this frame, so a single dry frame with no
/// prior state can't reach it. See `focused_frame_with_selection`'s doc
/// comment for why a real warm-up frame, not just a stored
/// `TextEditState`, is what's needed.
pub fn focused_frame_with_indent_settings(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    indent_settings: IndentSettings,
    events: Vec<egui::Event>,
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
            indent_settings,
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
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            doc,
            parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            indent_settings,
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
}

/// Combines `focused_frame_with_indent_settings` (custom
/// `IndentSettings`) and `focused_frame_with_selection` (an injected
/// cursor/selection) — needed to exercise the Tab-with-no-selection
/// live-template path under a non-default indent mode, which needs
/// both: the cursor positioned right after a trigger word, and control
/// over `use_tabs`.
pub fn focused_frame_with_indent_settings_and_selection(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    indent_settings: IndentSettings,
    selection: std::ops::Range<usize>,
    events: Vec<egui::Event>,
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
            indent_settings,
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
    let _ = ctx.run_ui(raw_input, |ui| {
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            doc,
            parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            indent_settings,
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
}

/// Runs one more frame on `ctx`/`id` (already focused and holding
/// whatever selection the previous frame left persisted — unlike
/// `focused_frame_with_selection`, this does *not* reset the selection
/// first) with `event` as the only input, and returns the resulting
/// persisted selection as a plain `Range<usize>`. Shared by the
/// Ctrl+W/Ctrl+Shift+W tests below, which need to chain several presses
/// in sequence — each reading the *previous* press's result as its own
/// starting selection — rather than the single request/response shape
/// every other helper in this file provides.
pub fn run_frame_reading_selection(
    ctx: &egui::Context,
    id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    event: egui::Event,
) -> std::ops::Range<usize> {
    let modifiers = match &event {
        egui::Event::Key { modifiers, .. } => *modifiers,
        _ => egui::Modifiers::NONE,
    };
    let raw_input = egui::RawInput {
        events: vec![event],
        modifiers,
        ..Default::default()
    };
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
    text_area::peek_caret(ctx, id)
        .expect("a selection should be persisted after the frame")
        .range()
}
