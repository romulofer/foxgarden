//! The Tools menu.

use fg_core::EditorState;
use fg_i18n::{msg, t};

use super::{AnalyzerEntry, MenuBarOutcome};
use crate::keymap;
use crate::panels::command_palette::Command;
use crate::widgets::editor::{AccessorKind, GenerateMethodKind};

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
    // Only where an extension knows a framework that has some.
    if !state.languages.component_maps().is_empty()
        && ui
            .add_enabled(
                state.project.is_some(),
                keymap::menu_button(t().palettes.component_map, Command::ShowComponents),
            )
            .clicked()
    {
        outcome.component_map_request = true;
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
