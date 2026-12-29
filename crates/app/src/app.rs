mod answers;
mod background;
mod closing;
mod commands;
mod disk_changes;
mod drafts;
mod files;
mod frame;
mod renaming;
mod running;
mod session;
mod settings;
mod shortcuts;
mod storage_keys;

use std::collections::HashSet;
use std::path::PathBuf;

use fg_core::EditorState;
use syntax::IncrementalParser;
use crate::auto_save::{AutoSaveSettings, AutoSaveState};
use crate::debug_state;
use crate::goto_definition::GotoDefinitionState;
use crate::runtime_inventory::RuntimeInventories;
use crate::lsp_settings::LspSettings;
#[cfg(test)]
use crate::lsp_settings::ServerSettings;
use crate::lsp_state::LspState;
use crate::panels::bottom_dock::{BottomDock, BottomTab};
use crate::panels::build_panel;
use crate::panels::debug_panel;
use crate::panels::exception_classes::ExceptionClassesDialog;
use crate::panels::git_diff::DiffState;
use crate::panels::git_stage::GitStageState;
use crate::panels::go_to_file::GoToFileState;
use crate::panels::extensions::{self as extensions_ui, ExtensionsState};
use crate::panels::runtimes::RuntimesState;
use crate::panels::lsp_servers::LspServersState;
use crate::panels::go_to_line::GoToLineDialog;
use crate::panels::menu_bar::{self, MenuBarState};
use crate::panels::new_project::NewProjectWizardState;
use crate::panels::quick_switcher::QuickSwitcherState;
use crate::panels::project_settings::ProjectSettingsState;
use crate::panels::run_configs::RunConfigsDialogState;
use crate::panels::side_panel::SidePanelState;
use crate::panels::config_properties::ConfigPropertiesState;
use crate::panels::http_routes::HttpRoutesState;
use crate::panels::static_analysis::{ExternalToolPaths, StaticAnalysisState};
use crate::panels::tabs;
use crate::draft_writer::DraftWriter;
use crate::project_trust::ProjectTrust;
use crate::rename::RenameState;
use crate::style::fonts::{DEFAULT_FONT_SIZE, EditorFont};
use crate::style::indent::IndentSettings;
use crate::style::theme;
use crate::style::view::ViewSettings;
use crate::widgets::editor::{
    CodeActionGutter, CompletionState, FindReferencesState, GenerateAccessorsDialog, GenerateMethodDialog, HoverState,
    OverrideMethodDialog, ParameterInfoState, PeekState, RenameBox, UserTemplates, jump_to,
};

use commands::new_terminal_session;
use files::resolve_pending_navigation;
use running::LastLaunch;
use session::{persist_session, restore_session};
use settings::{
    DEFAULT_DARK_MODE, DEFAULT_SIDE_PANEL_WIDTH, persist_settings, restore_settings, stored_language,
};
use storage_keys::RECENT_PROJECTS_KEY;

