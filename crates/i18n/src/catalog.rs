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
    /// The strip's right-edge button, which closes the dock entirely
    /// (whichever tab is showing) rather than switching tabs.
    pub hide: &'static str,
}

/// The menu bar: `File`, `Settings`, `Tools`, `Run`, `View`, `Help`, plus
/// the side-panel toggle pinned to its right edge.
pub struct Menu {
    pub file: &'static str,
    pub new_file: &'static str,
    pub open_folder: &'static str,
    pub new_project: &'static str,
    pub close_tab: &'static str,
    pub reopen_closed_tab: &'static str,
    pub exit: &'static str,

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
    pub language: &'static str,
    /// Settings > Accessibility… — the low-vision settings dialog
    /// (`panels::menu_bar::show_accessibility_settings`).
    pub accessibility: &'static str,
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
    /// Tools > Find… / Replace…: the find bar, with or without its
    /// replace row.
    pub find: &'static str,
    pub replace: &'static str,
    pub find_in_files: &'static str,
    pub format_document: &'static str,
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
    pub terminal_panel: &'static str,
    pub source_control: &'static str,
    pub build_output: &'static str,
    pub profiler_panel: &'static str,
    pub word_wrap: &'static str,
    pub render_whitespace: &'static str,
    pub indentation_guides: &'static str,
    pub sticky_scroll: &'static str,
    pub sticky_scroll_hint: &'static str,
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

/// Settings > Font… and Help > Live Templates….
pub struct Dialogs {
    pub font_heading: &'static str,
    pub font_size: &'static str,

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
}

/// Help > About. The product name itself ("FoxGarden") is not a translated
/// string, so it isn't here.
pub struct About {
    pub author: &'static str,
    pub shortcuts_heading: &'static str,
    /// The shortcut reference lines, in display order. A fixed-size array
    /// rather than a slice so a language that forgets a line fails to
    /// compile instead of silently showing a shorter list.
    pub shortcuts: [&'static str; 27],
}

/// The project tree and its toolbar.
pub struct SidePanel {
    pub open_folder_hint: &'static str,
    pub new_file_hint: &'static str,
    pub open_terminal_hint: &'static str,
    /// The toolbar's target button: expands the tree down to the open
    /// file, selects it and scrolls it into view.
    pub select_opened_file_hint: &'static str,
    pub create: &'static str,
    pub no_folder_open: &'static str,
    pub use_as_server_root: &'static str,
    pub reset_server_root: &'static str,
    pub use_as_root_of_one: &'static str,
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
    pub binary: &'static str,
    /// Placeholder in the empty binary-path field — points at what to do
    /// when nothing is configured yet.
    pub binary_hint: &'static str,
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
    /// Lists the tests of the open files.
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
    pub http_routes: &'static str,
    pub new_terminal: &'static str,
    pub scanning_project: &'static str,
    pub no_terminal_session: &'static str,
}

/// The editor's right-click context menu.
pub struct Editor {
    pub undo: &'static str,
    pub redo: &'static str,
    pub select_all: &'static str,
    pub toggle_line_comment: &'static str,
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
    pub override_for: &'static str,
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
    /// Debug, with the run configuration of a build tool's task chosen.
    pub task_cannot_be_debugged: &'static str,
    pub no_dockerfile_detected: &'static str,
    pub no_compose_file_detected: &'static str,
    pub rename_empty_name: &'static str,
    pub rename_no_parent: &'static str,
}

/// Strings used by more than one area — button verbs, mostly.
pub struct Common {
    pub restore: &'static str,
    /// Clears every toast at once.
    pub dismiss_all: &'static str,
    pub ok: &'static str,
    pub close: &'static str,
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
    /// The language server that has the debugger does not start.
    pub needs_server: &'static str,
    /// Why an expression has no value where the debugger does not know the
    /// language.
    pub only_variables: &'static str,
}

/// Brazilian Portuguese — the primary language.
pub const PT_BR: Strings = Strings {
    menu: Menu {
        file: "Arquivo",
        new_file: "Novo Arquivo…",
        open_folder: "Abrir Pasta…",
        new_project: "Novo Projeto…",
        close_tab: "Fechar Aba",
        reopen_closed_tab: "Reabrir Aba Fechada",
        exit: "Sair",

        settings: "Configurações",
        theme: "Tema",
        theme_light: "Claro",
        theme_dark: "Escuro",
        font: "Fonte…",
        indentation: "Indentação",
        indent_spaces: "Espaços",
        indent_tabs: "Tabulações",
        indent_width: "Largura",
        indent_detect: "Detectar pelo Arquivo",
        auto_save: "Salvamento Automático",
        auto_save_enabled: "Ativado",
        auto_save_on_focus_loss: "Ao Perder o Foco",
        auto_save_after_idle: "Após Inatividade",
        auto_save_idle_seconds: "Segundos de Inatividade",
        trim_trailing_whitespace: "Remover Espaços ao Salvar",
        trim_trailing_whitespace_hint: "Remove espaços e tabulações no fim de cada linha ao salvar. Desligue para não gerar diferenças em linhas que você não editou.",
        insert_final_newline: "Inserir Quebra de Linha Final ao Salvar",
        insert_final_newline_hint: "Ao salvar, termina o arquivo com uma quebra de linha se ele ainda não terminar com uma.",
        format_on_save: "Formatar ao Salvar",
        format_on_save_hint: "Formata cada arquivo que você salva com o formatador do projeto (Prettier, Ruff, Black) ou, sem um, com o language server. O salvamento automático não formata.",
        show_linter_problems: "Mostrar Problemas do Linter do Projeto",
        show_linter_problems_hint: "Verifica cada arquivo que você abre ou salva com o linter do projeto (ESLint, Ruff) e oferece as correções dele com Alt+Enter. Isso executa programas e a configuração do projeto.",
        fix_all_linter_problems: "Corrigir tudo o que o linter corrige no arquivo",
        fix_no_longer_fits: "o texto mudou desde que foi verificado",
        language: "Idioma",
        accessibility: "Acessibilidade…",
        language_servers: "Servidores de Linguagem…",
        external_tools: "Ferramentas Externas…",

        tools: "Ferramentas",
        read_only: "Somente Leitura",
        generate_getters: "Gerar Getters",
        generate_setters: "Gerar Setters",
        generate_constructor: "Gerar Construtor",
        generate_to_string: "Gerar toString()",
        generate_equals_and_hash_code: "Gerar equals() e hashCode()",
        override_method: "Sobrescrever Método",
        generate_doc_comment: "Gerar Comentário de Documentação",
        convert_to_uppercase: "Converter para MAIÚSCULAS",
        convert_to_lowercase: "Converter para minúsculas",
        convert_to_title_case: "Converter para Iniciais Maiúsculas",
        find: "Localizar…",
        replace: "Substituir…",
        find_in_files: "Localizar nos Arquivos…",
        format_document: "Formatar Documento",
        sort_lines: "Ordenar Linhas",
        unique_lines: "Remover Linhas Duplicadas",

        run: "Executar",
        edit_configurations: "Editar Configurações…",
        project_settings: "Configurações do Projeto…",
        build: "Compilar",
        run_project: "Executar Projeto",
        run_tests: "Executar Testes",
        run_with_coverage: "Executar com Cobertura",
        docker_build_and_run: "Docker: Construir e Executar",
        docker_compose_up: "Docker Compose: Subir",
        debug_project: "Depurar Projeto",
        pause_on_exceptions: "Pausar em Exceções",
        exception_classes: "Só Algumas Classes…",
        profile: "Analisar Processo em Execução",

        view: "Exibir",
        zen_mode: "Modo Zen",
        side_panel: "Painel Lateral",
        terminal_panel: "Painel do Terminal",
        source_control: "Controle de Versão",
        build_output: "Saída da Compilação",
        profiler_panel: "Painel de Perfil",
        word_wrap: "Quebra Automática de Linha",
        render_whitespace: "Exibir Espaços em Branco",
        indentation_guides: "Guias de Indentação",
        sticky_scroll: "Rolagem Fixa",
        sticky_scroll_hint: "Fixa o cabeçalho da classe/método atual durante a rolagem (Java)",
        blinking_cursor: "Cursor Piscante",
        editor_outline: "Contorno do Editor",
        editor_outline_hint: "Borda ao redor do painel de edição ativo, destacada enquanto ele tem o foco",
        inline_blame: "Blame na Linha",
        inline_blame_hint: "Anotação esmaecida de autor/data/resumo na linha atual do cursor",
        fold_all: "Recolher Tudo",
        expand_all: "Expandir Tudo",

        extensions: "Extensões",
        manage_extensions: "Gerenciar Extensões…",

        help: "Ajuda",
        live_templates: "Modelos Dinâmicos…",
        about: "Sobre",

        collapse_side_panel: "Recolher Painel Lateral (Ctrl+B)",
        expand_side_panel: "Expandir Painel Lateral (Ctrl+B)",
    },
    dialogs: Dialogs {
        font_heading: "Fonte",
        font_size: "Tamanho",
        accessibility_heading: "Acessibilidade",
        ui_scale: "Tamanho da interface",
        ui_scale_hint: "Aumenta tudo junto — menus, árvore do projeto, abas, barra de status e o código — \
                        ao contrário de Configurações > Fonte…, que muda só o tamanho do código. \
                        Atalhos: Ctrl+= aumenta, Ctrl+- diminui, Ctrl+0 volta a 100%.",
        ui_scale_reset: "Voltar a 100%",

        live_templates_heading: "Modelos Dinâmicos",
        live_templates_intro: "Digite um gatilho abaixo e pressione Tab sem seleção para expandi-lo.",
        live_templates_custom_intro: "Adicione os seus abaixo — um gatilho seu substitui um embutido de mesmo nome.",
        live_templates_global: "Global",
        live_templates_global_hint: "Expande da mesma forma em qualquer arquivo, Java/Kotlin ou não.",
        live_templates_yours: "Seus Modelos",
        live_templates_trigger_hint: "gatilho",
        live_templates_expansion_hint: "expansão — ${cursor} marca onde o cursor para",
    },
    about: About {
        author: "Por Rômulo Fernandes Evangelista",
        shortcuts_heading: "Atalhos:",
        shortcuts: [
            "Ctrl+S — salvar a aba ativa",
            "Ctrl+Shift+T — reabrir a última aba fechada",
            "Clique do meio numa aba — fechá-la",
            "F11 — alternar o Modo Zen (esconde menu e painel lateral)",
            "Ctrl+B — alternar o painel lateral",
            "Ctrl+J — juntar a linha atual com a seguinte",
            "Ctrl+Shift+Space — parâmetros da chamada no cursor",
            "Ctrl+E — ir para um arquivo recente",
            "Ctrl+Shift+E — buscar rotas HTTP",
            "Ctrl+/ — comentar/descomentar linhas",
            "Ctrl+Shift+I — formatar o documento",
            "Ctrl+Shift+G — gerar getters e setters (Java)",
            "Ctrl+Shift+U/L — converter a seleção para MAIÚSCULAS/minúsculas",
            "Menu Ferramentas — gerar só getters/setters, ou Iniciais Maiúsculas",
            "Digite um gatilho de snippet (ex.: \"sout\") e Tab para expandi-lo",
            "Ajuda > Modelos Dinâmicos… — lista completa de gatilhos",
            "Alt+Up/Down — mover a linha atual para cima/baixo",
            "Alt+Shift+Up/Down — duplicar a linha atual",
            "Home — ir ao primeiro caractere não-branco, depois à coluna 0",
            "Ctrl+N — novo arquivo",
            "Ctrl+F — localizar no arquivo",
            "Ctrl+H — substituir no arquivo",
            "F3/Shift+F3 — próxima/anterior ocorrência",
            "F5/Ctrl+F5/Shift+F5 — depurar (ou continuar)/executar o projeto/parar",
            "Ctrl+Shift+F5 — executar de novo o último programa ou teste",
            "F9, F10/F11/Shift+F11 — breakpoint na linha, passo por cima/para dentro/para fora",
            "Esc — fechar o diálogo atual",
        ],
    },
    side_panel: SidePanel {
        open_folder_hint: "Abrir Pasta",
        new_file_hint: "Novo Arquivo",
        open_terminal_hint: "Abrir Terminal",
        select_opened_file_hint: "Selecionar Arquivo Aberto na Árvore",
        create: "Criar",
        no_folder_open: "Nenhuma pasta aberta",
        use_as_server_root: "Usar como Raiz dos Servidores de Linguagem",
        reset_server_root: "Voltar Servidores de Linguagem à Raiz do Projeto",
        use_as_root_of_one: "Usar como Raiz de Um Servidor de Linguagem",
        server_root_hint: "Servidores de linguagem só veem esta pasta",
    },
    welcome: Welcome {
        tagline: "Uma IDE leve para qualquer linguagem",
        recent_projects: "Projetos recentes",
        hint_go_to_file: "Ctrl+P: ir para arquivo",
        hint_recent_files: "Ctrl+E: arquivos recentes",
        hint_command_palette: "Ctrl+Shift+P: comandos",
        hint_terminal: "Ctrl+`: terminal",
    },
    tabs: Tabs {
        no_file_open: "Nenhum arquivo aberto",
        allow_editing: "Permitir Edição",
        discard: "Descartar",
        close: "Fechar",
        close_others: "Fechar as Outras",
        close_to_the_right: "Fechar as da Direita",
        copy_path: "Copiar Caminho",
        reveal_in_tree: "Mostrar na Árvore",
        run_file_tests: "Executar Testes do Arquivo",
        debug_file_tests: "Depurar Testes do Arquivo",
        right_click_to_debug: "Clique com o botão direito para depurar",
        more_tabs: "mais",
        more_tabs_hint: "Abas fora da vista — role a barra ou use Ctrl+E",
        save_all: "Salvar Todos",
        empty_pane: "Nenhuma aba neste painel — clique em uma aba para abri-la aqui.",
        split_editor: "Dividir Editor",
        unsplit_editor: "Desfazer Divisão",
    },
    file_history: FileHistory {
        menu_item: "Histórico do Arquivo…",
        heading_prefix: "Histórico: ",
        loading: "Carregando…",
        empty: "Nenhum snapshot ainda",
        revert: "Reverter para Esta Versão",
        side_by_side: "Lado a Lado",
        inline: "Em Linha",
    },
    git: Git {
        heading: "Controle de Versão",
        refresh: "Atualizar",
        push: "Push",
        commit: "Commit",
        commit_message_hint: "Mensagem do commit",
        loading: "Carregando…",
        loading_hunks: "Carregando hunks…",
        no_changes: "Nenhuma alteração",
        hunks: "Hunks",
        show_hunks: "Mostrar hunks",
        diff: "Diff",
        stage_hunk: "Stage do Hunk",
        unstage_hunk: "Unstage do Hunk",
        side_by_side: "Lado a Lado",
        inline: "Em Linha",
    },
    lsp: Lsp {
        heading: "Servidores de Linguagem",
        up_to_date: "Atualizado",
        binary: "Binário",
        binary_hint: "caminho do executável, ou use Instalar",
        detect: "Detectar",
        detect_hint: "Procura nesta máquina uma instalação em que o servidor consiga rodar.",
        project_release: "Release do Projeto",
        project_release_hover: "Lido dos arquivos de build do projeto. As fontes são diagnosticadas neste release, usando \
                             o runtime correspondente da lista encontrada nesta máquina.",
        project_release_undeclared: "não declarado — o servidor usa o release do próprio runtime",
    },
    external_tools: ExternalTools {
        heading: "Ferramentas Externas",
    },
    run_configs: RunConfigs {
        heading: "Configurações de Execução",
        new: "+ Nova",
        program: "Programa",
        tests: "Testes",
        task: "Tarefa",
        task_hint: "clean verify, bootRun, run build",
        all_tests: "Todos os testes",
        choose_tests: "Escolher…",
        no_tests_open: "Nenhum arquivo de teste aberto",
        duplicate: "Duplicar",
        name: "Nome",
        name_hint: "Minha Configuração",
        main_class: "Classe Principal",
        main_class_hint: "com.exemplo.Main",
        vm_args: "Argumentos da VM",
        vm_args_hint: "-Xmx512m -ea",
        program_args: "Argumentos do Programa",
        program_args_hint: "--verbose entrada.txt",
        working_dir: "Diretório de Trabalho",
        working_dir_hint: "raiz do projeto",
        browse: "Procurar…",
        env_vars: "Variáveis de Ambiente",
        env_key_hint: "CHAVE",
        env_value_hint: "valor",
        add: "Adicionar",
        empty_hint: "Nenhuma configuração de execução ainda — clique em \"+ Nova\" para adicionar uma.",
        unnamed: "(sem nome)",
    },
    new_project: NewProject {
        heading: "Novo Projeto",
        description: "Cria um novo projeto Java ou Kotlin e o abre.",
        group_id: "Group ID",
        group_id_hint: "com.exemplo",
        artifact_id: "Artifact ID",
        artifact_id_hint: "minha-app",
        location: "Local",
        location_hint: "~/projetos",
        browse: "Procurar…",
        runtime_version: "Versão",
        build_tool: "Ferramenta de Build",
        language: "Linguagem",
        template: "Modelo",
        standard_template: "Padrão",
        no_scaffold_for_target: "nenhuma extensão gera esse tipo de projeto",
        create: "Criar",
    },
    palettes: Palettes {
        run_a_command: "Executar comando",
        next_diagnostic: "Próximo problema",
        go_to_counterpart: "Ir para expect/actual",
        run_source_set_tests: "Executar testes deste source set",
        no_source_set_tests: "Este arquivo não está em um source set com testes",
        no_counterpart: "Nenhum expect/actual correspondente nesta linha",
        go_to_file: "Ir para arquivo",
        go_to_recent_file: "Ir para arquivo recente",
        http_routes: "Rotas HTTP",
        new_terminal: "Novo Terminal",
        scanning_project: "Analisando o projeto…",
        no_terminal_session: "Nenhuma sessão de terminal",
    },
    editor: Editor {
        undo: "Desfazer",
        redo: "Refazer",
        select_all: "Selecionar Tudo",
        toggle_line_comment: "Comentar/Descomentar Linha",
        duplicate_line: "Duplicar Linha",
        find_hint: "Localizar",
        find_match_case: "Diferenciar Maiúsculas e Minúsculas",
        find_whole_word: "Palavra Inteira",
        find_previous: "Ocorrência Anterior (Shift+Enter, Shift+F3)",
        find_next: "Próxima Ocorrência (Enter, F3)",
        find_close: "Fechar (Esc)",
        find_no_results: "Nenhum resultado",
        find_one_result: "1 resultado",
        find_regex: "Usar Expressão Regular",
        find_invalid_regex: "Expressão regular inválida",
        find_toggle_replace: "Alternar Substituição (Ctrl+H)",
        find_replace_hint: "Substituir",
        find_replace: "Substituir (Enter)",
        find_replace_all: "Substituir Tudo",
    },
    codegen: Codegen {
        generate_for: "Gerar para:",
        generate_accessors_for: "Gerar acessores para:",
        override_for: "Sobrescrever:",
        generate: "Gerar",
        read_only: "somente leitura",
    },
    install: Install {
        install: "Instalar",
        reinstall: "Reinstalar",
        installing: "Instalando…",
        checking: "Verificando…",
        check_for_updates: "Verificar Atualizações",
    },
    status_bar: StatusBar {
        plain_text: "Texto",
        diagnostics_hint: "Erros e avisos neste arquivo. Clique para listar os do projeto",
        source_set_hint: "Conjunto de fontes. O servidor de linguagem analisa todos como um só módulo: a análise é parcial, e os falsos erros de expect/actual são filtrados.",
        ready: "Pronto",
        detecting_runtime: "Procurando um runtime…",
        scanning_classpath: "Lendo o classpath do projeto…",
        running_git: "Consultando o git…",
    },
    errors: Errors {
        select_text_first: "Selecione algum texto primeiro e tente de novo.",
        accessors_unsupported: "Gerar getters/setters não está disponível para este tipo de arquivo.",
        no_doc_target: "Nada para documentar aqui: o cursor está fora de uma declaração, ou ela já tem um comentário de documentação.",
        no_class_fields: "Nenhum campo de classe encontrado neste arquivo.",
        every_field_is_final: "Nada a gerar: todos os campos aqui são somente leitura.",
        accessors_no_tree: "Não foi possível gerar os acessores: ainda não há árvore sintática.",
        generate_unsupported: "Gerar Construtor/toString/equals() não está disponível para este tipo de arquivo.",
        generate_no_tree: "Não foi possível gerar: ainda não há árvore sintática.",
        override_unsupported: "Sobrescrever Método não está disponível para este tipo de arquivo.",
        override_needs_class: "Posicione o cursor dentro de uma classe para sobrescrever um método.",
        override_no_tree: "Não foi possível procurar métodos sobrescrevíveis: ainda não há árvore sintática.",
        no_profiler: "Nenhuma extensão instalada oferece um profiler.",
        no_project_open: "Abra um projeto antes de executar — sem raiz não há classpath para resolver.",
        no_run_config: "Crie uma configuração de execução primeiro, em Executar > Editar Configurações…",
        task_cannot_be_debugged: "A configuração escolhida é uma tarefa da ferramenta de build, que só pode ser executada (Ctrl+F5)",
        no_dockerfile_detected: "Nenhum Dockerfile encontrado na raiz do projeto.",
        no_compose_file_detected: "Nenhum arquivo compose.yaml/docker-compose.yml encontrado na raiz do projeto.",
        no_compiled_classes: "Nenhuma classe compilada encontrada. Execute Executar > Compilar primeiro.",
        rename_empty_name: "falha ao renomear: nome vazio",
        rename_no_parent: "falha ao renomear: sem diretório pai",
    },
    common: Common {
        dismiss_all: "Dispensar tudo",
        restore: "Restaurar",
        ok: "OK",
        close: "Fechar",
        cancel: "Cancelar",
        save: "Salvar",
        delete: "Excluir",
        copy: "Copiar",
        cut: "Recortar",
        paste: "Colar",
        rename: "Renomear",
        new_file: "Novo Arquivo",
        remove: "Remover",
        add: "+ Adicionar",
        dismiss: "Dispensar",
        reload: "Recarregar",
        keep_mine: "Manter o Meu",
        not_installed: "Não instalado",
        no_matches: "Nenhum resultado",
        running_build: "Compilando…",
        running_run: "Executando…",
        running_tests: "Executando Testes…",
        running_coverage: "Executando Cobertura…",
        running_docker_build: "Construindo e Executando Docker…",
        running_docker_compose: "Subindo Docker Compose…",
        running_debug: "Depurando…",
        profiling: "Analisando…",
        profiler_title: "Perfil (Flame Graph)",
        profiler_no_profile: "Nenhum perfil capturado ainda. Execute um projeto e use Executar › Analisar Processo em Execução.",
        profiler_reset_zoom: "Reduzir Zoom",
        profiler_hint: "Clique num quadro para dar zoom; clique no topo para reduzir.",
        stop: "Parar",
        run_again: "Executar de Novo",
        debug_continue: "Continuar",
        debug_step_over: "Passar Por Cima",
        debug_step_into: "Entrar Em",
        debug_step_out: "Sair De",
    },
    debug: Debug {
        exception: "Exceção",
        exception_classes_help: "Pausar só nas exceções destas classes, e das que as estendem, mesmo as lançadas por uma biblioteca. Sem nenhuma aqui, em todas.",
        exception_class_hint: "Classe da exceção (Enter adiciona)",
        unknown_exception_class: "Classe desconhecida: escreva o nome completo, com o pacote.",
        not_paused: "Não pausado.",
        call_stack: "Pilha de Chamadas",
        variables: "Variáveis",
        loading: "(carregando…)",
        none: "(nenhuma)",
        expressions: "Expressões",
        evaluate_hint: "Avaliar uma expressão (Enter)",
        add_watch: "Observar a cada pausa",
        remove_watch: "Parar de observar",
        edit_watch: "Editar",
        slow_watch_running: "Ainda avaliando… O programa só continua quando terminar; se nunca terminar, pare a depuração.",
        slow_watch_skipped: "Não avaliada a cada pausa: demorou demais.",
        evaluate_watch: "Avaliar agora",
        show_more: "Mostrar mais…",
        add_breakpoint: "Adicionar Breakpoint",
        remove_breakpoint: "Remover Breakpoint",
        add_conditional_breakpoint: "Adicionar Breakpoint Condicional…",
        add_log_point: "Adicionar Ponto de Log…",
        edit_breakpoint: "Editar Breakpoint…",
        condition: "Condição",
        hit_count: "Contagem",
        log_message: "Mensagem de log",
        condition_hint: "pausa só quando for verdadeira; vazio: pausa sempre",
        hit_count_hint: "pausa só na n-ésima vez; vazio: pausa sempre",
        log_message_hint: "imprime sem pausar, ex.: i vale {i}",
        needs_server: "Depurar precisa do servidor de linguagem do Java. Instale-o ou ative-o em Configurações > Servidores de Linguagem…",
        only_variables: "Aqui só variáveis e suas propriedades têm valor, como order.id.",
    },
    runtimes: Runtimes {
        none_registered: "Nenhum registrado ainda.",
        auto_detect: "Detectar automaticamente",
    },
    project_settings: ProjectSettings {
        heading: "Configurações do Projeto",
        none: "Nenhuma extensão oferece configurações para este projeto.",
        from_build_file: "Definido pelo projeto",
        runtime_missing: "Esta pasta não existe nesta máquina; a configuração é ignorada.",
        path_missing: "Este caminho não existe nesta máquina; a configuração é ignorada.",
        found: "Encontrados…",
    },
    dock: Dock {
        terminal: "Terminal",
        build: "Compilação",
        profiler: "Perfil",
        search: "Pesquisa",
        search_hint: "Localizar nos arquivos",
        searching: "Pesquisando…",
        search_no_results: "Nenhum resultado",
        search_one_result: "1 resultado",
        search_no_project: "Abra uma pasta para pesquisar nos arquivos.",
        search_toggle_replace: "Alternar Substituição",
        search_replace_hint: "Substituir por",
        search_replace_capped: "Resultados demais para substituir: refine a pesquisa",
        search_replace_match: "Substituir",
        search_replace_file: "Substituir Neste Arquivo",
        search_replace_note: "Arquivos que não estão abertos em uma aba são gravados na hora, sem como desfazer.",
        search_toggle_filters: "Arquivos a incluir e excluir",
        search_include_hint: "Incluir (ex.: *.java, src/main)",
        search_exclude_hint: "Excluir (ex.: target, *.min.js)",
        problems: "Problemas",
        problems_errors: "Erros",
        problems_warnings: "Avisos",
        problems_none: "Nenhum problema encontrado.",
        hide: "Ocultar painel",
    },
    extensions: Extensions {
        heading: "Extensões",
        intro: "Extensões adicionam suporte a linguagens e ferramentas. Selecione uma para ver o que ela traz ou para desativá-la.",
        restart_required: "Reinicie o FoxGarden para aplicar as mudanças.",
        languages: "Linguagens",
        language_servers: "Servidores de linguagem",
        build_tools: "Ferramentas de build",
        analyzers: "Analisadores",
        permissions: "Permissões",
        search_hint: "Buscar extensões",
        built_in: "Embutida",
        installed: "Instalada",
        off: "Desativada",
        failed: "Falhou",
        no_matches: "Nenhuma extensão corresponde à busca.",
        no_selection: "Selecione uma extensão para ver os detalhes.",
        enabled: "Ativada",
        built_in_source: "Incluída no FoxGarden.",
        folder: "Pasta",
        pending_install: "Instalada agora: fica ativa depois de reiniciar.",
        install_from_folder: "Instalar de Pasta…",
        open_folder: "Abrir Pasta de Extensões",
        uninstall: "Desinstalar…",
        uninstall_body: "A pasta da extensão é apagada. Ela continua ativa até o FoxGarden reiniciar.",
        restart_now: "Reiniciar Agora",
    },
};

/// US English.
pub const EN_US: Strings = Strings {
    menu: Menu {
        file: "File",
        new_file: "New File…",
        open_folder: "Open Folder…",
        new_project: "New Project…",
        close_tab: "Close Tab",
        reopen_closed_tab: "Reopen Closed Tab",
        exit: "Exit",

        settings: "Settings",
        theme: "Theme",
        theme_light: "Light",
        theme_dark: "Dark",
        font: "Font…",
        indentation: "Indentation",
        indent_spaces: "Spaces",
        indent_tabs: "Tabs",
        indent_width: "Width",
        indent_detect: "Detect From File",
        auto_save: "Auto-save",
        auto_save_enabled: "Enabled",
        auto_save_on_focus_loss: "On Focus Loss",
        auto_save_after_idle: "After Idle",
        auto_save_idle_seconds: "Idle Seconds",
        trim_trailing_whitespace: "Trim Trailing Whitespace on Save",
        trim_trailing_whitespace_hint: "Strips spaces and tabs at the end of every line when saving. Turn off to avoid touching lines you didn't edit.",
        insert_final_newline: "Insert Final Newline on Save",
        insert_final_newline_hint: "When saving, ends the file with a line break if it does not already end with one.",
        format_on_save: "Format on Save",
        format_on_save_hint: "Formats each file you save with the project's formatter (Prettier, Ruff, Black) or, without one, with the language server. Auto-save does not format.",
        show_linter_problems: "Show Problems of the Project's Linter",
        show_linter_problems_hint: "Checks each file you open or save with the project's linter (ESLint, Ruff) and offers its fixes on Alt+Enter. This runs the project's programs and configuration.",
        fix_all_linter_problems: "Fix all the linter can fix in the file",
        fix_no_longer_fits: "the text has changed since it was checked",
        language: "Language",
        accessibility: "Accessibility…",
        language_servers: "Language Servers…",
        external_tools: "External Tools…",

        tools: "Tools",
        read_only: "Read-Only",
        generate_getters: "Generate Getters",
        generate_setters: "Generate Setters",
        generate_constructor: "Generate Constructor",
        generate_to_string: "Generate toString()",
        generate_equals_and_hash_code: "Generate equals() and hashCode()",
        override_method: "Override Method",
        generate_doc_comment: "Generate Doc Comment",
        convert_to_uppercase: "Convert to UPPERCASE",
        convert_to_lowercase: "Convert to lowercase",
        convert_to_title_case: "Convert to Title Case",
        find: "Find…",
        replace: "Replace…",
        find_in_files: "Find in Files…",
        format_document: "Format Document",
        sort_lines: "Sort Lines",
        unique_lines: "Unique Lines",

        run: "Run",
        edit_configurations: "Edit Configurations…",
        project_settings: "Project Settings…",
        build: "Build",
        run_project: "Run Project",
        run_tests: "Run Tests",
        run_with_coverage: "Run with Coverage",
        docker_build_and_run: "Docker: Build & Run",
        docker_compose_up: "Docker Compose: Up",
        debug_project: "Debug Project",
        pause_on_exceptions: "Pause on Exceptions",
        exception_classes: "Only Some Classes…",
        profile: "Profile Running Process",

        view: "View",
        zen_mode: "Zen Mode",
        side_panel: "Side Panel",
        terminal_panel: "Terminal Panel",
        source_control: "Source Control",
        build_output: "Build Output",
        profiler_panel: "Profiler Panel",
        word_wrap: "Word Wrap",
        render_whitespace: "Render Whitespace",
        indentation_guides: "Indentation Guides",
        sticky_scroll: "Sticky Scroll",
        sticky_scroll_hint: "Pin the enclosing class/method header while scrolling (Java)",
        blinking_cursor: "Blinking Cursor",
        editor_outline: "Editor Outline",
        editor_outline_hint: "Border around the active editor pane, highlighted while it has focus",
        inline_blame: "Inline Blame",
        inline_blame_hint: "Dimmed author/date/summary annotation on the cursor's current line",
        fold_all: "Fold All",
        expand_all: "Expand All",

        extensions: "Extensions",
        manage_extensions: "Manage Extensions…",

        help: "Help",
        live_templates: "Live Templates…",
        about: "About",

        collapse_side_panel: "Collapse Side Panel (Ctrl+B)",
        expand_side_panel: "Expand Side Panel (Ctrl+B)",
    },
    dialogs: Dialogs {
        font_heading: "Font",
        font_size: "Size",
        accessibility_heading: "Accessibility",
        ui_scale: "Interface size",
        ui_scale_hint: "Scales everything together — menus, the project tree, tabs, the status bar and the \
                        code — unlike Settings > Font…, which only changes the code's own size. \
                        Shortcuts: Ctrl+= to enlarge, Ctrl+- to shrink, Ctrl+0 back to 100%.",
        ui_scale_reset: "Back to 100%",

        live_templates_heading: "Live Templates",
        live_templates_intro: "Type a trigger below, then press Tab with no selection to expand it.",
        live_templates_custom_intro: "Add your own below — a custom trigger overrides a built-in one of the same name.",
        live_templates_global: "Global",
        live_templates_global_hint: "Expands the same way in every file, Java/Kotlin or not.",
        live_templates_yours: "Your Templates",
        live_templates_trigger_hint: "trigger",
        live_templates_expansion_hint: "expansion — ${cursor} marks where the cursor lands",
    },
    about: About {
        author: "By Rômulo Fernandes Evangelista",
        shortcuts_heading: "Shortcuts:",
        shortcuts: [
            "Ctrl+S — save the active tab",
            "Ctrl+Shift+T — reopen the last closed tab",
            "Middle-click a tab — close it",
            "F11 — toggle Zen Mode (hide menu bar and side panel)",
            "Ctrl+B — toggle the side panel",
            "Ctrl+J — join the current line with the next one",
            "Ctrl+Shift+Space — parameters of the call at the caret",
            "Ctrl+E — go to a recent file",
            "Ctrl+Shift+E — search HTTP routes",
            "Ctrl+/ — toggle line comments",
            "Ctrl+Shift+I — format the document",
            "Ctrl+Shift+G — generate getters and setters (Java)",
            "Ctrl+Shift+U/L — convert selection to UPPER/lowercase",
            "Tools menu — generate just getters/setters, or Title Case",
            "Type a snippet trigger (e.g. \"sout\") then Tab to expand it",
            "Help > Live Templates… — full list of snippet triggers",
            "Alt+Up/Down — move the current line up/down",
            "Alt+Shift+Up/Down — duplicate the current line",
            "Home — jump to first non-whitespace, then column 0",
            "Ctrl+N — new file",
            "Ctrl+F — find in file",
            "Ctrl+H — replace in file",
            "F3/Shift+F3 — next/previous match",
            "F5/Ctrl+F5/Shift+F5 — debug (or continue)/run the project/stop",
            "Ctrl+Shift+F5 — run the last program or test again",
            "F9, F10/F11/Shift+F11 — breakpoint on the line, step over/into/out",
            "Esc — close the current dialog",
        ],
    },
    side_panel: SidePanel {
        open_folder_hint: "Open Folder",
        new_file_hint: "New File",
        open_terminal_hint: "Open Terminal",
        select_opened_file_hint: "Select Opened File in Tree",
        create: "Create",
        no_folder_open: "No folder open",
        use_as_server_root: "Use as Language Server Root",
        reset_server_root: "Reset Language Servers to Project Root",
        use_as_root_of_one: "Use as Root of One Language Server",
        server_root_hint: "Language servers only see this folder",
    },
    welcome: Welcome {
        tagline: "A light IDE for any language",
        recent_projects: "Recent projects",
        hint_go_to_file: "Ctrl+P: go to file",
        hint_recent_files: "Ctrl+E: recent files",
        hint_command_palette: "Ctrl+Shift+P: commands",
        hint_terminal: "Ctrl+`: terminal",
    },
    tabs: Tabs {
        no_file_open: "No file open",
        allow_editing: "Allow Editing",
        discard: "Discard",
        close: "Close",
        close_others: "Close Others",
        close_to_the_right: "Close to the Right",
        copy_path: "Copy Path",
        reveal_in_tree: "Reveal in Tree",
        run_file_tests: "Run Tests in File",
        debug_file_tests: "Debug Tests in File",
        right_click_to_debug: "Right-click to debug",
        more_tabs: "more",
        more_tabs_hint: "Tabs scrolled out of view — scroll the bar, or use Ctrl+E",
        save_all: "Save All",
        empty_pane: "No tab in this pane — click a tab to open it here.",
        split_editor: "Split Editor",
        unsplit_editor: "Unsplit Editor",
    },
    file_history: FileHistory {
        menu_item: "File History…",
        heading_prefix: "History: ",
        loading: "Loading…",
        empty: "No snapshots yet",
        revert: "Revert to This Version",
        side_by_side: "Side by Side",
        inline: "Inline",
    },
    git: Git {
        heading: "Source Control",
        refresh: "Refresh",
        push: "Push",
        commit: "Commit",
        commit_message_hint: "Commit message",
        loading: "Loading…",
        loading_hunks: "Loading hunks…",
        no_changes: "No changes",
        hunks: "Hunks",
        show_hunks: "Show hunks",
        diff: "Diff",
        stage_hunk: "Stage Hunk",
        unstage_hunk: "Unstage Hunk",
        side_by_side: "Side by Side",
        inline: "Inline",
    },
    lsp: Lsp {
        heading: "Language Servers",
        up_to_date: "Up to date",
        binary: "Binary",
        binary_hint: "path to the executable, or use Install",
        detect: "Detect",
        detect_hint: "Scans this machine for an install the server can run on.",
        project_release: "Project release",
        project_release_hover: "Read from the project's own build files. Sources are diagnosed at this release, using \
                             the matching runtime from the list found on this machine.",
        project_release_undeclared: "not declared — the server uses its own runtime's release",
    },
    external_tools: ExternalTools {
        heading: "External Tools",
    },
    run_configs: RunConfigs {
        heading: "Run Configurations",
        new: "+ New",
        program: "Program",
        tests: "Tests",
        task: "Task",
        task_hint: "clean verify, bootRun, run build",
        all_tests: "All tests",
        choose_tests: "Choose…",
        no_tests_open: "No test file is open",
        duplicate: "Duplicate",
        name: "Name",
        name_hint: "My Configuration",
        main_class: "Main Class",
        main_class_hint: "com.example.Main",
        vm_args: "VM Args",
        vm_args_hint: "-Xmx512m -ea",
        program_args: "Program Args",
        program_args_hint: "--verbose input.txt",
        working_dir: "Working Dir",
        working_dir_hint: "project root",
        browse: "Browse…",
        env_vars: "Environment Variables",
        env_key_hint: "KEY",
        env_value_hint: "value",
        add: "Add",
        empty_hint: "No run configurations yet — click \"+ New\" to add one.",
        unnamed: "(unnamed)",
    },
    new_project: NewProject {
        heading: "New Project",
        description: "Creates a new Java or Kotlin project and opens it.",
        group_id: "Group ID",
        group_id_hint: "com.example",
        artifact_id: "Artifact ID",
        artifact_id_hint: "my-app",
        location: "Location",
        location_hint: "~/projects",
        browse: "Browse…",
        runtime_version: "Version",
        build_tool: "Build Tool",
        language: "Language",
        template: "Template",
        standard_template: "Standard",
        no_scaffold_for_target: "no extension scaffolds that kind of project",
        create: "Create",
    },
    palettes: Palettes {
        run_a_command: "Run a command",
        next_diagnostic: "Next problem",
        go_to_counterpart: "Go to expect/actual",
        run_source_set_tests: "Run tests for this source set",
        no_source_set_tests: "This file is not in a source set with tests",
        no_counterpart: "No matching expect/actual for this line",
        go_to_file: "Go to file",
        go_to_recent_file: "Go to recent file",
        http_routes: "HTTP routes",
        new_terminal: "New Terminal",
        scanning_project: "Scanning project…",
        no_terminal_session: "No terminal session",
    },
    editor: Editor {
        undo: "Undo",
        redo: "Redo",
        select_all: "Select All",
        toggle_line_comment: "Toggle Line Comment",
        duplicate_line: "Duplicate Line",
        find_hint: "Find",
        find_match_case: "Match Case",
        find_whole_word: "Match Whole Word",
        find_previous: "Previous Match (Shift+Enter, Shift+F3)",
        find_next: "Next Match (Enter, F3)",
        find_close: "Close (Esc)",
        find_no_results: "No results",
        find_one_result: "1 match",
        find_regex: "Use Regular Expression",
        find_invalid_regex: "Invalid regular expression",
        find_toggle_replace: "Toggle Replace (Ctrl+H)",
        find_replace_hint: "Replace",
        find_replace: "Replace (Enter)",
        find_replace_all: "Replace All",
    },
    codegen: Codegen {
        generate_for: "Generate for:",
        generate_accessors_for: "Generate accessors for:",
        override_for: "Override:",
        generate: "Generate",
        read_only: "read-only",
    },
    install: Install {
        install: "Install",
        reinstall: "Reinstall",
        installing: "Installing…",
        checking: "Checking…",
        check_for_updates: "Check for Updates",
    },
    status_bar: StatusBar {
        plain_text: "Plain Text",
        diagnostics_hint: "Errors and warnings in this file. Click to list the project's",
        source_set_hint: "Source set. The language server reads all of them as one module, so analysis is partial and its false expect/actual errors are filtered out.",
        ready: "Ready",
        detecting_runtime: "Looking for a runtime…",
        scanning_classpath: "Reading the project classpath…",
        running_git: "Running git…",
    },
    errors: Errors {
        select_text_first: "Select some text first, then try again.",
        accessors_unsupported: "Generate getters/setters isn't available for this file type.",
        no_doc_target: "Nothing to document here: the cursor is outside a declaration, or it already has a doc comment.",
        no_class_fields: "No class fields found in this file.",
        every_field_is_final: "Nothing to generate: every field here is read-only.",
        accessors_no_tree: "Couldn't generate accessors: no syntax tree available yet.",
        generate_unsupported: "Generate Constructor/toString/equals() isn't available for this file type.",
        generate_no_tree: "Couldn't generate: no syntax tree available yet.",
        override_unsupported: "Override Method isn't available for this file type.",
        override_needs_class: "Place the cursor inside a class to override a method.",
        override_no_tree: "Couldn't find overridable methods: no syntax tree available yet.",
        no_profiler: "No installed extension offers a profiler.",
        no_project_open: "Open a project before running — with no root there is no classpath to resolve.",
        no_run_config: "Create a Run Configuration first, under Run > Edit Configurations…",
        task_cannot_be_debugged: "The chosen configuration is a build tool task, which can only be run (Ctrl+F5)",
        no_dockerfile_detected: "No Dockerfile found at the project root.",
        no_compose_file_detected: "No compose.yaml/docker-compose.yml found at the project root.",
        no_compiled_classes: "No compiled classes found. Run Run > Build first.",
        rename_empty_name: "rename failed: empty name",
        rename_no_parent: "rename failed: no parent directory",
    },
    common: Common {
        dismiss_all: "Dismiss all",
        restore: "Restore",
        ok: "OK",
        close: "Close",
        cancel: "Cancel",
        save: "Save",
        delete: "Delete",
        copy: "Copy",
        cut: "Cut",
        paste: "Paste",
        rename: "Rename",
        new_file: "New File",
        remove: "Remove",
        add: "+ Add",
        dismiss: "Dismiss",
        reload: "Reload",
        keep_mine: "Keep Mine",
        not_installed: "Not installed",
        no_matches: "No matches",
        running_build: "Building…",
        running_run: "Running…",
        running_tests: "Running Tests…",
        running_coverage: "Running Coverage…",
        running_docker_build: "Building & Running Docker…",
        running_docker_compose: "Bringing Up Docker Compose…",
        running_debug: "Debugging…",
        profiling: "Profiling…",
        profiler_title: "Profile (Flame Graph)",
        profiler_no_profile: "No profile captured yet. Run a project, then use Run › Profile Running Process.",
        profiler_reset_zoom: "Reset Zoom",
        profiler_hint: "Click a frame to zoom in; click the top frame to zoom out.",
        stop: "Stop",
        run_again: "Run Again",
        debug_continue: "Continue",
        debug_step_over: "Step Over",
        debug_step_into: "Step Into",
        debug_step_out: "Step Out",
    },
    debug: Debug {
        exception: "Exception",
        exception_classes_help: "Pause only on exceptions of these classes, and of those that extend them, even when a library throws them. With none here, on all.",
        exception_class_hint: "Class of the exception (Enter adds it)",
        unknown_exception_class: "Unknown class: write its full name, package included.",
        not_paused: "Not paused.",
        call_stack: "Call Stack",
        variables: "Variables",
        loading: "(loading…)",
        none: "(none)",
        expressions: "Expressions",
        evaluate_hint: "Evaluate an expression (Enter)",
        add_watch: "Watch at every pause",
        remove_watch: "Stop watching",
        edit_watch: "Edit",
        slow_watch_running: "Still evaluating… The program goes on only once this ends; if it never does, stop debugging.",
        slow_watch_skipped: "Not evaluated at every pause: it took too long.",
        evaluate_watch: "Evaluate now",
        show_more: "Show more…",
        add_breakpoint: "Add Breakpoint",
        remove_breakpoint: "Remove Breakpoint",
        add_conditional_breakpoint: "Add Conditional Breakpoint…",
        add_log_point: "Add Log Point…",
        edit_breakpoint: "Edit Breakpoint…",
        condition: "Condition",
        hit_count: "Hit count",
        log_message: "Log message",
        condition_hint: "pauses only when true; empty: always pauses",
        hit_count_hint: "pauses the nth time only; empty: always pauses",
        log_message_hint: "prints without pausing, e.g. i is {i}",
        needs_server: "Debugging needs the Java language server. Install it or turn it on in Settings > Language Servers…",
        only_variables: "Only variables and their properties have a value here, like order.id.",
    },
    runtimes: Runtimes {
        none_registered: "None registered yet.",
        auto_detect: "Auto-detect",
    },
    project_settings: ProjectSettings {
        heading: "Project Settings",
        none: "No extension offers settings for this project.",
        from_build_file: "Set by the project",
        runtime_missing: "This folder is not on this machine; the setting is ignored.",
        path_missing: "This path is not on this machine; the setting is ignored.",
        found: "Found…",
    },
    dock: Dock {
        terminal: "Terminal",
        build: "Build",
        profiler: "Profiler",
        search: "Search",
        search_hint: "Find in files",
        searching: "Searching…",
        search_no_results: "No results",
        search_one_result: "1 match",
        search_no_project: "Open a folder to search its files.",
        search_toggle_replace: "Toggle Replace",
        search_replace_hint: "Replace with",
        search_replace_capped: "Too many matches to replace: narrow the search",
        search_replace_match: "Replace",
        search_replace_file: "Replace in This File",
        search_replace_note: "Files not open in a tab are written at once and cannot be undone.",
        search_toggle_filters: "Files to include and exclude",
        search_include_hint: "Include (e.g. *.java, src/main)",
        search_exclude_hint: "Exclude (e.g. target, *.min.js)",
        problems: "Problems",
        problems_errors: "Errors",
        problems_warnings: "Warnings",
        problems_none: "No problems found.",
        hide: "Hide panel",
    },
    extensions: Extensions {
        heading: "Extensions",
        intro: "Extensions add language and tooling support. Select one to see what it brings or to switch it off.",
        restart_required: "Restart FoxGarden to apply the changes.",
        languages: "Languages",
        language_servers: "Language servers",
        build_tools: "Build tools",
        analyzers: "Analyzers",
        permissions: "Permissions",
        search_hint: "Search extensions",
        built_in: "Built-in",
        installed: "Installed",
        off: "Off",
        failed: "Failed",
        no_matches: "No extension matches the search.",
        no_selection: "Select an extension to see its details.",
        enabled: "Enabled",
        built_in_source: "Ships with FoxGarden.",
        folder: "Folder",
        pending_install: "Just installed: active after a restart.",
        install_from_folder: "Install from Folder…",
        open_folder: "Open Extensions Folder",
        uninstall: "Uninstall…",
        uninstall_body: "The extension's folder is deleted. It stays active until FoxGarden restarts.",
        restart_now: "Restart Now",
    },
};
