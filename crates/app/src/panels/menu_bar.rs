mod display_settings;
mod edit_menu;
mod live_templates;
mod run_menu;
mod settings_menu;
mod tools_menu;
mod view_menu;

use fg_core::EditorState;
use fg_extension::DebugAdapterContribution;
use fg_i18n::{msg, t};
use syntax::IncrementalParser;

use super::bottom_dock::BottomDock;
use super::command_palette::Command;
use super::side_panel::SidePanelState;
use super::tabs;
use crate::auto_save::AutoSaveSettings;
use crate::keymap;
use crate::style::fonts::EditorFont;
use crate::style::indent::IndentSettings;
use crate::style::view::ViewSettings;
use crate::widgets::editor::{AccessorKind, CaseConversion, FindMode, GenerateMethodKind, UserTemplates};
use crate::widgets::modal::show_modal;

use display_settings::{show_accessibility_settings, show_font_settings};
use edit_menu::show_edit_menu;
use live_templates::show_live_templates;

use run_menu::{Running, show_run_buttons, show_run_menu};
use settings_menu::show_settings_menu;
use tools_menu::show_tools_menu;
use view_menu::show_view_menu;

/// Persistent state for menu-triggered dialogs.
#[derive(Default)]
pub struct MenuBarState {
    /// File > Open Folder's dialog, when one is up — see
    /// `crate::folder_picker` for why it isn't opened inline.
    folder_picker: crate::folder_picker::FolderPicker,
    about_open: bool,
    /// The Settings menu is to open, asked for by its key.
    opens_settings: bool,
    /// Settings > Font… — see `show_font_settings`.
    font_settings_open: bool,
    /// Settings > Accessibility… — see `show_accessibility_settings`.
    accessibility_open: bool,
    /// Settings > Live Templates… — see `show_live_templates`.
    live_templates_open: bool,
    /// A new custom template being typed per language id — `(trigger,
    /// body)`, not yet added to `UserTemplates` — see
    /// `show_user_templates_editor`.
    new_templates: std::collections::HashMap<String, (String, String)>,
    /// Same, for the language-agnostic Global section
    /// (`UserTemplates::global`).
    new_global_trigger: String,
    new_global_body: String,
}

impl MenuBarState {
    /// Opens the Settings menu in the next frame it is drawn.
    pub fn open_settings(&mut self) {
        self.opens_settings = true;
    }
}

