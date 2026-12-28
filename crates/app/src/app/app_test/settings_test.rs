//! The settings, written and read back.

use eframe::Storage as _;

use super::FakeStorage;
use crate::app::storage_keys::{
    AUTO_SAVE_IDLE_SECONDS_KEY, AUTO_SAVE_MODE_KEY, FONT_SIZE_KEY, INDENT_WIDTH_KEY, LANGUAGE_KEY,
};
use crate::app::*;
use crate::auto_save::{AutoSaveMode, AutoSaveSettings};
use crate::panels::static_analysis::AnalyzerSettings;
use crate::runtime_inventory::{RegisteredRuntime, RuntimeInventory};
use crate::widgets::editor::UserTemplate;

#[test]
fn persisted_settings_round_trip() {
    let mut storage = FakeStorage::default();
    let saved_indent = IndentSettings {
        use_tabs: true,
        width: 2,
        detect: false,
    };
    let saved_view = ViewSettings {
        word_wrap: false,
        show_whitespace: true,
        show_linter_problems: true,
        show_minimap: true,
        color_punctuation: true,
        show_indent_guides: true,
        show_sticky_scroll: true,
        cursor_blink: false,
        show_editor_outline: false,
        show_inline_blame: false,
    };
    let mut saved_templates = UserTemplates::default();
    saved_templates.global = vec![UserTemplate {
        trigger: "mypipe".to_string(),
        body: "|".to_string(),
    }];
    *saved_templates.for_language_mut("java") = vec![UserTemplate {
        trigger: "myown".to_string(),
        body: "custom body".to_string(),
    }];
    let mut saved_tools = ExternalToolPaths::default();
    *saved_tools.get_mut("checkstyle") = AnalyzerSettings {
        binary: "/usr/bin/checkstyle".to_string(),
        config: "/usr/share/checkstyle/sun_checks.xml".to_string(),
        installed_version: "10.26.1".to_string(),
    };
    *saved_tools.get_mut("pmd") = AnalyzerSettings {
        binary: "/usr/bin/pmd".to_string(),
        config: "rulesets/java/quickstart.xml".to_string(),
        installed_version: "7.26.0".to_string(),
    };
    *saved_tools.get_mut("spotbugs") = AnalyzerSettings {
        binary: "/usr/bin/spotbugs".to_string(),
        config: String::new(),
        installed_version: "4.10.3".to_string(),
    };
    let saved_auto_save = AutoSaveSettings {
        enabled: true,
        mode: AutoSaveMode::AfterIdle,
        idle_seconds: 45,
    };
    let saved_lsp = LspSettings {
        enabled: true,
        memory_limit_mb: 4096,
        cores: 2,
        servers: std::collections::BTreeMap::from([
            (
                "jdtls".to_string(),
                ServerSettings {
                    binary: "/usr/bin/jdtls".to_string(),
                    installed_version: "1.60.0".to_string(),
                    installed_launcher: String::new(),
                    runtime_home: "/usr/lib/jvm/java-21".to_string(),
                },
            ),
            (
                "kotlin-language-server".to_string(),
                ServerSettings {
                    binary: "/usr/bin/kotlin-language-server".to_string(),
                    installed_version: "1.3.13".to_string(),
                    installed_launcher: String::new(),
                    runtime_home: String::new(),
                },
            ),
            (
                "jedi".to_string(),
                ServerSettings {
                    installed_version: "0.47.0".to_string(),
                    installed_launcher: "/cache/jedi-language-server".to_string(),
                    ..ServerSettings::default()
                },
            ),
        ]),
    };
    let saved_runtimes = RuntimeInventories::from([(
        "jdk".to_string(),
        RuntimeInventory {
            runtimes: vec![RegisteredRuntime {
                label: "Java 21".to_string(),
                home: PathBuf::from("/usr/lib/jvm/java-21"),
                major_version: Some(21),
            }],
        },
    )]);
    // The TypeScript extension's semicolon action is off by default, so
    // restoring it on proves the stored choice wins over the default.
    let saved_save_options = fg_core::SaveOptions {
        trim_trailing_whitespace: false,
        insert_final_newline: false,
        save_actions: vec!["ts.semicolons".to_string()],
        format_on_save: true,
    };
    persist_settings(
        &mut storage,
        EditorFont::Default,
        22.5,
        false,
        saved_indent,
        saved_view,
        275.0,
        false,
        1.25,
        BottomDock::restored(true, BottomTab::Build).with_font(EditorFont::JetBrainsMono, 11.0),
        true,
        &saved_templates,
        &saved_tools,
        &fg_languages::builtin_registry(),
        saved_auto_save,
        &saved_save_options,
        &saved_lsp,
        &saved_runtimes,
    );

    let mut editor_font = EditorFont::JetBrainsMono;
    let mut font_size = DEFAULT_FONT_SIZE;
    let mut dark_mode = DEFAULT_DARK_MODE;
    let mut indent_settings = IndentSettings::default();
    let mut view_settings = ViewSettings::default();
    let mut side_panel_width = DEFAULT_SIDE_PANEL_WIDTH;
    let mut side_panel_visible = true;
    let mut ui_scale = 1.0;
    let mut bottom_dock = BottomDock::default();
    let mut source_control_visible = false;
    let mut custom_templates = UserTemplates::default();
    let mut external_tool_paths = ExternalToolPaths::default();
    let mut auto_save_settings = AutoSaveSettings::default();
    let mut lsp_settings = LspSettings::default();
    let mut runtimes = RuntimeInventories::default();
    let mut save_options = fg_core::SaveOptions::default();
    restore_settings(
        &storage,
        &mut editor_font,
        &mut font_size,
        &mut dark_mode,
        &mut indent_settings,
        &mut view_settings,
        &mut side_panel_width,
        &mut side_panel_visible,
        &mut ui_scale,
        &mut bottom_dock,
        &mut source_control_visible,
        &mut custom_templates,
        &mut external_tool_paths,
        &fg_languages::builtin_registry(),
        &mut auto_save_settings,
        &mut save_options,
        &mut lsp_settings,
        &mut runtimes,
    );

    assert_eq!(editor_font, EditorFont::Default);
    assert_eq!(font_size, 22.5);
    assert!(!dark_mode);
    assert_eq!(indent_settings, saved_indent);
    assert_eq!(view_settings, saved_view);
    assert_eq!(side_panel_width, 275.0);
    assert!(!side_panel_visible);
    assert_eq!(ui_scale, 1.25, "the accessibility zoom survives a restart");
    assert!(bottom_dock.shows(BottomTab::Build));
    assert_eq!((bottom_dock.font, bottom_dock.font_size), (EditorFont::JetBrainsMono, 11.0));
    assert!(source_control_visible);
    assert_eq!(custom_templates.for_language("java"), saved_templates.for_language("java"));
    assert!(custom_templates.for_language("kotlin").is_empty());
    assert_eq!(custom_templates.global, saved_templates.global);
    for id in ["checkstyle", "pmd", "spotbugs"] {
        assert_eq!(external_tool_paths.get(id), saved_tools.get(id), "{id}");
    }
    assert_eq!(auto_save_settings, saved_auto_save);
    assert_eq!(save_options, saved_save_options);
    assert_eq!(lsp_settings, saved_lsp);
    assert_eq!(runtimes, saved_runtimes);
}

