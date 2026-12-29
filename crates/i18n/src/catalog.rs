//! The string catalogue itself: [`Strings`] and one `const` per language.
//!
//! Grouped into one sub-struct per UI area, so a call site reads as
//! `t().menu.file` / `t().git.commit` rather than as a flat namespace of a
//! few hundred fields. Strings shared by more than one area (a `Close`
//! button, a `Cancel`) live in [`Common`] instead of being repeated per
//! area — the alternative drifts, and a `Cancelar` next to a `Cancelar!` in
//! two dialogs is exactly the kind of thing a catalogue exists to prevent.
//!
//! Product and protocol nouns are deliberately *not* translated: `Java`,
//! `Kotlin`, `Spring`, `Checkstyle`, `PMD`, `commit`, `push`, `blame`,
//! `getter`/`setter`, `JAVA_HOME`. These are what a Brazilian Java developer
//! actually says and searches for; translating them would make the UI
//! harder to use, not easier.

mod en_us;
mod pt_br;

pub use en_us::EN_US;
pub use pt_br::PT_BR;

/// Every user-visible fixed string in the app, for one language.
pub struct Strings {
    pub menu: Menu,
    pub dialogs: Dialogs,
    pub about: About,
    pub side_panel: SidePanel,
    pub tabs: Tabs,
    pub welcome: Welcome,
    pub file_history: FileHistory,
    pub git: Git,
    pub lsp: Lsp,
    pub external_tools: ExternalTools,
    pub run_configs: RunConfigs,
    pub new_project: NewProject,
    pub palettes: Palettes,
    pub editor: Editor,
    pub codegen: Codegen,
    pub install: Install,
    pub status_bar: StatusBar,
    pub errors: Errors,
    pub common: Common,
    pub debug: Debug,
    pub runtimes: Runtimes,
    pub project_settings: ProjectSettings,
    pub dock: Dock,
    pub extensions: Extensions,
    pub keyboard: Keyboard,
    pub closing: Closing,
    pub renaming: Renaming,
}

/// What renaming a type changes (`panels::type_rename`).
pub struct Renaming {
    /// Over the names of the variables that follow.
    pub variables: &'static str,
    /// Over those of the ones that do not, and why.
    pub kept: &'static str,
    pub kept_because: &'static str,
}

/// Extensions > Manage Extensions… (`panels::extensions`).
pub struct Extensions {
    pub heading: &'static str,
    pub intro: &'static str,
    pub restart_required: &'static str,
    pub languages: &'static str,
    pub language_servers: &'static str,
    pub build_tools: &'static str,
    pub analyzers: &'static str,
    pub permissions: &'static str,
    pub search_hint: &'static str,
    /// List badges: where an extension comes from, and its state.
    pub built_in: &'static str,
    pub installed: &'static str,
    pub off: &'static str,
    pub failed: &'static str,
    pub no_matches: &'static str,
    pub no_selection: &'static str,
    /// The details pane's checkbox for the selected extension.
    pub enabled: &'static str,
    pub built_in_source: &'static str,
    pub folder: &'static str,
    /// Shown on an extension installed since this launch.
    pub pending_install: &'static str,
    pub install_from_folder: &'static str,
    pub open_folder: &'static str,
    pub uninstall: &'static str,
    /// The body of the uninstall confirmation; its heading names the extension.
    pub uninstall_body: &'static str,
    pub restart_now: &'static str,
    /// The address of an index of extensions, and what it offers.
    pub index: &'static str,
    pub index_hint: &'static str,
    pub load_index: &'static str,
    pub available: &'static str,
    pub update: &'static str,
    pub install: &'static str,
    pub trust_index: &'static str,
}

/// The question before a window is closed that something still runs in.
pub struct Closing {
    pub title: &'static str,
    pub still_running: &'static str,
    pub stop_and_close: &'static str,
}