/// What the menus want done this frame — at most one of these is ever `Some`
/// in a given frame, since each is set by a distinct button click.
#[derive(Default)]
pub struct MenuBarOutcome {
    /// What the palette can do as well, done as if it was picked there.
    pub commands: Vec<Command>,
    /// Keys and clipboard events for the editor in use, which gets the keyboard
    /// back with them.
    pub editor_input: Vec<egui::Event>,
    pub open_command_palette_request: bool,
    pub generate_request: Option<AccessorKind>,
    pub generate_method_request: Option<GenerateMethodKind>,
    pub override_method_request: bool,
    /// Tools > Generate Doc Comment — a doc-comment skeleton above the
    /// declaration at the caret.
    pub generate_doc_comment_request: bool,
    pub case_conversion_request: Option<CaseConversion>,
    /// Edit > Find… / Replace….
    pub find_request: Option<FindMode>,
    /// Edit > Find in Files… (Ctrl+Shift+F).
    pub find_in_files_request: bool,
    pub format_document_request: bool,
    pub format_selection_request: bool,
    pub sort_lines_request: bool,
    pub unique_lines_request: bool,
    pub open_run_configs_request: bool,
    /// Run > Pause on Exceptions > Classes…: opens `panels::exception_classes`
    /// for this debugger.
    pub open_exception_classes_request: Option<DebugAdapterContribution>,
    /// Settings > Project Settings… — opens `panels::project_settings`.
    pub open_project_settings_request: bool,
    pub fold_all_request: bool,
    pub expand_all_request: bool,
    /// Settings > <runtime kind>…: the index, into the runtime kinds the menu
    /// was shown with, of the one picked — opens `panels::runtimes`' dialog
    /// (`PLAN.md` Track 29 Phase 1). Deliberately separate from Language
    /// Servers…: a server's `LspSettings::runtime_home_for` is "which
    /// install runs the server itself", this is "which installs exist to *target*" (any
    /// version).
    pub open_runtime_request: Option<usize>,
    /// File > New Project… — opens `panels::new_project`'s wizard
    /// (`PLAN.md` Track 29 Phase 3).
    pub open_new_project_wizard_request: bool,
    /// Settings > Keyboard Shortcuts….
    pub keyboard_shortcuts_request: bool,
    pub component_map_request: bool,
    /// Settings > External Tools… — opens `static_analysis::
    /// StaticAnalysisState`'s dialog, which lives on `FoxGardenApp` rather
    /// than `MenuBarState`, same "the feature's own state, not menu_bar's"
    /// shape `open_run_configs_request` already established for `RunConfigsDialogState`.
    pub open_external_tools_settings_request: bool,
    /// Settings > Language Servers… — opens `panels::lsp_servers`' dialog,
    /// which owns the enable/binary-path settings that used to live in a
    /// nested Settings submenu, plus installing the servers themselves.
    pub open_lsp_servers_settings_request: bool,
    /// Extensions > Manage Extensions… — opens `panels::extensions`' dialog.
    pub open_extensions_request: bool,
    /// Tools > Run <analyzer>: the index, into the analyzers the menu was
    /// shown with, of the one picked.
    pub run_analyzer_request: Option<usize>,
    /// Run > Build (`PLAN.md` Track 22 Phase 1).
    pub build_request: bool,
    /// Run > Run Project (`PLAN.md` Track 22 Phase 2).
    pub run_project_request: bool,
    /// Run > Run File: the active one, as a program.
    pub run_file_request: bool,
    /// Run > Run Tests (`PLAN.md` Track 22 Phase 3).
    pub run_tests_request: bool,
    /// Run > Run with Coverage (`PLAN.md` Track 13 Phase 1, Maven-only).
    pub run_with_coverage_request: bool,
    /// Run > "Docker: Build & Run" (`PLAN.md` Track 14 Phase 1).
    pub docker_build_run_request: bool,
    /// Run > "Docker Compose: Up" (`PLAN.md` Track 14 Phase 1).
    pub docker_compose_up_request: bool,
    /// Run > Debug Project.
    pub debug_request: bool,
    /// Run > Stop, and the button beside the menus: whatever runs.
    pub stop_request: bool,
    /// Run > Profile Running Process — attach async-profiler to the launched
    /// `java` run and capture a CPU profile (`PLAN.md` Track 26 Phase 1).
    pub profile_request: bool,
}

/// Clamp range for Settings > Accessibility…'s interface scale. Down to
/// 80% (a little tighter than default, for a large display), up to 300% —
/// that upper end is the point of the setting: at 3× the menu bar, the
/// project tree and the code are all legible to someone who can't read the
/// default at all, and egui's own `zoom_factor` scales spacing and widget
/// hit-targets with the text rather than just the glyphs.
pub const UI_SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.8..=3.0;

/// One analyzer's Tools menu entry: what to call it and whether a scan of it
/// is in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzerEntry {
    pub name: String,
    pub running: bool,
}

