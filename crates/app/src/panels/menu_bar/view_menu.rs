//! The View menu.

use fg_core::EditorState;
use fg_i18n::t;

use super::MenuBarOutcome;
use crate::panels::bottom_dock::{BottomDock, BottomTab};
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
    if checkbox_with_shortcut(ui, zen_mode, t().menu.zen_mode, "F11").changed() {
        ui.close();
    }
    if checkbox_with_shortcut(ui, side_panel_visible, t().menu.side_panel, "Ctrl+B").changed() {
        ui.close();
    }
    // The three bottom panels share one dock now (`panels::
    // bottom_dock`), so each checkbox reads "is this the tab on
    // screen" rather than owning a flag of its own: ticking one
    // with another already showing switches tabs instead of
    // stacking a second panel under it, and un-ticking the one
    // showing closes the dock. `dock.toggle` is the single place
    // that rule lives — see its own doc comment.
    for (tab, label, shortcut) in [
        (BottomTab::Terminal, t().menu.terminal_panel, Some("Ctrl+`")),
        (BottomTab::Build, t().menu.build_output, None),
        (BottomTab::Problems, t().dock.problems, Some("Ctrl+Shift+M")),
        (BottomTab::Profiler, t().menu.profiler_panel, None),
    ] {
        let mut showing = bottom_dock.shows(tab);
        let response = match shortcut {
            Some(shortcut) => checkbox_with_shortcut(ui, &mut showing, label, shortcut),
            None => ui.checkbox(&mut showing, label),
        };
        if response.changed() {
            bottom_dock.toggle(tab);
            ui.close();
        }
    }
    if ui.checkbox(source_control_visible, t().menu.source_control).changed() {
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
            egui::Button::new(split_label).shortcut_text("Ctrl+\\"),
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
        .add_enabled(has_active_tab, egui::Button::new(t().menu.fold_all))
        .clicked()
    {
        outcome.fold_all_request = true;
        ui.close();
    }
    if ui
        .add_enabled(has_active_tab, egui::Button::new(t().menu.expand_all))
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
    ui.add(egui::Checkbox::new(
        checked,
        (label, egui::Atom::grow(), egui::RichText::new(shortcut).weak()),
    ))
}