/// Before analyzers were contributed by extensions, PMD's ruleset was stored
/// under `pmd_ruleset`; an upgrade must keep it, and the binary and installed
/// version keys never changed.
#[test]
fn restore_settings_reads_the_ruleset_key_older_builds_wrote_for_pmd() {
    let mut storage = FakeStorage::default();
    storage.set_string("pmd_binary", "/usr/bin/pmd".to_string());
    storage.set_string("pmd_ruleset", "rulesets/java/quickstart.xml".to_string());
    storage.set_string("pmd_installed_version", "7.26.0".to_string());

    let mut tools = ExternalToolPaths::default();
    tools.restore(&storage, &["pmd"]);

    let pmd = tools.get("pmd").unwrap();
    assert_eq!(pmd.binary, "/usr/bin/pmd");
    assert_eq!(pmd.config, "rulesets/java/quickstart.xml");
    assert_eq!(pmd.installed_version, "7.26.0");

    // Once the current key exists it wins.
    storage.set_string("pmd_config", "mine.xml".to_string());
    tools.restore(&storage, &["pmd"]);
    assert_eq!(tools.get("pmd").unwrap().config, "mine.xml");
}

/// Settings > Language is persisted like any other setting, but through
/// `fg_i18n`'s process-global rather than a field on `FoxGardenApp` — these
/// cover both ends of that without ever writing to the global, which the
/// rest of this test binary is reading in parallel.
#[test]
fn persist_settings_writes_the_active_language() {
    let mut storage = FakeStorage::default();

    persist_settings(
        &mut storage,
        EditorFont::default(),
        DEFAULT_FONT_SIZE,
        DEFAULT_DARK_MODE,
        IndentSettings::default(),
        ViewSettings::default(),
        DEFAULT_SIDE_PANEL_WIDTH,
        true,
        1.0,
        BottomDock::default(),
        false,
        &UserTemplates::default(),
        &ExternalToolPaths::default(),
        &fg_extension::Registry::new(),
        AutoSaveSettings::default(),
        &fg_core::SaveOptions::default(),
        &LspSettings::default(),
        &RuntimeInventories::default(),
    );

    assert_eq!(storage.get_string(LANGUAGE_KEY).as_deref(), Some(fg_i18n::lang().tag()));
}