#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is an independently-owned piece of app-wide state a distinct menu section reads or mutates (editor settings, dialog state, error/input plumbing), not a bundle waiting to be a struct — same shape and reasoning as widgets::editor::show's own allowance"
)]
pub fn show(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    side_panel: &mut SidePanelState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    pending_close: &mut Vec<std::path::PathBuf>,
    menu: &mut MenuBarState,
    editor_font: &mut EditorFont,
    font_size: &mut f32,
    dark_mode: &mut bool,
    ui_scale: &mut f32,
    indent_settings: &mut IndentSettings,
    view_settings: &mut ViewSettings,
    auto_save_settings: &mut AutoSaveSettings,
    save_options: &mut fg_core::SaveOptions,
    zen_mode: &mut bool,
    side_panel_visible: &mut bool,
    bottom_dock: &mut BottomDock,
    source_control_visible: &mut bool,
    last_error: &mut Option<String>,
    custom_templates: &mut UserTemplates,
    analyzers: &[AnalyzerEntry],
    runtime_names: &[String],
    save_actions: &[fg_extension::SaveActionContribution],
    build_running: bool,
    run_running: bool,
    test_running: bool,
    coverage_running: bool,
    docker_build_run_running: bool,
    docker_compose_running: bool,
    debug_running: bool,
    profile_available: bool,
    profiling: bool,
) -> MenuBarOutcome {
    let running = Running {
        build_running,
        run_running,
        test_running,
        coverage_running,
        docker_build_run_running,
        docker_compose_running,
        debug_running,
        profile_available,
        profiling,
    };
    let mut outcome = MenuBarOutcome::default();

    egui::MenuBar::new().ui(ui, |ui| {
        let mut bar_buttons = Vec::with_capacity(8);
        bar_buttons.push(ui.menu_button(t().menu.file, |ui| {
            show_file_menu(
                ui,
                state,
                side_panel,
                parsers,
                pending_close,
                menu,
                save_options,
                last_error,
                &mut outcome,
            );
        }).response);

        bar_buttons.push(ui.menu_button(t().menu.edit, |ui| {
            show_edit_menu(ui, state, &mut outcome);
        }).response);

        bar_buttons.push(ui.menu_button(t().menu.view, |ui| {
            show_view_menu(
                ui,
                state,
                view_settings,
                zen_mode,
                side_panel_visible,
                bottom_dock,
                source_control_visible,
                &mut outcome,
            );
        }).response);

        bar_buttons.push(ui.menu_button(t().menu.run, |ui| {
            show_run_menu(ui, state, running, &mut outcome);
        }).response);

        bar_buttons.push(ui.menu_button(t().menu.tools, |ui| {
            show_tools_menu(ui, state, analyzers, &mut outcome);
        }).response);

        let settings_button = ui.menu_button(t().menu.settings, |ui| {
            show_settings_menu(
                ui,
                state,
                menu,
                dark_mode,
                indent_settings,
                view_settings,
                auto_save_settings,
                save_options,
                runtime_names,
                save_actions,
                &mut outcome,
            );
        }).response;
        if std::mem::take(&mut menu.opens_settings) {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&settings_button));
            ui.ctx().request_repaint();
        }
        bar_buttons.push(settings_button);

        bar_buttons.push(ui.menu_button(t().menu.extensions, |ui| {
            if ui.button(t().menu.manage_extensions).clicked() {
                outcome.open_extensions_request = true;
                ui.close();
            }
        }).response);

        bar_buttons.push(ui.menu_button(t().menu.help, |ui| {
            if ui.button(t().menu.about).clicked() {
                menu.about_open = true;
                ui.close();
            }
        }).response);
        switch_open_menu_on_hover(ui.ctx(), &bar_buttons);

        // Pinned to the far right of the menu bar — unlike the matching
        // "◀" button in the side panel's own toolbar (which disappears
        // along with the rest of that panel once collapsed), the menu bar
        // stays up whenever the app isn't in Zen Mode, so this is always
        // reachable to bring the panel back, not just to hide it.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (icon, hover) = if *side_panel_visible {
                ("◀", t().menu.collapse_side_panel)
            } else {
                ("▶", t().menu.expand_side_panel)
            };
            if ui.button(icon).on_hover_text(keymap::hint(hover, Command::ToggleSidePanel)).clicked() {
                *side_panel_visible = !*side_panel_visible;
            }
            ui.separator();
            show_run_buttons(ui, state, running, &mut outcome);
        });
    });

    // Polled here rather than at the menu item itself: the menu closes as
    // soon as it's clicked, so by the time the user answers the dialog
    // there is no menu left to run that code.
    if let Some(folder) = menu.folder_picker.poll()
        && let Err(err) = state.open_project(folder)
    {
        crate::errors::report(last_error, msg::failed_to_open_project(&err.to_string()));
    }

    show_about(ui, menu);
    show_font_settings(ui, menu, editor_font, font_size, bottom_dock);
    show_accessibility_settings(ui, menu, ui_scale);
    show_live_templates(ui, menu, *dark_mode, custom_templates, &state.languages);

    outcome
}

