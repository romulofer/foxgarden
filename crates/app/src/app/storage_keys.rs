//! The keys settings and the session are stored under in `app.ron`.

pub(super) const LAST_PROJECT_KEY: &str = "last_project";

/// Newline-joined roots of previously opened projects, most recent first —
/// what the welcome screen offers. Same newline encoding (and same reason)
/// as `OPEN_TABS_KEY`.
pub(super) const RECENT_PROJECTS_KEY: &str = "recent_projects";

/// Newline-joined absolute paths of the tabs that were open at last exit, in
/// tab order. Newline-joined rather than a structured format since neither
/// `eframe::Storage` nor this crate currently pulls in `serde` — a file path
/// can't itself contain a `\n`, so this is an unambiguous, dependency-free
/// encoding.
pub(super) const OPEN_TABS_KEY: &str = "open_tabs";

/// The path of whichever tab was focused at last exit, so restoring session
/// doesn't just reopen the same tabs but land on the first one arbitrarily.
pub(super) const ACTIVE_TAB_KEY: &str = "active_tab";

/// Every file's breakpoints, of any project, as a JSON object by path.
pub(super) const BREAKPOINTS_KEY: &str = "breakpoints";

/// The debugger's watched expressions, as JSON by project root.
pub(super) const WATCHES_KEY: &str = "debug_watches";

/// The run configuration chosen in each project, as a JSON object by its root.
pub(super) const CHOSEN_RUN_CONFIGS_KEY: &str = "chosen_run_configs";

/// The exceptions the debugger pauses on, as a JSON object by adapter.
pub(super) const EXCEPTION_FILTERS_KEY: &str = "debug_exception_filters";

/// The only classes of them, as a JSON object by adapter, then by project.
pub(super) const EXCEPTION_CLASSES_KEY: &str = "debug_exception_classes";

pub(super) const EDITOR_FONT_KEY: &str = "editor_font";

pub(super) const FONT_SIZE_KEY: &str = "font_size";

pub(super) const DARK_MODE_KEY: &str = "dark_mode";

/// The UI language, as a `fg_i18n::Lang::tag` (`"pt-BR"`, `"en-US"`).
///
/// Absent until the user picks one in Settings > Language: an unset key
/// means "follow the system locale", which is what a fresh install does.
pub(super) const LANGUAGE_KEY: &str = "language";

pub(super) const INDENT_USE_TABS_KEY: &str = "indent_use_tabs";

pub(super) const INDENT_WIDTH_KEY: &str = "indent_width";

pub(super) const INDENT_DETECT_KEY: &str = "indent_detect";

pub(super) const WORD_WRAP_KEY: &str = "word_wrap";

pub(super) const SHOW_WHITESPACE_KEY: &str = "show_whitespace";

pub(super) const SHOW_LINTER_PROBLEMS_KEY: &str = "show_linter_problems";
pub(super) const SHOW_MINIMAP_KEY: &str = "show_minimap";
pub(super) const COLOR_PUNCTUATION_KEY: &str = "color_punctuation";

pub(super) const SHOW_INDENT_GUIDES_KEY: &str = "show_indent_guides";

pub(super) const SHOW_STICKY_SCROLL_KEY: &str = "show_sticky_scroll";

pub(super) const CURSOR_BLINK_KEY: &str = "cursor_blink";

pub(super) const SHOW_EDITOR_OUTLINE_KEY: &str = "show_editor_outline";

pub(super) const SHOW_INLINE_BLAME_KEY: &str = "show_inline_blame";

/// Pre-dock keys, still *read* so an existing install's open terminal/build
/// panel survives the upgrade to the tabbed dock (`panels::bottom_dock`);
/// nothing writes them any more — see `restore_settings`/`persist_settings`.
pub(super) const TERMINAL_PANEL_VISIBLE_KEY: &str = "terminal_panel_visible";

pub(super) const BUILD_PANEL_VISIBLE_KEY: &str = "build_panel_visible";