pub struct FoxGardenApp {
    state: EditorState,
    /// Set by `main` only; the default never fires (`quit_signal`).
    pub(crate) quit_signal: crate::quit_signal::QuitSignal,
    /// Built once, on the first frame that has an `egui::Context` to clone,
    /// and handed to every language server spawned after it — a per-frame
    /// `Arc::new` for something only a session spawn ever consumes would be
    /// pure allocation on the paint path.
    lsp_wake: Option<crate::lsp_client::Waker>,
    /// Kept index-aligned with `state.open_tabs`: one incremental parser per
    /// open document.
    parsers: Vec<Option<IncrementalParser>>,
    /// Unsaved tabs waiting on a save/discard answer before they close, in
    /// the order they'll be asked about — see `tabs::request_close_tab`.
    pending_close: Vec<PathBuf>,
    /// Non-blocking failure notices, drained from `last_error` every frame.
    toasts: crate::toasts::Toasts,
    /// `Ctrl+Shift+P` — every common action by name, with its shortcut.
    command_palette: crate::panels::command_palette::CommandPaletteState,
    /// Settings > Keyboard Shortcuts….
    keyboard_shortcuts: crate::panels::keyboard_shortcuts::KeyboardShortcutsDialog,
    /// The project's extra tasks, read when the palette opens and dropped when
    /// it closes: listing them reads build files, which a frame must not do.
    palette_tasks: Option<Vec<fg_extension::ProjectTaskHandle>>,
    /// The project's run configurations, which the open palette lists where there
    /// is a choice.
    palette_run_configs: Vec<fg_core::RunConfig>,
    /// When unsaved buffers were last copied to `.foxgarden/drafts/` — see
    /// `DRAFT_INTERVAL_SECONDS`.
    drafts_written_at: f64,
    /// Drafts found at startup, waiting for the user to say whether to
    /// restore them (`show_draft_restore_prompt`).
    pending_drafts: Vec<fg_core::Draft>,
    /// The files with a draft: one goes as soon as its file is saved or its tab
    /// closed (`discard_settled_drafts`).
    drafts: DraftWriter,
    /// The project root the last frame saw: another one now means a project
    /// was just opened.
    last_seen_project: Option<PathBuf>,
    /// Project roots opened before, most recent first — offered on the
    /// welcome screen and persisted across restarts.
    recent_projects: Vec<PathBuf>,
    trust: ProjectTrust,
    /// Open while the active tab's file has more than one class with
    /// eligible fields and "Generate Getters/Setters" was just requested —
    /// lets the user pick which class, then which fields, before
    /// generating (see `widgets::editor::GenerateAccessorsDialog`). A
    /// single eligible class skips this and generates immediately, so this
    /// is only ever `Some` when there was real ambiguity to resolve.
    generate_dialog: Option<GenerateAccessorsDialog>,
    /// Same as `generate_dialog`, for "Generate Constructor"/"Generate
    /// toString()"/"Generate equals() and hashCode()"
    /// (`widgets::editor::GenerateMethodDialog`) instead.
    generate_method_dialog: Option<GenerateMethodDialog>,
    /// Open while "Override Method" found at least one overridable,
    /// not-already-overridden method on the enclosing class's superclass —
    /// see `widgets::editor::OverrideMethodDialog`. Unlike `generate_dialog`/
    /// `generate_method_dialog`, this always opens (never skips straight to
    /// inserting) once there's at least one candidate: the choice being
    /// made is *which* methods to override, not a class-ambiguity
    /// resolution step that's only sometimes needed.
    override_method_dialog: Option<OverrideMethodDialog>,
    /// The completion popup for whichever tab is currently focused — see
    /// `widgets::editor::completion::CompletionState`. Same "one field, not
    /// one per open tab" shape `override_method_dialog` already uses: only
    /// the active tab's editor ever renders, so there's never more than one
    /// popup open at a time regardless of how many tabs are open.
    completion: Option<CompletionState>,
    /// The hover-docs popup for whichever tab is currently focused —
    /// `widgets::editor::hover::HoverState` (`PLAN.md` Track 20 Phase 3).
    /// Same "one field, not one per open tab" shape `completion` above
    /// already uses, for the same reason.
    hover: HoverState,
    /// What the call at the caret takes, in the focused tab.
    parameter_info: ParameterInfoState,
    /// The go-to-definition request/reply for whichever tab is currently
    /// focused — `goto_definition::GotoDefinitionState` (`PLAN.md` Track 20
    /// Phase 4). Same "one field, not one per open tab" shape `hover` above
    /// already uses, for the same reason; unlike `hover` it owns no popup
    /// state, just the async request this frame's `resolve_pending_
    /// navigation` block polls.
    goto_definition: GotoDefinitionState,
    /// The peek-definition popup for whichever tab is currently focused —
    /// `widgets::editor::peek::PeekState` (`PLAN.md` Track 17 Phase 1). Same
    /// "one field, not one per open tab" shape `hover`/`goto_definition`
    /// above already use, for the same reason.
    peek: PeekState,
    /// The find-references results list for whichever tab is currently
    /// focused — `widgets::editor::references::FindReferencesState`
    /// (`PLAN.md` Track 20 Phase 6). Same "one field, not one per open
    /// tab" shape `hover`/`goto_definition`/`peek` above already use, for
    /// the same reason; a row click there is handed back through `take_
    /// navigation`, polled the same frame as `goto_definition`'s own
    /// `poll` right below.
    find_references: FindReferencesState,
    /// The "new name" input box for whichever tab is currently focused —
    /// `widgets::editor::rename::RenameBox` (`PLAN.md` Track 20 Phase 7).
    /// Same "one field, not one per open tab" shape `hover`/`goto_
    /// definition`/`peek`/`find_references` above already use, for the
    /// same reason.
    rename_box: RenameBox,
    /// The type that is renamed in the whole project, while its files are read.
    type_rename: crate::type_rename::TypeRenameState,
    type_rename_dialog: crate::panels::type_rename::TypeRenameDialog,
    /// The async `textDocument/rename` request/reply and `WorkspaceEdit`
    /// application for whichever tab is currently focused —
    /// `rename::RenameState` (`PLAN.md` Track 20 Phase 7). Unlike `rename_
    /// box` this owns no popup of its own, just the request `resolve_
    /// pending_rename` (this file's own update loop) polls.
    rename: RenameState,
    /// Format Document and Format on Save.
    formatting: crate::formatting::Formatting,
    /// The project's linter, run on the files on screen.
    linting: crate::linting::Linting,
    /// The gutter lightbulb + quick-fix picker for whichever tab is
    /// currently focused — `widgets::editor::code_action::
    /// CodeActionGutter` (`PLAN.md` Track 15 Phase 1). Owns its own
    /// `textDocument/codeAction` request/reply, unlike `rename_box`/
    /// `rename` above: picking an offer needs no further network
    /// round-trip (the edit is already resolved), so there's no separate
    /// app.rs-level polling state — `take_confirmed` (below) hands the
    /// picked `WorkspaceEdit` straight to `workspace_edit::apply`.
    code_action_gutter: CodeActionGutter,
    /// Synthetic key events (Undo/Redo/Select All) queued by the editor's
    /// right-click menu, drained back into real input at the top of the
    /// very next frame — see `widgets::editor::show`'s doc comment on why
    /// that's the only way to drive those three from outside egui's own
    /// `TextEdit`.
    pending_editor_input: Vec<egui::Event>,
    /// The editor's right-click menu's Paste item's last OS-clipboard read,
    /// refreshed only on the frame the menu opens rather than on every
    /// frame it stays open (see `context_menu::show_context_menu`) — kept
    /// here, not on a per-tab basis, since only the active tab's editor (and
    /// so only one context menu) is ever shown at a time.
    cached_clipboard_text: Option<String>,
    /// The HTTP route map's jump-to-handler: a
    /// picked popup row's `(path, byte offset)`, set the frame the popup
    /// closes and resolved (converted to a char offset, then cleared) the
    /// next time `resolve_pending_navigation` runs, once `open_path` has
    /// made that path's document the active tab.
    pending_navigation: Option<(PathBuf, usize)>,
    /// How many characters to select from where `pending_navigation` lands:
    /// a find-in-files result's match.
    pending_selection: Option<(PathBuf, usize)>,
    /// An open document picked in the tree this frame, whose editor takes
    /// the keyboard next frame, ahead of `tabs::show`: egui drops focus from
    /// a widget not drawn in the frame, and the tab switch lands after this
    /// frame's editor is already drawn.
    pending_focus: Option<PathBuf>,
    side_panel: SidePanelState,
    /// The project tree panel's current width, in points — read back every
    /// frame from `egui::Panel::left`'s own response rect (so it tracks a
    /// live drag), fed back in as that same panel's `default_size` next
    /// frame, and persisted/restored across launches by `persist_settings`/
    /// `restore_settings` so a resize sticks around the way every other
    /// Settings choice already does, rather than resetting to `egui::Panel`'s
    /// built-in default on every relaunch.
    side_panel_width: f32,
    /// Whether the project tree panel is shown at all — toggled by the View
    /// menu's "Side Panel" checkbox or `Ctrl+B`, both of which just flip this
    /// one flag. Independent of `zen_mode`, which hides this *and* the menu
    /// bar together; this hides only the project panel, leaving the menu bar
    /// (and so a way back via the View menu) in place.
    side_panel_visible: bool,
    /// Whether the bottom dock is open and, if so, which of its tabs
    /// (Terminal / Build Output / Profiler) it's showing — see
    /// `panels::bottom_dock`, which replaced the three independent
    /// `*_panel_visible` booleans those panels used to carry. Both halves
    /// are persisted across restarts, just like `side_panel_visible`: a
    /// dead shell process has no scrollback/state worth resuming
    /// (a non-goal), but *which panel was open* is itself
    /// a preference worth remembering. `FoxGardenApp::new` spawns a fresh
    /// terminal session when the restored dock lands on the Terminal tab,
    /// the same "opening the terminal starts a shell" convention
    /// `Ctrl+\``'s own handler established, so a relaunch resumes to a
    /// Whole-interface zoom for low vision (Settings > Accessibility…), as
    /// a multiplier handed to `egui::Context::set_zoom_factor` — 1.0 is the
    /// default size. Distinct from `font_size`, which only scales code
    /// inside the editor: this scales the menu bar, the project tree, tab
    /// labels, dialogs and the status bar along with it, which is the whole
    /// reason it exists as its own setting. Persisted, like every other
    /// Settings choice.
    ui_scale: f32,
    /// working terminal rather than an empty panel.
    bottom_dock: BottomDock,
    /// Whether the dock showed its Terminal tab at the end of the previous
    /// frame, so `ui` can spot the closed -> showing transition that starts
    /// a shell — see its own comment there for why that check can't be a
    /// within-frame one. Runtime-only; a fresh launch starts it `false` and
    /// `FoxGardenApp::new`'s own spawn covers a restored-open dock.
    terminal_tab_showing_last_frame: bool,
    /// Kept index-aligned with `state.terminal_tabs`, same shape as
    /// `parsers`/`open_tabs`: each session's real pty child process/writer/
    /// output can't live on `EditorState` (`crates/core` stays headless,
    /// `AGENTS.md`), so it lives here instead, one per `TerminalTab`.
    terminal_sessions: Vec<crate::pty_session::PtySession>,
    menu_bar: MenuBarState,
    /// `Ctrl+E`'s recent-files popup.
    quick_switcher: QuickSwitcherState,
    go_to_line: GoToLineDialog,
    closing: closing::Closing,
    /// `Ctrl+P`'s fuzzy-file-open popup.
    go_to_file: GoToFileState,
    search_panel: crate::panels::search_panel::SearchPanelState,
    problems_panel: crate::panels::problems::ProblemsPanelState,
    /// The picker for a declaration with several `expect`/`actual`
    /// counterparts (`Command::GoToCounterpart`).
    counterparts: crate::panels::counterparts::CounterpartsState,
    /// `Ctrl+Shift+E`'s HTTP route map popup.
    http_routes: HttpRoutesState,
    component_map: crate::panels::component_map::ComponentMapState,
    /// Run > Edit Configurations… — see `panels::run_configs`.
    run_configs_dialog: RunConfigsDialogState,
    exception_classes: ExceptionClassesDialog,
    last_launch: Option<LastLaunch>,
    /// Settings > Project Settings… — see `panels::project_settings`.
    project_settings_ui: ProjectSettingsState,
    editor_font: EditorFont,
    /// The editor's code-font point size, adjustable via Settings > Font
    /// Size. Independent of `editor_font` (the family) — both feed into
    /// `widgets::editor::show`'s `FontId`.
    font_size: f32,
    /// Ctrl+mouse wheel's part-way zoom toward the next whole point of
    /// `font_size`.
    wheel_font_zoom: crate::style::fonts::WheelFontZoom,
    editor_windows: tabs::EditorWindows,
    /// Mirrors whichever theme Settings > Theme last applied to
    /// `egui::Context`'s visuals — `eframe::App::save` has no `Context`
    /// access to read that back at persist time, so this field is the
    /// source of truth `persist_settings` reads instead.
    dark_mode: bool,
    /// Tabs-vs-spaces and indent width, adjustable via Settings >
    /// Indentation. Feeds `widgets::editor::show`'s auto-indent, Tab/
    /// Shift+Tab block indent/dedent, and plain-Tab-with-no-selection paths.
    indent_settings: IndentSettings,
    /// Word wrap, whitespace rendering, and indentation guides, adjustable
    /// via Settings/View. Feeds `widgets::editor::show`'s layouter and
    /// overlay painting — display-only, unlike `indent_settings`, which
    /// governs editing behavior.
    view_settings: ViewSettings,
    /// User-added live templates (Settings > Live Templates…), alongside the
    /// built-in `widgets::editor::JAVA_TEMPLATES`/`KOTLIN_TEMPLATES` — a
    /// personal editor preference like `editor_font`/`indent_settings`, not
    /// project-specific data like `RunConfig` (see that type's own doc
    /// comment on the distinction), so it's persisted the same way as every
    /// other Settings value here rather than under a project's `.foxgarden/`.
    custom_templates: UserTemplates,
    /// Hides the menu bar and side panel, leaving just the tab bar and
    /// editor. Toggled by `F11` (checked every frame, independent of
    /// whether the menu bar is currently shown — otherwise there'd be no
    /// way back out once the menu holding the toggle is itself hidden) or
    /// via View > Zen Mode while the menu is visible.
    zen_mode: bool,
    /// The most recent user-facing failure from any panel (open/save/rename/
    /// delete/create a file, open or refresh a project, restore last
    /// session, ...), moved into `toasts` at the end of each frame (see
    /// `drain_errors_into_toasts`).
    /// A single shared slot rather than one flag per failure kind: every
    /// site that used to just `eprintln!` — invisible outside a terminal
    /// the GUI user probably isn't watching — sets this instead, so a new
    /// failure kind never needs a new field, just another `*last_error =
    /// Some(...)` at the point it's detected. Last write wins if two
    /// failures somehow land the same frame, which in practice never
    /// happens since these all come from distinct, mutually exclusive user
    /// actions.
    last_error: Option<String>,
    /// `None` if `notify::recommended_watcher` itself failed (rare — e.g.
    /// an inotify instance limit) — file watching just silently does
    /// nothing rather than crashing the app over a background convenience
    /// feature.
    file_watcher: Option<notify::RecommendedWatcher>,
    /// The other end of `file_watcher`'s `notify::EventHandler` sender —
    /// events arrive on `notify`'s own background thread and are drained
    /// here once per frame (`DiskChanges::observe`), never blocking.
    file_event_rx: std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
    /// The changed files that are being read.
    disk_changes: disk_changes::DiskChanges,
    /// Which directories `file_watcher` currently has a `watch()` on —
    /// re-derived from `state.open_tabs` every frame
    /// (`file_watch::watched_dirs_for`) so closing the last tab in a
    /// directory actually stops watching it, not just closing tabs in
    /// general.
    watched_dirs: HashSet<PathBuf>,
    /// Paths of open tabs currently showing the "changed on disk, and you
    /// have unsaved edits here too" conflict banner — cleared by Reload or
    /// Keep Mine.
    external_conflicts: HashSet<PathBuf>,
    /// Paths of open tabs whose file was deleted out from under them.
    externally_deleted: HashSet<PathBuf>,
    /// Settings > External Tools… dialog state and any in-flight Checkstyle
    /// scan — see `panels::static_analysis`.
    static_analysis: StaticAnalysisState,
    /// The current project's own scanned config properties (Track
    /// 12), lazily scanned the first time a `.properties`/`.yml` file's
    /// completion trigger actually needs them — see `panels::config_properties`.
    config_properties: ConfigPropertiesState,
    /// Settings > External Tools — binary/config paths for Checkstyle/PMD/
    /// SpotBugs, a personal per-machine preference like `editor_font`, so
    /// persisted the same way (see `restore_settings`/`persist_settings`),
    /// not under a project's `.foxgarden/`.
    external_tool_paths: ExternalToolPaths,
    /// Settings > Auto-save — see `auto_save::AutoSaveSettings`.
    auto_save_settings: AutoSaveSettings,
    /// When the project tree should be rebuilt after an external
    /// filesystem change, as an `egui` input-time timestamp — `None` when
    /// no rebuild is pending. See `TREE_REFRESH_DEBOUNCE_SECONDS`.
    tree_refresh_due: Option<f64>,
    /// A background project-tree walk in flight, if any — see
    /// `tree_refresh_due`.
    tree_refresh_rx: Option<std::sync::mpsc::Receiver<std::io::Result<fg_core::Project>>>,
    /// Whether `Document::save` strips trailing whitespace from every line
    /// (Settings > Trim Trailing Whitespace on Save). On by default; off
    /// exists so opening and saving a file in a codebase that never had
    /// this doesn't rewrite lines the user never touched.
    save_options: fg_core::SaveOptions,
    /// Settings > Language Server — see `lsp_settings::LspSettings`. Off by
    /// default; `lsp_state::LspState` is its Phase 1 consumer and launches
    /// an external `jdtls`/`kotlin-language-server` process only after the
    /// user enables it and opens a matching project document.
    lsp_settings: LspSettings,
    /// Runtime-only owner of the opt-in Java/Kotlin server processes. Kept
    /// beside the persisted settings, but never persisted itself: a fresh
    /// launch performs a fresh handshake against the current project.
    lsp: LspState,
    /// Settings > Language Servers… — the dialog that edits `lsp_settings`
    /// above, plus the background installs/update checks behind it
    /// (`lsp_manager`). Runtime-only: what an install produced is persisted
    /// through `lsp_settings`, and a job in flight at shutdown is simply
    /// gone, not resumed.
    lsp_servers: LspServersState,
    /// Machine-wide inventories of registered runtimes, one per kind an
    /// extension contributes (JDKs, for the JVM one; `PLAN.md` Track 29,
    /// Phase 1) — persisted (an install is a fact about the machine, same
    /// as `lsp_settings` above), edited through Settings > <kind>… via
    /// `runtimes_ui`.
    runtimes: RuntimeInventories,
    /// Settings > <runtime kind>… — the dialog that edits `runtimes` above.
    /// Runtime-only, same reasoning as `lsp_servers` above.
    runtimes_ui: RuntimesState,
    /// Extensions > Manage Extensions… — which shipped extensions are
    /// switched off. Persisted; applies on the next launch, since the
    /// registry is built once, before the session restores.
    extensions_ui: ExtensionsState,
    /// The active file's source set (`Extension::source_set`), asked once per
    /// (project, file) because it reads build files and the status bar paints
    /// every frame.
    source_set_cache: std::cell::RefCell<Option<(SourceSetKey, Option<String>)>>,
    /// File > New Project… — `PLAN.md` Track 29 Phase 3. Runtime-only, same
    /// reasoning as `lsp_servers`/`runtimes_ui` above: nothing here is
    /// meaningful to resume across a restart.
    new_project_wizard: NewProjectWizardState,
    /// Focus-edge/idle-clock tracking `auto_save_settings`'s triggers need —
    /// runtime-only, never persisted (there's nothing meaningful to resume
    /// across a restart: `was_focused` starts however the OS hands focus to
    /// a freshly launched window, and the idle clock starts over anyway).
    auto_save_state: AutoSaveState,
    /// In-flight/completed `git diff` scans backing the diff gutter
    /// (`PLAN.md` Track 9 Phase 1) — see `panels::git_diff::DiffState`.
    /// Runtime-only, same as `auto_save_state`: a fresh launch just runs a
    /// fresh diff for every reopened tab rather than trying to resume
    /// anything.
    diff: DiffState,
    /// Whether the Source Control (stage/commit) panel is docked open on
    /// the right — toggled by the View menu's "Source Control" checkbox,
    /// same "one flag, one menu toggle" shape as `side_panel_visible`/
    /// `terminal_panel_visible`. Persisted across restarts the same way —
    /// unlike the terminal, there's no session to spawn on resume, just an
    /// empty panel that refreshes itself once a project's open.
    source_control_visible: bool,
    /// The Source Control panel's own status list plus any in-flight
    /// `git status`/add/reset/commit — see `panels::git_stage::GitStageState`.
    /// Runtime-only, same as `diff`: a fresh launch just runs a fresh
    /// `git status` once the panel's shown rather than resuming anything.
    git_stage: GitStageState,
    /// The tab context menu's "File History…" window (`PLAN.md` Track 4
    /// Phase 2) — see `panels::file_history::FileHistoryState`. Runtime-
    /// only, same as `git_stage`: nothing here is worth resuming across a
    /// relaunch, a snapshot list is cheap to re-scan the next time it's
    /// opened.
    file_history: crate::panels::file_history::FileHistoryState,
    /// The Build Output panel's own accumulated log lines plus any
    /// in-flight `mvn`/`gradle` build — see `panels::build_panel::
    /// BuildState`. Runtime-only: a fresh launch has no build to resume.
    build_state: build_panel::BuildState,
    /// async-profiler installer plus at most one in-flight capture against a
    /// launched Run's JVM (`PLAN.md` Track 26 Phase 1) — see
    /// `profiler_state::ProfilerState`. Runtime-only, same as `build_state`.
    profiler_state: crate::profiler_state::ProfilerState,
    /// Installs the profilers and the debug adapters that are downloaded.
    archived_tools: crate::archived_tools::ArchivedTools,
    /// The Profiler panel's zoom/focus state (`PLAN.md` Track 26 Phase 2).
    /// Runtime-only: it has nothing worth persisting across a relaunch, the
    /// same as `build_state`. Whether the panel is *shown* lives on
    /// `bottom_dock` with its two sibling panels'.
    flame_graph: crate::widgets::flame_graph::FlameGraphState,
    /// One in-flight or attached Java debug session (`PLAN.md` Track 23
    /// Phase 1) — see `debug_state::DebugState`. Runtime-only, same as
    /// `build_state`: no real process is ever worth trying to resume across
    /// a relaunch.
    debug_state: debug_state::DebugState,
    expression_inputs: debug_panel::ExpressionInputs,
}

