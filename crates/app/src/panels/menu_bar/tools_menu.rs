//! The Tools menu.

use fg_core::EditorState;
use fg_i18n::{msg, t};

use super::{AnalyzerEntry, MenuBarOutcome};
use crate::widgets::editor::{AccessorKind, CaseConversion, FindMode, GenerateMethodKind};

pub(super) fn show_tools_menu(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    analyzers: &[AnalyzerEntry],
    outcome: &mut MenuBarOutcome,
) {
    // Every item here is only meaningful given some precondition
    // (Java + cursor inside a class body; a non-empty selection)
    // that can't be checked from the menu — `widgets::editor::show`
    // reports a mismatch through `last_error` rather than silently
    // doing nothing, same as `Ctrl+Shift+G`/`Ctrl+Shift+U`/`L`
    // (which request the same actions, just narrower or via the
    // keyboard).
    let has_active_tab = state.active_tab.is_some();
    if let Some(active) = state.active_tab
        && ui
            .checkbox(&mut state.open_tabs[active].read_only, t().menu.read_only)
            .clicked()
    {
        ui.close();
    }
    ui.separator();
    let find_items = [
        (t().menu.find, "Ctrl+F", FindMode::Find),
        (t().menu.replace, "Ctrl+H", FindMode::Replace),
    ];
    for (label, shortcut, mode) in find_items {
        if ui
            .add_enabled(has_active_tab, egui::Button::new(label).shortcut_text(shortcut))
            .clicked()
        {
            outcome.find_request = Some(mode);
            ui.close();
        }
    }
    if ui
        .add_enabled(
            state.project.is_some(),
            egui::Button::new(t().menu.find_in_files).shortcut_text("Ctrl+Shift+F"),
        )
        .clicked()
    {
        outcome.find_in_files_request = true;
        ui.close();
    }
    let formattable = state.active_tab.is_some_and(|active| !state.open_tabs[active].read_only);
    if ui
        .add_enabled(formattable, egui::Button::new(t().menu.format_document).shortcut_text("Ctrl+Shift+I"))
        .clicked()
    {
        outcome.format_document_request = true;
        ui.close();
    }
    if ui
        .add_enabled(formattable, egui::Button::new(t().menu.format_selection).shortcut_text("Ctrl+Alt+I"))
        .clicked()
    {
        outcome.format_selection_request = true;
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.generate_getters))
        .clicked()
    {
        outcome.generate_request = Some(AccessorKind::Getters);
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.generate_setters))
        .clicked()
    {
        outcome.generate_request = Some(AccessorKind::Setters);
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.generate_constructor))
        .clicked()
    {
        outcome.generate_method_request = Some(GenerateMethodKind::Constructor);
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.generate_to_string))
        .clicked()
    {
        outcome.generate_method_request = Some(GenerateMethodKind::ToString);
        ui.close();
    }
    if ui
        .add_enabled(
            has_active_tab,
            egui::Button::new(t().menu.generate_equals_and_hash_code),
        )
        .clicked()
    {
        outcome.generate_method_request = Some(GenerateMethodKind::EqualsAndHashCode);
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.override_method))
        .clicked()
    {
        outcome.override_method_request = true;
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.generate_doc_comment))
        .clicked()
    {
        outcome.generate_doc_comment_request = true;
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(
            has_active_tab,
            egui::Button::new(t().menu.convert_to_uppercase).shortcut_text("Ctrl+Shift+U"),
        )
        .clicked()
    {
        outcome.case_conversion_request = Some(CaseConversion::Upper);
        ui.close();
    }
    if ui
        .add_enabled(
            has_active_tab,
            egui::Button::new(t().menu.convert_to_lowercase).shortcut_text("Ctrl+Shift+L"),
        )
        .clicked()
    {
        outcome.case_conversion_request = Some(CaseConversion::Lower);
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.convert_to_title_case))
        .clicked()
    {
        outcome.case_conversion_request = Some(CaseConversion::Title);
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.sort_lines))
        .clicked()
    {
        outcome.sort_lines_request = true;
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.unique_lines))
        .clicked()
    {
        outcome.unique_lines_request = true;
        ui.close();
    }
    ui.separator();
    for (index, analyzer) in analyzers.iter().enumerate() {
        if ui
            .add_enabled(
                state.project.is_some() && !analyzer.running,
                egui::Button::new(if analyzer.running {
                    msg::running_analyzer(&analyzer.name)
                } else {
                    msg::run_analyzer(&analyzer.name)
                }),
            )
            .clicked()
        {
            outcome.run_analyzer_request = Some(index);
            ui.close();
        }
    }
}
