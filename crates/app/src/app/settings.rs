//! The user's settings, read at the start and stored with the session.

use super::session::restore_bottom_dock;
use super::storage_keys::{
    AUTO_SAVE_ENABLED_KEY, AUTO_SAVE_IDLE_SECONDS_KEY, AUTO_SAVE_MODE_AFTER_IDLE, AUTO_SAVE_MODE_KEY,
    AUTO_SAVE_MODE_ON_FOCUS_LOSS, BOTTOM_DOCK_FONT_KEY, BOTTOM_DOCK_FONT_SIZE_KEY, BOTTOM_DOCK_OPEN_KEY, BOTTOM_DOCK_TAB_KEY, COLOR_PUNCTUATION_KEY, CURSOR_BLINK_KEY,
    CUSTOM_GLOBAL_TEMPLATES_KEY, DARK_MODE_KEY, EDITOR_FONT_KEY, FONT_SIZE_KEY, FORMAT_ON_SAVE_KEY, INDENT_DETECT_KEY,
    INDENT_USE_TABS_KEY, INDENT_WIDTH_KEY, INSERT_FINAL_NEWLINE_KEY, LANGUAGE_KEY, LSP_ENABLED_KEY, LSP_CORES_KEY, LSP_MEMORY_LIMIT_KEY,
    SHOW_EDITOR_OUTLINE_KEY, SHOW_INDENT_GUIDES_KEY, SHOW_INLINE_BLAME_KEY, SHOW_LINTER_PROBLEMS_KEY, SHOW_MINIMAP_KEY,
    SHOW_STICKY_SCROLL_KEY, SHOW_WHITESPACE_KEY, SIDE_PANEL_VISIBLE_KEY, SIDE_PANEL_WIDTH_KEY,
    SOURCE_CONTROL_PANEL_VISIBLE_KEY, TRIM_TRAILING_WHITESPACE_KEY, UI_SCALE_KEY, WORD_WRAP_KEY, custom_templates_key,
    lsp_server_keys, save_action_key,
};
use crate::auto_save::{AutoSaveMode, AutoSaveSettings};
use crate::lsp_settings::LspSettings;
use crate::panels::bottom_dock::BottomDock;
use crate::panels::menu_bar;
use crate::panels::static_analysis::ExternalToolPaths;
use crate::runtime_inventory;
use crate::runtime_inventory::RuntimeInventories;
use crate::style::fonts::EditorFont;
use crate::style::indent::IndentSettings;
use crate::style::view::ViewSettings;
use crate::widgets::editor::UserTemplates;

/// Matches `egui::Visuals::default()`'s own `dark_mode: true` — the
/// out-of-the-box theme before any Settings > Theme choice or persisted
/// setting overrides it.
pub(super) const DEFAULT_DARK_MODE: bool = true;

/// Matches `egui::Panel::left`'s own built-in default outer width, so a
/// fresh install (no persisted `SIDE_PANEL_WIDTH_KEY` yet) looks exactly as
/// if this app had never overridden it.
pub(super) const DEFAULT_SIDE_PANEL_WIDTH: f32 = 200.0;

/// Restores the font family/size, theme choice, and indentation style saved
/// by `persist_settings`, leaving each parameter at its current (default)
/// value if its key is missing or unparseable — same "best-effort, one
/// missing key doesn't block the rest" shape as `restore_session`. Separate
/// from that function because this is "how the editor looks/behaves," not
/// "what was open"; the two happen to both live in `eframe::Storage` but
/// are independent concerns.
/// The language the user explicitly chose in Settings > Language, if any.
///
/// `None` means "nobody has chosen" — no storage at all (a first run), no
/// `LANGUAGE_KEY` in it, or a tag this build doesn't recognise (a settings
/// file written by a newer FoxGarden, or hand-edited). All three deserve
/// the same answer: fall back to the host system's locale rather than to an
/// arbitrary language.
///
/// Split out of `FoxGardenApp::new` so it can be tested without touching
/// `fg_i18n`'s process-global active language, which the rest of the test
/// binary is simultaneously reading.
pub(super) fn stored_language(storage: Option<&dyn eframe::Storage>) -> Option<fg_i18n::Lang> {
    storage
        .and_then(|storage| storage.get_string(LANGUAGE_KEY))
        .and_then(|tag| fg_i18n::Lang::from_tag(&tag))
}

