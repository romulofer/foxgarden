//! Settings > Project Settings… — the open project's own settings, one field
//! per `fg_extension::ProjectSettingContribution` its build tool has. What a
//! setting means is the extension's business; this only edits the strings in
//! `.foxgarden/project.json` (`fg_core::ProjectConfig::settings`), which the
//! extension reads back when it next starts a build, a run or a server.

use std::collections::BTreeMap;
use std::path::Path;

use fg_extension::{ProjectSettingContribution, ProjectSettingKind, ProjectSettingOption, Registry, RuntimeHandle};
use fg_i18n::{msg, t};

use crate::runtime_inventory::RuntimeInventories;
use crate::widgets::modal::show_modal;

const FIELD_WIDTH: f32 = 340.0;
/// How tall the menu of the paths found grows before it scrolls.
const FOUND_HEIGHT: f32 = 300.0;

/// The dialog while open: the settings this project offers, and the values as
/// edited so far. Nothing is written until Save, since saving restarts the
/// language server.
#[derive(Default)]
pub struct ProjectSettingsState {
    open: Option<Draft>,
}

struct Draft {
    settings: Vec<ProjectSettingContribution>,
    /// What was found to choose for the settings that are paths, by id.
    found: BTreeMap<String, Vec<ProjectSettingOption>>,
    values: BTreeMap<String, String>,
}

impl ProjectSettingsState {
    pub fn open(&mut self, project_root: &Path, languages: &Registry) {
        let settings: Vec<ProjectSettingContribution> =
            languages.project_settings(project_root).into_iter().cloned().collect();
        self.open = Some(Draft {
            found: settings
                .iter()
                .filter(|setting| setting.kind == ProjectSettingKind::Path)
                .map(|setting| (setting.id.clone(), languages.project_setting_options(&setting.id, project_root)))
                .collect(),
            settings,
            values: fg_core::load_project_config(project_root).settings,
        });
    }
}

/// Draws the dialog if it is open. `Some` on the frame Save is clicked, with
/// how the write went.
pub fn show(
    ui: &egui::Ui,
    project_root: &Path,
    state: &mut ProjectSettingsState,
    runtimes: &[RuntimeHandle],
    inventories: &RuntimeInventories,
) -> Option<std::io::Result<()>> {
    let draft = state.open.as_mut()?;
    let (mut save, mut cancel) = (false, false);
    let outcome = show_modal(ui, "project_settings_dialog", t().project_settings.heading, Some(()), |ui, ()| {
        ui.set_min_width(560.0);
        if draft.settings.is_empty() {
            ui.label(egui::RichText::new(t().project_settings.none).weak());
        }
        egui::Grid::new("project_settings_grid")
            .num_columns(2)
            .spacing([16.0, 14.0])
            .show(ui, |ui| {
                for setting in &draft.settings {
                    // Beside its field, not halfway down the hint under that.
                    let name = egui::Label::new(setting.label(fg_i18n::lang().tag())).extend();
                    let name = ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| ui.add(name)).inner;
                    ui.vertical(|ui| {
                        let value = draft.values.entry(setting.id.clone()).or_default();
                        if setting.kind == ProjectSettingKind::Path {
                            let found = draft.found.get(&setting.id).map(Vec::as_slice).unwrap_or_default();
                            show_path_field(ui, project_root, setting, value, name.id, found);
                        } else {
                            show_field(ui, setting, value, name.id, runtimes, inventories);
                        }
                        if let Some(hint) = setting.hint(fg_i18n::lang().tag()) {
                            ui.add(egui::Label::new(egui::RichText::new(hint).weak()).wrap());
                        }
                    });
                    ui.end_row();
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            save = ui.button(t().common.save).clicked();
            cancel = ui.button(t().common.cancel).clicked();
        });
    });
    let dismissed = outcome.is_some_and(|(_, escape)| escape);
    if save {
        let values = std::mem::take(&mut draft.values);
        state.open = None;
        return Some(save_settings(project_root, values));
    }
    if cancel || dismissed {
        state.open = None;
    }
    None
}

/// Writes `values` over the project's settings, dropping the ones left at
/// their default. The rest of the file is kept as it is on disk now.
fn save_settings(project_root: &Path, values: BTreeMap<String, String>) -> std::io::Result<()> {
    let mut config = fg_core::load_project_config(project_root);
    let values = values
        .into_iter()
        .map(|(id, value)| (id, value.trim().to_owned()))
        .filter(|(_, value)| !value.is_empty())
        .collect();
    if config.settings == values {
        return Ok(());
    }
    config.settings = values;
    fg_core::save_project_config(project_root, &config)
}

