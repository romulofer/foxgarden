//! The choice of the exceptions the debugger pauses on: a submenu of Run, and the
//! same one in the debug toolbar while a session runs.

use egui::containers::menu::{MenuButton, MenuConfig, SubMenuButton, is_in_menu};
use fg_core::EditorState;
use fg_extension::{DebugAdapterContribution, LocalizedText};
use fg_i18n::t;

/// The filters `adapter` is to pause on: those the user chose, else its own
/// defaults.
pub fn chosen(state: &EditorState, adapter: &DebugAdapterContribution) -> Vec<String> {
    let offered = adapter.exception_filters.iter();
    let chosen = state.exception_filters.get(&adapter.adapter_id);
    offered
        .filter(|filter| chosen.map_or(filter.is_default, |chosen| chosen.contains(&filter.id)))
        .map(|filter| filter.id.clone())
        .collect()
}

/// The submenu, for an adapter that can pause on any.
pub fn show(ui: &mut egui::Ui, state: &mut EditorState, adapter: &DebugAdapterContribution) {
    if adapter.exception_filters.is_empty() {
        return;
    }
    let content = |ui: &mut egui::Ui| {
        let mut chosen = chosen(state, adapter);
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
    };
    // Several may be wanted.
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    if is_in_menu(ui) {
        SubMenuButton::new(t().menu.pause_on_exceptions).config(config).ui(ui, content);
    } else {
        MenuButton::new(t().menu.pause_on_exceptions).config(config).ui(ui, content);
    }
}

#[cfg(test)]
#[path = "exception_filters_test.rs"]
mod exception_filters_test;