/// Where extensions the user installed live: one directory each, holding an
/// `extension.toml`.
fn installed_extensions_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "foxgarden").map(|dirs| dirs.data_dir().join("extensions"))
}

/// The (project root, file) a cached source set was asked for.
type SourceSetKey = (PathBuf, PathBuf);

impl FoxGardenApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Registering the shipped extensions is what gives this editor any
        // languages at all — an `EditorState` with an empty registry opens
        // every file as plain text. The registrations go in before
        // anything restores a session below, since a restored tab's
        // language is resolved as it is opened.
        let disabled_extensions = extensions_ui::stored_disabled(cc.storage);
        let mut registry = fg_languages::builtin_registry_without(&disabled_extensions);
        let installed_dir = installed_extensions_dir();
        let installed_problems = match &installed_dir {
            Some(dir) => fg_languages::register_installed(&mut registry, dir, &disabled_extensions),
            None => Vec::new(),
        };
        let mut state = EditorState::with_languages(registry);
        let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();
        let mut last_error = None;
        for problem in &installed_problems {
            crate::errors::report(&mut last_error, problem.to_string());
        }
        // Declaring a language and being able to parse it are two separate
        // things since Track 24 Phase 3: an extension contributes a
        // grammar, and this is where the editor actually loads the ones it
        // was given. One grammar failing is not a reason to refuse to
        // start — that language degrades to "opens, edits, paints plain" —
        // so the failures are surfaced and the rest of the session
        // proceeds.
        for error in syntax::install_grammars(&state.languages) {
            crate::errors::report(&mut last_error, error.to_string());
        }
        // Run markers and HTTP routes come from the same extensions, through a separate
        // install because they need no loading and so cannot fail.
        syntax::install_extension_providers(&state.languages);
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
        let mut custom_templates = UserTemplates::default();
        let mut external_tool_paths = ExternalToolPaths::default();
        let mut auto_save_settings = AutoSaveSettings::default();
        let mut save_options = fg_core::SaveOptions::default();
        let mut recent_projects: Vec<PathBuf> = Vec::new();
        let mut trust = ProjectTrust::default();
        let mut lsp_settings = LspSettings::default();
        let mut runtimes = RuntimeInventories::default();

        // Resolved before anything else can render, and deliberately outside
        // the `if let Some(storage)` below — a first run has no storage at
        // all, and that's exactly the case where detection matters most.
        match stored_language(cc.storage) {
            Some(chosen) => fg_i18n::set_lang(chosen),
            // Under `cargo test` the host locale is whatever the developer's
            // shell happens to export, which would make every label
            // assertion in the e2e suite pass or fail depending on who ran
            // it — and the language is process-global, so one test's app
            // launch would flip it under every other test running in
            // parallel. Test builds therefore stay on `Lang`'s default
            // (pt-BR, the primary language) unless something sets one.
            None if !cfg!(test) => fg_i18n::set_lang(fg_i18n::detect_from_env()),
            None => {}
        }

        crate::keymap::restore(cc.storage);
        if let Some(storage) = cc.storage {
            if let Some(stored) = storage.get_string(RECENT_PROJECTS_KEY) {
                recent_projects = stored.lines().map(PathBuf::from).filter(|path| path.is_dir()).collect();
            }
            restore_session(storage, &mut state, &mut parsers, &mut last_error);
            trust = ProjectTrust::restore(storage, &recent_projects);
            restore_settings(
                storage,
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
                &state.languages,
                &mut auto_save_settings,
                &mut save_options,
                &mut lsp_settings,
                &mut runtimes,
            );
        }
        theme::apply(&cc.egui_ctx, dark_mode);
        // The restored accessibility zoom has to reach egui before the
        // first frame renders — `ui`'s own sync reads *from* the context,
        // so without this the persisted value would be adopted away on
        // frame one and the user's setting would silently reset on every
        // launch.
        cc.egui_ctx.set_zoom_factor(ui_scale);

        let (file_event_tx, file_event_rx) = std::sync::mpsc::channel();
        // An idle window draws no frame, and the events are read by one.
        let ctx = cc.egui_ctx.clone();
        let file_watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Reading a file is an event too, and drawing may read files.
            let accessed = event.as_ref().is_ok_and(|event| event.kind.is_access());
            if !accessed && file_event_tx.send(event).is_ok() {
                ctx.request_repaint();
            }
        })
        .ok();

        let mut app = Self {
            quit_signal: crate::quit_signal::QuitSignal::default(),
            state,
            lsp_wake: None,
            parsers,
            pending_close: Vec::new(),
            toasts: crate::toasts::Toasts::default(),
            command_palette: crate::panels::command_palette::CommandPaletteState::default(),
            keyboard_shortcuts: crate::panels::keyboard_shortcuts::KeyboardShortcutsDialog::default(),
            palette_tasks: None,
            palette_run_configs: Vec::new(),
            drafts_written_at: 0.0,
            pending_drafts: Vec::new(),
            drafts: DraftWriter::default(),
            last_seen_project: None,
            recent_projects,
            trust,
            generate_dialog: None,
            generate_method_dialog: None,
            override_method_dialog: None,
            completion: None,
            hover: HoverState::default(),
            parameter_info: ParameterInfoState::default(),
            goto_definition: GotoDefinitionState::default(),
            peek: PeekState::default(),
            find_references: FindReferencesState::default(),
            rename_box: RenameBox::default(),
            type_rename: Default::default(),
            type_rename_dialog: Default::default(),
            rename: RenameState::default(),
            formatting: Default::default(),
            linting: Default::default(),
            code_action_gutter: CodeActionGutter::default(),
            pending_editor_input: Vec::new(),
            cached_clipboard_text: None,
            pending_navigation: None,
            pending_selection: None,
            pending_focus: None,
            side_panel: SidePanelState::default(),
            side_panel_width,
            side_panel_visible,
            ui_scale,
            bottom_dock,
            terminal_tab_showing_last_frame: false,
            source_control_visible,
            git_stage: GitStageState::default(),
            file_history: crate::panels::file_history::FileHistoryState::default(),
            build_state: build_panel::BuildState::waking(&cc.egui_ctx),
            profiler_state: crate::profiler_state::ProfilerState::default(),
            archived_tools: crate::archived_tools::ArchivedTools::default(),
            flame_graph: crate::widgets::flame_graph::FlameGraphState::default(),
            debug_state: debug_state::DebugState::default(),
            expression_inputs: Default::default(),
            terminal_sessions: Vec::new(),
            menu_bar: MenuBarState::default(),
            quick_switcher: QuickSwitcherState::default(),
            go_to_line: GoToLineDialog::default(),
            closing: closing::Closing::default(),
            go_to_file: GoToFileState::default(),
            search_panel: Default::default(),
            problems_panel: Default::default(),
            counterparts: Default::default(),
            http_routes: HttpRoutesState::default(),
            component_map: Default::default(),
            run_configs_dialog: RunConfigsDialogState::default(),
            exception_classes: ExceptionClassesDialog::default(),
            last_launch: None,
            project_settings_ui: ProjectSettingsState::default(),
            editor_font,
            font_size,
            wheel_font_zoom: Default::default(),
            editor_windows: Default::default(),
            dark_mode,
            indent_settings,
            view_settings,
            custom_templates,
            zen_mode: false,
            last_error,
            file_watcher,
            file_event_rx,
            disk_changes: Default::default(),
            watched_dirs: HashSet::new(),
            external_conflicts: HashSet::new(),
            externally_deleted: HashSet::new(),
            static_analysis: StaticAnalysisState::default(),
            config_properties: ConfigPropertiesState::default(),
            external_tool_paths,
            auto_save_settings,
            tree_refresh_due: None,
            tree_refresh_rx: None,
            save_options,
            lsp_settings,
            lsp: LspState::default(),
            lsp_servers: LspServersState::default(),
            runtimes,
            runtimes_ui: RuntimesState::default(),
            source_set_cache: std::cell::RefCell::new(None),
            extensions_ui: ExtensionsState::new(
                fg_languages::shipped_extensions(),
                installed_dir.as_deref().map(fg_languages::installed_extensions).unwrap_or_default(),
                &installed_problems,
                disabled_extensions,
                installed_dir.clone(),
            ),
            new_project_wizard: NewProjectWizardState::default(),
            auto_save_state: AutoSaveState::default(),
            diff: DiffState::default(),
        };
        app.extensions_ui.restore_index_address(cc.storage);

        // A resumed-open terminal panel has no session of its own yet (a
        // real child process can't be persisted/restored) — spawn one right
        // away, the same "opening the terminal starts a shell" convention
        // `Ctrl+\``'s own handler already uses, so the panel resumes to a
        // working terminal instead of the empty "No terminal session" state.
        if app.bottom_dock.shows(BottomTab::Terminal) {
            new_terminal_session(
                &mut app.state,
                &mut app.terminal_sessions,
                &cc.egui_ctx,
                &mut app.last_error,
            );
        }
        // Same "resumed already open" gap the terminal panel above just
        // fixed, for the Source Control panel: `FoxGardenApp::ui`'s own
        // `!source_control_was_visible` transition check only fires when
        // the panel goes from closed to open *during* a run, so a session
        // that starts with it already open (restored from `persist_
        // settings` below) would otherwise sit there showing a stale empty
        // list until the user manually hit Refresh — a real bug reported
        // against the very first version of this panel.
        if app.source_control_visible
            && let Some(root) = app.state.project.as_ref().map(|p| p.root.clone())
        {
            app.git_stage.refresh(root.clone());
            app.git_stage.load_committer_first_name(&root);
        }
        app
    }
}