/// Keeps an interface scale inside what Settings > Accessibility… itself
/// offers — a hand-edited settings file, or a `Ctrl+=` held down past the
/// top of the range, can otherwise produce a zoom nothing on screen is
/// usable at (and which the user would then have to edit the settings file
/// to escape from, the menu being unreadable).
pub(super) fn clamp_ui_scale(scale: f32) -> f32 {
    scale.clamp(*menu_bar::UI_SCALE_RANGE.start(), *menu_bar::UI_SCALE_RANGE.end())
}

#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is an independently-owned Settings value restored from its own storage key, not a bundle waiting to be a struct — same shape and reasoning as menu_bar::show's own allowance"
)]
pub(super) fn restore_settings(
    storage: &dyn eframe::Storage,
    editor_font: &mut EditorFont,
    font_size: &mut f32,
    dark_mode: &mut bool,
    indent_settings: &mut IndentSettings,
    view_settings: &mut ViewSettings,
    side_panel_width: &mut f32,
    side_panel_visible: &mut bool,
    ui_scale: &mut f32,
    bottom_dock: &mut BottomDock,
    source_control_visible: &mut bool,
    custom_templates: &mut UserTemplates,
    external_tool_paths: &mut ExternalToolPaths,
    languages: &fg_extension::Registry,
    auto_save_settings: &mut AutoSaveSettings,
    save_options: &mut fg_core::SaveOptions,
    lsp_settings: &mut LspSettings,
    runtimes: &mut RuntimeInventories,
) {
    if let Some(key) = storage.get_string(EDITOR_FONT_KEY)
        && let Some(font) = EditorFont::from_storage_key(&key)
    {
        *editor_font = font;
    }
    if let Some(size) = storage.get_string(FONT_SIZE_KEY).and_then(|s| s.parse::<f32>().ok()) {
        *font_size = size;
    }
    if let Some(dark) = storage.get_string(DARK_MODE_KEY) {
        *dark_mode = dark == "true";
    }
    if let Some(use_tabs) = storage.get_string(INDENT_USE_TABS_KEY) {
        indent_settings.use_tabs = use_tabs == "true";
    }
    if let Some(width) = storage
        .get_string(INDENT_WIDTH_KEY)
        .and_then(|s| s.parse::<usize>().ok())
    {
        indent_settings.width = width;
    }
    if let Some(detect) = storage.get_string(INDENT_DETECT_KEY) {
        indent_settings.detect = detect == "true";
    }
    if let Some(word_wrap) = storage.get_string(WORD_WRAP_KEY) {
        view_settings.word_wrap = word_wrap == "true";
    }
    if let Some(show_whitespace) = storage.get_string(SHOW_WHITESPACE_KEY) {
        view_settings.show_whitespace = show_whitespace == "true";
    }
    if let Some(show_linter_problems) = storage.get_string(SHOW_LINTER_PROBLEMS_KEY) {
        view_settings.show_linter_problems = show_linter_problems == "true";
    }
    if let Some(show_minimap) = storage.get_string(SHOW_MINIMAP_KEY) {
        view_settings.show_minimap = show_minimap == "true";
    }
    if let Some(color_punctuation) = storage.get_string(COLOR_PUNCTUATION_KEY) {
        view_settings.color_punctuation = color_punctuation == "true";
    }
    if let Some(show_indent_guides) = storage.get_string(SHOW_INDENT_GUIDES_KEY) {
        view_settings.show_indent_guides = show_indent_guides == "true";
    }
    if let Some(show_sticky_scroll) = storage.get_string(SHOW_STICKY_SCROLL_KEY) {
        view_settings.show_sticky_scroll = show_sticky_scroll == "true";
    }
    if let Some(cursor_blink) = storage.get_string(CURSOR_BLINK_KEY) {
        view_settings.cursor_blink = cursor_blink == "true";
    }
    if let Some(show_editor_outline) = storage.get_string(SHOW_EDITOR_OUTLINE_KEY) {
        view_settings.show_editor_outline = show_editor_outline == "true";
    }
    if let Some(show_inline_blame) = storage.get_string(SHOW_INLINE_BLAME_KEY) {
        view_settings.show_inline_blame = show_inline_blame == "true";
    }
    if let Some(width) = storage
        .get_string(SIDE_PANEL_WIDTH_KEY)
        .and_then(|s| s.parse::<f32>().ok())
    {
        *side_panel_width = width;
    }
    if let Some(visible) = storage.get_string(SIDE_PANEL_VISIBLE_KEY) {
        *side_panel_visible = visible == "true";
    }
    if let Some(scale) = storage.get_string(UI_SCALE_KEY).and_then(|s| s.parse::<f32>().ok()) {
        *ui_scale = clamp_ui_scale(scale);
    }
    // Sessions from before the dock had a font of its own: the terminal was
    // written in the editor's.
    let dock_font = storage.get_string(BOTTOM_DOCK_FONT_KEY).and_then(|key| EditorFont::from_storage_key(&key));
    let dock_font_size = storage.get_string(BOTTOM_DOCK_FONT_SIZE_KEY).and_then(|size| size.parse::<f32>().ok());
    *bottom_dock = restore_bottom_dock(storage)
        .with_font(dock_font.unwrap_or(*editor_font), dock_font_size.filter(|size| size.is_finite()).unwrap_or(*font_size));
    if let Some(visible) = storage.get_string(SOURCE_CONTROL_PANEL_VISIBLE_KEY) {
        *source_control_visible = visible == "true";
    }
    for registered in languages.languages() {
        if let Some(saved) = storage.get_string(&custom_templates_key(registered.static_id)) {
            *custom_templates.for_language_mut(registered.static_id) =
                crate::widgets::editor::parse_user_templates(&saved);
        }
    }
    if let Some(saved) = storage.get_string(CUSTOM_GLOBAL_TEMPLATES_KEY) {
        custom_templates.global = crate::widgets::editor::parse_user_templates(&saved);
    }
    let analyzers = languages.analyzers();
    external_tool_paths.restore(storage, &analyzers.iter().map(|a| a.id()).collect::<Vec<_>>());
    if let Some(enabled) = storage.get_string(AUTO_SAVE_ENABLED_KEY) {
        auto_save_settings.enabled = enabled == "true";
    }
    if let Some(mode) = storage.get_string(AUTO_SAVE_MODE_KEY) {
        auto_save_settings.mode = match mode.as_str() {
            AUTO_SAVE_MODE_AFTER_IDLE => AutoSaveMode::AfterIdle,
            _ => AutoSaveMode::OnFocusLoss,
        };
    }
    if let Some(idle_seconds) = storage
        .get_string(AUTO_SAVE_IDLE_SECONDS_KEY)
        .and_then(|s| s.parse::<u32>().ok())
    {
        auto_save_settings.idle_seconds = idle_seconds;
    }
    if let Some(trim) = storage.get_string(TRIM_TRAILING_WHITESPACE_KEY) {
        save_options.trim_trailing_whitespace = trim == "true";
    }
    if let Some(insert) = storage.get_string(INSERT_FINAL_NEWLINE_KEY) {
        save_options.insert_final_newline = insert == "true";
    }
    if let Some(format) = storage.get_string(FORMAT_ON_SAVE_KEY) {
        save_options.format_on_save = format == "true";
    }
    save_options.save_actions = languages
        .save_actions()
        .iter()
        .filter(|action| match storage.get_string(&save_action_key(&action.id)) {
            Some(stored) => stored == "true",
            None => action.enabled_by_default,
        })
        .map(|action| action.id.clone())
        .collect();
    if let Some(enabled) = storage.get_string(LSP_ENABLED_KEY) {
        lsp_settings.enabled = enabled == "true";
    }
    if let Some(limit) = storage.get_string(LSP_MEMORY_LIMIT_KEY).and_then(|limit| limit.parse().ok()) {
        lsp_settings.memory_limit_mb = limit;
    }
    if let Some(cores) = storage.get_string(LSP_CORES_KEY).and_then(|cores| cores.parse().ok()) {
        lsp_settings.cores = cores;
    }
    for server in languages.language_servers() {
        let keys = lsp_server_keys(&server.id);
        // Only a server with something stored gets an entry: one that is found
        // by itself (on `PATH`) has nothing to remember, and an empty entry
        // would read back as a setting the user made.
        let (path, version) = (storage.get_string(&keys.binary), storage.get_string(&keys.installed_version));
        if path.as_deref().is_some_and(|p| !p.is_empty()) || version.as_deref().is_some_and(|v| !v.is_empty()) {
            let (binary, installed_version) = lsp_settings.fields_for(&server.id);
            *binary = path.unwrap_or_default();
            *installed_version = version.unwrap_or_default();
            if let (Some(launcher), Some(server)) =
                (storage.get_string(&keys.installed_launcher), lsp_settings.servers.get_mut(&server.id))
            {
                server.installed_launcher = launcher;
            }
        }
        if server.host_runtime.is_some()
            && let Some(home) = storage.get_string(&keys.runtime_home)
        {
            *lsp_settings.runtime_home_mut(&server.id) = home;
        }
    }
    for handle in languages.runtimes() {
        runtimes.insert(handle.id().to_string(), runtime_inventory::restore(storage, handle.id()));
    }
}