/// The bottom dock's own tab strip (`panels::bottom_dock`). Deliberately
/// shorter than the `View` menu's own wording for the same panels
/// (`menu.terminal_panel`/`menu.build_output`/`menu.profiler_panel`): a tab
/// sits in a strip a few dozen pixels tall and competes for width with its
/// siblings, where a menu row has a whole line to itself.
pub struct Dock {
    pub terminal: &'static str,
    pub build: &'static str,
    pub profiler: &'static str,
    /// Find in files (Ctrl+Shift+F): the tab and its field.
    pub search: &'static str,
    pub search_hint: &'static str,
    pub searching: &'static str,
    pub search_no_results: &'static str,
    pub search_one_result: &'static str,
    pub search_no_project: &'static str,
    /// Replace in files: the chevron that shows the replace row, the
    /// field, why Replace All is off, and the confirmation's warning.
    pub search_toggle_replace: &'static str,
    pub search_replace_hint: &'static str,
    pub search_replace_capped: &'static str,
    pub search_replace_note: &'static str,
    /// A result row's button: replace that match, or every match in that
    /// file.
    pub search_replace_match: &'static str,
    pub search_replace_file: &'static str,
    /// The `…` toggle that shows the files to include and exclude.
    pub search_toggle_filters: &'static str,
    pub search_include_hint: &'static str,
    pub search_exclude_hint: &'static str,
    /// The Problems tab (Ctrl+Shift+M), also its View menu item, and its
    /// filters.
    pub problems: &'static str,
    pub problems_errors: &'static str,
    pub problems_warnings: &'static str,
    pub problems_none: &'static str,
    /// The Build tab before anything ran.
    pub build_empty: &'static str,
    /// In the Build tab, behind the output.
    pub coverage_failed: &'static str,
    /// The strip's right-edge button, which closes the dock entirely
    /// (whichever tab is showing) rather than switching tabs.
    pub hide: &'static str,
}

/// The menu bar: `File`, `Edit`, `View`, `Run`, `Tools`, `Settings`,
/// `Extensions`, `Help`, plus the buttons pinned to its right edge.
pub struct Menu {
    pub file: &'static str,
    pub new_file: &'static str,
    pub open_folder: &'static str,
    pub new_project: &'static str,
    pub close_tab: &'static str,
    pub reopen_closed_tab: &'static str,
    pub exit: &'static str,
    pub edit: &'static str,

    pub settings: &'static str,
    pub theme: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub font: &'static str,
    pub indentation: &'static str,
    pub indent_spaces: &'static str,
    pub indent_tabs: &'static str,
    pub indent_width: &'static str,
    pub indent_detect: &'static str,
    pub auto_save: &'static str,
    pub auto_save_enabled: &'static str,
    pub auto_save_on_focus_loss: &'static str,
    pub auto_save_after_idle: &'static str,
    pub auto_save_idle_seconds: &'static str,
    pub trim_trailing_whitespace: &'static str,
    pub trim_trailing_whitespace_hint: &'static str,
    pub insert_final_newline: &'static str,
    pub insert_final_newline_hint: &'static str,
    pub format_on_save: &'static str,
    pub format_on_save_hint: &'static str,
    pub show_linter_problems: &'static str,
    pub show_linter_problems_hint: &'static str,
    /// Offered with a linter's fix for one problem, where there are more.
    pub fix_all_linter_problems: &'static str,
    /// Why such a fix was not applied.
    pub fix_no_longer_fits: &'static str,
    /// In the quick fixes, while a library is searched for.
    pub searching_library: &'static str,
    pub language: &'static str,
    /// Settings > Accessibility… — the low-vision settings dialog
    /// (`panels::menu_bar::show_accessibility_settings`).
    pub accessibility: &'static str,
    pub keyboard_shortcuts: &'static str,
    pub language_servers: &'static str,
    pub external_tools: &'static str,

    pub tools: &'static str,
    pub read_only: &'static str,
    pub generate_getters: &'static str,
    pub generate_setters: &'static str,
    pub generate_constructor: &'static str,
    pub generate_to_string: &'static str,
    pub generate_equals_and_hash_code: &'static str,
    pub override_method: &'static str,
    pub generate_doc_comment: &'static str,
    pub convert_to_uppercase: &'static str,
    pub convert_to_lowercase: &'static str,
    pub convert_to_title_case: &'static str,
    /// Edit > Find… / Replace…: the find bar, with or without its
    /// replace row.
    pub find: &'static str,
    pub replace: &'static str,
    pub find_in_files: &'static str,
    pub format_document: &'static str,
    pub format_selection: &'static str,
    pub sort_lines: &'static str,
    pub unique_lines: &'static str,