/// Moves whatever failed this frame into the toast stack.
///
/// These used to be a modal, which meant a language server dying in the
/// background, or a `git` refresh failing, stole focus mid-keystroke and
/// had to be dismissed before typing could continue. None of them are
/// questions — the modals that remain (reload-or-keep, confirm delete,
/// save-before-closing) are the ones that actually need an answer.
///
/// One toast per line, since `errors::report` accumulates several failures
/// into one string.
fn drain_errors_into_toasts(last_error: &mut Option<String>, toasts: &mut crate::toasts::Toasts) {
    let Some(message) = last_error.take() else {
        return;
    };
    for line in message.lines() {
        toasts.push(line.to_string());
    }
}

impl eframe::App for FoxGardenApp {
    /// Runs for a minimized window too, for which `ui` does not.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.hold_closing(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let is_back = self.editor_windows.follow_focus(ui.ctx(), &mut self.state);
        if is_back && ui.memory(|memory| memory.focused().is_none()) {
            // Its own keys took the focus while another window was used.
            let shown = self.state.active_tab.map(|tab| self.state.open_tabs[tab].path.clone());
            self.pending_focus = self.pending_focus.take().or(shown);
        }
        let has_windows_keys = self.editor_windows.take_keys(ui.ctx());
        let (windows_zoom, is_window_active) = self.editor_windows.take_activity();
        self.font_size = self.wheel_font_zoom.apply(windows_zoom, self.font_size);

