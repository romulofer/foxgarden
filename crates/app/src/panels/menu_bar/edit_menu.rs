//! The Edit menu.

use fg_core::EditorState;
use fg_i18n::t;

use super::MenuBarOutcome;
use crate::keymap::{self, Action};
use crate::panels::command_palette::Command;
use crate::widgets::editor::{CaseConversion, clipboard_text};

/// What changes the text is off for a read-only file. Whether there is a
/// selection cannot be told from here: the editor says so where one is needed.
pub(super) fn show_edit_menu(ui: &mut egui::Ui, state: &EditorState, outcome: &mut MenuBarOutcome) {
    let doc = state.active_tab.and_then(|active| state.open_tabs.get(active));
    let has_file = doc.is_some();
    let is_writable = doc.is_some_and(|doc| !doc.read_only);

    if item(ui, is_writable, keymap::menu_button(t().editor.undo, Action::Undo)) {
        outcome.editor_input.push(keymap::press_of(Action::Undo));
    }
    if item(ui, is_writable, keymap::menu_button(t().editor.redo, Action::Redo)) {
        outcome.editor_input.push(keymap::press_of(Action::Redo));
    }
    ui.separator();
    if item(ui, is_writable, egui::Button::new(t().common.cut).shortcut_text("Ctrl+X")) {
        outcome.editor_input.push(egui::Event::Cut);
    }
    if item(ui, has_file, egui::Button::new(t().common.copy).shortcut_text("Ctrl+C")) {
        outcome.editor_input.push(egui::Event::Copy);
    }
    if item(ui, is_writable, egui::Button::new(t().common.paste).shortcut_text("Ctrl+V")) {
        outcome.editor_input.extend(clipboard_text().map(egui::Event::Paste));
    }
    if item(ui, has_file, keymap::menu_button(t().editor.select_all, Action::SelectAll)) {
        outcome.editor_input.push(keymap::press_of(Action::SelectAll));
    }
    ui.separator();
    for command in [Command::Find, Command::Replace] {
        if item(ui, has_file, keymap::menu_button(command.label(), command)) {
            outcome.commands.push(command);
        }
    }
    if item(ui, state.project.is_some(), keymap::menu_button(t().menu.find_in_files, Command::FindInFiles)) {
        outcome.commands.push(Command::FindInFiles);
    }
    ui.separator();
    if item(ui, is_writable, keymap::menu_button(t().editor.toggle_line_comment, Action::ToggleLineComment)) {
        outcome.editor_input.push(keymap::press_of(Action::ToggleLineComment));
    }
    if item(ui, is_writable, keymap::menu_button(t().keyboard.rename_symbol, Action::Rename)) {
        outcome.editor_input.push(keymap::press_of(Action::Rename));
    }
    let conversions = [
        (keymap::menu_button(t().menu.convert_to_uppercase, Action::ToUppercase), CaseConversion::Upper),
        (keymap::menu_button(t().menu.convert_to_lowercase, Action::ToLowercase), CaseConversion::Lower),
        (egui::Button::new(t().menu.convert_to_title_case), CaseConversion::Title),
    ];
    for (button, conversion) in conversions {
        if item(ui, is_writable, button) {
            outcome.case_conversion_request = Some(conversion);
        }
    }
    ui.separator();
    for command in [Command::SortLines, Command::UniqueLines, Command::FormatDocument, Command::FormatSelection] {
        if item(ui, is_writable, keymap::menu_button(command.label(), command)) {
            outcome.commands.push(command);
        }
    }
}

/// Whether the item was clicked, which closes the menu.
fn item(ui: &mut egui::Ui, is_enabled: bool, button: egui::Button<'_>) -> bool {
    let is_clicked = ui.add_enabled(is_enabled, button).clicked();
    if is_clicked {
        ui.close();
    }
    is_clicked
}
