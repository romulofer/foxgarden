//! The shortcuts that count wherever the focus is.

use super::FoxGardenApp;
use crate::app::settings::clamp_ui_scale;
use crate::panels::bottom_dock::BottomTab;
use crate::panels::terminal_panel;
use crate::shortcut;

impl FoxGardenApp {
    /// The zoom, and the shortcuts that count wherever the focus is.
    pub(super) fn handle_shortcuts(&mut self, ui: &mut egui::Ui) {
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
        // Ctrl+mouse wheel anywhere in the window sizes the code font (the
        // editor and the terminal), not egui's interface zoom: that one
        // stays on Ctrl+=/Ctrl+- and Settings > Accessibility….
        let zoom_delta = ui.input(|i| i.zoom_delta());
        self.font_size = self.wheel_font_zoom.apply(zoom_delta, self.font_size);
        if !self.debug_state.is_running() && ui.input(|i| shortcut::pressed(i, egui::Key::F11, |held| !held.shift)) {
            self.zen_mode = !self.zen_mode;
        }
        // Gates every Ctrl+letter shortcut below (but not `Ctrl+\``/`F11`,
        // neither of which collides with a real terminal control byte):
        // The terminal panel wires these same letters up as
        // real control bytes (`Ctrl+P` recalls shell history, `Ctrl+E`
        // moves to end-of-line, ...), so without this guard, typing one of
        // them into a focused terminal session would *also* fire the app's
        // own global popup/panel toggle.
        let terminal_focused = terminal_panel::is_terminal_focused(ui.ctx());
        // A dialog may hold what a run goes by, not saved yet.
        if !terminal_focused && ui.memory(|m| m.top_modal_layer().is_none()) {
            self.handle_run_keys(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::E, |held| held.command && !held.shift)) {
            self.quick_switcher.toggle();
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::P, |held| held.command && !held.shift)) {
            self.go_to_file.toggle();
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::P, |held| held.command && held.shift)) {
            self.command_palette.toggle();
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::F, |held| held.command && held.shift)) {
            self.open_find_in_files(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::M, |held| held.command && held.shift)) {
            self.bottom_dock.toggle(BottomTab::Problems);
        }
        if !terminal_focused
            && ui.memory(|m| m.top_modal_layer().is_none())
            && ui.input(|i| shortcut::pressed(i, egui::Key::I, |held| held.command && held.shift))
        {
            self.format_document(ui.ctx());
        }
        if !terminal_focused
            && ui.memory(|m| m.top_modal_layer().is_none())
            && ui.input(|i| shortcut::pressed(i, egui::Key::I, |held| held.command && held.alt && !held.shift))
        {
            self.format_selection(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::E, |held| held.command && held.shift)) {
            self.http_routes
                .toggle(self.state.project.as_ref().map(|p| &p.tree), &self.state.languages);
        }
        if !terminal_focused
            && ui.input(|i| shortcut::pressed(i, egui::Key::N, |held| held.command))
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            self.side_panel.begin_new_file(root);
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::B, |held| held.command && !held.alt)) {
            self.side_panel_visible = !self.side_panel_visible;
        }
        // Go to expect/actual, Ctrl+Alt+B as IntelliJ's "go to implementation".
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::B, |held| held.command && held.alt)) {
            self.go_to_counterpart(ui.ctx());
        }
        // Split / unsplit the editor (`PLAN.md` Track 11), Ctrl+\ as in VS
        // Code. A no-op with no tab open — nothing to split into two panes.
        if !terminal_focused
            && self.state.active_tab.is_some()
            && ui.input(|i| shortcut::pressed(i, egui::Key::Backslash, |held| held.command))
        {
            if self.state.is_split() {
                self.state.unsplit();
            } else {
                self.state.split_editor();
            }
        }
        // The session this may need is spawned by the one shared
        // `terminal_tab_was_showing` transition check further down, which
        // covers every other way of reaching the tab too.
        if ui.input(|i| shortcut::pressed(i, egui::Key::Backtick, |held| held.command)) {
            self.bottom_dock.toggle(BottomTab::Terminal);
        }
    }
}
