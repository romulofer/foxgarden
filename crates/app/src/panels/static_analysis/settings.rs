//! Settings > External Tools…: the paths of the analyzers, and installing and
//! uninstalling them, the profilers and the debuggers.

use fg_extension::{AnalyzerHandle, ArchivedTool};
use fg_i18n::{msg, t};

use super::{ExternalToolPaths, StaticAnalysisState};
use crate::archived_tools::ArchivedTools;
use crate::widgets::modal::show_modal;

/// The dialog: one section per analyzer (a binary path field, a configuration
/// field when the analyzer takes one, and an Install/Update row backed by
/// `crate::tool_manager` when the extension says how to fetch it), then one per
/// profiler and debugger. A tool doesn't have to already be on the user's
/// system for these fields to get filled in.
pub fn show_settings(
    ui: &egui::Ui,
    state: &mut StaticAnalysisState,
    tools: &mut ExternalToolPaths,
    analyzers: &[AnalyzerHandle],
    manager: &mut ArchivedTools,
    archived: &[ArchivedTool],
    // One of `archived` may be running.
    in_use: bool,
) {
    let outcome = show_modal(
        ui,
        "external_tools_dialog",
        state.settings_open.then_some(()),
        |ui, ()| {
            ui.set_min_width(460.0);
            ui.heading(t().external_tools.heading);
            ui.label(
                egui::RichText::new(
                    "Install fetches a specific, verified-compatible release into a local cache — not necessarily \
                 GitHub's newest (hover \"GitHub's latest\" below for why). The tool may still need its own runtime already on PATH. \
                 Or point the fields at a binary you've already installed yourself.",
                )
                .weak(),
            );
            ui.separator();

            for (index, analyzer) in analyzers.iter().enumerate() {
                if index > 0 {
                    ui.add_space(8.0);
                }
                let id = analyzer.id();
                ui.strong(analyzer.display_name());
                let installed_version = tools.get(id).map(|s| s.installed_version.clone()).unwrap_or_default();
                show_install_row(ui, state, analyzer, &installed_version);
                let settings = tools.get_mut(id);
                labeled_path_field(ui, &format!("{id}_binary_path"), "Binary", &mut settings.binary);
                if let Some(label) = &analyzer.contribution.config_label {
                    labeled_path_field(ui, &format!("{id}_config_path"), label, &mut settings.config);
                }
            }

            for tool in archived {
                ui.add_space(8.0);
                ui.strong(&tool.display_name);
                show_archived_row(ui, state, manager, tool, in_use);
            }

            ui.separator();
            ui.button(t().common.close).clicked()
        },
    );
    if let Some((close_clicked, escape_pressed)) = outcome
        && (close_clicked || escape_pressed)
        // Escape is the confirmation's while that is open.
        && state.confirm_uninstall.is_none()
    {
        state.settings_open = false;
    }
    show_uninstall_confirm(ui, state, tools, analyzers, manager, archived);
}

/// Asks whether to uninstall what its button was clicked on, and does so.
fn show_uninstall_confirm(
    ui: &egui::Ui,
    state: &mut StaticAnalysisState,
    tools: &mut ExternalToolPaths,
    analyzers: &[AnalyzerHandle],
    manager: &mut ArchivedTools,
    archived: &[ArchivedTool],
) {
    let Some(id) = state.confirm_uninstall.clone() else {
        return;
    };
    let analyzer = analyzers.iter().find(|analyzer| analyzer.id() == id);
    let archived = archived.iter().find(|tool| tool.id == id);
    let name = analyzer.map(AnalyzerHandle::display_name).or(archived.map(|tool| tool.display_name.as_str()));
    let outcome = show_modal(ui, "external_tool_uninstall_confirm", name, |ui, name| {
        ui.heading(msg::uninstall_extension(name));
        ui.label(t().lsp.uninstall_body);
        ui.horizontal(|ui| {
            let confirmed = ui.button(t().extensions.uninstall.trim_end_matches('…')).clicked();
            let cancelled = ui.button(t().common.cancel).clicked();
            (confirmed, cancelled)
        })
        .inner
    });
    let Some(((confirmed, cancelled), escape_pressed)) = outcome else {
        return;
    };
    if confirmed || cancelled || escape_pressed {
        state.confirm_uninstall = None;
    }
    if !confirmed {
        return;
    }
    if let Some(analyzer) = analyzer
        && let Some(install) = &analyzer.contribution.install
    {
        let copies = state.tool_manager.installed_copies(install);
        tools.forget_installed(analyzer, &copies);
        state.tool_manager.remove(&id, copies);
    } else if let Some(tool) = archived {
        manager.remove(tool);
    }
}