#[test]
fn stored_language_reads_back_an_explicit_choice() {
    let mut storage = FakeStorage::default();
    storage.set_string(LANGUAGE_KEY, "en-US".to_string());

    assert_eq!(stored_language(Some(&storage)), Some(fg_i18n::Lang::EnUs));
}

/// All three "nobody chose" shapes answer `None`, which is what makes
/// `FoxGardenApp::new` fall through to detecting the host locale instead of
/// pinning an arbitrary language.
#[test]
fn stored_language_is_none_when_nothing_valid_was_saved() {
    assert_eq!(stored_language(None), None, "no storage at all");
    assert_eq!(
        stored_language(Some(&FakeStorage::default())),
        None,
        "storage, but no key"
    );

    let mut storage = FakeStorage::default();
    storage.set_string(LANGUAGE_KEY, "tlh-Piqd".to_string());
    assert_eq!(stored_language(Some(&storage)), None, "a tag this build doesn't know");
}

#[test]
fn restore_settings_with_no_saved_keys_leaves_defaults_untouched() {
    let storage = FakeStorage::default();
    let mut editor_font = EditorFont::default();
    let mut font_size = DEFAULT_FONT_SIZE;
    let mut dark_mode = DEFAULT_DARK_MODE;
    let mut indent_settings = IndentSettings::default();
    let mut view_settings = ViewSettings::default();
    let mut side_panel_width = DEFAULT_SIDE_PANEL_WIDTH;
    let mut side_panel_visible = true;
    let mut ui_scale = 1.0;
    let mut bottom_dock = BottomDock::default();
    let mut source_control_visible = false;

    let mut auto_save_settings = AutoSaveSettings::default();
    let mut lsp_settings = LspSettings::default();
    let mut save_options = fg_core::SaveOptions::default();
    restore_settings(
        &storage,
        &mut editor_font,
        &mut font_size,
        &mut dark_mode,
        &mut indent_settings,
        &mut view_settings,
        &mut side_panel_width,
        &mut side_panel_visible,
        &mut ui_scale,
        &mut bottom_dock,
        &mut source_control_visible,
        &mut UserTemplates::default(),
        &mut ExternalToolPaths::default(),
        &fg_extension::Registry::new(),
        &mut auto_save_settings,
        &mut save_options,
        &mut lsp_settings,
        &mut RuntimeInventories::default(),
    );

    assert_eq!(editor_font, EditorFont::default());
    assert_eq!(font_size, DEFAULT_FONT_SIZE);
    assert_eq!(dark_mode, DEFAULT_DARK_MODE);
    assert_eq!(indent_settings, IndentSettings::default());
    assert_eq!(view_settings, ViewSettings::default());
    assert_eq!(side_panel_width, DEFAULT_SIDE_PANEL_WIDTH);
    assert!(side_panel_visible);
    assert_eq!(auto_save_settings, AutoSaveSettings::default());
}

#[test]
fn restore_settings_ignores_an_unparseable_font_size() {
    let mut storage = FakeStorage::default();
    storage.set_string(FONT_SIZE_KEY, "not-a-number".to_string());
    let mut editor_font = EditorFont::default();
    let mut font_size = DEFAULT_FONT_SIZE;
    let mut dark_mode = DEFAULT_DARK_MODE;
    let mut indent_settings = IndentSettings::default();
    let mut view_settings = ViewSettings::default();
    let mut side_panel_width = DEFAULT_SIDE_PANEL_WIDTH;
    let mut side_panel_visible = true;
    let mut ui_scale = 1.0;
    let mut bottom_dock = BottomDock::default();
    let mut source_control_visible = false;

    let mut auto_save_settings = AutoSaveSettings::default();
    let mut lsp_settings = LspSettings::default();
    let mut save_options = fg_core::SaveOptions::default();
    restore_settings(
        &storage,
        &mut editor_font,
        &mut font_size,
        &mut dark_mode,
        &mut indent_settings,
        &mut view_settings,
        &mut side_panel_width,
        &mut side_panel_visible,
        &mut ui_scale,
        &mut bottom_dock,
        &mut source_control_visible,
        &mut UserTemplates::default(),
        &mut ExternalToolPaths::default(),
        &fg_extension::Registry::new(),
        &mut auto_save_settings,
        &mut save_options,
        &mut lsp_settings,
        &mut RuntimeInventories::default(),
    );

    assert_eq!(font_size, DEFAULT_FONT_SIZE);
    assert_eq!(bottom_dock.font_size, DEFAULT_FONT_SIZE, "none was kept, so it is the editor's");
}