pub(super) const UI_SCALE_KEY: &str = "ui_scale";

pub(super) const BOTTOM_DOCK_OPEN_KEY: &str = "bottom_dock_open";

pub(super) const BOTTOM_DOCK_TAB_KEY: &str = "bottom_dock_tab";

pub(super) const BOTTOM_DOCK_FONT_KEY: &str = "bottom_dock_font";

pub(super) const BOTTOM_DOCK_FONT_SIZE_KEY: &str = "bottom_dock_font_size";

pub(super) const SOURCE_CONTROL_PANEL_VISIBLE_KEY: &str = "source_control_panel_visible";

pub(super) const SIDE_PANEL_WIDTH_KEY: &str = "side_panel_width";

pub(super) const SIDE_PANEL_VISIBLE_KEY: &str = "side_panel_visible";

pub(super) const CUSTOM_GLOBAL_TEMPLATES_KEY: &str = "custom_global_templates";

pub(super) const AUTO_SAVE_ENABLED_KEY: &str = "auto_save_enabled";

pub(super) const AUTO_SAVE_MODE_KEY: &str = "auto_save_mode";

pub(super) const AUTO_SAVE_IDLE_SECONDS_KEY: &str = "auto_save_idle_seconds";

/// Settings > Trim Trailing Whitespace on Save. Absent (a fresh install)
/// means on, matching what saving always did before this became a choice.
pub(super) const TRIM_TRAILING_WHITESPACE_KEY: &str = "trim_trailing_whitespace_on_save";

/// Settings > Insert Final Newline on Save. Absent means on.
pub(super) const INSERT_FINAL_NEWLINE_KEY: &str = "insert_final_newline_on_save";

pub(super) const FORMAT_ON_SAVE_KEY: &str = "format_on_save";

/// Settings' checkbox for an extension's save action `id`, stored as
/// `"true"`/`"false"`. Absent means the action's own default.
pub(super) fn save_action_key(id: &str) -> String {
    format!("save_action.{id}")
}

/// `AUTO_SAVE_MODE_KEY`'s persisted value for `AutoSaveMode::OnFocusLoss` —
/// an explicit string rather than `{:?}`, so a future `Debug` reformat
/// (e.g. renaming the variant) can't silently change what's on disk and
/// break restoring an existing install's choice.
pub(super) const AUTO_SAVE_MODE_ON_FOCUS_LOSS: &str = "on_focus_loss";

pub(super) const AUTO_SAVE_MODE_AFTER_IDLE: &str = "after_idle";

pub(super) const LSP_ENABLED_KEY: &str = "lsp_enabled";
pub(super) const LSP_MEMORY_LIMIT_KEY: &str = "lsp_memory_limit_mb";
pub(super) const LSP_CORES_KEY: &str = "lsp_cores";

/// The storage key a language's user live templates are saved under. The
/// shipped languages keep the keys older builds wrote (`custom_java_templates`).
pub(super) fn custom_templates_key(language_id: &str) -> String {
    format!("custom_{language_id}_templates")
}

/// The storage keys of one language server's settings: `lsp_<id>_binary` and
/// friends with `-` as `_`, which spells exactly the keys the first two
/// servers (the JVM ones) always used. The runtime home keeps its original `_java_home` suffix so
/// an existing install's choice survives the move to per-server settings.
pub(super) struct LspServerKeys {
    pub(super) binary: String,
    pub(super) installed_version: String,
    pub(super) installed_launcher: String,
    pub(super) runtime_home: String,
}

pub(super) fn lsp_server_keys(server_id: &str) -> LspServerKeys {
    let stem = format!("lsp_{}", server_id.replace('-', "_"));
    LspServerKeys {
        binary: format!("{stem}_binary"),
        installed_version: format!("{stem}_installed_version"),
        installed_launcher: format!("{stem}_installed_launcher"),
        // The key keeps the name it had when only a JVM server used it, so a
        // stored setting still reads.
        runtime_home: format!("{stem}_java_home"),
    }
}