    pub run: &'static str,
    pub edit_configurations: &'static str,
    pub project_settings: &'static str,
    pub build: &'static str,
    pub run_project: &'static str,
    pub run_tests: &'static str,
    pub run_with_coverage: &'static str,
    pub docker_build_and_run: &'static str,
    pub docker_compose_up: &'static str,
    pub debug_project: &'static str,
    /// A submenu: the kinds of exceptions the debugger pauses on.
    pub pause_on_exceptions: &'static str,
    /// In it: opens the dialog that chooses the classes, while there are none.
    pub exception_classes: &'static str,
    pub profile: &'static str,

    pub view: &'static str,
    pub zen_mode: &'static str,
    pub side_panel: &'static str,
    pub bottom_panel: &'static str,
    pub terminal_panel: &'static str,
    pub source_control: &'static str,
    pub build_output: &'static str,
    pub profiler_panel: &'static str,
    pub word_wrap: &'static str,
    pub render_whitespace: &'static str,
    pub indentation_guides: &'static str,
    pub sticky_scroll: &'static str,
    pub sticky_scroll_hint: &'static str,
    pub minimap: &'static str,
    pub minimap_hint: &'static str,
    pub color_punctuation: &'static str,
    pub color_punctuation_hint: &'static str,
    pub blinking_cursor: &'static str,
    pub editor_outline: &'static str,
    pub editor_outline_hint: &'static str,
    pub inline_blame: &'static str,
    pub inline_blame_hint: &'static str,
    pub fold_all: &'static str,
    pub expand_all: &'static str,

    pub extensions: &'static str,
    pub manage_extensions: &'static str,

    pub help: &'static str,
    pub live_templates: &'static str,
    pub about: &'static str,

    pub collapse_side_panel: &'static str,
    pub expand_side_panel: &'static str,
}

/// Settings > Font… and Settings > Live Templates….
pub struct Dialogs {
    pub font_heading: &'static str,
    pub font_size: &'static str,
    /// The two places a font is chosen for: code, and the dock with the
    /// terminal and the build's output.
    pub font_of_editor: &'static str,
    pub font_of_bottom_panel: &'static str,

    /// Settings > Accessibility…: a whole-interface zoom, distinct from
    /// `font_size`, which only scales code in the editor — menus, the
    /// project tree, tab labels and the status bar all stay put at their
    /// own size otherwise, which is exactly the problem for a low-vision
    /// user.
    pub accessibility_heading: &'static str,
    pub ui_scale: &'static str,
    pub ui_scale_hint: &'static str,
    pub ui_scale_reset: &'static str,

    pub live_templates_heading: &'static str,
    pub live_templates_intro: &'static str,
    pub live_templates_custom_intro: &'static str,
    pub live_templates_global: &'static str,
    pub live_templates_global_hint: &'static str,
    pub live_templates_yours: &'static str,
    pub live_templates_trigger_hint: &'static str,
    pub live_templates_expansion_hint: &'static str,
    /// Above the editor, once a project not seen before would run something by itself.
    pub trust_question: &'static str,
    pub trust_project: &'static str,
    pub not_now: &'static str,
    /// Above the question about what the trash did not take.
    pub delete_for_good: &'static str,
}