#[test]
fn restore_settings_ignores_an_unparseable_indent_width() {
    let mut storage = FakeStorage::default();
    storage.set_string(INDENT_WIDTH_KEY, "not-a-number".to_string());
    let mut editor_font = EditorFont::default();
    let mut font_size = DEFAULT_FONT_SIZE;
    let mut dark_mode = DEFAULT_DARK_MODE;
    let mut indent_settings = IndentSettings::default();
    let mut view_settings = ViewSettings::default();
    let mut side_panel_width = DEFAULT_SIDE_PANEL_WIDTH;
    let mut side_panel_visible = true;
    let mut ui_scale = 1.0;
    let mut bottom_dock = BottomDock::default();
    let mut source_control_visible = false;

    let mut auto_save_settings = AutoSaveSettings::default();
    let mut lsp_settings = LspSettings::default();
    let mut save_options = fg_core::SaveOptions::default();
    restore_settings(
        &storage,
        &mut editor_font,
        &mut font_size,
        &mut dark_mode,
        &mut indent_settings,
        &mut view_settings,
        &mut side_panel_width,
        &mut side_panel_visible,
        &mut ui_scale,
        &mut bottom_dock,
        &mut source_control_visible,
        &mut UserTemplates::default(),
        &mut ExternalToolPaths::default(),
        &fg_extension::Registry::new(),
        &mut auto_save_settings,
        &mut save_options,
        &mut lsp_settings,
        &mut RuntimeInventories::default(),
    );

    assert_eq!(indent_settings.width, IndentSettings::default().width);
}

#[test]
fn restore_settings_ignores_an_unparseable_auto_save_idle_seconds() {
    let mut storage = FakeStorage::default();
    storage.set_string(AUTO_SAVE_IDLE_SECONDS_KEY, "not-a-number".to_string());
    let mut editor_font = EditorFont::default();
    let mut font_size = DEFAULT_FONT_SIZE;
    let mut dark_mode = DEFAULT_DARK_MODE;
    let mut indent_settings = IndentSettings::default();
    let mut view_settings = ViewSettings::default();
    let mut side_panel_width = DEFAULT_SIDE_PANEL_WIDTH;
    let mut side_panel_visible = true;
    let mut ui_scale = 1.0;
    let mut bottom_dock = BottomDock::default();
    let mut source_control_visible = false;
    let mut auto_save_settings = AutoSaveSettings::default();

    let mut lsp_settings = LspSettings::default();
    let mut save_options = fg_core::SaveOptions::default();
    restore_settings(
        &storage,
        &mut editor_font,
        &mut font_size,
        &mut dark_mode,
        &mut indent_settings,
        &mut view_settings,
        &mut side_panel_width,
        &mut side_panel_visible,
        &mut ui_scale,
        &mut bottom_dock,
        &mut source_control_visible,
        &mut UserTemplates::default(),
        &mut ExternalToolPaths::default(),
        &fg_extension::Registry::new(),
        &mut auto_save_settings,
        &mut save_options,
        &mut lsp_settings,
        &mut RuntimeInventories::default(),
    );

    assert_eq!(
        auto_save_settings.idle_seconds,
        AutoSaveSettings::default().idle_seconds
    );
}

#[test]
fn restore_settings_falls_back_to_on_focus_loss_for_an_unrecognized_mode() {
    let mut storage = FakeStorage::default();
    storage.set_string(AUTO_SAVE_MODE_KEY, "not-a-real-mode".to_string());
    let mut editor_font = EditorFont::default();
    let mut font_size = DEFAULT_FONT_SIZE;
    let mut dark_mode = DEFAULT_DARK_MODE;
    let mut indent_settings = IndentSettings::default();
    let mut view_settings = ViewSettings::default();
    let mut side_panel_width = DEFAULT_SIDE_PANEL_WIDTH;
    let mut side_panel_visible = true;
    let mut ui_scale = 1.0;
    let mut bottom_dock = BottomDock::default();
    let mut source_control_visible = false;
    let mut auto_save_settings = AutoSaveSettings {
        enabled: true,
        mode: AutoSaveMode::AfterIdle,
        idle_seconds: 30,
    };

    let mut lsp_settings = LspSettings::default();
    let mut save_options = fg_core::SaveOptions::default();
    restore_settings(
        &storage,
        &mut editor_font,
        &mut font_size,
        &mut dark_mode,
        &mut indent_settings,
        &mut view_settings,
        &mut side_panel_width,
        &mut side_panel_visible,
        &mut ui_scale,
        &mut bottom_dock,
        &mut source_control_visible,
        &mut UserTemplates::default(),
        &mut ExternalToolPaths::default(),
        &fg_extension::Registry::new(),
        &mut auto_save_settings,
        &mut save_options,
        &mut lsp_settings,
        &mut RuntimeInventories::default(),
    );

    assert_eq!(auto_save_settings.mode, AutoSaveMode::OnFocusLoss);
}