/// Inverse of `restore_settings`.
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is an independently-owned Settings value written to its own storage key, not a bundle waiting to be a struct — same shape and reasoning as restore_settings' own allowance"
)]
pub(super) fn persist_settings(
    storage: &mut dyn eframe::Storage,
    editor_font: EditorFont,
    font_size: f32,
    dark_mode: bool,
    indent_settings: IndentSettings,
    view_settings: ViewSettings,
    side_panel_width: f32,
    side_panel_visible: bool,
    ui_scale: f32,
    bottom_dock: BottomDock,
    source_control_visible: bool,
    custom_templates: &UserTemplates,
    external_tool_paths: &ExternalToolPaths,
    languages: &fg_extension::Registry,
    auto_save_settings: AutoSaveSettings,
    save_options: &fg_core::SaveOptions,
    lsp_settings: &LspSettings,
    runtimes: &RuntimeInventories,
) {
    storage.set_string(EDITOR_FONT_KEY, editor_font.storage_key().to_string());
    storage.set_string(FONT_SIZE_KEY, font_size.to_string());
    storage.set_string(DARK_MODE_KEY, dark_mode.to_string());
    // Read straight off `fg_i18n`'s global rather than taken as a
    // parameter: the active language *is* that global (see
    // `menu_bar`'s Settings > Language), so there's no copy on
    // `FoxGardenApp` that could disagree with it.
    storage.set_string(LANGUAGE_KEY, fg_i18n::lang().tag().to_string());
    storage.set_string(INDENT_USE_TABS_KEY, indent_settings.use_tabs.to_string());
    storage.set_string(INDENT_WIDTH_KEY, indent_settings.width.to_string());
    storage.set_string(INDENT_DETECT_KEY, indent_settings.detect.to_string());
    storage.set_string(WORD_WRAP_KEY, view_settings.word_wrap.to_string());
    storage.set_string(SHOW_WHITESPACE_KEY, view_settings.show_whitespace.to_string());
    storage.set_string(SHOW_LINTER_PROBLEMS_KEY, view_settings.show_linter_problems.to_string());
    storage.set_string(SHOW_MINIMAP_KEY, view_settings.show_minimap.to_string());
    storage.set_string(COLOR_PUNCTUATION_KEY, view_settings.color_punctuation.to_string());
    storage.set_string(SHOW_INDENT_GUIDES_KEY, view_settings.show_indent_guides.to_string());
    storage.set_string(SHOW_STICKY_SCROLL_KEY, view_settings.show_sticky_scroll.to_string());
    storage.set_string(CURSOR_BLINK_KEY, view_settings.cursor_blink.to_string());
    storage.set_string(SHOW_EDITOR_OUTLINE_KEY, view_settings.show_editor_outline.to_string());
    storage.set_string(SHOW_INLINE_BLAME_KEY, view_settings.show_inline_blame.to_string());
    storage.set_string(SIDE_PANEL_WIDTH_KEY, side_panel_width.to_string());
    storage.set_string(SIDE_PANEL_VISIBLE_KEY, side_panel_visible.to_string());
    storage.set_string(UI_SCALE_KEY, ui_scale.to_string());
    storage.set_string(BOTTOM_DOCK_OPEN_KEY, bottom_dock.is_open().to_string());
    storage.set_string(BOTTOM_DOCK_TAB_KEY, bottom_dock.active().key().to_string());
    storage.set_string(BOTTOM_DOCK_FONT_KEY, bottom_dock.font.storage_key().to_string());
    storage.set_string(BOTTOM_DOCK_FONT_SIZE_KEY, bottom_dock.font_size.to_string());
    storage.set_string(SOURCE_CONTROL_PANEL_VISIBLE_KEY, source_control_visible.to_string());
    for registered in languages.languages() {
        storage.set_string(
            &custom_templates_key(registered.static_id),
            crate::widgets::editor::serialize_user_templates(custom_templates.for_language(registered.static_id)),
        );
    }
    storage.set_string(
        CUSTOM_GLOBAL_TEMPLATES_KEY,
        crate::widgets::editor::serialize_user_templates(&custom_templates.global),
    );
    let analyzers = languages.analyzers();
    external_tool_paths.persist(storage, &analyzers.iter().map(|a| a.id()).collect::<Vec<_>>());
    storage.set_string(AUTO_SAVE_ENABLED_KEY, auto_save_settings.enabled.to_string());
    storage.set_string(
        AUTO_SAVE_MODE_KEY,
        match auto_save_settings.mode {
            AutoSaveMode::OnFocusLoss => AUTO_SAVE_MODE_ON_FOCUS_LOSS,
            AutoSaveMode::AfterIdle => AUTO_SAVE_MODE_AFTER_IDLE,
        }
        .to_string(),
    );
    storage.set_string(AUTO_SAVE_IDLE_SECONDS_KEY, auto_save_settings.idle_seconds.to_string());
    storage.set_string(
        TRIM_TRAILING_WHITESPACE_KEY,
        save_options.trim_trailing_whitespace.to_string(),
    );
    storage.set_string(INSERT_FINAL_NEWLINE_KEY, save_options.insert_final_newline.to_string());
    storage.set_string(FORMAT_ON_SAVE_KEY, save_options.format_on_save.to_string());
    for action in languages.save_actions() {
        storage.set_string(
            &save_action_key(&action.id),
            save_options.save_actions.contains(&action.id).to_string(),
        );
    }
    storage.set_string(LSP_ENABLED_KEY, lsp_settings.enabled.to_string());
    storage.set_string(LSP_MEMORY_LIMIT_KEY, lsp_settings.memory_limit_mb.to_string());
    storage.set_string(LSP_CORES_KEY, lsp_settings.cores.to_string());
    for server in languages.language_servers() {
        let keys = lsp_server_keys(&server.id);
        let configured = lsp_settings.servers.get(&server.id).cloned().unwrap_or_default();
        storage.set_string(&keys.binary, configured.binary);
        storage.set_string(&keys.installed_version, configured.installed_version);
        storage.set_string(&keys.installed_launcher, configured.installed_launcher);
        if server.host_runtime.is_some() {
            storage.set_string(&keys.runtime_home, configured.runtime_home);
        }
    }
    for (kind, inventory) in runtimes {
        runtime_inventory::persist(storage, kind, inventory);
    }
}
