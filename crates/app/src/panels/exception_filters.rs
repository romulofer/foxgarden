//! The choice of the exceptions the debugger pauses on: a submenu of Run, and the
//! same one in the debug toolbar while a session runs.

use egui::containers::menu::{MenuButton, MenuConfig, SubMenuButton, is_in_menu};
use fg_core::EditorState;
use fg_extension::{DebugAdapterContribution, ExceptionChoice, LocalizedText};
use fg_i18n::{msg, t};

/// The exceptions `adapter` is to pause on.
pub fn chosen(state: &EditorState, adapter: &DebugAdapterContribution) -> ExceptionChoice {
    let project = state.project.as_ref().filter(|_| adapter.pauses_by_class);
    let classes = project.and_then(|project| state.exception_classes.get(&adapter.adapter_id)?.get(&project.root));
    ExceptionChoice { filters: chosen_filters(state, adapter), classes: classes.cloned().unwrap_or_default() }
}

/// The kinds of them: those the user chose, else the adapter's own defaults.
fn chosen_filters(state: &EditorState, adapter: &DebugAdapterContribution) -> Vec<String> {
    let offered = adapter.exception_filters.iter();
    let chosen = state.exception_filters.get(&adapter.adapter_id);
    offered
        .filter(|filter| chosen.map_or(filter.is_default, |chosen| chosen.contains(&filter.id)))
        .map(|filter| filter.id.clone())
        .collect()
}

/// A checkbox for each kind of exception `adapter` can pause on.
pub fn show_filters(ui: &mut egui::Ui, state: &mut EditorState, adapter: &DebugAdapterContribution) {
    let mut chosen = chosen_filters(state, adapter);
    for filter in &adapter.exception_filters {
        let label = LocalizedText::pick(&filter.labels, fg_i18n::lang().tag()).unwrap_or(&filter.id);
        let mut is_chosen = chosen.contains(&filter.id);
        if ui.checkbox(&mut is_chosen, label).changed() {
            chosen.retain(|id| *id != filter.id);
            if is_chosen {
                chosen.push(filter.id.clone());
            }
            state.exception_filters.insert(adapter.adapter_id.clone(), chosen.clone());
        }
    }
}

/// The submenu, for an adapter that can pause on any. Whether the classes are to
/// be chosen (`exception_classes`).
pub fn show(ui: &mut egui::Ui, state: &mut EditorState, adapter: &DebugAdapterContribution) -> bool {
    if adapter.exception_filters.is_empty() {
        return false;
    }
    let mut picks_classes = false;
    let content = |ui: &mut egui::Ui| {
        show_filters(ui, state, adapter);
        if adapter.pauses_by_class && state.project.is_some() {
            ui.separator();
            let label = match chosen(state, adapter).classes.len() {
                0 => t().menu.exception_classes.to_string(),
                count => msg::exception_classes(count),
            };
            if ui.button(label).clicked() {
                picks_classes = true;
                ui.close();
            }
        }
    };
    // Several may be wanted.
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    if is_in_menu(ui) {
        SubMenuButton::new(t().menu.pause_on_exceptions).config(config).ui(ui, content);
    } else {
        MenuButton::new(t().menu.pause_on_exceptions).config(config).ui(ui, content);
    }
    picks_classes
}

#[cfg(test)]
#[path = "exception_filters_test.rs"]
mod exception_filters_test;