        self.handle_shortcuts(ui);

        // `i.time`/`i.focused`/`i.events` are read up front (frame-stable),
        // but the actual auto-save trigger check happens *after*
        // `follow_project` below, so it sees this frame's freshest
        // `external_conflicts` — a conflict banner that just appeared this
        // very frame must already suppress it, not wait a frame.
        let (now, focused, had_activity) = ui.input(|i| {
            let is_focused = i.focused || i.raw.viewports.values().any(|window| window.focused == Some(true));
            (i.time, is_focused, !i.events.is_empty())
        });
        if had_activity || is_window_active {
            self.auto_save_state.record_activity(now);
        }
        let auto_save_fired = self.auto_save_state.tick(self.auto_save_settings, focused, now);

        // Computed once and reused at every `git diff` trigger point below
        // (open/save/reload) — `None` when no project is open, in which
        // case each of those points is simply a no-op (nothing to diff
        // against).
        let diff_root = self.state.project.as_ref().map(|p| p.root.clone());

        self.follow_project(ui, now, &diff_root);
        // Before the dock is painted: a recording that is over opens its tab, and
        // no later frame is asked for.
        self.poll_profiler();

        if auto_save_fired {
            // A file that changed may be in conflict too, once it is read.
            let kept = self.external_conflicts.iter().chain(self.disk_changes.unread()).cloned().collect();
            tabs::save_all_dirty_tabs(
                ui.ctx(),
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &kept,
                &self.save_options,
            );
        }

