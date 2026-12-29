//! The shortcuts that count wherever the focus is.

use super::FoxGardenApp;
use crate::app::settings::clamp_ui_scale;
use crate::keymap::{self, Action};
use crate::panels::bottom_dock::BottomTab;
use crate::panels::command_palette::Command;
use crate::panels::menu_bar::MenuBarOutcome;
use crate::panels::terminal_panel;

impl FoxGardenApp {
    /// The zoom, and the shortcuts that count wherever the focus is.
    pub(super) fn handle_shortcuts(&mut self, ui: &mut egui::Ui) {
        // Before anything answers the key that is being chosen.
        self.keyboard_shortcuts.record(ui.ctx());
        // Settings > Accessibility…'s interface zoom is *read back* from
        // egui here rather than pushed into it: egui owns the conventional
        // Ctrl+=/Ctrl+-/Ctrl+0 shortcuts itself (`Options::
        // zoom_with_keyboard`, applied at the end of each frame), so an
        // app-side push every frame silently undoes every keyboard zoom —
        // found live, where the shortcuts appeared to do nothing at all.
        // This field is therefore the *persisted mirror* of
        // `Context::zoom_factor`, written back only when the dialog's own
        // slider moves it (just after `menu_bar::show` below).
        //
        // The clamp is ours, not egui's: egui allows 0.2–5.0, well past
        // either end of what Settings > Accessibility… offers, and a 20%
        // interface is one nobody can find the menu in to undo.
        let zoom = ui.ctx().zoom_factor();
        if (zoom - self.ui_scale).abs() > f32::EPSILON {
            self.ui_scale = clamp_ui_scale(zoom);
            if (self.ui_scale - zoom).abs() > f32::EPSILON {
                ui.ctx().set_zoom_factor(self.ui_scale);
            }
        }
        // Ctrl+mouse wheel anywhere in the window sizes the code font, or the
        // bottom dock's own over the dock, not egui's interface zoom: that one
        // stays on Ctrl+=/Ctrl+- and Settings > Accessibility….
        let zoom_delta = ui.input(|i| i.zoom_delta());
        let is_over_dock = zoom_delta != 1.0 && !self.zen_mode && self.bottom_dock.is_pointed_at(ui.ctx());
        let font_size = if is_over_dock { &mut self.bottom_dock.font_size } else { &mut self.font_size };
        *font_size = self.wheel_font_zoom.apply(zoom_delta, *font_size);
        // While a program is debugged, the key of its steps is theirs.
        let steps = self.debug_state.is_running() && ui.input(|i| keymap::pressed(i, Action::StepInto));
        if !steps && ui.input(|i| keymap::pressed(i, Command::ZenMode.into())) {
            self.zen_mode = !self.zen_mode;
        }
        // Gates every shortcut below (but not `Ctrl+\``/`F11`,
        // neither of which collides with a real terminal control byte):
        // The terminal panel wires these same letters up as
        // real control bytes (`Ctrl+P` recalls shell history, `Ctrl+E`
        // moves to end-of-line, ...), so without this guard, typing one of
        // them into a focused terminal session would *also* fire the app's
        // own global popup/panel toggle.
        let terminal_focused = terminal_panel::is_terminal_focused(ui.ctx());
        if !terminal_focused {
            keymap::drop_typed_letters(ui.ctx());
        }
        // A dialog may hold what a run goes by, not saved yet.
        if !terminal_focused && ui.memory(|m| m.top_modal_layer().is_none()) {
            self.handle_run_keys(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Command::RecentFiles.into())) {
            self.quick_switcher.toggle();
        }
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Command::GoToFile.into())) {
            self.go_to_file.toggle();
        }
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Action::CommandPalette)) {
            self.command_palette.toggle();
        }
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Command::FindInFiles.into())) {
            self.open_find_in_files(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Command::ToggleProblems.into())) {
            self.bottom_dock.toggle(BottomTab::Problems);
        }
        if !terminal_focused
            && ui.memory(|m| m.top_modal_layer().is_none())
            && ui.input(|i| keymap::pressed(i, Command::FormatDocument.into()))
        {
            self.format_document(ui.ctx());
        }
        if !terminal_focused
            && ui.memory(|m| m.top_modal_layer().is_none())
            && ui.input(|i| keymap::pressed(i, Command::FormatSelection.into()))
        {
            self.format_selection(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Action::HttpRoutes)) {
            self.http_routes
                .toggle(self.state.project.as_ref().map(|p| &p.tree), &self.state.languages);
        }
        if !terminal_focused
            && ui.input(|i| keymap::pressed(i, Command::NewFile.into()))
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            self.side_panel.begin_new_file(root);
        }
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Command::ToggleSidePanel.into())) {
            self.side_panel_visible = !self.side_panel_visible;
        }
        // Go to expect/actual, Ctrl+Alt+B as IntelliJ's "go to implementation".
        if !terminal_focused && ui.input(|i| keymap::pressed(i, Command::GoToCounterpart.into())) {
            self.go_to_counterpart(ui.ctx());
        }
        // Split / unsplit the editor (`PLAN.md` Track 11), Ctrl+\ as in VS
        // Code. A no-op with no tab open — nothing to split into two panes.
        if !terminal_focused
            && self.state.active_tab.is_some()
            && ui.input(|i| keymap::pressed(i, Action::SplitEditor))
        {
            if self.state.is_split() {
                self.state.unsplit();
            } else {
                self.state.split_editor();
            }
        }
        if !terminal_focused && ui.memory(|m| m.top_modal_layer().is_none()) {
            self.handle_place_keys(ui.ctx());
        }
        // The session this may need is spawned by the one shared
        // `terminal_tab_was_showing` transition check further down, which
        // covers every other way of reaching the tab too.
        if ui.input(|i| keymap::pressed(i, Command::ToggleTerminal.into())) {
            self.bottom_dock.toggle(BottomTab::Terminal);
        }
        if ui.input(|i| keymap::pressed(i, Command::ToggleBottomPanel.into())) {
            self.bottom_dock.toggle_open();
        }
    }

    /// The keys of a pane, or of a tab by its place.
    fn handle_place_keys(&mut self, ctx: &egui::Context) {
        let is_pressed = |action| ctx.input(|i| keymap::pressed(i, action));
        if let Some(pane) = (0..2).find(|pane| is_pressed(Action::FocusPane(*pane))) {
            if self.state.is_split() {
                self.state.focus_pane(pane.into());
            } else if pane == 0 {
                self.state.focus_main_window();
            } else {
                return;
            }
            self.go_on_in_shown_tab(ctx);
        }
        if let Some(place) = (0..keymap::NUMBERED_TABS).find(|place| is_pressed(Action::GoToTab(*place)))
            && let Some(tab) = self.state.main_tabs().get(usize::from(place))
        {
            self.show_tab(ctx, *tab);
        }
    }

    /// The keys of the palette's commands that nothing else answers: done as if
    /// they were picked there.
    pub(super) fn handle_command_keys(&mut self, ctx: &egui::Context, menu_outcome: &mut MenuBarOutcome) {
        let is_elsewhere = terminal_panel::is_terminal_focused(ctx) || ctx.memory(|m| m.top_modal_layer().is_some());
        if is_elsewhere {
            return;
        }
        let pressed = Command::ALL
            .into_iter()
            .find(|command| !command.has_own_key_handler() && ctx.input(|i| keymap::pressed(i, (*command).into())));
        if let Some(command) = pressed {
            self.run_command(ctx, command, menu_outcome);
        }
    }
}
