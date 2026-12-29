//! The View menu.

use fg_core::EditorState;
use fg_i18n::t;

use super::MenuBarOutcome;
use crate::keymap::{self, Action};
use crate::panels::bottom_dock::{BottomDock, BottomTab};
use crate::panels::command_palette::Command;
use crate::style::view::ViewSettings;

#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn show_view_menu(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    view_settings: &mut ViewSettings,
    zen_mode: &mut bool,
    side_panel_visible: &mut bool,
    bottom_dock: &mut BottomDock,
    source_control_visible: &mut bool,
    outcome: &mut MenuBarOutcome,
) {
    if ui.add(keymap::menu_button(t().keyboard.command_palette, Action::CommandPalette)).clicked() {
        outcome.open_command_palette_request = true;
        ui.close();
    }
    ui.separator();
    if checkbox_with_shortcut(ui, zen_mode, t().menu.zen_mode, &keymap::shown(Command::ZenMode)).changed() {
        ui.close();
    }
    if checkbox_with_shortcut(ui, side_panel_visible, t().menu.side_panel, &keymap::shown(Command::ToggleSidePanel)).changed() {
        ui.close();
    }
    let mut is_panel_open = bottom_dock.is_open();
    let keys = keymap::shown(Command::ToggleBottomPanel);
    if checkbox_with_shortcut(ui, &mut is_panel_open, t().menu.bottom_panel, &keys).changed() {
        bottom_dock.toggle_open();
        ui.close();
    }
    // The bottom panels share one dock now (`panels::
    // bottom_dock`), so each checkbox reads "is this the tab on
    // screen" rather than owning a flag of its own: ticking one
    // with another already showing switches tabs instead of
    // stacking a second panel under it, and un-ticking the one
    // showing closes the dock. `dock.toggle` is the single place
    // that rule lives — see its own doc comment.
    for (tab, label, command) in [
        (BottomTab::Terminal, t().menu.terminal_panel, Some(Command::ToggleTerminal)),
        (BottomTab::Build, t().menu.build_output, Some(Command::ToggleBuildPanel)),
        (BottomTab::Problems, t().dock.problems, Some(Command::ToggleProblems)),
        (BottomTab::Search, t().dock.search, Some(Command::FindInFiles)),
        (BottomTab::Profiler, t().menu.profiler_panel, None),
    ] {
        let mut showing = bottom_dock.shows(tab);
        let response = match command {
            Some(command) => checkbox_with_shortcut(ui, &mut showing, label, &keymap::shown(command)),
            None => ui.checkbox(&mut showing, label),
        };
        if response.changed() {
            bottom_dock.toggle(tab);
            ui.close();
        }
    }
    if checkbox_with_shortcut(
        ui,
        source_control_visible,
        t().menu.source_control,
        &keymap::shown(Command::ToggleSourceControl),
    ).changed() {
        ui.close();
    }
    ui.separator();
    // Split editor (`PLAN.md` Track 11): one toggle, its label
    // reflecting the current state, enabled only when there's a tab to
    // split. Ctrl+\ mirrors VS Code's own split shortcut.
    let split_label = if state.is_split() {
        t().tabs.unsplit_editor
    } else {
        t().tabs.split_editor
    };
    if ui
        .add_enabled(
            state.active_tab.is_some(),
            keymap::menu_button(split_label, Action::SplitEditor),
        )
        .clicked()
    {
        if state.is_split() {
            state.unsplit();
        } else {
            state.split_editor();
        }
        ui.close();
    }
    let window_label =
        if state.is_window_used() { t().tabs.move_to_main_window } else { t().tabs.move_to_window };
    if ui.add_enabled(state.active_tab.is_some(), keymap::menu_button(window_label, Command::MoveToWindow)).clicked() {
        if let Some(active) = state.active_tab {
            crate::panels::tabs::toggle_window(ui.ctx(), state, active);
        }
        ui.close();
    }
    ui.separator();
    if ui.checkbox(&mut view_settings.word_wrap, t().menu.word_wrap).changed() {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.show_whitespace, t().menu.render_whitespace)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.show_indent_guides, t().menu.indentation_guides)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.show_sticky_scroll, t().menu.sticky_scroll)
        .on_hover_text(t().menu.sticky_scroll_hint)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.show_minimap, t().menu.minimap)
        .on_hover_text(t().menu.minimap_hint)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.color_punctuation, t().menu.color_punctuation)
        .on_hover_text(t().menu.color_punctuation_hint)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.cursor_blink, t().menu.blinking_cursor)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.show_editor_outline, t().menu.editor_outline)
        .on_hover_text(t().menu.editor_outline_hint)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.show_inline_blame, t().menu.inline_blame)
        .on_hover_text(t().menu.inline_blame_hint)
        .changed()
    {
        ui.close();
    }
    ui.separator();
    let has_active_tab = state.active_tab.is_some();
    if ui
        .add_enabled(has_active_tab, keymap::menu_button(t().menu.fold_all, Command::FoldAll))
        .clicked()
    {
        outcome.fold_all_request = true;
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, keymap::menu_button(t().menu.expand_all, Command::ExpandAll))
        .clicked()
    {
        outcome.expand_all_request = true;
        ui.close();
    }
}

/// Draws a checkbox with its keyboard shortcut right-aligned in weak text,
/// the same visual as `egui::Button::shortcut_text` — `egui::Checkbox` has
/// no such builder method of its own, but it does accept the same `Atoms`
/// tuple shape `shortcut_text` builds internally (label, then a growing
/// spacer, then the weak shortcut text), so building that tuple by hand gets
/// the identical look.
fn checkbox_with_shortcut(ui: &mut egui::Ui, checked: &mut bool, label: &str, shortcut: &str) -> egui::Response {
    if shortcut.is_empty() {
        return ui.checkbox(checked, label);
    }
    ui.add(egui::Checkbox::new(
        checked,
        (label, egui::Atom::grow(), egui::RichText::new(shortcut).weak()),
    ))
}