        // Resolved here, once per frame, ahead of `tabs::show` below so its
        // own `jump_to_char` reflects whatever a popup pick set last frame
        // (`http_routes::show`, further down this same function, is
        // what actually sets `pending_navigation` — see its own call site).
        let jump_target = resolve_pending_navigation(&self.state, &mut self.pending_navigation);
        if let Some((path, char_offset)) = &jump_target {
            match self.pending_selection.take().filter(|(selected, _)| selected == path) {
                Some((_, length)) => {
                    let len_chars = self.state.find_tab(path).map_or(0, |i| self.state.open_tabs[i].buffer.len_chars());
                    let end = (char_offset + length).min(len_chars);
                    crate::widgets::editor::select_range(ui.ctx(), path, *char_offset, end);
                }
                None => jump_to(ui.ctx(), path, *char_offset),
            }
        }
        // What is under a dialog cannot have the keyboard, nor in the frame after
        // the dialog was closed: until then it is waited for. egui paints two
        // frames for each one asked for.
        let is_free = ui.memory(|memory| memory.top_modal_layer().is_none());
        let pending_focus = if is_free { self.pending_focus.take() } else { None };
        let is_focus_asked = jump_target.is_some() || pending_focus.is_some();
        if let Some(path) = pending_focus {
            let focused = self.state.focused_pane();
            let is_there = self.state.pane_active(focused).is_some_and(|active| self.state.open_tabs[active].path == path);
            crate::widgets::editor::focus(ui.ctx(), &path, if is_there { focused } else { 0 });
        }
        if is_focus_asked && self.state.is_window_used() && !ui.ctx().embed_viewports() {
            // The keyboard is with that window, which focuses its own editor.
            ui.memory_mut(|memory| memory.stop_text_input());
        }

