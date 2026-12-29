//! Closing the window while something still runs: it would end with it, so
//! that is asked first.

use fg_core::RunConfig;
use fg_i18n::t;

use super::FoxGardenApp;
use super::running::Launch;
use crate::widgets::modal::show_modal;

#[derive(Default)]
pub(super) struct Closing {
    /// What ran when the window was to be closed, while the question is open.
    asked_about: Option<Vec<String>>,
    is_confirmed: bool,
}

impl FoxGardenApp {
    /// Keeps the window open where there is something to ask first. Not for a
    /// signal to quit: nobody may be there to answer.
    pub(super) fn hold_closing(&mut self, ctx: &egui::Context) {
        if self.quit_signal.requested() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.closing.is_confirmed || !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        let running = self.running_programs();
        if running.is_empty() {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        // It may have been closed from the taskbar, where no question is seen.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
        self.closing.asked_about = Some(running);
    }

    /// What ends with the editor, by the names the user knows it by.
    fn running_programs(&self) -> Vec<String> {
        let terminals = self.state.terminal_tabs.iter().zip(&self.terminal_sessions);
        let busy_terminals = terminals.filter(|(_, session)| session.is_running_a_program()).map(|(tab, _)| tab.title.clone());
        self.running_task_name().into_iter().chain(busy_terminals).collect()
    }

    fn running_task_name(&self) -> Option<String> {
        let build = &self.build_state;
        if !build.running() {
            return None;
        }
        if build.is_run_running()
            && let Some(Launch::Config(RunConfig { name, .. })) = self.last_launch.as_ref().map(|last| &last.what)
            && !name.is_empty()
        {
            return Some(name.clone());
        }
        let task = crate::panels::status_bar::running_task(build).unwrap_or(t().common.running_run);
        Some(task.to_string())
    }

    pub(super) fn show_closing_question(&mut self, ui: &egui::Ui) {
        let strings = &t().closing;
        let asked = self.closing.asked_about.as_ref();
        let outcome = show_modal(ui, "close_while_running", strings.title, asked, |ui, running| {
            ui.label(strings.still_running);
            for name in *running {
                ui.strong(name);
            }
            ui.horizontal(|ui| (ui.button(strings.stop_and_close).clicked(), ui.button(t().common.cancel).clicked())).inner
        });
        let Some(((is_confirmed, is_cancelled), dismissed)) = outcome else { return };
        if is_confirmed {
            self.closing = Closing { asked_about: None, is_confirmed: true };
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        } else if is_cancelled || dismissed {
            self.closing.asked_about = None;
            crate::restart::forget();
        }
    }
}