/// Help > About. The product name itself ("FoxGarden") is not a translated
/// string, so it isn't here.
pub struct About {
    pub author: &'static str,
    pub shortcuts_heading: &'static str,
    /// The shortcut reference lines, in display order. A fixed-size array
    /// rather than a slice so a language that forgets a line fails to
    /// compile instead of silently showing a shorter list.
    pub shortcuts: [&'static str; 7],
}

/// The project tree and its toolbar.
pub struct SidePanel {
    pub open_folder_hint: &'static str,
    pub new_file_hint: &'static str,
    pub open_terminal_hint: &'static str,
    /// In the menu of a row of the tree.
    pub new_folder: &'static str,
    pub open_in_terminal: &'static str,
    pub show_in_file_manager: &'static str,
    /// The toolbar's target button: expands the tree down to the open
    /// file, selects it and scrolls it into view.
    pub select_opened_file_hint: &'static str,
    pub create: &'static str,
    pub no_folder_open: &'static str,
    pub use_as_server_root: &'static str,
    pub reset_server_root: &'static str,
    pub use_as_root_of_one: &'static str,
    pub add_as_root_of_one: &'static str,
    pub server_root_hint: &'static str,
}

/// The tab bar and its close-with-unsaved-changes prompt.
/// The empty-state screen shown when no file is open.
pub struct Welcome {
    pub tagline: &'static str,
    pub recent_projects: &'static str,
    pub hint_go_to_file: &'static str,
    pub hint_recent_files: &'static str,
    pub hint_command_palette: &'static str,
    pub hint_terminal: &'static str,
}

pub struct Tabs {
    pub no_file_open: &'static str,
    pub allow_editing: &'static str,
    pub discard: &'static str,
    pub close: &'static str,
    pub close_others: &'static str,
    pub close_to_the_right: &'static str,
    pub copy_path: &'static str,
    pub reveal_in_tree: &'static str,
    /// Runs the file as a program, in the Run menu and the palette too.
    pub run_file: &'static str,
    pub debug_file: &'static str,
    pub run_file_tests: &'static str,
    pub debug_file_tests: &'static str,
    /// Second line of a run marker's tooltip, where its right-click menu also
    /// debugs.
    pub right_click_to_debug: &'static str,
    /// Overflow indicator on the tab bar: how many tabs are scrolled out of
    /// view, e.g. "4 mais".
    pub more_tabs: &'static str,
    pub more_tabs_hint: &'static str,
    pub save_all: &'static str,
    /// Shown in a split editor pane that has no tab active in it.
    pub empty_pane: &'static str,
    /// View-menu items for the split editor (`PLAN.md` Track 11).
    pub split_editor: &'static str,
    pub move_to_window: &'static str,
    pub move_to_main_window: &'static str,
    pub unsplit_editor: &'static str,
}

/// The tab context menu's "File History…" window (`PLAN.md` Track 4 Phase
/// 2): every `.foxgarden/history/` snapshot for one file, diffed against
/// its own currently open (possibly unsaved) buffer.
pub struct FileHistory {
    pub menu_item: &'static str,
    pub heading_prefix: &'static str,
    pub loading: &'static str,
    pub empty: &'static str,
    pub revert: &'static str,
    pub side_by_side: &'static str,
    pub inline: &'static str,
}

/// The Source Control panel. `commit`, `push`, `stage` and `hunk` stay in
/// English: they're git's own vocabulary, which is what the CLI, the docs
/// and every Brazilian developer's conversation already use.
pub struct Git {
    pub heading: &'static str,
    pub refresh: &'static str,
    pub push: &'static str,
    pub commit: &'static str,
    pub commit_message_hint: &'static str,
    pub loading: &'static str,
    pub loading_hunks: &'static str,
    pub no_changes: &'static str,
    pub hunks: &'static str,
    /// Full Diff window: brings its own file's hunks back after another
    /// row was expanded in the panel.
    pub show_hunks: &'static str,
    pub diff: &'static str,
    pub stage_hunk: &'static str,
    pub unstage_hunk: &'static str,
    pub side_by_side: &'static str,
    pub inline: &'static str,
}

/// Settings > Language Servers….
pub struct Lsp {
    pub heading: &'static str,
    pub up_to_date: &'static str,
    pub use_servers: &'static str,
    pub intro: &'static str,
    pub binary: &'static str,
    /// Placeholder in the empty binary-path field — points at what to do
    /// when nothing is configured yet.
    pub binary_hint: &'static str,
    /// Opens the fields for what is found by itself.
    pub advanced: &'static str,
    /// The state of a server that was not installed here.
    pub on_this_computer: &'static str,
    /// The body of the uninstall confirmation; its heading names the server.
    pub uninstall_body: &'static str,
    /// Beside a server whose installed copy is being deleted.
    pub removing: &'static str,
    pub memory_limit: &'static str,
    pub no_memory_limit: &'static str,
    pub memory_limit_hint: &'static str,
    pub cores: &'static str,
    pub all_cores: &'static str,
    pub cores_hint: &'static str,
    /// Hover on the runtime home label — why it exists and what blank means.
    pub detect: &'static str,
    pub detect_hint: &'static str,
    pub project_release: &'static str,
    /// Hover on the "Project release" label — where the release is read from.
    pub project_release_hover: &'static str,
    pub project_release_undeclared: &'static str,
}

/// A runtime kind's inventory dialog (`panels::runtimes`) — the machine-wide
/// list of installs a project can target. Its heading, description and the
/// install's name come from the extension that contributes the kind.
pub struct Runtimes {
    pub none_registered: &'static str,
    pub auto_detect: &'static str,
}

/// Settings > Project Settings…, one field per setting an extension declares.
pub struct ProjectSettings {
    pub heading: &'static str,
    /// A project whose build tool has no settings of its own.
    pub none: &'static str,
    /// What an unset choice shows: the build file's own answer stands.
    pub from_build_file: &'static str,
    /// Beside a runtime whose folder is not on this machine.
    pub runtime_missing: &'static str,
    /// Beside a path that is not on this machine.
    pub path_missing: &'static str,
    /// The menu of the paths found for a setting.
    pub found: &'static str,
}

/// Settings > External Tools…, one section per contributed analyzer.
pub struct ExternalTools {
    pub heading: &'static str,
    pub intro: &'static str,
}

/// Run > Edit Configurations….
pub struct RunConfigs {
    pub heading: &'static str,
    pub new: &'static str,
    /// What "New" makes: a configuration of a program, of tests or of a build
    /// tool's task. `tests` and `task` are their fields' labels as well.
    pub program: &'static str,
    pub tests: &'static str,
    pub task: &'static str,
    pub task_hint: &'static str,
    /// Nothing named: every test, also as a new configuration's name.
    pub all_tests: &'static str,
    /// Lists the tests of the open files, or the project's tasks.
    pub choose_tests: &'static str,
    pub no_tests_open: &'static str,
    pub duplicate: &'static str,
    pub name: &'static str,
    /// Placeholder examples shown in each empty field — a hint at the
    /// expected format, never a value that gets submitted.
    pub name_hint: &'static str,
    pub main_class: &'static str,
    pub main_class_hint: &'static str,
    pub vm_args: &'static str,
    pub vm_args_hint: &'static str,
    pub program_args: &'static str,
    pub program_args_hint: &'static str,
    pub working_dir: &'static str,
    pub working_dir_hint: &'static str,
    pub browse: &'static str,
    pub env_vars: &'static str,
    pub env_key_hint: &'static str,
    pub env_value_hint: &'static str,
    pub add: &'static str,
    pub empty_hint: &'static str,
    /// One with neither a name nor a main class.
    pub unnamed: &'static str,
}

/// File > New Project… — `PLAN.md` Track 29 Phase 3. `create`/`cancel`'s
/// generic sibling lives in [`Common`] (`t().common.cancel`) since Cancel
/// is worded identically everywhere in this app; `create` isn't, since no
/// other dialog has a matching terminal action to share the word with.
pub struct NewProject {
    pub heading: &'static str,
    pub description: &'static str,
    pub group_id: &'static str,
    /// Placeholder shown in the empty Group ID field — an example Maven
    /// coordinate, not a default that gets submitted.
    pub group_id_hint: &'static str,
    pub artifact_id: &'static str,
    /// The same field, for a build tool that knows no group.
    pub name: &'static str,
    pub artifact_id_hint: &'static str,
    pub location: &'static str,
    pub location_hint: &'static str,
    pub browse: &'static str,
    pub runtime_version: &'static str,
    pub build_tool: &'static str,
    pub language: &'static str,
    /// The label of the starting-point picker, shown when the build tool and
    /// language have more than one.
    pub template: &'static str,
    /// What an extension's unnamed (ordinary) template is called there.
    pub standard_template: &'static str,
    /// Create was asked for a build tool/language pair no registered
    /// extension generates.
    pub no_scaffold_for_target: &'static str,
    pub create: &'static str,
}

/// The `Ctrl+P`/`Ctrl+E`/`Ctrl+Shift+E` popups and the terminal panel's
/// tab strip.
pub struct Palettes {
    /// The command palette's own prompt, and the name of the one command
    /// that has no menu item to borrow wording from.
    pub run_a_command: &'static str,
    pub next_diagnostic: &'static str,
    pub go_to_counterpart: &'static str,
    pub run_source_set_tests: &'static str,
    pub no_source_set_tests: &'static str,
    pub no_counterpart: &'static str,
    pub go_to_file: &'static str,
    pub go_to_recent_file: &'static str,
    pub go_to_line: &'static str,
    pub go_to_line_hint: &'static str,
    pub next_tab: &'static str,
    pub previous_tab: &'static str,
    pub http_routes: &'static str,
    /// What a project's framework puts together, and its parts.
    pub component_map: &'static str,
    pub no_components: &'static str,
    pub component_from_elsewhere: &'static str,
    pub open_source: &'static str,
    pub new_terminal: &'static str,
    pub scanning_project: &'static str,
    pub no_terminal_session: &'static str,
}

/// Settings > Keyboard Shortcuts…, and the names of the commands that no menu
/// has.
pub struct Keyboard {
    pub heading: &'static str,
    pub help: &'static str,
    pub filter_hint: &'static str,
    pub press_keys: &'static str,
    pub add: &'static str,
    pub change: &'static str,
    pub remove: &'static str,
    pub reset: &'static str,
    pub reset_all: &'static str,
    /// Why a key pressed for a command does not do.
    pub needs_ctrl_or_alt: &'static str,
    pub taken: &'static str,
    pub command_palette: &'static str,
    pub move_lines_up: &'static str,
    pub move_lines_down: &'static str,
    pub duplicate_line_up: &'static str,
    pub duplicate_line_down: &'static str,
    pub join_lines: &'static str,
    pub delete_lines: &'static str,
    pub insert_line_below: &'static str,
    pub insert_line_above: &'static str,
    pub indent_lines: &'static str,
    pub outdent_lines: &'static str,
    pub select_line: &'static str,
    pub focus_left_pane: &'static str,
    pub focus_right_pane: &'static str,
    /// The first tab, the second and so on.
    pub go_to_tab: [&'static str; 9],
    pub generate_accessors: &'static str,
    pub select_next_occurrence: &'static str,
    pub select_next_occurrence_matching_case: &'static str,
    pub expand_selection: &'static str,
    pub shrink_selection: &'static str,
    pub complete: &'static str,
    pub parameter_info: &'static str,
    pub quick_fix: &'static str,
    pub go_to_definition: &'static str,
    pub peek_definition: &'static str,
    pub find_references: &'static str,
    pub rename_symbol: &'static str,
    pub previous_diagnostic: &'static str,
    pub toggle_breakpoint: &'static str,
}

/// The editor's right-click context menu.
pub struct Editor {
    pub undo: &'static str,
    pub redo: &'static str,
    pub select_all: &'static str,
    pub toggle_line_comment: &'static str,
    /// Why Format Selection changed nothing.
    pub only_the_whole_file_formats: &'static str,
    pub duplicate_line: &'static str,
    /// The find bar (Ctrl+F, `widgets::editor::find`): the query field's
    /// placeholder, the option and button tooltips, and the counts shown
    /// when nothing or one thing matches.
    pub find_hint: &'static str,
    pub find_match_case: &'static str,
    pub find_whole_word: &'static str,
    pub find_previous: &'static str,
    pub find_next: &'static str,
    pub find_close: &'static str,
    pub find_no_results: &'static str,
    pub find_one_result: &'static str,
    /// The find bar's regex option, and what it shows when the query does
    /// not compile.
    pub find_regex: &'static str,
    pub find_invalid_regex: &'static str,
    /// The replace row (Ctrl+H): the toggle that shows it, its field's
    /// placeholder and its two buttons.
    pub find_toggle_replace: &'static str,
    pub find_replace_hint: &'static str,
    pub find_replace: &'static str,
    pub find_replace_all: &'static str,
}

/// The Generate/Override pickers the Tools menu opens over the editor.
pub struct Codegen {
    pub generate_for: &'static str,
    pub generate_accessors_for: &'static str,
    /// The titles of the pickers: of fields, and of methods to override.
    pub fields_heading: &'static str,
    pub override_heading: &'static str,
    pub generate: &'static str,
    /// Marks a field the setter half of an accessor request skips.
    pub read_only: &'static str,
}

/// The install/update row shared by Settings > Language Servers… and
/// Settings > External Tools….
pub struct Install {
    pub install: &'static str,
    pub reinstall: &'static str,
    pub installing: &'static str,
    pub checking: &'static str,
    pub check_for_updates: &'static str,
}

/// The bottom status bar's own fixed labels — the jobs it reports that
/// name nothing at runtime. The ones that name a language server or a tool
/// (`Iniciando JDTLS…`) interpolate that name, so they live in
/// [`crate::msg`] instead.
pub struct StatusBar {
    /// The language indicator's text for a file with no recognized
    /// language — it still opens and edits, it just has no highlighting.
    pub plain_text: &'static str,
    /// Hover text over the error/warning counts.
    pub diagnostics_hint: &'static str,
    /// Hover text over a file's source set: the language server reads every
    /// source set as one module, so its answers there are partial.
    pub source_set_hint: &'static str,
    /// Shown when nothing at all is running, so the bar keeps its height
    /// (and its meaning: "the app is not busy", not "the bar is broken").
    pub ready: &'static str,
    /// A build, a run or tests, while nothing else is told.
    pub run_failed: &'static str,
    pub run_failed_hint: &'static str,
    pub detecting_runtime: &'static str,
    pub scanning_classpath: &'static str,
    pub running_git: &'static str,
}

/// Error messages that interpolate nothing, so they can stay `&'static
/// str`. The ones that carry a path or an underlying error live in
/// [`crate::msg`] instead.
pub struct Errors {
    pub select_text_first: &'static str,
    pub accessors_unsupported: &'static str,
    pub no_doc_target: &'static str,
    pub no_class_fields: &'static str,
    pub every_field_is_final: &'static str,
    pub accessors_no_tree: &'static str,
    pub generate_unsupported: &'static str,
    pub generate_no_tree: &'static str,
    pub override_unsupported: &'static str,
    pub override_needs_class: &'static str,
    pub override_no_tree: &'static str,
    pub no_compiled_classes: &'static str,
    /// Profile was asked for but no extension contributes a profiler.
    pub no_profiler: &'static str,
    /// The run gutter's ▶ clicked with no project open at all — there's no
    /// root to resolve a classpath against, so nothing to run.
    pub no_project_open: &'static str,
    pub no_run_config: &'static str,
    /// Run File, on one that is not a program.
    pub file_does_not_run: &'static str,
    /// Debug, with the run configuration of a build tool's task chosen.
    pub task_cannot_be_debugged: &'static str,
    pub no_dockerfile_detected: &'static str,
    pub no_compose_file_detected: &'static str,
    pub rename_empty_name: &'static str,
    pub rename_no_parent: &'static str,
    /// Rename symbol, where the server knows of no symbol.
    pub rename_nothing: &'static str,
    /// The text a rename was asked for is no longer the one in the tabs.
    pub rename_text_changed: &'static str,
    pub rename_no_server: &'static str,
    /// A server's edit that does more than change text.
    pub edit_moves_files: &'static str,
}

/// Strings used by more than one area — button verbs, mostly.
pub struct Common {
    pub restore: &'static str,
    /// Clears every toast at once.
    pub dismiss_all: &'static str,
    pub ok: &'static str,
    pub close: &'static str,
    /// On the button at the top right of a dialog.
    pub close_dialog: &'static str,
    pub cancel: &'static str,
    pub save: &'static str,
    pub delete: &'static str,
    pub copy: &'static str,
    pub cut: &'static str,
    pub paste: &'static str,
    pub rename: &'static str,
    pub new_file: &'static str,
    pub remove: &'static str,
    pub add: &'static str,
    pub dismiss: &'static str,
    pub reload: &'static str,
    pub keep_mine: &'static str,
    pub not_installed: &'static str,
    pub no_matches: &'static str,
    /// The Run menu shows this in place of `menu.build` while a build is in
    /// flight, and the status bar reports the same build with the same
    /// words — same "one string, so the two can't drift apart" shape as
    /// `msg::running_analyzer`.
    pub running_build: &'static str,
    pub running_run: &'static str,
    pub running_tests: &'static str,
    pub running_coverage: &'static str,
    /// The Run menu shows this in place of `menu.docker_build_and_run`
    /// while `docker build`/`docker run` is in flight (`PLAN.md` Track 14
    /// Phase 1).
    pub running_docker_build: &'static str,
    /// Same as `running_docker_build`, for `menu.docker_compose_up` while
    /// `docker compose up --build` is in flight.
    pub running_docker_compose: &'static str,
    /// The Run menu shows this in place of `menu.debug_project` once a
    /// debug session is starting or attached (`PLAN.md` Track 23 Phase 1),
    /// same "one string, so the button and any status line can't drift
    /// apart" shape every other `running_*` entry here already follows.
    pub running_debug: &'static str,
    /// The Run menu shows this in place of `menu.profile` while an
    /// async-profiler capture is sampling the launched run (`PLAN.md` Track
    /// 26 Phase 1).
    pub profiling: &'static str,
    /// The profiler panel's own title and states (`PLAN.md` Track 26 Phase 2).
    pub profiler_title: &'static str,
    pub profiler_no_profile: &'static str,
    pub profiler_reset_zoom: &'static str,
    pub profiler_hint: &'static str,
    /// Stops a currently-running Run (`PLAN.md` Track 22 Phase 2) — a
    /// generic enough verb to belong here rather than under `Menu`/
    /// `RunConfigs`, matching this struct's own "shared by more than one
    /// area" purpose. Now also `PLAN.md` Track 23's own Stop-a-debug-
    /// session control, per this field's own prior doc comment predicting
    /// exactly that reuse.
    pub stop: &'static str,
    pub run_again: &'static str,
    /// Debug toolbar buttons (`PLAN.md` Track 23 Phase 2) — only enabled
    /// while a debug session is actually paused at a breakpoint.
    pub debug_continue: &'static str,
    pub debug_step_over: &'static str,
    pub debug_step_into: &'static str,
    pub debug_step_out: &'static str,
}

/// The debugger's variables/call-stack panel (`debug_panel`), shown only
/// while a session is live.
pub struct Debug {
    /// The heading over the exception the program is paused at.
    pub exception: &'static str,
    /// The dialog that chooses the classes to pause on: what it does, the hint
    /// inside its field, and what it says of a name it does not know.
    pub exception_classes_help: &'static str,
    pub exception_class_hint: &'static str,
    pub unknown_exception_class: &'static str,
    /// Shown while a session is running but not stopped at a breakpoint.
    pub not_paused: &'static str,
    pub call_stack: &'static str,
    pub variables: &'static str,
    /// Placeholder while the adapter's variable scopes haven't arrived yet.
    pub loading: &'static str,
    /// A scope that resolved to no variables.
    pub none: &'static str,
    /// The field for expressions and those watched: a heading and the hint
    /// inside the field.
    pub expressions: &'static str,
    pub evaluate_hint: &'static str,
    /// Shows the value of the expression just evaluated at every pause.
    pub add_watch: &'static str,
    pub remove_watch: &'static str,
    pub edit_watch: &'static str,
    /// In place of the value of a watch that takes too long: while it runs, and
    /// afterwards, when only the button beside it evaluates it.
    pub slow_watch_running: &'static str,
    pub slow_watch_skipped: &'static str,
    pub evaluate_watch: &'static str,
    /// Under the first elements of a long array: loads the next ones.
    pub show_more: &'static str,
    /// The breakpoint gutter's right-click menu.
    pub add_breakpoint: &'static str,
    pub remove_breakpoint: &'static str,
    pub add_conditional_breakpoint: &'static str,
    pub add_log_point: &'static str,
    pub edit_breakpoint: &'static str,
    /// The breakpoint dialog: what kinds there are, and the hint inside the
    /// field of each.
    pub condition: &'static str,
    pub hit_count: &'static str,
    pub log_message: &'static str,
    pub condition_hint: &'static str,
    pub hit_count_hint: &'static str,
    pub log_message_hint: &'static str,
    /// The language server that has the debugger is not installed.
    pub needs_server: &'static str,
    /// It is, but servers are turned off.
    pub server_is_off: &'static str,
    /// It did not start, or ended.
    pub server_failed: &'static str,
    /// Why an expression has no value where the debugger does not know the
    /// language.
    pub only_variables: &'static str,
}