        let mut menu_outcome = menu_bar::MenuBarOutcome::default();

        let can_run_again = self.can_run_again();

        // Compared against `self.source_control_visible` after `menu_bar::
        // show` runs (which mutates it directly, same "one flag, two
        // triggers" shape every other View checkbox here already uses) to
        // detect a false -> true transition — the panel has no saved
        // status to resume (unlike the terminal panel's session), so
        // opening it needs an explicit first `git status` to have anything
        // to show at all.
        let source_control_was_visible = self.source_control_visible;

        let is_picked = self.show_command_palette(ui, &mut menu_outcome);
        self.handle_command_keys(ui.ctx(), &mut menu_outcome);
        let (asked, debug_toolbar_outcome) = self.show_panels(
            ui,
            &mut menu_outcome,
            is_picked,
            can_run_again,
            source_control_was_visible,
            &diff_root,
        );

        let rebuild_request = self.answer_panels(ui, asked, &menu_outcome, now, &diff_root);
        self.answer_run_requests(ui, &mut menu_outcome, rebuild_request);
        self.answer_debug_toolbar(&debug_toolbar_outcome);
        self.answer_settings_requests(ui.ctx(), &menu_outcome);
        self.poll_background_work(ui, &diff_root);

        self.show_editors(ui, menu_outcome, jump_target);
        self.answer_editors(ui, &diff_root);