fn show_field(
    ui: &mut egui::Ui,
    setting: &ProjectSettingContribution,
    value: &mut String,
    label_id: egui::Id,
    runtimes: &[RuntimeHandle],
    inventories: &RuntimeInventories,
) {
    ui.set_max_width(FIELD_WIDTH);
    let unset = t().project_settings.from_build_file;
    match &setting.kind {
        // `show_path_field`'s, which needs to know the project.
        ProjectSettingKind::Path => {}
        ProjectSettingKind::Text => {
            ui.add(egui::TextEdit::singleline(value).id_salt(&setting.id).desired_width(FIELD_WIDTH))
                .labelled_by(label_id);
        }
        ProjectSettingKind::Choice { options } => {
            let tag = fg_i18n::lang().tag();
            let shown = match options.iter().find(|option| option.value == *value) {
                Some(option) => option.label(tag),
                None if value.is_empty() => unset,
                None => value.as_str(),
            }
            .to_owned();
            egui::ComboBox::from_id_salt(&setting.id)
                .selected_text(shown)
                .width(FIELD_WIDTH)
                .show_ui(ui, |ui| {
                    ui.selectable_value(value, String::new(), unset);
                    for option in options {
                        ui.selectable_value(value, option.value.clone(), option.label(tag));
                    }
                })
                .response
                .labelled_by(label_id);
        }
        ProjectSettingKind::Runtime { runtime_id } => {
            let registered = inventories.get(runtime_id).map(|i| i.runtimes.as_slice()).unwrap_or_default();
            let described = |label: &str, home: &str| format!("{label}  {home}");
            let homes: Vec<(String, String)> = registered
                .iter()
                .map(|runtime| (runtime.home.display().to_string(), runtime.label.clone()))
                .collect();
            let shown = match homes.iter().find(|(home, _)| home == value) {
                Some((home, label)) => described(label, home),
                None if value.is_empty() => unset.to_owned(),
                None => value.clone(),
            };
            egui::ComboBox::from_id_salt(&setting.id)
                .selected_text(shown)
                .width(FIELD_WIDTH)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(value, String::new(), unset);
                    for (home, label) in &homes {
                        ui.selectable_value(value, home.clone(), described(label, home));
                    }
                })
                .response
                .labelled_by(label_id);
            if !value.is_empty() && !Path::new(value.as_str()).is_dir() {
                ui.colored_label(ui.visuals().warn_fg_color, t().project_settings.runtime_missing);
            }
            if homes.is_empty()
                && let Some(kind) = runtimes.iter().find(|handle| handle.id() == runtime_id)
            {
                ui.label(egui::RichText::new(msg::no_runtimes_to_pick(kind.display_name())).weak());
            }
        }
    }
}

/// A path to type, with a menu of those the extension found.
fn show_path_field(
    ui: &mut egui::Ui,
    project_root: &Path,
    setting: &ProjectSettingContribution,
    value: &mut String,
    label_id: egui::Id,
    found: &[ProjectSettingOption],
) {
    let tag = fg_i18n::lang().tag();
    ui.set_max_width(FIELD_WIDTH);
    ui.horizontal(|ui| {
        // The menu is laid out first, from the right: the field takes the rest.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(!found.is_empty(), |ui| {
                ui.menu_button(t().project_settings.found, |ui| {
                    egui::ScrollArea::vertical().max_height(FOUND_HEIGHT).show(ui, |ui| {
                        for option in found {
                            let shown = format!("{}  {}", option.label(tag), option.value);
                            let entry = egui::Button::selectable(option.value == *value, shown).wrap_mode(egui::TextWrapMode::Extend);
                            if ui.add(entry).clicked() {
                                *value = option.value.clone();
                                ui.close();
                            }
                        }
                    });
                });
            });
            ui.add(
                egui::TextEdit::singleline(value)
                    .id_salt(&setting.id)
                    .hint_text(t().project_settings.from_build_file)
                    .desired_width(ui.available_width()),
            )
            .labelled_by(label_id);
        });
    });
    let path = value.trim();
    if !path.is_empty() && !project_root.join(path).exists() {
        ui.colored_label(ui.visuals().warn_fg_color, t().project_settings.path_missing);
    }
}

#[cfg(test)]
#[path = "project_settings_test.rs"]
mod project_settings_test;