#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
fn show_file_menu(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    side_panel: &mut SidePanelState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    pending_close: &mut Vec<std::path::PathBuf>,
    menu: &mut MenuBarState,
    save_options: &mut fg_core::SaveOptions,
    last_error: &mut Option<String>,
    outcome: &mut MenuBarOutcome,
) {
    if ui
        .add(keymap::menu_button(t().menu.new_file, Command::NewFile))
        .clicked()
    {
        if let Some(root) = state.project.as_ref().map(|p| p.root.clone()) {
            side_panel.begin_new_file(root);
        }
        ui.close();
    }
    if ui
        .add_enabled(!menu.folder_picker.is_open(), keymap::menu_button(t().menu.open_folder, Command::OpenFolder))
        .clicked()
    {
        menu.folder_picker.open(state.project.as_ref().map(|p| p.root.clone()));
        ui.close();
    }
    if ui.add(keymap::menu_button(t().menu.new_project, Command::NewProject)).clicked() {
        outcome.open_new_project_wizard_request = true;
        ui.close();
    }
    ui.separator();
    let go_to = [
        (Command::GoToFile, state.project.is_some()),
        (Command::RecentFiles, true),
        (Command::GoToLine, state.active_tab.is_some()),
    ];
    for (command, is_enabled) in go_to {
        if ui.add_enabled(is_enabled, keymap::menu_button(command.label(), command)).clicked() {
            outcome.commands.push(command);
            ui.close();
        }
    }
    ui.separator();
    if ui
        .add_enabled(
            state.active_tab.is_some(),
            keymap::menu_button(t().common.save, Command::Save),
        )
        .clicked()
    {
        tabs::save_active_tab(ui.ctx(), state, parsers, last_error, &*save_options);
        ui.close();
    }
    let any_dirty = state.open_tabs.iter().any(|doc| doc.is_dirty());
    if ui
        .add_enabled(
            any_dirty,
            keymap::menu_button(t().tabs.save_all, Command::SaveAll),
        )
        .clicked()
    {
        tabs::save_all_tabs(ui.ctx(), state, parsers, last_error, &*save_options);
        ui.close();
    }
    if ui
        .add_enabled(state.active_tab.is_some(), keymap::menu_button(t().menu.close_tab, Command::CloseTab))
        .clicked()
    {
        if let Some(active) = state.active_tab {
            tabs::request_close_tab(state, parsers, pending_close, active);
        }
        ui.close();
    }
    if ui
        .add_enabled(
            !state.closed_tabs.is_empty(),
            keymap::menu_button(t().menu.reopen_closed_tab, Command::ReopenClosedTab),
        )
        .clicked()
    {
        tabs::reopen_last_closed_tab(state, parsers);
        ui.close();
    }
    ui.separator();
    if ui.button(t().menu.exit).clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        ui.close();
    }
}

/// egui opens a menu-bar menu on click only. Once one of them is open,
/// pointing at another bar button opens that one instead, as desktop menu
/// bars do; with none open, hovering does nothing. The switch shows on the
/// next frame, hence the repaint.
fn switch_open_menu_on_hover(ctx: &egui::Context, buttons: &[egui::Response]) {
    let popup_ids: Vec<egui::Id> = buttons.iter().map(egui::Popup::default_response_id).collect();
    if !popup_ids.iter().any(|id| egui::Popup::is_id_open(ctx, *id)) {
        return;
    }
    let hovered_closed = buttons
        .iter()
        .zip(&popup_ids)
        .find(|(button, id)| button.hovered() && !egui::Popup::is_id_open(ctx, **id));
    if let Some((_, id)) = hovered_closed {
        egui::Popup::open_id(ctx, *id);
        ctx.request_repaint();
    }
}

fn show_about(ui: &mut egui::Ui, menu: &mut MenuBarState) {
    let outcome = show_modal(ui, "about_dialog", "FoxGarden", menu.about_open.then_some(()), |ui, ()| {
        ui.label(msg::version(env!("CARGO_PKG_VERSION")));
        ui.label(env!("CARGO_PKG_DESCRIPTION"));
        ui.label(t().about.author);
        ui.hyperlink_to("github.com/romulofer/foxgarden", env!("CARGO_PKG_REPOSITORY"));
        ui.separator();
        ui.label(t().about.shortcuts_heading);
        // The list lives in the catalogue (`About::shortcuts`) rather than
        // as literals here, since every line is translated. Note that both
        // languages spell the arrow keys as plain "Up"/"Down" rather than
        // `↑`/`↓`: the bundled font set (Hack + Ubuntu-Light + the emoji
        // fonts `style::fonts::install` leaves untouched, see that fn's doc
        // comment) has no glyph for the plain Arrows-block `U+2191`/
        // `U+2193`, so those rendered as tofu; every other line in the list
        // is already plain shortcut text, not a symbol.
        for shortcut in t().about.shortcuts {
            ui.label(shortcut);
        }
        ui.separator();
        ui.button(t().common.close).clicked()
    });
    if let Some((close_clicked, dismissed)) = outcome
        && (close_clicked || dismissed)
    {
        menu.about_open = false;
    }
}