        // The frame's own `Ctrl+S`/File > Save/close-confirmation-modal
        // Save/right-click Save/auto-save outcomes have all already landed
        // by now (every one of them happens inside `tabs::show` above, or —
        // for auto-save — earlier this same frame) — this is what lets
        // `check_for_saves`'s dirty-transition check see the *post*-save
        // state and fire for whichever of those actually happened, without
        // any of those save call sites needing to know this feature exists.
        self.diff.check_for_saves(&self.state, diff_root.as_deref());

        self.show_dialogs(ui, &diff_root);
        self.show_closing_question(ui);

        // A project opened during this frame is acted on by the next one.
        if self.state.project.as_ref().map(|project| &project.root) != self.last_seen_project.as_ref() {
            ui.ctx().request_repaint();
        }

        self.show_draft_restore_prompt(ui);
        self.discard_settled_drafts();
        drain_errors_into_toasts(&mut self.last_error, &mut self.toasts);
        self.toasts.show(ui);

        // A dialog or a list that a key pressed in another window opened here.
        let wants_keys = ui.memory(|memory| memory.top_modal_layer().is_some() || memory.focused().is_some());
        if has_windows_keys && wants_keys && self.state.is_window_used() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
        } else {
            self.editor_windows.follow_state(ui.ctx(), &self.state);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        persist_session(storage, &self.state, &self.recent_projects);
        self.trust.persist(storage);
        persist_settings(
            storage,
            self.editor_font,
            self.font_size,
            self.dark_mode,
            self.indent_settings,
            self.view_settings,
            self.side_panel_width,
            self.side_panel_visible,
            self.ui_scale,
            self.bottom_dock,
            self.source_control_visible,
            &self.custom_templates,
            &self.external_tool_paths,
            &self.state.languages,
            self.auto_save_settings,
            &self.save_options,
            &self.lsp_settings,
            &self.runtimes,
        );
        extensions_ui::persist_disabled(storage, self.extensions_ui.disabled());
        self.extensions_ui.persist_index_address(storage);
        crate::keymap::persist(storage);
    }

    /// Stop anything that would otherwise outlive the window on quit. A
    /// running Docker container/stack (`PLAN.md` Track 14 Phase 2) lives on
    /// the daemon, not as our child process, so closing the window doesn't
    /// stop it — `BuildState::shutdown` sends the daemon the `docker stop`/
    /// `compose down` and waits for it here, before the process goes away.
    /// The debug session gets the same courtesy (its own launched debuggee
    /// VM is a real child that should not be left running detached).
    /// What was typed since the last draft is kept as well.
    fn on_exit(&mut self) {
        self.write_drafts();
        self.build_state.shutdown();
        self.debug_state.stop();
        self.drafts.finish();
    }
}

#[cfg(test)]
mod app_test;

#[cfg(test)]
mod e2e_test;