/// Whether `tool` is installed, and its Install and Uninstall… buttons.
fn show_archived_row(ui: &mut egui::Ui, state: &mut StaticAnalysisState, manager: &mut ArchivedTools, tool: &ArchivedTool, in_use: bool) {
    let Some(install) = &tool.install else {
        ui.label(egui::RichText::new(msg::profiler_unavailable(&tool.display_name)).weak());
        return;
    };
    let is_installed = !manager.installed_copies(tool).is_empty();
    let is_current = manager.installed_launcher(tool).is_some();
    let is_free = !manager.installing() && !manager.removing() && !in_use;
    ui.horizontal(|ui| {
        if is_current {
            ui.label(msg::installed_version(&install.version));
        } else if !is_installed {
            ui.label(egui::RichText::new(t().common.not_installed).weak());
        }
        let label = match (manager.installing(), is_current) {
            (true, _) => t().install.installing,
            (false, true) => t().install.reinstall,
            (false, false) => t().install.install,
        };
        if ui.add_enabled(is_free, egui::Button::new(label)).clicked() {
            manager.install(tool.clone());
        }
        show_uninstall(ui, state, &tool.id, is_installed, is_free, manager.removing());
    });
}

/// The Uninstall… button of what `is_installed`, or that it is being deleted.
fn show_uninstall(ui: &mut egui::Ui, state: &mut StaticAnalysisState, id: &str, is_installed: bool, is_free: bool, is_going: bool) {
    if is_going {
        ui.spinner();
        ui.label(t().lsp.removing);
    } else if is_installed && ui.add_enabled(is_free, egui::Button::new(t().extensions.uninstall)).clicked() {
        state.confirm_uninstall = Some(id.to_string());
    }
}

/// One analyzer's Install/Update row: installed-version status, an Install
/// (or Reinstall) button, and a Check for Updates button + whatever its last
/// result was. Kicks off `state.tool_manager`'s background work directly
/// from the button click — this dialog already owns `&mut
/// StaticAnalysisState`, so there's no need to bubble a `menu_bar`-style
/// outcome flag up through `FoxGardenApp::ui` just to start it one frame
/// later. Nothing is drawn for an analyzer the extension can't fetch.
fn show_install_row(ui: &mut egui::Ui, state: &mut StaticAnalysisState, analyzer: &AnalyzerHandle, installed_version: &str) {
    let Some(install) = &analyzer.contribution.install else {
        return;
    };
    let id = analyzer.id();
    ui.horizontal(|ui| {
        if installed_version.is_empty() {
            ui.label(egui::RichText::new(t().common.not_installed).weak());
        } else {
            ui.label(msg::installed_version(installed_version));
        }

        let installing = state.tool_manager.installing(id);
        let install_label = if installing {
            t().install.installing
        } else if installed_version.is_empty() {
            t().install.install
        } else {
            t().install.reinstall
        };
        // A scan under way still reads the files of the copy there.
        let is_free = !installing && !state.tool_manager.removing(id) && !state.running(id);
        if ui.add_enabled(is_free, egui::Button::new(install_label)).clicked() {
            state
                .tool_manager
                .install(id, analyzer.display_name(), install.clone());
        }

        let is_installed = !state.tool_manager.installed_copies(install).is_empty();
        show_uninstall(ui, state, id, is_installed, is_free, state.tool_manager.removing(id));

        if let Some(latest) = &install.latest_release {
            let checking = state.tool_manager.checking(id);
            if ui
                .add_enabled(
                    !checking,
                    egui::Button::new(if checking {
                        t().install.checking
                    } else {
                        t().install.check_for_updates
                    }),
                )
                .clicked()
            {
                state.tool_manager.check_latest(id, latest.clone());
            }
        }

        match state.latest_version(id) {
            Some(Ok(version)) if version == installed_version => {
                ui.label(egui::RichText::new(msg::up_to_date_at(version)).weak());
            }
            // Deliberately not "you're behind" phrasing — Install never
            // auto-upgrades to this, so a version mismatch here is the
            // normal steady state, not a warning. See the hover text.
            Some(Ok(version)) => {
                ui.label(egui::RichText::new(msg::githubs_latest(version)).weak())
                    .on_hover_text(msg::install_pin_explanation(&install.version));
            }
            Some(Err(err)) => {
                ui.label(egui::RichText::new(msg::update_check_failed(&err.to_string())).weak());
            }
            None => {}
        }
    });
}

fn labeled_path_field(ui: &mut egui::Ui, id_salt: &str, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).id_salt(id_salt).desired_width(280.0));
    });
}
