//! The Settings menu.

use fg_core::EditorState;
use fg_i18n::{Lang, t};

use super::{MenuBarOutcome, MenuBarState};
use crate::auto_save::{AutoSaveMode, AutoSaveSettings};
use crate::style::indent::IndentSettings;
use crate::style::theme;
use crate::style::view::ViewSettings;

/// Clamp range for the Settings > Indentation width control.
const INDENT_WIDTH_RANGE: std::ops::RangeInclusive<usize> = 1..=8;

/// Clamp range for the Settings > Auto-save idle-seconds control — long
/// enough to survive a brief pause without saving mid-thought, short enough
/// to still count as "auto."
const AUTO_SAVE_IDLE_SECONDS_RANGE: std::ops::RangeInclusive<u32> = 5..=600;

#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn show_settings_menu(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    menu: &mut MenuBarState,
    dark_mode: &mut bool,
    indent_settings: &mut IndentSettings,
    view_settings: &mut ViewSettings,
    auto_save_settings: &mut AutoSaveSettings,
    save_options: &mut fg_core::SaveOptions,
    runtime_names: &[String],
    save_actions: &[fg_extension::SaveActionContribution],
    outcome: &mut MenuBarOutcome,
) {
    ui.menu_button(t().menu.theme, |ui| {
        if ui.button(t().menu.theme_light).clicked() {
            *dark_mode = false;
            theme::apply(ui.ctx(), false);
            ui.close();
        }
        if ui.button(t().menu.theme_dark).clicked() {
            *dark_mode = true;
            theme::apply(ui.ctx(), true);
            ui.close();
        }
    });
    // Each language is listed under its own name (`Lang::autonym`),
    // not translated into the active one — someone who opened the
    // app in a language they don't read has to be able to find
    // their own in this list.
    //
    // No outcome flag: the active language is process-global, so
    // `set_lang` is the whole change (the rest of this very frame
    // already draws translated), and `persist_settings` reads
    // `fg_i18n::lang()` straight off that global at save time —
    // there's nothing for `FoxGardenApp` to carry.
    ui.menu_button(t().menu.language, |ui| {
        let active = fg_i18n::lang();
        for language in Lang::ALL {
            if ui.radio(active == language, language.autonym()).clicked() {
                fg_i18n::set_lang(language);
                ui.close();
            }
        }
    });
    if ui.button(t().menu.font).clicked() {
        menu.font_settings_open = true;
        ui.close();
    }
    if ui.button(t().menu.keyboard_shortcuts).clicked() {
        outcome.keyboard_shortcuts_request = true;
        ui.close();
    }
    if ui.button(t().menu.accessibility).clicked() {
        menu.accessibility_open = true;
        ui.close();
    }
    ui.separator();
    ui.menu_button(t().menu.indentation, |ui| {
        if ui.radio(!indent_settings.use_tabs, t().menu.indent_spaces).clicked() {
            indent_settings.use_tabs = false;
            ui.close();
        }
        if ui.radio(indent_settings.use_tabs, t().menu.indent_tabs).clicked() {
            indent_settings.use_tabs = true;
            ui.close();
        }
        ui.add_enabled_ui(!indent_settings.use_tabs, |ui| {
            ui.horizontal(|ui| {
                ui.label(t().menu.indent_width);
                ui.add(egui::DragValue::new(&mut indent_settings.width).range(INDENT_WIDTH_RANGE));
            });
        });
        ui.separator();
        // On: each file keeps the indentation it is written with,
        // and the choice above covers only files that show none.
        if ui.checkbox(&mut indent_settings.detect, t().menu.indent_detect).clicked() {
            ui.close();
        }
    });
    ui.menu_button(t().menu.auto_save, |ui| {
        if ui
            .checkbox(&mut auto_save_settings.enabled, t().menu.auto_save_enabled)
            .clicked()
        {
            ui.close();
        }
        ui.add_enabled_ui(auto_save_settings.enabled, |ui| {
            if ui
                .radio(
                    auto_save_settings.mode == AutoSaveMode::OnFocusLoss,
                    t().menu.auto_save_on_focus_loss,
                )
                .clicked()
            {
                auto_save_settings.mode = AutoSaveMode::OnFocusLoss;
                ui.close();
            }
            if ui
                .radio(
                    auto_save_settings.mode == AutoSaveMode::AfterIdle,
                    t().menu.auto_save_after_idle,
                )
                .clicked()
            {
                auto_save_settings.mode = AutoSaveMode::AfterIdle;
                ui.close();
            }
            ui.add_enabled_ui(auto_save_settings.mode == AutoSaveMode::AfterIdle, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t().menu.auto_save_idle_seconds);
                    ui.add(
                        egui::DragValue::new(&mut auto_save_settings.idle_seconds)
                            .range(AUTO_SAVE_IDLE_SECONDS_RANGE),
                    );
                });
            });
        });
    });
    if ui
        .checkbox(&mut save_options.trim_trailing_whitespace, t().menu.trim_trailing_whitespace)
        .on_hover_text(t().menu.trim_trailing_whitespace_hint)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut save_options.insert_final_newline, t().menu.insert_final_newline)
        .on_hover_text(t().menu.insert_final_newline_hint)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut save_options.format_on_save, t().menu.format_on_save)
        .on_hover_text(t().menu.format_on_save_hint)
        .changed()
    {
        ui.close();
    }
    if ui
        .checkbox(&mut view_settings.show_linter_problems, t().menu.show_linter_problems)
        .on_hover_text(t().menu.show_linter_problems_hint)
        .changed()
    {
        ui.close();
    }
    // One checkbox per extension save action, labeled in the
    // extension's own words.
    for action in save_actions {
        let mut enabled = save_options.save_actions.contains(&action.id);
        if ui.checkbox(&mut enabled, action.label(fg_i18n::lang().tag())).changed() {
            save_options.save_actions.retain(|id| *id != action.id);
            if enabled {
                save_options.save_actions.push(action.id.clone());
            }
            ui.close();
        }
    }
    if ui.button(t().menu.live_templates).clicked() {
        menu.live_templates_open = true;
        ui.close();
    }
    ui.separator();
    if ui.button(t().menu.language_servers).clicked() {
        outcome.open_lsp_servers_settings_request = true;
        ui.close();
    }
    if ui
        .add_enabled(state.project.is_some(), egui::Button::new(t().menu.project_settings))
        .clicked()
    {
        outcome.open_project_settings_request = true;
        ui.close();
    }
    for (index, name) in runtime_names.iter().enumerate() {
        if ui.button(format!("{name}…")).clicked() {
            outcome.open_runtime_request = Some(index);
            ui.close();
        }
    }
    if ui.button(t().menu.external_tools).clicked() {
        outcome.open_external_tools_settings_request = true;
        ui.close();
    }
}
