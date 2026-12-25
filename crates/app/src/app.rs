use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use fg_core::{ClosedBreakpoints, EditorState, Language, RunConfigKind};
use fg_i18n::{msg, t};
use notify::Watcher;
use ropey::Rope;
use syntax::IncrementalParser;

use crate::shortcut;
use crate::auto_save::{AutoSaveMode, AutoSaveSettings, AutoSaveState};
use crate::debug_state;
use crate::file_watch::{self, ReconcileOutcome};
use crate::goto_definition::{GotoDefinitionState, Target as GotoDefinitionTarget};
use crate::runtime_inventory::{self, RuntimeInventories};
use crate::lsp_settings::LspSettings;
#[cfg(test)]
use crate::lsp_settings::ServerSettings;
use crate::lsp_state::LspState;
use crate::panels::bottom_dock::{self, BottomDock, BottomTab};
use crate::panels::build_panel::{self, BuildPanelAction};
use crate::panels::debug_panel;
use crate::panels::debug_toolbar;
use crate::panels::exception_classes::{self, ExceptionClassesDialog};
use crate::panels::exception_filters;
use crate::panels::git_diff::DiffState;
use crate::panels::git_stage::{self, GitStageState};
use crate::panels::go_to_file::{self, GoToFileState};
use crate::panels::extensions::{self as extensions_ui, ExtensionsState};
use crate::panels::runtimes::{self as runtimes_ui, RuntimesState};
use crate::panels::lsp_servers::{self, LspServersState};
use crate::panels::menu_bar::{self, MenuBarState};
use crate::panels::new_project::{self, NewProjectWizardState};
use crate::panels::quick_switcher::{self, QuickSwitcherState};
use crate::panels::project_settings::{self as project_settings_ui, ProjectSettingsState};
use crate::panels::run_configs::{self, RunConfigsDialogState};
use crate::panels::side_panel::{self, SidePanelState};
use crate::panels::config_properties::ConfigPropertiesState;
use crate::panels::http_routes::{self, HttpRoutesState};
use crate::panels::static_analysis::{self, ExternalToolPaths, StaticAnalysisState};
use crate::panels::status_bar;
use crate::panels::tabs;
use crate::panels::terminal_panel;
use crate::pty_session::PtySession;
use crate::rename::RenameState;
use crate::style::fonts::EditorFont;
use crate::style::indent::IndentSettings;
use crate::style::theme;
use crate::style::view::ViewSettings;
use crate::widgets::editor::{
    CodeActionGutter, CompletionState, FindMode, FindReferencesState, GenerateAccessorsDialog, GenerateMethodDialog, HoverState, ParameterInfoState,
    OverrideMethodDialog, PeekState, QuickFix, RenameBox, UserTemplates, jump_to,
};
use crate::widgets::modal::show_modal;
use crate::workspace_edit::ProjectFixOutcome;

const LAST_PROJECT_KEY: &str = "last_project";
/// Newline-joined roots of previously opened projects, most recent first —
/// what the welcome screen offers. Same newline encoding (and same reason)
/// as `OPEN_TABS_KEY`.
const RECENT_PROJECTS_KEY: &str = "recent_projects";
/// Newline-joined absolute paths of the tabs that were open at last exit, in
/// tab order. Newline-joined rather than a structured format since neither
/// `eframe::Storage` nor this crate currently pulls in `serde` — a file path
/// can't itself contain a `\n`, so this is an unambiguous, dependency-free
/// encoding.
const OPEN_TABS_KEY: &str = "open_tabs";
/// The path of whichever tab was focused at last exit, so restoring session
/// doesn't just reopen the same tabs but land on the first one arbitrarily.
const ACTIVE_TAB_KEY: &str = "active_tab";
/// Every file's breakpoints, of any project, as a JSON object by path.
const BREAKPOINTS_KEY: &str = "breakpoints";
/// The debugger's watched expressions, as JSON by project root.
const WATCHES_KEY: &str = "debug_watches";
/// The run configuration chosen in each project, as a JSON object by its root.
const CHOSEN_RUN_CONFIGS_KEY: &str = "chosen_run_configs";
/// The exceptions the debugger pauses on, as a JSON object by adapter.
const EXCEPTION_FILTERS_KEY: &str = "debug_exception_filters";
/// The only classes of them, as a JSON object by adapter, then by project.
const EXCEPTION_CLASSES_KEY: &str = "debug_exception_classes";

const EDITOR_FONT_KEY: &str = "editor_font";
const FONT_SIZE_KEY: &str = "font_size";
const DARK_MODE_KEY: &str = "dark_mode";
/// The UI language, as a `fg_i18n::Lang::tag` (`"pt-BR"`, `"en-US"`).
///
/// Absent until the user picks one in Settings > Language: an unset key
/// means "follow the system locale", which is what a fresh install does.
const LANGUAGE_KEY: &str = "language";
const INDENT_USE_TABS_KEY: &str = "indent_use_tabs";
const INDENT_WIDTH_KEY: &str = "indent_width";
const INDENT_DETECT_KEY: &str = "indent_detect";
const WORD_WRAP_KEY: &str = "word_wrap";
const SHOW_WHITESPACE_KEY: &str = "show_whitespace";
const SHOW_LINTER_PROBLEMS_KEY: &str = "show_linter_problems";
const SHOW_INDENT_GUIDES_KEY: &str = "show_indent_guides";
const SHOW_STICKY_SCROLL_KEY: &str = "show_sticky_scroll";
const CURSOR_BLINK_KEY: &str = "cursor_blink";
const SHOW_EDITOR_OUTLINE_KEY: &str = "show_editor_outline";
const SHOW_INLINE_BLAME_KEY: &str = "show_inline_blame";
/// Pre-dock keys, still *read* so an existing install's open terminal/build
/// panel survives the upgrade to the tabbed dock (`panels::bottom_dock`);
/// nothing writes them any more — see `restore_settings`/`persist_settings`.
const TERMINAL_PANEL_VISIBLE_KEY: &str = "terminal_panel_visible";
const BUILD_PANEL_VISIBLE_KEY: &str = "build_panel_visible";
const UI_SCALE_KEY: &str = "ui_scale";
const BOTTOM_DOCK_OPEN_KEY: &str = "bottom_dock_open";
const BOTTOM_DOCK_TAB_KEY: &str = "bottom_dock_tab";
const SOURCE_CONTROL_PANEL_VISIBLE_KEY: &str = "source_control_panel_visible";
const SIDE_PANEL_WIDTH_KEY: &str = "side_panel_width";
const SIDE_PANEL_VISIBLE_KEY: &str = "side_panel_visible";
const CUSTOM_GLOBAL_TEMPLATES_KEY: &str = "custom_global_templates";
const AUTO_SAVE_ENABLED_KEY: &str = "auto_save_enabled";
const AUTO_SAVE_MODE_KEY: &str = "auto_save_mode";
const AUTO_SAVE_IDLE_SECONDS_KEY: &str = "auto_save_idle_seconds";
/// Settings > Trim Trailing Whitespace on Save. Absent (a fresh install)
/// means on, matching what saving always did before this became a choice.
const TRIM_TRAILING_WHITESPACE_KEY: &str = "trim_trailing_whitespace_on_save";
/// Settings > Insert Final Newline on Save. Absent means on.
const INSERT_FINAL_NEWLINE_KEY: &str = "insert_final_newline_on_save";
const FORMAT_ON_SAVE_KEY: &str = "format_on_save";

/// Settings' checkbox for an extension's save action `id`, stored as
/// `"true"`/`"false"`. Absent means the action's own default.
fn save_action_key(id: &str) -> String {
    format!("save_action.{id}")
}
/// `AUTO_SAVE_MODE_KEY`'s persisted value for `AutoSaveMode::OnFocusLoss` —
/// an explicit string rather than `{:?}`, so a future `Debug` reformat
/// (e.g. renaming the variant) can't silently change what's on disk and
/// break restoring an existing install's choice.
const AUTO_SAVE_MODE_ON_FOCUS_LOSS: &str = "on_focus_loss";
const AUTO_SAVE_MODE_AFTER_IDLE: &str = "after_idle";
const LSP_ENABLED_KEY: &str = "lsp_enabled";

/// The editor's default code-font point size, before any Settings > Font
/// Size adjustment.
const DEFAULT_FONT_SIZE: f32 = 14.0;
/// Matches `egui::Visuals::default()`'s own `dark_mode: true` — the
/// out-of-the-box theme before any Settings > Theme choice or persisted
/// setting overrides it.
const DEFAULT_DARK_MODE: bool = true;
/// Matches `egui::Panel::left`'s own built-in default outer width, so a
/// fresh install (no persisted `SIDE_PANEL_WIDTH_KEY` yet) looks exactly as
/// if this app had never overridden it.
const DEFAULT_SIDE_PANEL_WIDTH: f32 = 200.0;

/// How long the project tree waits for filesystem events to stop arriving
/// before rebuilding itself. One external action (`git checkout`, an
/// unzip, a build that writes into a watched source folder) produces many
/// individual events; rebuilding per event would walk the whole project
/// repeatedly for what the user experiences as a single change.
const TREE_REFRESH_DEBOUNCE_SECONDS: f64 = 0.3;

/// How often unsaved buffers are copied into `.foxgarden/drafts/`. Short
/// enough that a crash costs seconds of typing rather than an afternoon,
/// long enough that a burst of keystrokes doesn't turn into a burst of
/// writes — the drafts are a safety net, not a second save path.
const DRAFT_INTERVAL_SECONDS: f64 = 5.0;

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
    /// The files with a draft, each after its project's root: a draft goes as
    /// soon as its file is saved or its tab closed (`discard_settled_drafts`).
    drafted: Vec<(PathBuf, PathBuf)>,
    /// The project root the last frame saw: another one now means a project
    /// was just opened.
    last_seen_project: Option<PathBuf>,
    /// Project roots opened before, most recent first — offered on the
    /// welcome screen and persisted across restarts.
    recent_projects: Vec<PathBuf>,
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
    /// `Ctrl+P`'s fuzzy-file-open popup.
    go_to_file: GoToFileState,
    search_panel: crate::panels::search_panel::SearchPanelState,
    problems_panel: crate::panels::problems::ProblemsPanelState,
    /// The picker for a declaration with several `expect`/`actual`
    /// counterparts (`Command::GoToCounterpart`).
    counterparts: crate::panels::counterparts::CounterpartsState,
    /// `Ctrl+Shift+E`'s HTTP route map popup.
    http_routes: HttpRoutesState,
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
    /// User-added live templates (Help > Live Templates…), alongside the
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
    /// here once per frame (`process_file_events`), never blocking.
    file_event_rx: std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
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

/// Opens `path` in a new tab (or focuses its existing tab, via
/// `EditorState::open_tab`'s own dedup), surfacing any failure through
/// `last_error`. Shared by the side panel's "open a file from the tree"
/// outcome and the recent-files quick switcher (`Ctrl+E`) — both just want
/// "open this path, tell the user if it didn't work," identically. Also
/// kicks off a `git diff` for the newly-opened tab (`PLAN.md` Track 9 Phase
/// 1's "on open" trigger) — a no-op when `diff_root` is `None` (no project
/// open). Deliberately unconditional, even when `open_tab` just focused an
/// *already*-open tab rather than truly opening a new one: cheap enough to
/// re-run, and simpler than threading a "was this actually new" flag out of
/// `EditorState::open_tab`'s own dedup just to skip it.
/// Opens `path` in a tab and hands back its index — the piece of
/// `open_path` a draft restore needs (it has to write into the buffer
/// afterwards) without the diff/error plumbing that isn't relevant when the
/// file is about to be overwritten from a draft anyway.
fn open_path_for_draft(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    path: PathBuf,
) -> Option<usize> {
    let index = state.open_tab(path).ok()?;
    if index == parsers.len() {
        let parser = tabs::open_parser_for(&mut state.open_tabs[index]);
        parsers.push(parser);
    }
    Some(index)
}

fn open_path(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    last_error: &mut Option<String>,
    diff: &mut DiffState,
    diff_root: Option<PathBuf>,
    path: PathBuf,
) {
    match state.open_tab(path) {
        Ok(index) => {
            if index == parsers.len() {
                let parser = tabs::open_parser_for(&mut state.open_tabs[index]);
                parsers.push(parser);
            }
            if let Some(root) = diff_root {
                diff.run(state.open_tabs[index].path.clone(), root);
            }
        }
        Err(err) => {
            // Both variants carry their own `PathBuf`, so the display string
            // is built here in the failure arm only, instead of
            // unconditionally before the match on every open attempt.
            let message = match &err {
                fg_core::OpenDocumentError::Binary(path) => msg::couldnt_open_not_text(&path.display().to_string()),
                fg_core::OpenDocumentError::Io(path, e) => {
                    msg::couldnt_open(&path.display().to_string(), &e.to_string())
                }
            };
            crate::errors::report(last_error, message);
        }
    }
}

/// Spawns a new pty session (the open project's root as its cwd, if any)
/// and, only once that succeeds, appends a matching `TerminalTab` — keeping
/// `sessions` and `state.terminal_tabs` index-aligned the same way
/// `open_path` keeps `parsers` aligned with `open_tabs`. A spawn failure
/// (no shell found, pty allocation failed, ...) surfaces through
/// `last_error` instead of leaving a `TerminalTab` with no real session
/// behind it.
fn new_terminal_session(
    state: &mut EditorState,
    sessions: &mut Vec<PtySession>,
    ctx: &egui::Context,
    last_error: &mut Option<String>,
) {
    let cwd = state.project.as_ref().map(|project| project.root.clone());
    match PtySession::spawn(cwd.as_deref(), ctx.clone()) {
        Ok(session) => {
            sessions.push(session);
            state.new_terminal_tab();
        }
        Err(err) => crate::errors::report(last_error, msg::failed_to_start_terminal(&err.to_string())),
    }
}

/// Removes both the session at `index` (dropping it kills its child
/// process, see `PtySession`'s own `Drop`) and its `TerminalTab`, together —
/// same index-aligned-removal shape `new_terminal_session` uses on the way
/// in.
fn close_terminal_session(state: &mut EditorState, sessions: &mut Vec<PtySession>, index: usize) {
    if index < sessions.len() {
        sessions.remove(index);
    }
    state.close_terminal_tab(index);
}

/// Resolves `pending_navigation` (the HTTP route map's jump-to-handler) once its target document is open: converts the byte
/// offset to a char offset via that document's buffer, clears the field, and
/// returns `(path, char_offset)` for the caller to act on. `None` if there's
/// nothing pending, or the target document isn't open yet — left pending for
/// a later frame to retry, though in practice `open_path` always opens it
/// synchronously before this ever runs, so that path doesn't currently
/// happen.
fn resolve_pending_navigation(
    state: &EditorState,
    pending_navigation: &mut Option<(PathBuf, usize)>,
) -> Option<(PathBuf, usize)> {
    let (path, byte) = pending_navigation.clone()?;
    let doc = state.open_tabs.iter().find(|d| d.path == path)?;
    // `byte` was resolved against the target buffer's text at the moment
    // the navigation was queued; an edit (this document's own, or an
    // external reload) landing before this frame gets to resolve it can
    // shrink the buffer out from under that offset. `Rope::byte_to_char`
    // panics on an out-of-bounds offset, so clamp to the buffer's current
    // length first — same defensive clamp `build_click`'s own line/column
    // resolution already applies for the identical "stale target" shape.
    let byte = byte.min(doc.buffer.len_bytes());
    let char_offset = doc.buffer.byte_to_char(byte);
    *pending_navigation = None;
    Some((path, char_offset))
}

/// Closes every open tab whose path is `path` itself or starts inside it,
/// keeping `parsers` in lockstep — used when `path` was deleted out from
/// under the tree. A directory delete removes every file beneath it (via
/// `remove_dir_all`), so every tab pointing anywhere under it needs to
/// close, not just one pointing at `path` exactly; a plain file delete is
/// just the case where the only tab that can match is `path` itself.
/// Iterates back-to-front so removing an index never shifts the position
/// of one still to be checked.
fn close_tabs_under(state: &mut EditorState, parsers: &mut Vec<Option<IncrementalParser>>, path: &Path) {
    for index in (0..state.open_tabs.len()).rev() {
        if state.open_tabs[index].path().starts_with(path) {
            state.close_tab(index);
            parsers.remove(index);
        }
    }
    state.move_closed_breakpoints(path, None);
}

/// Repoints every open tab under `old` to the equivalent path under `new`,
/// recreating each one's parser if the rename changed its language —
/// including to or from no language at all (e.g. `.java` -> `.kt`, or
/// `.java` -> `.txt`). A directory rename moves every file beneath it, so
/// every tab pointing anywhere under `old` needs repointing; `strip_prefix`
/// against a tab whose path *is* `old` (the plain file-rename case) yields
/// an empty suffix. `new.join(suffix)` on an empty suffix is *not* simply
/// `new`: it appends a trailing separator (e.g. `new/`), which `PathBuf`'s
/// `==` treats as equal to `new` but which the OS does not — a later
/// `std::fs::write` to that path fails with "Is a directory", since a
/// trailing separator tells the OS the path must resolve to one. So the
/// empty-suffix case is handled separately, without going through `join` at
/// all.
fn handle_rename(state: &mut EditorState, parsers: &mut [Option<IncrementalParser>], old: &Path, new: &Path) {
    state.move_closed_breakpoints(old, Some(new));
    // Split-borrowed so the loop below can read the language registry
    // while holding `open_tabs` mutably — they are separate fields, but
    // only an explicit destructure tells the borrow checker that.
    let EditorState {
        languages, open_tabs, ..
    } = state;
    for (index, doc) in open_tabs.iter_mut().enumerate() {
        let Ok(suffix) = doc.path().strip_prefix(old) else {
            continue;
        };
        let new_path = if suffix.as_os_str().is_empty() {
            new.to_path_buf()
        } else {
            new.join(suffix)
        };
        doc.path = new_path.clone();

        let new_language = languages
            .language_for_path(&new_path)
            .map(|registered| Language::new(registered.static_id));
        if new_language != doc.language {
            doc.language = new_language;
            parsers[index] = tabs::open_parser_for(doc);
        }
    }
}

/// Replaces tab `index`'s buffer with `new_content` (an external change
/// `file_watch::ReconcileOutcome::ReloadTransparently` cleared to reload, or
/// the external-change banner's manual "Reload" button) and gives it a
/// fresh parser — the same "content changed out from under the existing
/// tree, start over" move `handle_rename` already makes for a rename that
/// changes a file's language, and every brand-new tab open already makes
/// for its very first parse. Also kicks off a fresh `git diff`
/// unconditionally (`PLAN.md` Track 9 Phase 1's "on reload" trigger, a
/// no-op when `diff_root` is `None`) — `panels::git_diff::DiffState::
/// check_for_saves`'s own dirty-transition heuristic already happens to
/// catch the manual-Reload case (discarding local edits is itself a dirty
/// -> clean transition) but *not* this transparent-auto-reload case (never
/// dirty before or after, since it only fires when there were no local
/// edits to begin with), so this explicit call is what actually covers it;
/// re-running for the manual-Reload case too is harmless, just redundant.
fn reload_tab_from_disk(
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    index: usize,
    new_content: &str,
    diff: &mut DiffState,
    diff_root: Option<PathBuf>,
) {
    let doc = &mut state.open_tabs[index];
    let old_text = doc.buffer.to_string();
    let edit = syntax::diff_edit(&old_text, new_content);
    crate::widgets::editor::move_breakpoints(doc, &old_text, new_content, &edit);
    doc.buffer.replace(Rope::from_str(new_content));
    doc.saved_buffer = doc.buffer.rope().clone();
    doc.detected_indent = fg_core::detect_indent(new_content);
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    doc.lsp_save_pending = true;
    parsers[index] = tabs::open_parser_for(doc);
    if let Some(root) = diff_root {
        diff.run(doc.path.clone(), root);
    }
}

/// Adds/removes `watcher`'s directory watches to match whatever `state`'s
/// open tabs currently need (`file_watch::watched_dirs_for`), called once
/// a frame — cheap even every frame (a HashSet diff over, realistically, a
/// handful of paths), and simpler than trying to hook this into every
/// individual place a tab can open or close instead. A `watch`/`unwatch`
/// failure (a directory that vanished, permissions) is silently dropped
/// rather than surfaced through `last_error`: this runs unconditionally
/// every frame regardless of whether anything actually changed, so a
/// persistently-failing directory would otherwise spam the same error
/// every frame forever.
fn sync_watched_dirs(
    watcher: &mut Option<notify::RecommendedWatcher>,
    watched_dirs: &mut HashSet<PathBuf>,
    state: &EditorState,
) {
    let Some(watcher) = watcher else { return };
    let mut needed = file_watch::watched_dirs_for(state.open_tabs.iter().map(|doc| doc.path()));
    // Every directory the project tree shows, so a file created or deleted
    // outside FoxGarden (a `git checkout`, a `mvn archetype:generate`, an
    // editor in another window) updates the side panel instead of leaving
    // it quietly wrong until the user happens to do something that
    // refreshes it. `Project::directories` already excludes `target/`,
    // `.git/` and friends, so this doesn't register watches for build
    // churn.
    if let Some(project) = &state.project {
        needed.extend(project.directories());
    }
    for dir in needed.difference(watched_dirs) {
        let _ = watcher.watch(dir, notify::RecursiveMode::NonRecursive);
    }
    for dir in watched_dirs.difference(&needed) {
        let _ = watcher.unwatch(dir);
    }
    *watched_dirs = needed;
}

/// What a run in the build panel starts.
#[derive(Clone)]
enum Launch {
    /// A run configuration, or what a ▶ or the Run menu runs without one.
    Config(fg_core::RunConfig),
    /// One of the project's extra tasks.
    Task(fg_extension::ProjectTaskHandle),
}

impl Launch {
    /// The tests `filter` names, which failed in this run: with its variables
    /// and VM arguments.
    fn of_failed_tests(self, filter: String) -> Self {
        let (env, vm_args) = match self {
            Launch::Config(config) => (config.env, config.vm_args),
            Launch::Task(_) => Default::default(),
        };
        Launch::Config(fg_core::RunConfig { env, vm_args, ..fg_core::RunConfig::of_tests("", filter) })
    }
}

/// The last `Launch`, to be started once more.
#[derive(Clone)]
struct LastLaunch {
    root: PathBuf,
    tool: fg_extension::BuildToolHandle,
    what: Launch,
    debug: bool,
}

/// What `process_file_events` found beyond the open tabs it reconciled.
#[derive(Default)]
struct FileEvents {
    /// A file or folder appeared or went away.
    tree_changed: bool,
    /// Every file reported, open in a tab or not.
    changed: file_watch::ChangedFiles,
}

/// Drains every filesystem event `file_watcher` has queued since the last
/// frame, reconciling each one that touches an open tab
/// (`file_watch::reconcile`) — `try_recv` never blocks, so a frame with no
/// pending events costs one empty channel check. Paths outside any open
/// tab (most events, for a directory holding more than one file) are only
/// listed in the result; `find_tab` is the same "does this path have an open
/// tab" lookup every other path-driven outcome in this app already uses.
fn process_file_events(
    rx: &std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    external_conflicts: &mut HashSet<PathBuf>,
    externally_deleted: &mut HashSet<PathBuf>,
    diff: &mut DiffState,
    diff_root: Option<&Path>,
) -> FileEvents {
    let mut events = FileEvents::default();
    while let Ok(event_result) = rx.try_recv() {
        let Ok(event) = event_result else { continue };
        if !matches!(
            event.kind,
            notify::EventKind::Modify(_) | notify::EventKind::Create(_) | notify::EventKind::Remove(_)
        ) {
            continue;
        }
        // A create or delete changes the *shape* of the tree, so the side
        // panel needs rebuilding — including for paths with no open tab,
        // which is the common case (a file appearing in a folder nobody
        // has opened yet). A plain content modification never does.
        if matches!(event.kind, notify::EventKind::Create(_) | notify::EventKind::Remove(_)) {
            events.tree_changed = true;
        }
        let created = matches!(event.kind, notify::EventKind::Create(_));
        for path in &event.paths {
            *events.changed.entry(path.clone()).or_default() |= created;
            let Some(index) = state.find_tab(path) else {
                continue;
            };
            let disk_content = std::fs::read_to_string(path).ok();
            let doc = &state.open_tabs[index];
            let outcome = file_watch::reconcile(doc.is_dirty(), &doc.buffer.to_string(), disk_content.as_deref());

            match outcome {
                ReconcileOutcome::Unchanged => {
                    external_conflicts.remove(path);
                    externally_deleted.remove(path);
                }
                ReconcileOutcome::ReloadTransparently => {
                    reload_tab_from_disk(
                        state,
                        parsers,
                        index,
                        &disk_content.expect("Some per ReloadTransparently"),
                        diff,
                        diff_root.map(Path::to_path_buf),
                    );
                    external_conflicts.remove(path);
                    externally_deleted.remove(path);
                }
                ReconcileOutcome::Conflict => {
                    external_conflicts.insert(path.clone());
                }
                ReconcileOutcome::Deleted => {
                    externally_deleted.insert(path.clone());
                    external_conflicts.remove(path);
                }
            }
        }
    }
    // Once per file, however many events told of it.
    for path in events.changed.keys() {
        state.follow_closed_file(path);
    }
    events
}

/// Draws the "changed on disk" / "deleted on disk" banner for the active
/// tab, if it's flagged in either set — directly above the tab bar/editor,
/// inside the same `CentralPanel` (see `FoxGardenApp::ui`), rather than as
/// its own dialog: this is meant to read as "a heads-up about the file
/// you're already looking at," not an interruption that has to be
/// dismissed before continuing to work.
fn show_external_change_banner(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    external_conflicts: &mut HashSet<PathBuf>,
    externally_deleted: &mut HashSet<PathBuf>,
    diff: &mut DiffState,
) {
    let Some(active) = state.active_tab else {
        return;
    };
    let path = state.open_tabs[active].path().to_path_buf();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    if externally_deleted.contains(&path) {
        ui.horizontal(|ui| {
            ui.label(msg::file_deleted_on_disk(&name));
            if ui.button(t().common.dismiss).clicked() {
                externally_deleted.remove(&path);
            }
        });
        ui.separator();
    } else if external_conflicts.contains(&path) {
        ui.horizontal(|ui| {
            ui.label(msg::file_changed_on_disk(&name));
            if ui.button(t().common.reload).clicked() {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    // No explicit `git diff` trigger here — discarding
                    // local edits to match disk is itself a dirty -> clean
                    // transition, which `DiffState::check_for_saves`
                    // (called once per frame from `FoxGardenApp::ui`)
                    // already catches generically. See `reload_tab_from_
                    // disk`'s own doc comment.
                    reload_tab_from_disk(state, parsers, active, &content, diff, None);
                }
                external_conflicts.remove(&path);
            }
            if ui.button(t().common.keep_mine).clicked() {
                external_conflicts.remove(&path);
            }
        });
        ui.separator();
    }
}

/// Reopens whatever `persist_session` saved: the last project folder, its
/// open tabs (each given a parser, same as any other tab open), and which
/// one was focused. Free function (rather than inlined into `new`) so it's
/// testable against a fake `Storage` without needing a real
/// `eframe::CreationContext`, which isn't practically constructible in a
/// unit test.
fn restore_session(
    storage: &dyn eframe::Storage,
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    last_error: &mut Option<String>,
) {
    // Before the project, which finds its files' breakpoints again in what they
    // say now, and the tabs, each of which takes its own.
    if let Some(breakpoints) = storage.get_string(BREAKPOINTS_KEY) {
        state.closed_breakpoints = parse_breakpoints(&breakpoints);
    }

    if let Some(last_project) = storage.get_string(LAST_PROJECT_KEY) {
        let path = PathBuf::from(last_project);
        if path.is_dir()
            && let Err(err) = state.open_project(path)
        {
            crate::errors::report(last_error, msg::failed_to_reopen_last_project(&err.to_string()));
        }
    }

    if let Some(watches) = storage.get_string(WATCHES_KEY) {
        state.watches = serde_json::from_str(&watches).unwrap_or_default();
    }
    if let Some(filters) = storage.get_string(EXCEPTION_FILTERS_KEY) {
        state.exception_filters = serde_json::from_str(&filters).unwrap_or_default();
    }
    if let Some(classes) = storage.get_string(EXCEPTION_CLASSES_KEY) {
        state.exception_classes = serde_json::from_str(&classes).unwrap_or_default();
    }
    if let Some(chosen) = storage.get_string(CHOSEN_RUN_CONFIGS_KEY) {
        state.chosen_run_configs = serde_json::from_str(&chosen).unwrap_or_default();
    }

    if let Some(open_tabs) = storage.get_string(OPEN_TABS_KEY) {
        for path_str in open_tabs.lines() {
            let path = PathBuf::from(path_str);
            if !path.is_file() {
                // Deleted, moved, or on since-unmounted storage since last
                // exit — just skip it rather than surfacing an error for a
                // tab the user can't act on.
                continue;
            }
            match state.open_tab(path) {
                Ok(index) => {
                    if index == parsers.len() {
                        let doc = &mut state.open_tabs[index];
                        doc.read_only = crate::goto_definition::is_virtual_document(doc.path());
                        parsers.push(tabs::open_parser_for(doc));
                    }
                }
                Err(err) => crate::errors::report(last_error, msg::failed_to_reopen_tab(&err.to_string())),
            }
        }
    }

    if let Some(active_path) = storage.get_string(ACTIVE_TAB_KEY)
        && let Some(index) = state.find_tab(Path::new(&active_path))
    {
        state.focus_tab(index);
    }
}

/// The breakpoints `persist_session` stored. Those stored before the lines
/// they are on were kept with them are read too.
fn parse_breakpoints(stored: &str) -> BTreeMap<PathBuf, ClosedBreakpoints> {
    serde_json::from_str(stored).unwrap_or_else(|_| {
        let by_line_only: BTreeMap<PathBuf, fg_core::Breakpoints> = serde_json::from_str(stored).unwrap_or_default();
        by_line_only.into_iter().map(|(path, at)| (path, ClosedBreakpoints::without_text(at))).collect()
    })
}

/// Inverse of `restore_session`: writes the project folder, open tab paths
/// (in tab order), and the focused tab's path, so the next launch can
/// reconstruct the same session.
fn persist_session(storage: &mut dyn eframe::Storage, state: &EditorState, recent_projects: &[PathBuf]) {
    storage.set_string(
        RECENT_PROJECTS_KEY,
        recent_projects
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n"),
    );
    if let Some(project) = &state.project {
        storage.set_string(LAST_PROJECT_KEY, project.root.to_string_lossy().into_owned());
    }

    let open_tabs = state
        .open_tabs
        .iter()
        .map(|doc| doc.path().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    storage.set_string(OPEN_TABS_KEY, open_tabs);

    let active_tab = state
        .active_tab
        .and_then(|index| state.open_tabs.get(index))
        .map(|doc| doc.path().to_string_lossy().into_owned())
        .unwrap_or_default();
    storage.set_string(ACTIVE_TAB_KEY, active_tab);

    let open = state.open_tabs.iter().filter(|doc| !doc.breakpoints.is_empty()).map(|doc| {
        let breakpoints = ClosedBreakpoints::new(doc.breakpoints.clone(), &doc.buffer.to_string());
        (doc.path.to_string_lossy(), Cow::Owned(breakpoints))
    });
    let closed = state.closed_breakpoints.iter();
    let breakpoints: BTreeMap<_, _> =
        open.chain(closed.map(|(path, closed)| (path.to_string_lossy(), Cow::Borrowed(closed)))).collect();
    storage.set_string(BREAKPOINTS_KEY, serde_json::to_string(&breakpoints).unwrap_or_default());

    let by_project = |lists: &BTreeMap<PathBuf, Vec<String>>| {
        let lists = lists.iter().filter(|(_, list)| !list.is_empty());
        lists.map(|(root, list)| (root.to_string_lossy().into_owned(), list.clone())).collect::<BTreeMap<_, _>>()
    };
    storage.set_string(WATCHES_KEY, serde_json::to_string(&by_project(&state.watches)).unwrap_or_default());

    storage.set_string(EXCEPTION_FILTERS_KEY, serde_json::to_string(&state.exception_filters).unwrap_or_default());
    let classes: BTreeMap<_, _> = state.exception_classes.iter().map(|(adapter, classes)| (adapter, by_project(classes))).collect();
    storage.set_string(EXCEPTION_CLASSES_KEY, serde_json::to_string(&classes).unwrap_or_default());

    let chosen: BTreeMap<_, _> =
        state.chosen_run_configs.iter().map(|(root, name)| (root.to_string_lossy(), name)).collect();
    storage.set_string(CHOSEN_RUN_CONFIGS_KEY, serde_json::to_string(&chosen).unwrap_or_default());
}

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
fn stored_language(storage: Option<&dyn eframe::Storage>) -> Option<fg_i18n::Lang> {
    storage
        .and_then(|storage| storage.get_string(LANGUAGE_KEY))
        .and_then(|tag| fg_i18n::Lang::from_tag(&tag))
}

/// Keeps an interface scale inside what Settings > Accessibility… itself
/// offers — a hand-edited settings file, or a `Ctrl+=` held down past the
/// top of the range, can otherwise produce a zoom nothing on screen is
/// usable at (and which the user would then have to edit the settings file
/// to escape from, the menu being unreadable).
fn clamp_ui_scale(scale: f32) -> f32 {
    scale.clamp(*menu_bar::UI_SCALE_RANGE.start(), *menu_bar::UI_SCALE_RANGE.end())
}

/// Restores the bottom dock (`panels::bottom_dock`), including the
/// one-way migration off the three separate `*_panel_visible` flags that
/// preceded it.
///
/// An install upgrading into the dock has no `BOTTOM_DOCK_*` keys but may
/// well have a terminal or build panel saved as open, and silently
/// swallowing that would read as "the upgrade closed my terminal". So the
/// legacy keys decide both halves when the new ones are absent: open if
/// *either* old panel was, on the Terminal tab if that one was open (it
/// owned the shortcut, so it's the likelier of the two to have been the one
/// in use) and the Build tab otherwise. The profiler had no persisted flag
/// of its own to migrate — it only ever opened itself when a capture
/// landed.
fn restore_bottom_dock(storage: &dyn eframe::Storage) -> BottomDock {
    if let Some(open) = storage.get_string(BOTTOM_DOCK_OPEN_KEY) {
        let active = storage
            .get_string(BOTTOM_DOCK_TAB_KEY)
            .and_then(|tab| BottomTab::from_key(&tab))
            .unwrap_or_default();
        return BottomDock::restored(open == "true", active);
    }
    let terminal_was_open = storage
        .get_string(TERMINAL_PANEL_VISIBLE_KEY)
        .is_some_and(|v| v == "true");
    let build_was_open = storage.get_string(BUILD_PANEL_VISIBLE_KEY).is_some_and(|v| v == "true");
    let active = if terminal_was_open {
        BottomTab::Terminal
    } else {
        BottomTab::Build
    };
    BottomDock::restored(terminal_was_open || build_was_open, active)
}

/// The storage key a language's user live templates are saved under. The
/// shipped languages keep the keys older builds wrote (`custom_java_templates`).
fn custom_templates_key(language_id: &str) -> String {
    format!("custom_{language_id}_templates")
}

#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is an independently-owned Settings value restored from its own storage key, not a bundle waiting to be a struct — same shape and reasoning as menu_bar::show's own allowance"
)]
fn restore_settings(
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
    *bottom_dock = restore_bottom_dock(storage);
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

/// The storage keys of one language server's settings: `lsp_<id>_binary` and
/// friends with `-` as `_`, which spells exactly the keys the first two
/// servers (the JVM ones) always used. The runtime home keeps its original `_java_home` suffix so
/// an existing install's choice survives the move to per-server settings.
struct LspServerKeys {
    binary: String,
    installed_version: String,
    runtime_home: String,
}

fn lsp_server_keys(server_id: &str) -> LspServerKeys {
    let stem = format!("lsp_{}", server_id.replace('-', "_"));
    LspServerKeys {
        binary: format!("{stem}_binary"),
        installed_version: format!("{stem}_installed_version"),
        // The key keeps the name it had when only a JVM server used it, so a
        // stored setting still reads.
        runtime_home: format!("{stem}_java_home"),
    }
}

/// Inverse of `restore_settings`.
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is an independently-owned Settings value written to its own storage key, not a bundle waiting to be a struct — same shape and reasoning as restore_settings' own allowance"
)]
fn persist_settings(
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
    for server in languages.language_servers() {
        let keys = lsp_server_keys(&server.id);
        let configured = lsp_settings.servers.get(&server.id).cloned().unwrap_or_default();
        storage.set_string(&keys.binary, configured.binary);
        storage.set_string(&keys.installed_version, configured.installed_version);
        if server.host_runtime.is_some() {
            storage.set_string(&keys.runtime_home, configured.runtime_home);
        }
    }
    for (kind, inventory) in runtimes {
        runtime_inventory::persist(storage, kind, inventory);
    }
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

        if let Some(storage) = cc.storage {
            if let Some(stored) = storage.get_string(RECENT_PROJECTS_KEY) {
                recent_projects = stored.lines().map(PathBuf::from).filter(|path| path.is_dir()).collect();
            }
            restore_session(storage, &mut state, &mut parsers, &mut last_error);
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
            palette_tasks: None,
            palette_run_configs: Vec::new(),
            drafts_written_at: 0.0,
            pending_drafts: Vec::new(),
            drafted: Vec::new(),
            last_seen_project: None,
            recent_projects,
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
            build_state: build_panel::BuildState::default(),
            profiler_state: crate::profiler_state::ProfilerState::default(),
            flame_graph: crate::widgets::flame_graph::FlameGraphState::default(),
            debug_state: debug_state::DebugState::default(),
            expression_inputs: Default::default(),
            terminal_sessions: Vec::new(),
            menu_bar: MenuBarState::default(),
            quick_switcher: QuickSwitcherState::default(),
            go_to_file: GoToFileState::default(),
            search_panel: Default::default(),
            problems_panel: Default::default(),
            counterparts: Default::default(),
            http_routes: HttpRoutesState::default(),
            run_configs_dialog: RunConfigsDialogState::default(),
            exception_classes: ExceptionClassesDialog::default(),
            last_launch: None,
            project_settings_ui: ProjectSettingsState::default(),
            editor_font,
            font_size,
            wheel_font_zoom: Default::default(),
            dark_mode,
            indent_settings,
            view_settings,
            custom_templates,
            zen_mode: false,
            last_error,
            file_watcher,
            file_event_rx,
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

impl FoxGardenApp {
    /// What the status bar reports about the active tab: where the caret
    /// is, what the file is, how it indents, and how many problems it has.
    ///
    /// The caret lives in the editor widget's own persisted state (it is
    /// the widget, not the document, that owns a cursor), so this reads it
    /// back through `text_area::peek_caret` rather than duplicating it on
    /// `Document`. `None` when no tab is open — the bar then shows only
    /// background activity, as it always did.
    /// Performs a command picked from the palette.
    ///
    /// Anything the menus already raise as a request is routed through
    /// `menu_outcome` rather than reimplemented here, so a palette command
    /// and its menu item can't drift apart — they are literally the same
    /// code path from this point on. Only the actions that are plain state
    /// flips (panel toggles, theme) or direct calls are handled inline.
    /// Copies every unsaved buffer into `.foxgarden/drafts/`, and clears
    /// the draft of anything that now matches disk.
    ///
    /// Best-effort throughout: a read-only `.foxgarden/`, a full disk, a
    /// file outside the project — none of that is worth interrupting the
    /// user over, since the buffer they're typing into is unaffected. The
    /// worst case is the safety net not being there, which is where this
    /// app already was.
    fn write_drafts(&mut self) {
        self.drafted.clear();
        for doc in &self.state.open_tabs {
            let Some(root) = &doc.project_root else {
                continue;
            };
            // A draft still waiting on the restore prompt is the only copy
            // of that work; its tab being clean is no reason to discard it.
            if self.pending_drafts.iter().any(|draft| draft.file_path == doc.path()) {
                continue;
            }
            if doc.is_dirty() {
                let _ = fg_core::write_draft(root, doc.path(), &doc.buffer.to_string());
                self.drafted.push((root.clone(), doc.path().to_path_buf()));
            } else {
                let _ = fg_core::discard_draft(root, doc.path());
            }
        }
    }

    /// Deletes the draft of whatever is no longer unsaved in a tab. Left to
    /// the next `write_drafts`, it would outlive an editor closed right after
    /// saving, and be offered in place of the newer file.
    fn discard_settled_drafts(&mut self) {
        let open_tabs = &self.state.open_tabs;
        self.drafted.retain(|(root, path)| {
            let is_unsaved = open_tabs.iter().any(|doc| doc.path() == path.as_path() && doc.is_dirty());
            if !is_unsaved {
                let _ = fg_core::discard_draft(root, path);
            }
            is_unsaved
        });
    }

    /// Offers to restore whatever unsaved work the last session left
    /// behind. One prompt for all of them, not one per file: they were all
    /// lost by the same event, and answering the same question six times
    /// is its own annoyance.
    ///
    /// Restoring opens each file and puts the draft's text into its buffer
    /// *without saving* — the result is exactly the dirty tab the user had,
    /// not a decision made on their behalf about what belongs on disk.
    fn show_draft_restore_prompt(&mut self, ui: &egui::Ui) {
        if self.pending_drafts.is_empty() {
            return;
        }
        let names: Vec<String> = self
            .pending_drafts
            .iter()
            .filter_map(|draft| draft.file_path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();

        let outcome = show_modal(ui, "restore_drafts", Some(names.len()), |ui, _| {
            ui.label(msg::unsaved_work_found(names.len()));
            ui.weak(names.join("\n"));
            ui.horizontal(|ui| {
                (
                    ui.button(t().common.restore).clicked(),
                    ui.button(t().tabs.discard).clicked(),
                )
            })
            .inner
        });

        let Some(((restore, discard), escaped)) = outcome else {
            return;
        };
        if !restore && !discard && !escaped {
            return;
        }
        let drafts = std::mem::take(&mut self.pending_drafts);
        for draft in drafts {
            let root = self.state.project.as_ref().map(|project| project.root.clone());
            if restore {
                match open_path_for_draft(&mut self.state, &mut self.parsers, draft.file_path.clone()) {
                    Some(index) => {
                        let doc = &mut self.state.open_tabs[index];
                        doc.buffer.replace(Rope::from_str(&draft.content));
                        doc.lsp_version += 1;
                        doc.lsp_sync_pending = true;
                        self.parsers[index] = tabs::open_parser_for(doc);
                        self.drafted.extend(root.map(|root| (root, draft.file_path)));
                    }
                    None => continue,
                }
            } else if let Some(root) = root {
                // Declined (or dismissed): the draft has served its
                // purpose and must not be offered again next launch.
                let _ = fg_core::discard_draft(&root, &draft.file_path);
            }
        }
    }

    /// Jumps from the `expect`/`actual` declaration on the caret's line to its
    /// counterpart: straight there when there is one, a picker when there are
    /// several, a toast when there are none.
    fn go_to_counterpart(&mut self, ctx: &egui::Context) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(doc) = self.state.active_tab.and_then(|index| self.state.open_tabs.get(index)) else {
            return;
        };
        let caret = crate::widgets::editor::peek_caret(ctx, egui::Id::new(doc.path.to_string_lossy().into_owned()));
        let char_offset = caret.map_or(0, |caret| caret.primary).min(doc.buffer.len_chars());
        let byte = doc.buffer.char_to_byte(char_offset);
        self.go_to_counterpart_of(root, byte);
    }

    /// `go_to_counterpart` for the declaration on 0-based `line` of the active
    /// file — what a click on the gutter marker means, wherever the caret is.
    fn go_to_counterpart_at(&mut self, line: usize) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(doc) = self.state.active_tab.and_then(|index| self.state.open_tabs.get(index)) else {
            return;
        };
        let byte = doc.buffer.char_to_byte(doc.buffer.line_to_char(line.min(doc.buffer.len_lines().saturating_sub(1))));
        self.go_to_counterpart_of(root, byte);
    }

    fn go_to_counterpart_of(&mut self, root: PathBuf, byte: usize) {
        let Some(doc) = self.state.active_tab.and_then(|index| self.state.open_tabs.get(index)) else {
            return;
        };
        let found = syntax::counterparts(&root, &doc.path, &doc.buffer.to_string(), byte);
        match found.len() {
            0 => self.toasts.push(t().palettes.no_counterpart.to_string()),
            1 => self.open_counterpart(root, found[0].path.clone(), found[0].byte_offset),
            _ => self.counterparts.open(&root, found),
        }
    }

    /// Runs the tests the active file's source set covers.
    fn run_source_set_tests(&mut self, ctx: &egui::Context) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(path) = self.state.active_tab.and_then(|i| self.state.open_tabs.get(i)).map(|d| d.path.clone()) else {
            return;
        };
        match self.state.languages.file_task(&root, &path) {
            Some(task) => self.run_project_task(ctx, &task),
            None => self.toasts.push(t().palettes.no_source_set_tests.to_string()),
        }
    }

    /// Runs one of the project's extra tasks in the build panel, its output
    /// read by the project's build tool.
    fn run_project_task(&mut self, ctx: &egui::Context, task: &fg_extension::ProjectTaskHandle) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(tool) = self.state.languages.detect_build_tool(&root) else {
            crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages));
            return;
        };
        self.launch(ctx, &root, &tool, Launch::Task(task.clone()), false);
    }

    /// Whether anything of this project was run that can be run again.
    fn can_run_again(&self) -> bool {
        let root = self.state.project.as_ref().map(|project| &project.root);
        self.last_launch.as_ref().is_some_and(|last| Some(&last.root) == root)
    }

    /// Starts what was run last once more, or only the tests `failed` names of
    /// it. It goes by its run configuration as that is now.
    fn run_again(&mut self, ctx: &egui::Context, failed: Option<String>) {
        if !self.can_run_again() {
            return;
        }
        let Some(LastLaunch { root, tool, mut what, debug }) = self.last_launch.clone() else {
            return;
        };
        if let Launch::Config(config) = &mut what {
            let saved = fg_core::load_run_configs(&root).unwrap_or_default();
            let same = |other: &&fg_core::RunConfig| {
                other.name == config.name && other.kind == config.kind && other.target() == config.target()
            };
            if let Some(current) = saved.iter().find(same) {
                *config = current.clone();
            }
        }
        if let Some(filter) = failed {
            what = what.of_failed_tests(filter);
        }
        self.launch(ctx, &root, &tool, what, debug);
    }

    /// Saves every dirty tab, not just the one being run: the build compiles
    /// what's on disk, and a `main` that calls a class edited in another tab
    /// would otherwise silently run against the last-saved version of it. Same
    /// "Run saves your work" behavior IntelliJ has.
    fn save_before_build(&mut self, ctx: &egui::Context) {
        tabs::save_all_dirty_tabs(
            ctx,
            &mut self.state,
            &mut self.parsers,
            &mut self.last_error,
            &HashSet::new(),
            &self.save_options,
        );
    }

    /// Runs the project, under the debugger when `debug`: by the run
    /// configuration `name`, which is the chosen one from then on, else by the
    /// one chosen before. A project without any runs its only entry point.
    fn run_project(&mut self, ctx: &egui::Context, name: Option<String>, debug: bool) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let configs = match fg_core::load_run_configs(&root) {
            Ok(configs) => configs,
            Err(err) => return crate::errors::report(&mut self.last_error, msg::run_configs_unreadable(&err)),
        };
        if let Some(name) = name {
            self.state.chosen_run_configs.insert(root.clone(), name);
        }
        let chosen = self.state.chosen_run_configs.get(&root).map(String::as_str);
        let mut tool = self.state.languages.detect_build_tool(&root);
        let mut config = fg_core::chosen_run_config(&configs, chosen).map(|index| configs[index].clone());
        if tool.is_some()
            && config.is_none()
            && let [only] = run_configs::entry_points(&self.state, &self.parsers).as_slice()
        {
            tool = self.state.languages.detect_build_tool_of(&root, &only.extension_id);
            config = Some(only.to_config());
        }
        match (tool, config) {
            (Some(tool), Some(config)) => self.launch(ctx, &root, &tool, Launch::Config(config), debug),
            (Some(_), None) => crate::errors::report(&mut self.last_error, t().errors.no_run_config.to_string()),
            (None, _) => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
        }
    }

    /// What a ▶ on `target` runs: the run configuration of that entry point, with
    /// its arguments and variables, else the entry point alone.
    fn config_of_marker(&mut self, root: &Path, target: &fg_extension::RunTarget) -> fg_core::RunConfig {
        let configs = fg_core::load_run_configs(root).unwrap_or_else(|err| {
            crate::errors::report(&mut self.last_error, msg::run_configs_unreadable(&err));
            Vec::new()
        });
        let chosen = self.state.chosen_run_configs.get(root).map(String::as_str);
        let kind = match target.kind {
            fg_extension::RunKind::Main => RunConfigKind::Program,
            fg_extension::RunKind::Test | fg_extension::RunKind::SingleTest => RunConfigKind::Tests,
        };
        fg_core::run_config_for(&configs, chosen, kind, &target.entry_point).cloned().unwrap_or_else(|| match kind {
            RunConfigKind::Tests => fg_core::RunConfig::of_tests(&target.label, &target.entry_point),
            _ => fg_core::RunConfig {
                name: target.label.clone(),
                main_class: target.entry_point.clone(),
                ..fg_core::RunConfig::default()
            },
        })
    }

    /// F5, Ctrl+F5, Ctrl+Shift+F5 and Shift+F5, F10, F11 and Shift+F11, as in VS Code. In a
    /// debug session F11 always steps, even while the program runs on: a step
    /// may take longer than the user takes to press it again.
    fn handle_run_keys(&mut self, ctx: &egui::Context) {
        let pressed = |key, command: bool, shift: bool| {
            ctx.input(|i| {
                shortcut::pressed(i, key, |held| held.command == command && held.shift == shift && !held.alt)
            })
        };
        let debugging = self.debug_state.is_running();
        if pressed(egui::Key::F5, true, false) {
            self.run_project(ctx, None, false);
        } else if pressed(egui::Key::F5, true, true) {
            self.run_again(ctx, None);
        } else if pressed(egui::Key::F5, false, true) {
            if debugging {
                self.stop_debugging();
            } else {
                self.build_state.stop();
            }
        } else if pressed(egui::Key::F5, false, false) {
            if debugging {
                self.debug_state.continue_();
            } else {
                self.run_project(ctx, None, true);
            }
        } else if pressed(egui::Key::F10, false, false) {
            self.debug_state.step_over();
        } else if debugging && pressed(egui::Key::F11, false, false) {
            self.debug_state.step_into();
        } else if pressed(egui::Key::F11, false, true) {
            self.debug_state.step_out();
        }
    }

    /// Runs `what` in the build panel, under the debugger when `debug`.
    fn launch(
        &mut self,
        ctx: &egui::Context,
        root: &Path,
        tool: &fg_extension::BuildToolHandle,
        what: Launch,
        debug: bool,
    ) {
        if debug && matches!(&what, Launch::Config(config) if config.kind == RunConfigKind::Task) {
            return crate::errors::report(&mut self.last_error, t().errors.task_cannot_be_debugged.to_string());
        }
        self.last_launch =
            Some(LastLaunch { root: root.to_path_buf(), tool: tool.clone(), what: what.clone(), debug });
        let debug_port = if debug {
            // A second request restarts, the way running again does.
            self.debug_state.stop();
            let ctx = ctx.clone();
            let wake = std::sync::Arc::new(move || ctx.request_repaint());
            let files = self.state.project.as_ref().map(|project| crate::debug_state::files_to_stand_in_for(project, &self.state.languages, tool));
            match self.debug_state.start(&mut self.lsp, &self.state.languages, tool, root, files.unwrap_or_default(), wake) {
                Ok(port) => Some(port),
                Err(err) => return crate::errors::report(&mut self.last_error, err),
            }
        } else {
            None
        };
        self.save_before_build(ctx);
        let build = &mut self.build_state;
        let started = match what {
            Launch::Config(config) => build.start_config(root, tool, config, debug_port),
            Launch::Task(task) => build.start_task(tool, &task),
        };
        match started {
            Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
            Err(err) => {
                self.debug_state.stop();
                crate::errors::report(&mut self.last_error, msg::failed_to_start_build(&err.to_string()));
            }
        }
    }

    /// Ends the debug session and the program it was for.
    fn stop_debugging(&mut self) {
        self.debug_state.stop();
        if self.build_state.is_debug_running() {
            self.build_state.stop();
        }
    }

    /// Find in files' Replace All, confirmed, or a result's own button: each
    /// listed file rewritten through `workspace_edit::rewrite_file` (an open
    /// tab in its buffer, as an undo step; any other on disk), every match or
    /// the one the request names. A read-only tab is left alone.
    fn replace_in_files(&mut self, ctx: &egui::Context, request: &crate::panels::search_panel::ReplaceRequest) {
        let mut replaced = 0;
        let mut files = 0;
        let mut failures = Vec::new();
        for path in &request.files {
            if self.state.find_tab(path).is_some_and(|index| self.state.open_tabs[index].read_only) {
                continue;
            }
            let mut count = 0;
            let result = crate::workspace_edit::rewrite_file(ctx, path, &mut self.state, &mut self.parsers, |text| {
                let (new_text, n) = match request.only {
                    Some((line, column)) => request.matcher.replace_one_in(text, &request.replacement, line, column),
                    None => request.matcher.replace_in(text, &request.replacement),
                };
                count = n;
                Ok(new_text)
            });
            match result {
                Ok(true) => {
                    replaced += count;
                    files += 1;
                }
                Ok(false) => {}
                Err(err) => failures.push(format!("{}: {err}", path.display())),
            }
        }
        if !failures.is_empty() {
            self.last_error = Some(fg_i18n::msg::replace_in_files_failed(&failures.join("\n")));
        }
        self.search_panel.replaced(replaced, files);
        ctx.request_repaint();
    }

    /// Applies a quick fix that changes one of the project's own files, and
    /// says so: that file is often not the one on screen.
    fn apply_project_fix(
        &mut self,
        ctx: &egui::Context,
        fix: &syntax::ProjectFix,
        source_file: &Path,
    ) -> Result<ProjectFixOutcome, String> {
        let applied = crate::workspace_edit::apply_project_fix(
            ctx,
            fix,
            &mut self.state,
            &mut self.parsers,
            &mut self.last_error,
            &self.save_options,
        )?;
        crate::workspace_edit::add_import_of(ctx, fix, source_file, &mut self.state, &mut self.parsers)?;
        ctx.request_repaint();
        let name = fix.file.as_deref().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
        match &applied {
            ProjectFixOutcome::Unchanged => {}
            ProjectFixOutcome::Saved => self.toasts.push_done(msg::file_updated(&name)),
            ProjectFixOutcome::LeftUnsaved => self.toasts.push_done(msg::file_updated_unsaved(&name)),
        }
        Ok(applied)
    }

    /// Ctrl+Shift+F: the Search tab, its field taking the keyboard and the
    /// editor's one-line selection as the query.
    fn open_find_in_files(&mut self, ctx: &egui::Context) {
        let selection = self
            .state
            .active_tab
            .and_then(|active| self.state.open_tabs.get(active))
            .and_then(|doc| crate::widgets::editor::single_line_selection(ctx, doc));
        self.search_panel.open(selection);
        self.bottom_dock.open_tab(BottomTab::Search);
    }

    fn open_counterpart(&mut self, root: PathBuf, path: PathBuf, byte: usize) {
        open_path(
            &mut self.state,
            &mut self.parsers,
            &mut self.last_error,
            &mut self.diff,
            Some(root),
            path.clone(),
        );
        self.pending_navigation = Some((path, byte));
    }

    fn run_command(
        &mut self,
        ctx: &egui::Context,
        command: crate::panels::command_palette::Command,
        menu_outcome: &mut menu_bar::MenuBarOutcome,
    ) {
        use crate::panels::command_palette::Command;

        match command {
            Command::Save => tabs::save_active_tab(
                ctx,
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &self.save_options,
            ),
            Command::SaveAll => tabs::save_all_tabs(
                ctx,
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &self.save_options,
            ),
            Command::CloseTab => {
                if let Some(active) = self.state.active_tab {
                    tabs::request_close_tab(&mut self.state, &mut self.parsers, &mut self.pending_close, active);
                }
            }
            Command::ReopenClosedTab => tabs::reopen_last_closed_tab(&mut self.state, &mut self.parsers),
            Command::OpenFolder => self
                .side_panel
                .open_folder_picker(self.state.project.as_ref().map(|project| project.root.clone())),
            Command::NewFile => {
                if let Some(root) = self.state.project.as_ref().map(|project| project.root.clone()) {
                    self.side_panel.begin_new_file(root);
                }
            }
            Command::NewProject => menu_outcome.open_new_project_wizard_request = true,
            Command::GoToFile => self.go_to_file.toggle(),
            Command::RecentFiles => self.quick_switcher.toggle(),
            // The editor owns diagnostic navigation (it needs the caret),
            // so this arrives as the same key event pressing F8 does.
            Command::NextDiagnostic => self.pending_editor_input.push(egui::Event::Key {
                key: egui::Key::F8,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }),
            Command::GoToCounterpart => self.go_to_counterpart(ctx),
            Command::RunSourceSetTests => self.run_source_set_tests(ctx),
            Command::ToggleSidePanel => self.side_panel_visible = !self.side_panel_visible,
            Command::ToggleTerminal => self.bottom_dock.toggle(BottomTab::Terminal),
            Command::ToggleSourceControl => self.source_control_visible = !self.source_control_visible,
            Command::ToggleBuildPanel => self.bottom_dock.toggle(BottomTab::Build),
            Command::ToggleProblems => self.bottom_dock.toggle(BottomTab::Problems),
            Command::ToggleTheme => {
                self.dark_mode = !self.dark_mode;
                theme::apply(ctx, self.dark_mode);
            }
            Command::ZenMode => self.zen_mode = !self.zen_mode,
            Command::Build => menu_outcome.build_request = true,
            Command::RunProject => menu_outcome.run_project_request = true,
            Command::DebugProject => self.run_project(ctx, None, true),
            Command::RunAgain => self.run_again(ctx, None),
            Command::RunTests => menu_outcome.run_tests_request = true,
            Command::FoldAll => menu_outcome.fold_all_request = true,
            Command::ExpandAll => menu_outcome.expand_all_request = true,
            Command::Find => menu_outcome.find_request = Some(FindMode::Find),
            Command::Replace => menu_outcome.find_request = Some(FindMode::Replace),
            Command::FindInFiles => menu_outcome.find_in_files_request = true,
            Command::FormatDocument => menu_outcome.format_document_request = true,
            Command::SortLines => menu_outcome.sort_lines_request = true,
            Command::UniqueLines => menu_outcome.unique_lines_request = true,
        }
    }

    /// Has the focused file formatted; `formatting` starts it further down the
    /// frame. The keyboard goes back to the file, which a menu took it from.
    fn format_document(&mut self) {
        if let Some(doc) = self.state.active_tab.and_then(|active| self.state.open_tabs.get_mut(active)) {
            doc.format_request = Some(fg_core::FormatRequest::Asked);
            self.pending_focus = Some(doc.path.clone());
        }
    }

    /// The display name of analyzer `analyzer_id`, for messages. Falls back
    /// to the id itself for one no longer registered (it cannot happen in a
    /// build whose extensions never change, but a message beats a panic).
    fn analyzer_name(&self, analyzer_id: &str) -> String {
        self.state
            .languages
            .analyzers()
            .iter()
            .find(|analyzer| analyzer.id() == analyzer_id)
            .map_or_else(|| analyzer_id.to_string(), |analyzer| analyzer.display_name().to_string())
    }

    /// Tools > Run <analyzer>: checks it is configured, works out what it
    /// analyzes, and starts the scan on a background thread. Every way this
    /// can refuse is reported to the user rather than silently doing
    /// nothing.
    fn run_analyzer(&mut self, analyzer: fg_extension::AnalyzerHandle, project_root: PathBuf) {
        let settings = self.external_tool_paths.get(analyzer.id()).cloned().unwrap_or_default();
        let binary = settings.binary.trim();
        let config = settings.config.trim();
        let needs_config = analyzer.contribution.config_label.is_some();
        if binary.is_empty() || (needs_config && config.is_empty()) {
            let name = analyzer.display_name();
            crate::errors::report(
                &mut self.last_error,
                if needs_config {
                    msg::analyzer_not_configured(name)
                } else {
                    msg::analyzer_binary_not_configured(name)
                },
            );
            return;
        }

        let classes_dir = match analyzer.contribution.input {
            fg_extension::AnalyzerInput::Sources => None,
            fg_extension::AnalyzerInput::BuildOutput => {
                match self
                    .state
                    .languages
                    .detect_build_tool(&project_root)
                    .and_then(|tool| tool.classes_dir(&project_root))
                {
                    Some(dir) if dir.is_dir() => Some(dir),
                    Some(_) => {
                        crate::errors::report(&mut self.last_error, t().errors.no_compiled_classes.to_string());
                        return;
                    }
                    None => {
                        crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages));
                        return;
                    }
                }
            }
        };

        let run = fg_extension::AnalyzerRun {
            binary: PathBuf::from(binary),
            config: config.to_string(),
            project_root,
            classes_dir,
        };
        self.static_analysis.run(analyzer, run);
    }

    fn document_status(&self, ctx: &egui::Context) -> Option<status_bar::DocumentStatus> {
        let doc = self.state.open_tabs.get(self.state.active_tab?)?;
        let caret = crate::widgets::editor::peek_caret(ctx, egui::Id::new(doc.path.to_string_lossy().into_owned()));
        let offset = caret.map_or(0, |caret| caret.primary).min(doc.buffer.len_chars());
        let line = doc.buffer.char_to_line(offset);
        let column = offset - doc.buffer.line_to_char(line);

        let diagnostics = doc
            .diagnostics
            .iter()
            .chain(doc.analyzer_diagnostics.values().flatten())
            .chain(doc.lsp_diagnostics.iter());
        let (mut errors, mut warnings) = (0, 0);
        for diagnostic in diagnostics {
            match diagnostic.severity {
                fg_core::Severity::Error => errors += 1,
                fg_core::Severity::Warning => warnings += 1,
            }
        }

        let source_set = self.state.project.as_ref().and_then(|project| {
            let key = (project.root.clone(), doc.path.clone());
            let mut cache = self.source_set_cache.borrow_mut();
            if cache.as_ref().is_none_or(|(cached, _)| *cached != key) {
                let found = self.state.languages.source_set(&key.0, &key.1);
                *cache = Some((key, found));
            }
            cache.as_ref().and_then(|(_, found)| found.clone())
        });

        Some(status_bar::DocumentStatus {
            source_set,
            line: line + 1,
            column: column + 1,
            language_name: doc
                .language
                .and_then(|language| self.state.languages.language(language.id()))
                .map(|registered| registered.language.display_name.clone()),
            indent: self.indent_settings.for_document(doc),
            errors,
            warnings,
        })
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
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.quit_signal.requested() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Settings > Accessibility…'s interface zoom is *read back* from
        // egui here rather than pushed into it: egui owns the conventional
        // Ctrl+=/Ctrl+-/Ctrl+0 shortcuts itself (`Options::
        // zoom_with_keyboard`, applied at the end of each frame), so an
        // app-side push every frame silently undoes every keyboard zoom —
        // found live, where the shortcuts appeared to do nothing at all.
        // This field is therefore the *persisted mirror* of
        // `Context::zoom_factor`, written back only when the dialog's own
        // slider moves it (just after `menu_bar::show` below).
        //
        // The clamp is ours, not egui's: egui allows 0.2–5.0, well past
        // either end of what Settings > Accessibility… offers, and a 20%
        // interface is one nobody can find the menu in to undo.
        let zoom = ui.ctx().zoom_factor();
        if (zoom - self.ui_scale).abs() > f32::EPSILON {
            self.ui_scale = clamp_ui_scale(zoom);
            if (self.ui_scale - zoom).abs() > f32::EPSILON {
                ui.ctx().set_zoom_factor(self.ui_scale);
            }
        }
        // Ctrl+mouse wheel anywhere in the window sizes the code font (the
        // editor and the terminal), not egui's interface zoom: that one
        // stays on Ctrl+=/Ctrl+- and Settings > Accessibility….
        let zoom_delta = ui.input(|i| i.zoom_delta());
        self.font_size = self.wheel_font_zoom.apply(zoom_delta, self.font_size);
        if !self.debug_state.is_running() && ui.input(|i| shortcut::pressed(i, egui::Key::F11, |held| !held.shift)) {
            self.zen_mode = !self.zen_mode;
        }
        // Gates every Ctrl+letter shortcut below (but not `Ctrl+\``/`F11`,
        // neither of which collides with a real terminal control byte):
        // The terminal panel wires these same letters up as
        // real control bytes (`Ctrl+P` recalls shell history, `Ctrl+E`
        // moves to end-of-line, ...), so without this guard, typing one of
        // them into a focused terminal session would *also* fire the app's
        // own global popup/panel toggle.
        let terminal_focused = terminal_panel::is_terminal_focused(ui.ctx());
        // A dialog may hold what a run goes by, not saved yet.
        if !terminal_focused && ui.memory(|m| m.top_modal_layer().is_none()) {
            self.handle_run_keys(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::E, |held| held.command && !held.shift)) {
            self.quick_switcher.toggle();
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::P, |held| held.command && !held.shift)) {
            self.go_to_file.toggle();
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::P, |held| held.command && held.shift)) {
            self.command_palette.toggle();
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::F, |held| held.command && held.shift)) {
            self.open_find_in_files(ui.ctx());
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::M, |held| held.command && held.shift)) {
            self.bottom_dock.toggle(BottomTab::Problems);
        }
        if !terminal_focused
            && ui.memory(|m| m.top_modal_layer().is_none())
            && ui.input(|i| shortcut::pressed(i, egui::Key::I, |held| held.command && held.shift))
        {
            self.format_document();
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::E, |held| held.command && held.shift)) {
            self.http_routes
                .toggle(self.state.project.as_ref().map(|p| &p.tree), &self.state.languages);
        }
        if !terminal_focused
            && ui.input(|i| shortcut::pressed(i, egui::Key::N, |held| held.command))
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            self.side_panel.begin_new_file(root);
        }
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::B, |held| held.command && !held.alt)) {
            self.side_panel_visible = !self.side_panel_visible;
        }
        // Go to expect/actual, Ctrl+Alt+B as IntelliJ's "go to implementation".
        if !terminal_focused && ui.input(|i| shortcut::pressed(i, egui::Key::B, |held| held.command && held.alt)) {
            self.go_to_counterpart(ui.ctx());
        }
        // Split / unsplit the editor (`PLAN.md` Track 11), Ctrl+\ as in VS
        // Code. A no-op with no tab open — nothing to split into two panes.
        if !terminal_focused
            && self.state.active_tab.is_some()
            && ui.input(|i| shortcut::pressed(i, egui::Key::Backslash, |held| held.command))
        {
            if self.state.is_split() {
                self.state.unsplit();
            } else {
                self.state.split_editor();
            }
        }
        // The session this may need is spawned by the one shared
        // `terminal_tab_was_showing` transition check further down, which
        // covers every other way of reaching the tab too.
        if ui.input(|i| shortcut::pressed(i, egui::Key::Backtick, |held| held.command)) {
            self.bottom_dock.toggle(BottomTab::Terminal);
        }

        // `i.time`/`i.focused`/`i.events` are read up front (frame-stable),
        // but the actual auto-save trigger check happens *after*
        // `process_file_events` below, so it sees this frame's freshest
        // `external_conflicts` — a conflict banner that just appeared this
        // very frame must already suppress it, not wait a frame.
        let (now, focused, had_activity) = ui.input(|i| (i.time, i.focused, !i.events.is_empty()));
        if had_activity {
            self.auto_save_state.record_activity(now);
        }
        let auto_save_fired = self.auto_save_state.tick(self.auto_save_settings, focused, now);

        // Computed once and reused at every `git diff` trigger point below
        // (open/save/reload) — `None` when no project is open, in which
        // case each of those points is simply a no-op (nothing to diff
        // against).
        let diff_root = self.state.project.as_ref().map(|p| p.root.clone());
        // Whatever the last session left unsaved in this project: read once,
        // on the frame it's opened (including the restored session's own
        // project at startup), rather than polled. Keyed on its own field,
        // not on `recent_projects`: a restored session's project is already
        // first in that list, so keying on it never read drafts at startup —
        // exactly the crash-recovery case drafts exist for. And read before
        // `write_drafts` below, whose first run would otherwise discard the
        // drafts of every restored (still clean) tab before anyone saw them.
        if let Some(root) = &diff_root
            && self.last_seen_project.as_ref() != Some(root)
        {
            self.last_seen_project = Some(root.clone());
            self.pending_drafts = fg_core::pending_drafts(root);
            tabs::close_tabs_of_other_projects(&mut self.state, &mut self.parsers, &mut self.pending_close);
        }
        if now - self.drafts_written_at >= DRAFT_INTERVAL_SECONDS {
            self.drafts_written_at = now;
            self.write_drafts();
        }
        // Recorded here rather than at each `open_project` call site (the
        // side panel's own button, the menu, the welcome screen, a restored
        // session): whatever route was taken, this frame sees the result.
        if let Some(root) = &diff_root
            && self.recent_projects.first() != Some(root)
        {
            crate::panels::welcome::remember_project(&mut self.recent_projects, root);
        }

        sync_watched_dirs(&mut self.file_watcher, &mut self.watched_dirs, &self.state);
        let file_events = process_file_events(
            &self.file_event_rx,
            &mut self.state,
            &mut self.parsers,
            &mut self.external_conflicts,
            &mut self.externally_deleted,
            &mut self.diff,
            diff_root.as_deref(),
        );
        self.lsp.files_changed_on_disk(&file_events.changed);
        self.config_properties.free_members.files_changed(file_events.changed.keys());
        self.config_properties.type_library.files_changed(file_events.changed.keys());
        // Rebuilding the tree is a full directory walk, and a single
        // external action (a `git checkout`, an unzip) arrives as a burst
        // of individual create/delete events — so the rebuild is deferred
        // until the burst goes quiet rather than run once per event.
        if file_events.tree_changed {
            self.tree_refresh_due = Some(now + TREE_REFRESH_DEBOUNCE_SECONDS);
        }
        if let Some(due) = self.tree_refresh_due
            && now >= due
            && self.tree_refresh_rx.is_none()
            && let Some(root) = self.state.project.as_ref().map(|project| project.root.clone())
        {
            self.tree_refresh_due = None;
            // Walked on a background thread: on a real multi-module project
            // this reads thousands of directory entries, and doing that on
            // the UI thread turns "a file appeared on disk" into a visible
            // stutter.
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(fg_core::Project::open(root));
                ctx.request_repaint();
            });
            self.tree_refresh_rx = Some(rx);
        }
        if let Some(rx) = &self.tree_refresh_rx {
            match rx.try_recv() {
                Ok(Ok(project)) => {
                    self.state.refresh_project_tree(project);
                    self.config_properties.free_members.tree_changed();
                    self.tree_refresh_rx = None;
                }
                Ok(Err(err)) => {
                    crate::errors::report(&mut self.last_error, msg::failed_to_refresh_tree(&err.to_string()));
                    self.tree_refresh_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.tree_refresh_rx = None,
            }
        }
        if self.tree_refresh_due.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(TREE_REFRESH_DEBOUNCE_SECONDS));
        }

        // The process owner only polls channels/child state here; it never
        // waits. This keeps an unavailable or slow external language server
        // completely off the editor's keystroke-to-pixels path.
        //
        // The waker below is handed to every session spawned here, so its
        // reader thread wakes the UI the moment a reply or an unprompted
        // `publishDiagnostics` lands — the alternative is polling a
        // live-but-idle server forever on a timer, which is what
        // `LspState::wants_repaint` used to do.
        let wake = self.lsp_wake.get_or_insert_with(|| {
            let ctx = ui.ctx().clone();
            std::sync::Arc::new(move || ctx.request_repaint())
        });
        let lsp_errors = self.lsp.sync(
            &self.lsp_settings,
            self.state.project.as_ref().map(|project| project.root.as_path()),
            &mut self.state.open_tabs,
            &self.state.languages,
            wake,
        );
        // One-shot: a lifecycle error not reported now is never seen. Through
        // `errors::report`, so it joins whatever is already showing instead
        // of being dropped, and every server that failed this frame is named.
        for error in lsp_errors {
            crate::errors::report(&mut self.last_error, error);
        }
        // A handshake response or an unprompted `publishDiagnostics` can
        // land on the background reader thread at any time, not just in
        // reply to a keystroke — without this, a session sitting between
        // user input events would have its own replies sit unread in the
        // channel until some unrelated repaint happened to come along.
        if self.lsp.wants_repaint()
            || self.hover.wants_repaint()
            || self.parameter_info.wants_repaint()
            || self.goto_definition.wants_repaint()
            || self.peek.wants_repaint()
            || self.find_references.wants_repaint()
            || self.rename.wants_repaint()
            || self.formatting.wants_repaint()
            || self.code_action_gutter.wants_repaint()
            // The language server's answer and the program's arrival have no
            // waker (the debug adapter's messages do).
            || self.debug_state.is_running()
            // Its output is taken in here when its panel is not on screen.
            || self.build_state.running()
        {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }

        if auto_save_fired {
            tabs::save_all_dirty_tabs(
                ui.ctx(),
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &self.external_conflicts,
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
        if let Some(path) = self.pending_focus.take() {
            crate::widgets::editor::focus(ui.ctx(), &path);
        }

        let mut outcome = side_panel::SidePanelOutcome::default();
        let mut menu_outcome = menu_bar::MenuBarOutcome::default();
        let mut terminal_outcome = terminal_panel::TerminalPanelOutcome::default();
        let mut debug_toolbar_outcome = debug_toolbar::DebugToolbarOutcome::default();
        // Set by `build_panel::show` the frame something in it is clicked. A
        // compiler-error row is resolved into `pending_navigation` further down,
        // once `open_path` has made the target file's real buffer available
        // to convert its line/column into a byte offset (see that call
        // site's own comment).
        let mut build_click: Option<BuildPanelAction> = None;
        let can_run_again = self.can_run_again();
        // Set by `debug_panel::show` the frame a clickable call-stack frame
        // row is clicked (`PLAN.md` Track 23 Phase 3) — resolved the same
        // way `build_click` is below, just with an already-0-indexed line
        // (`debug_state::SourceLocation::line`) instead of a compiler's
        // 1-based one, so no `line_col_to_byte` column argument is needed.
        let mut debug_click: Option<debug_state::SourceLocation> = None;
        let mut search_action: Option<crate::panels::search_panel::SearchAction> = None;
        let mut problem_click: Option<crate::panels::problems::ProblemClick> = None;
        // Compared against `self.source_control_visible` after `menu_bar::
        // show` runs (which mutates it directly, same "one flag, two
        // triggers" shape every other View checkbox here already uses) to
        // detect a false -> true transition — the panel has no saved
        // status to resume (unlike the terminal panel's session), so
        // opening it needs an explicit first `git status` to have anything
        // to show at all.
        let source_control_was_visible = self.source_control_visible;

        // Drawn before the panels so a command picked this frame is acted
        // on by the very same code paths the menus feed, rather than a
        // frame later.
        let analyzers = self.state.languages.analyzers();
        let runtime_names: Vec<String> = self
            .state
            .languages
            .runtimes()
            .iter()
            .map(|runtime| runtime.display_name().to_string())
            .collect();
        let analyzer_names: Vec<String> = analyzers.iter().map(|a| a.display_name().to_string()).collect();
        let save_actions = self.state.languages.save_actions().to_vec();
        if !self.command_palette.is_open() {
            self.palette_tasks = None;
        } else if self.palette_tasks.is_none() {
            self.palette_tasks = Some(
                self.state
                    .project
                    .as_ref()
                    .map(|project| self.state.languages.project_tasks(&project.root))
                    .unwrap_or_default(),
            );
            let root = self.state.project.as_ref().map(|project| project.root.as_path());
            let configs = root.map(|root| fg_core::load_run_configs(root).unwrap_or_default());
            self.palette_run_configs = configs.filter(|configs| configs.len() > 1).unwrap_or_default();
        }
        let task_labels: Vec<String> = self
            .palette_tasks
            .iter()
            .flatten()
            .map(|task| task.task.label.clone())
            .collect();
        let run_configs: Vec<crate::panels::command_palette::RunConfigEntry> = self
            .palette_run_configs
            .iter()
            .map(|config| crate::panels::command_palette::RunConfigEntry {
                name: run_configs::title(config).to_string(),
                can_debug: config.kind != RunConfigKind::Task,
            })
            .collect();
        let picked = crate::panels::command_palette::show(
            ui,
            &mut self.command_palette,
            &analyzer_names,
            &task_labels,
            &run_configs,
        );
        match picked {
            Some(crate::panels::command_palette::Picked::Command(command)) => {
                self.run_command(ui.ctx(), command, &mut menu_outcome);
            }
            Some(crate::panels::command_palette::Picked::Analyzer(index)) => {
                menu_outcome.run_analyzer_request = Some(index);
            }
            Some(crate::panels::command_palette::Picked::Task(index)) => {
                if let Some(task) = self.palette_tasks.as_ref().and_then(|tasks| tasks.get(index)).cloned() {
                    self.run_project_task(ui.ctx(), &task);
                }
            }
            Some(crate::panels::command_palette::Picked::RunConfig { index, debug }) => {
                let name = self.palette_run_configs.get(index).map(|config| config.name.clone());
                self.run_project(ui.ctx(), name, debug);
            }
            None => {}
        }

        // Compared against `self.ui_scale` right after `menu_bar::show`
        // returns, to tell "the Accessibility dialog's slider moved" (which
        // has to be pushed into egui) apart from "egui's own Ctrl+= moved
        // it" (already applied, and adopted at the top of this function).
        let ui_scale_before_menu = self.ui_scale;
        if !self.zen_mode {
            let of_menu = egui::Panel::top("menu_bar")
                .show(ui, |ui| {
                    menu_bar::show(
                        ui,
                        &mut self.state,
                        &mut self.side_panel,
                        &mut self.parsers,
                        &mut self.pending_close,
                        &mut self.menu_bar,
                        &mut self.editor_font,
                        &mut self.font_size,
                        &mut self.dark_mode,
                        &mut self.ui_scale,
                        &mut self.indent_settings,
                        &mut self.view_settings,
                        &mut self.auto_save_settings,
                        &mut self.save_options,
                        &mut self.zen_mode,
                        &mut self.side_panel_visible,
                        &mut self.bottom_dock,
                        &mut self.source_control_visible,
                        &mut self.last_error,
                        &mut self.custom_templates,
                        &analyzers
                            .iter()
                            .map(|analyzer| menu_bar::AnalyzerEntry {
                                name: analyzer.display_name().to_string(),
                                running: self.static_analysis.running(analyzer.id()),
                            })
                            .collect::<Vec<_>>(),
                        &runtime_names,
                        &save_actions,
                        self.build_state.is_build_running(),
                        self.build_state.is_run_running(),
                        self.build_state.is_test_running(),
                        self.build_state.is_coverage_running(),
                        self.build_state.is_docker_build_run_running(),
                        self.build_state.is_docker_compose_running(),
                        self.debug_state.is_running(),
                        self.build_state.run_pid().is_some(),
                        self.profiler_state.is_capturing(),
                    )
                })
                .inner;
            // A command picked in the palette this frame stands.
            if picked.is_none() {
                menu_outcome = of_menu;
            }

            if (self.ui_scale - ui_scale_before_menu).abs() > f32::EPSILON {
                ui.ctx().set_zoom_factor(self.ui_scale);
            }

            // Shown exactly while a debug session is live (`PLAN.md` Track
            // 23 Phase 2) — not a `View`-menu-toggled dock like the build/
            // terminal panels below, since its whole purpose is 1:1 tied to
            // `self.debug_state` actually running.
            if self.debug_state.is_running() {
                egui::Panel::top("debug_toolbar").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        debug_toolbar_outcome = debug_toolbar::show(ui, self.debug_state.is_paused());
                        if let Some(adapter) = self.debug_state.adapter()
                            && exception_filters::show(ui, &mut self.state, adapter)
                        {
                            self.exception_classes.open(adapter.clone());
                        }
                    });
                });
            }

            // Same "tied 1:1 to a live session" visibility rule as the
            // toolbar above (`PLAN.md` Track 23 Phase 3) — see `debug_panel`'s
            // own header for why this isn't a `View`-menu-toggled dock.
            if self.debug_state.is_running() {
                egui::Panel::right("debug_panel")
                    .resizable(true)
                    .min_size(200.0)
                    .default_size(280.0)
                    .show(ui, |ui| {
                        let root = self.state.project.as_ref().map(|project| project.root.clone()).unwrap_or_default();
                        let watches = self.state.watches.entry(root).or_default();
                        debug_click = debug_panel::show(ui, &mut self.debug_state, &mut self.expression_inputs, watches);
                    });
            }

            // Added before every other bottom/side panel so it spans the
            // full window width along the very bottom edge, underneath the
            // project tree and the terminal both — egui gives each panel
            // the outermost strip of whatever space is left when it's
            // added, so anything registered earlier would push the bar
            // inward. Hidden in zen mode along with the rest of the chrome.
            //
            // What it reports is gathered here rather than after this
            // frame's own polls further down: a job that finished this
            // frame therefore stays on the bar for one more frame (~16ms),
            // exactly as the Tools menu's own "Running Checkstyle…" label
            // already does, and one frame of staleness is invisible next to
            // jobs that run for seconds or minutes.
            let work = status_bar::BackgroundWork::gather(
                &self.lsp,
                &self.lsp_servers,
                &self.static_analysis,
                &analyzers,
                &self.config_properties,
                &self.git_stage,
                &self.diff,
                &self.debug_state,
            );
            let activities = status_bar::activities(&work);
            let document_status = self.document_status(ui.ctx());
            let counts_clicked = egui::Panel::bottom("status_bar")
                .show(ui, |ui| status_bar::show(ui, &activities, document_status.as_ref()))
                .inner;
            if counts_clicked {
                self.bottom_dock.toggle(BottomTab::Problems);
            }

            if self.side_panel_visible {
                let no_roots = crate::lsp_state::ServerRoots::default();
                let (server_roots, problems) = match self.state.project.as_ref() {
                    Some(project) => self.lsp.tree_marks(&project.root, &self.state.languages),
                    None => (&no_roots, self.lsp.problems()),
                };
                let panel_response = egui::Panel::left("project_panel")
                    .default_size(self.side_panel_width)
                    .show(ui, |ui| side_panel::show(ui, &mut self.state, &mut self.side_panel, server_roots, problems));
                // Tracks a live drag, not just the size at the frame the
                // resize handle is released — so `self.side_panel_width`
                // (what `save()` persists) always reflects exactly what's on
                // screen.
                self.side_panel_width = panel_response.response.rect.width();
                outcome = panel_response.inner;
            }

            // One dock, one tab strip, one panel height — the three panels
            // below used to be three stacked `egui::Panel::bottom`s with a
            // visibility flag each (see `panels::bottom_dock`'s own header
            // for why that went). The strip is drawn first inside the panel
            // and can change `self.bottom_dock` in the same frame, so the
            // content below it renders whatever tab this frame's own click
            // selected rather than lagging a frame behind.
            if self.bottom_dock.is_open() {
                egui::Panel::bottom("bottom_dock")
                    .resizable(true)
                    .default_size(240.0)
                    .show(ui, |ui| match bottom_dock::show_tabs(ui, &mut self.bottom_dock) {
                        BottomTab::Terminal => {
                            terminal_outcome = terminal_panel::show(
                                ui,
                                &mut self.state,
                                &mut self.terminal_sessions,
                                self.editor_font,
                                self.font_size,
                                self.dark_mode,
                                self.view_settings.cursor_blink,
                            );
                        }
                        BottomTab::Build => {
                            build_click = build_panel::show(ui, &mut self.build_state, can_run_again);
                        }
                        BottomTab::Profiler => {
                            crate::panels::profiler_panel::show(ui, &self.profiler_state, &mut self.flame_graph);
                        }
                        BottomTab::Search => {
                            search_action = crate::panels::search_panel::show(ui, &mut self.search_panel, &self.state);
                        }
                        BottomTab::Problems => {
                            problem_click =
                                crate::panels::problems::show(ui, &mut self.problems_panel, &self.state, self.lsp.problems());
                        }
                    });
            }

            if self.source_control_visible
                && let Some(root) = diff_root.clone()
            {
                if !source_control_was_visible {
                    self.git_stage.refresh(root.clone());
                    self.git_stage.load_committer_first_name(&root);
                }
                egui::Panel::right("source_control_panel")
                    .resizable(true)
                    .default_size(280.0)
                    .show(ui, |ui| {
                        git_stage::show(
                            ui,
                            &mut self.git_stage,
                            &root,
                            self.editor_font,
                            self.font_size,
                            self.dark_mode,
                        );
                    });
            }
        }

        // Outside the `!zen_mode` chrome block on purpose: a coverage run
        // finishes whether or not its own tab happens to be the one on
        // screen (or the chrome is hidden at all), and what it produces is
        // gutter marks in the editor, not panel content. The pre-dock code
        // read this inside `if self.build_panel_visible`, which with a
        // tabbed dock would silently drop a finished run the moment the
        // user switched to the Terminal tab while it was still going.
        if let Some(result) = self.build_state.take_coverage_result() {
            match result {
                Ok(files) => build_panel::apply_coverage_results(&mut self.state, &files),
                Err(err) => crate::errors::report(&mut self.last_error, msg::coverage_report_failed(&err.to_string())),
            }
        }

        // Reaching the Terminal tab starts a shell, the same way a
        // restored-open dock does in `FoxGardenApp::new` — otherwise the
        // tab opens to an empty "No terminal session" panel and needs a
        // second click just to get a session going (VSCode's own
        // terminal-toggle behavior, which `Ctrl+\`` has always followed
        // here). One check, at the one place every trigger has already
        // funneled through by now: the shortcut, the View menu, the command
        // palette, and the dock's own tab strip.
        //
        // Deliberately a *cross-frame* transition (`terminal_tab_showing_
        // last_frame`, updated just below) rather than a snapshot taken
        // earlier in this same frame — several of those triggers are
        // handled before this function ever reads the dock, so a
        // within-frame "was it showing?" would already be `true` by here
        // and never fire. The transition also keeps a shell that fails to
        // spawn from being retried on every single frame for as long as the
        // tab stays open.
        let terminal_tab_showing = self.bottom_dock.shows(BottomTab::Terminal);
        if terminal_tab_showing && !self.terminal_tab_showing_last_frame && self.state.terminal_tabs.is_empty() {
            terminal_outcome.new_session_requested = true;
        }
        self.terminal_tab_showing_last_frame = terminal_tab_showing;
        if terminal_outcome.new_session_requested {
            new_terminal_session(
                &mut self.state,
                &mut self.terminal_sessions,
                ui.ctx(),
                &mut self.last_error,
            );
        }
        if let Some(index) = terminal_outcome.close_request {
            close_terminal_session(&mut self.state, &mut self.terminal_sessions, index);
        }

        if let Some(path) = outcome.open {
            let already_open = self.state.open_tabs.iter().any(|doc| doc.path == path);
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            // A file picked in the tree takes the keyboard, so typing goes
            // straight into it: an open one keeps its caret, a newly opened
            // one starts at the top. Both apply next frame, before its
            // editor is drawn.
            if already_open {
                self.pending_focus = Some(path);
            } else if self.state.open_tabs.iter().any(|doc| doc.path == path) {
                self.pending_navigation = Some((path, 0));
            }
        }
        // `build_panel::show` only hands back the compiler's own 1-based
        // line/column, not a byte offset (`pending_navigation`'s own unit) —
        // unlike the HTTP route map, which already knows a raw byte
        // offset at scan time, a build-output row has no buffer to convert
        // against until its file is actually open. `open_path` first, then
        // read the byte offset straight off that now-live `Rope` — no
        // separate on-disk read, and correct even if the buffer's content
        // differs slightly from what was just compiled (an unsaved edit
        // since the build started).
        // A find-in-files row: a 0-based line and character column.
        let (search_click, search_replace) = match search_action {
            Some(crate::panels::search_panel::SearchAction::Open(click)) => (Some(click), None),
            Some(crate::panels::search_panel::SearchAction::Replace(request)) => (None, Some(request)),
            None => (None, None),
        };
        if let Some(request) = search_replace {
            self.replace_in_files(ui.ctx(), &request);
        }
        if let Some((path, line, column, length)) = search_click {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                let byte = fg_core::line_col_to_byte(&doc.buffer, line + 1, Some(column + 1));
                self.pending_selection = Some((path.clone(), length));
                self.pending_navigation = Some((path, byte));
            }
        }
        if let Some((path, position)) = problem_click {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                self.pending_navigation = Some((path, position.byte_in(doc)));
            }
        }
        if menu_outcome.format_document_request {
            self.format_document();
        }
        if menu_outcome.find_in_files_request {
            self.open_find_in_files(ui.ctx());
        }
        let mut rebuild_request = false;
        if let Some(BuildPanelAction::Fix(fix)) = &build_click {
            let file = fix.file.clone().unwrap_or_default();
            match self.apply_project_fix(ui.ctx(), fix, &file) {
                // The build reads the file from disk.
                Ok(ProjectFixOutcome::LeftUnsaved) => {}
                Ok(_) => rebuild_request = true,
                Err(err) => crate::errors::report(&mut self.last_error, msg::failed_to_apply_code_action(&err)),
            }
        }
        match &build_click {
            Some(BuildPanelAction::RunAgain) => self.run_again(ui.ctx(), None),
            Some(BuildPanelAction::RunFailedTests(filter)) => self.run_again(ui.ctx(), Some(filter.clone())),
            _ => {}
        }
        if let Some(BuildPanelAction::Open(path, line, column)) = build_click {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                let byte = fg_core::line_col_to_byte(&doc.buffer, line, Some(column));
                self.pending_navigation = Some((path, byte));
            }
        }

        // A call-stack frame row's own `line` (`debug_state::
        // SourceLocation::line`) is already 0-indexed, unlike `build_
        // click`'s compiler-reported one above — `line_col_to_byte` still
        // wants 1-based input, so `+ 1` undoes that before conversion.
        // A program that just paused brings up where, the same way.
        // A library class's source is fetched first, unless a tab has it.
        let debug_location = debug_click.or_else(|| self.debug_state.take_new_pause());
        if let Some(debug_state::SourceLocation { path, virtual_uri: Some(uri), line }) = &debug_location
            && self.state.find_tab(path).is_none()
        {
            self.goto_definition.open_virtual_document(uri, *line, &mut self.lsp);
        } else if let Some(debug_state::SourceLocation { path, line, .. }) = debug_location {
            // An earlier pause's source must not open over this one.
            self.goto_definition.cancel();
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                let byte = fg_core::line_col_to_byte(&doc.buffer, line + 1, None);
                self.pending_navigation = Some((path, byte));
            }
        }

        for (old, new) in &outcome.renamed {
            handle_rename(&mut self.state, &mut self.parsers, old, new);
        }
        for path in &outcome.deleted {
            close_tabs_under(&mut self.state, &mut self.parsers, path);
        }
        if outcome.tree_changed {
            // Scheduled rather than walked here, so an in-app file
            // operation goes through the same debounced background refresh
            // an external one does — see `TREE_REFRESH_DEBOUNCE_SECONDS`.
            self.tree_refresh_due = Some(now);
        }
        if let Some(err) = outcome.error {
            crate::errors::report(&mut self.last_error, err);
        }
        if let Some(change) = outcome.server_root
            && let Some(root) = self.state.project.as_ref().map(|project| project.root.clone())
            && let Err(err) = self.lsp.set_server_root(&root, &change)
        {
            crate::errors::report(&mut self.last_error, msg::server_root_unsaved(&err.to_string()));
        }

        if menu_outcome.open_run_configs_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
            && let Err(err) = self
                .run_configs_dialog
                .open(
                    &root,
                    run_configs::entry_points(&self.state, &self.parsers),
                    run_configs::test_choices(&self.state, &self.parsers),
                    self.state.chosen_run_configs.get(&root).map(String::as_str),
                )
        {
            crate::errors::report(&mut self.last_error, msg::run_configs_unreadable(&err));
        }

        if let Some(adapter) = menu_outcome.open_exception_classes_request.take() {
            self.exception_classes.open(adapter);
        }

        if menu_outcome.open_project_settings_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            self.project_settings_ui.open(&root, &self.state.languages);
        }

        if (menu_outcome.build_request || rebuild_request)
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match self.state.languages.detect_build_tool(&root) {
                Some(tool) => {
                    self.save_before_build(ui.ctx());
                    let started = if rebuild_request {
                        self.build_state.start_rebuild(&root, &tool)
                    } else {
                        self.build_state.start_build(&root, &tool)
                    };
                    match started {
                        Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                        Err(err) => {
                            crate::errors::report(&mut self.last_error, msg::failed_to_start_build(&err.to_string()))
                        }
                    }
                }
                None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
            }
        }

        if menu_outcome.run_project_request {
            self.run_project(ui.ctx(), None, false);
        }

        if menu_outcome.run_tests_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match self.state.languages.detect_build_tool(&root) {
                Some(tool) => self.launch(ui.ctx(), &root, &tool, Launch::Config(fg_core::RunConfig::of_tests("", "")), false),
                None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
            }
        }

        if menu_outcome.run_with_coverage_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match self.state.languages.detect_build_tool(&root) {
                Some(tool) if tool.command(&root, fg_core::BuildTask::Coverage).is_some() => {
                    self.save_before_build(ui.ctx());
                    match self.build_state.start_coverage(&root, &tool) {
                        Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                        Err(err) => {
                            crate::errors::report(&mut self.last_error, msg::failed_to_start_build(&err.to_string()))
                        }
                    }
                }
                Some(tool) => {
                    crate::errors::report(&mut self.last_error, msg::coverage_unsupported(&tool.display_name))
                }
                None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
            }
        }

        if menu_outcome.docker_build_run_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            if fg_core::has_dockerfile(&root) {
                self.save_before_build(ui.ctx());
                match self.build_state.start_docker_build_and_run(&root) {
                    Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                    Err(err) => {
                        crate::errors::report(&mut self.last_error, msg::failed_to_start_docker(&err.to_string()))
                    }
                }
            } else {
                crate::errors::report(&mut self.last_error, t().errors.no_dockerfile_detected.to_string());
            }
        }

        if menu_outcome.docker_compose_up_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match fg_core::compose_file(&root) {
                Some(compose_file) => match self.build_state.start_docker_compose_up(&compose_file) {
                    Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                    Err(err) => {
                        crate::errors::report(&mut self.last_error, msg::failed_to_start_docker(&err.to_string()))
                    }
                },
                None => crate::errors::report(&mut self.last_error, t().errors.no_compose_file_detected.to_string()),
            }
        }

        // Same "one button, `is_running()` decides which action it means"
        // shape `menu_bar::MenuBarOutcome::debug_request`'s own doc comment
        // describes.
        if menu_outcome.debug_request {
            if self.debug_state.is_running() {
                self.stop_debugging();
            } else {
                self.run_project(ui.ctx(), None, true);
            }
        }

        // Profile Running Process (`PLAN.md` Track 26 Phase 1): attach the
        // contributed profiler to the launched run's PID and capture a CPU
        // profile. The menu entry is only enabled when a run has reached its
        // launched stage, so `run_pid()` is expected to be `Some` here; if the
        // profiler isn't cached yet, kick off its download and tell the user to
        // retry rather than blocking the UI on the fetch.
        if menu_outcome.profile_request
            && let Some(pid) = self.build_state.run_pid()
        {
            match self.state.languages.profilers().into_iter().next() {
                None => crate::errors::report(&mut self.last_error, t().errors.no_profiler.to_string()),
                Some(profiler) if profiler.contribution.install.is_none() => {
                    crate::errors::report(&mut self.last_error, msg::profiler_unavailable(profiler.display_name()));
                }
                Some(profiler) => match crate::profiler_manager::installed_launcher(&profiler) {
                    Some(launcher) => {
                        let secs = crate::profiler_state::DEFAULT_DURATION_SECS;
                        self.profiler_state
                            .start_capture(profiler, launcher, pid, fg_extension::ProfileEvent::Cpu, secs);
                        self.toasts.push(msg::profiling_pid(pid, secs));
                    }
                    None => {
                        self.toasts.push(msg::profiler_installing(profiler.display_name()));
                        if !self.profiler_state.manager.installing() {
                            self.profiler_state.manager.install(profiler);
                        }
                    }
                },
            }
        }

        // The profiler's background install finishing (Track 26 Phase 1).
        if let Some(result) = self.profiler_state.manager.poll_install() {
            match result {
                Ok(installed) => self.toasts.push(msg::profiler_installed(&installed.name, &installed.version)),
                Err(err) => crate::errors::report(&mut self.last_error, err),
            }
        }

        // A capture finishing: surface a one-line summary (Track 26 Phase 1);
        // the parsed tree is retained in `profiler_state.last_profile` for
        // Phase 2's flame-graph widget.
        if let Some(result) = self.profiler_state.poll_capture() {
            match result {
                Ok(tree) => {
                    self.toasts.push(msg::profile_captured(tree.total));
                    // A fresh capture replaces the tree the old zoom pointed
                    // into, so drop any stale focus and dock the panel open.
                    self.flame_graph.reset();
                    self.bottom_dock.open_tab(BottomTab::Profiler);
                }
                Err(err) => crate::errors::report(&mut self.last_error, err),
            }
        }

        // Debug toolbar dispatch (`PLAN.md` Track 23 Phase 2) — each button
        // maps straight to its matching `DebugState` method, all of which
        // are harmless no-ops outside a paused session (Continue/Step) or
        // an idle one (Stop), so no extra guard is needed here.
        if debug_toolbar_outcome.continue_request {
            self.debug_state.continue_();
        }
        if debug_toolbar_outcome.step_over_request {
            self.debug_state.step_over();
        }
        if debug_toolbar_outcome.step_into_request {
            self.debug_state.step_into();
        }
        if debug_toolbar_outcome.step_out_request {
            self.debug_state.step_out();
        }
        if debug_toolbar_outcome.stop_request {
            self.stop_debugging();
        }

        if menu_outcome.open_external_tools_settings_request {
            self.static_analysis.open_settings();
        }
        if menu_outcome.open_lsp_servers_settings_request {
            self.lsp_servers.open_settings(
                &self.lsp_settings,
                self.state.project.as_ref().map(|p| p.root.as_path()),
                &self.state.languages,
            );
        }
        if let Some(index) = menu_outcome.open_runtime_request
            && let Some(handle) = self.state.languages.runtimes().into_iter().nth(index)
        {
            self.runtimes_ui.open_settings(handle.id());
        }
        if menu_outcome.open_extensions_request {
            self.extensions_ui.open();
        }
        if menu_outcome.open_new_project_wizard_request {
            self.new_project_wizard.open(&self.state.languages);
        }
        if let Some(index) = menu_outcome.run_analyzer_request
            && let Some(analyzer) = self.state.languages.analyzers().into_iter().nth(index)
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            self.run_analyzer(analyzer, root);
        }
        for (analyzer_id, result) in self.static_analysis.poll() {
            match result {
                Ok(diagnostics) => static_analysis::apply_results(&mut self.state, &analyzer_id, &diagnostics),
                Err(err) => {
                    let name = self.analyzer_name(&analyzer_id);
                    crate::errors::report(&mut self.last_error, msg::analyzer_failed(&name, &err));
                }
            }
        }
        self.config_properties
            .observe(&self.state.languages, self.state.project.as_ref().map(|p| p.root.as_path()));
        self.config_properties.free_members.observe_tabs(&self.state.open_tabs, self.state.active_tab);
        self.config_properties.poll();
        self.build_state.poll();
        self.debug_state.reach_server(&mut self.lsp);
        if let Some(adapter) = self.debug_state.adapter() {
            let chosen = exception_filters::chosen(&self.state, adapter);
            self.debug_state.pause_on(&mut self.lsp, &self.state.languages, chosen);
        }
        self.debug_state.poll(&self.state.languages, self.state.breakpoints());
        if !self.build_state.is_debug_running() {
            self.debug_state.finish();
        }
        self.debug_state.sync_breakpoints(&self.state.languages, self.state.breakpoints());
        self.debug_state.load(self.hover.take_wanted());
        if let Some(project) = &self.state.project {
            self.debug_state.sync_watches(self.state.watches.get(&project.root).map_or(&[], Vec::as_slice));
        }
        for line in self.debug_state.take_output() {
            self.build_state.push_line(line);
        }
        for notice in self.debug_state.take_notices() {
            self.toasts.push(notice);
        }
        if let Some(err) = self.debug_state.take_failure() {
            // Its program would otherwise wait forever for a debugger.
            self.stop_debugging();
            crate::errors::report(&mut self.last_error, err);
        }
        for (analyzer_id, result) in self.static_analysis.tool_manager.poll_installs() {
            match result {
                Ok(installed) => self.external_tool_paths.apply_installed(&installed),
                Err(err) => {
                    let name = self.analyzer_name(&analyzer_id);
                    crate::errors::report(&mut self.last_error, msg::install_failed(&name, &err));
                }
            }
        }
        for (analyzer_id, result) in self.static_analysis.tool_manager.poll_checks() {
            self.static_analysis.record_latest_version(analyzer_id, result);
        }
        // A language-server install runs for minutes (jdt.ls is built from
        // source — see `lsp_manager`'s own header), reporting progress from
        // a background thread with no input event to ride in on, so its
        // dialog needs repaints requested for it the same way `lsp_state`'s
        // own background replies do.
        for (server_id, result) in self.lsp_servers.manager.poll_installs() {
            match result {
                Ok(installed) => self.lsp_settings.apply_installed(&installed),
                Err(err) => {
                    let name = self
                        .lsp_servers
                        .installers()
                        .iter()
                        .find(|server| server.id() == server_id)
                        .map_or(server_id.as_str(), |server| server.display_name());
                    crate::errors::report(
                        &mut self.last_error,
                        msg::language_server_install_failed(name, &err.to_string()),
                    );
                }
            }
        }
        for (server, result) in self.lsp_servers.manager.poll_checks() {
            self.lsp_servers.record_latest_version(server, result);
        }
        // A finished runtime scan always wins over what's in the field: it
        // only ever runs because the field was empty when the dialog opened,
        // or because Detect was clicked — which is a direct request to
        // replace whatever is there. A machine with no qualifying install
        // leaves it empty, so the server falls back to its own lookup.
        for (server_id, found) in self.lsp_servers.manager.poll_runtime_detections() {
            if let Some(home) = &found {
                *self.lsp_settings.runtime_home_mut(&server_id) = home.display().to_string();
            }
            // A machine with no qualifying install is reported inside the
            // dialog next to the field itself, not as an app-wide error: the
            // scan runs unprompted whenever the dialog opens empty, and a
            // modal error over the dialog the user just opened would be noise.
            self.lsp_servers.record_runtime_detection(server_id, found.is_some());
        }
        if self.lsp_servers.manager.busy() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        // Keep polling while an async-profiler download or capture runs on a
        // background thread (`PLAN.md` Track 26 Phase 1), the same "no input
        // event will wake us, so ask for a timed repaint" shape the language-
        // server installer above uses.
        if self.profiler_state.manager.installing() || self.profiler_state.is_capturing() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.diff.poll(&mut self.state);

        if let Some(result) = self.git_stage.poll_status()
            && let Err(err) = result
        {
            crate::errors::report(&mut self.last_error, msg::git_status_failed(&err.to_string()));
        }
        if let Some(result) = self.git_stage.poll_op() {
            match result {
                // A stage/unstage/commit/push/hunk-(un)stage only ever
                // changes what `git status` would report, never `diff_
                // hunks`/`blame` directly, so a fresh `git_stage.refresh`
                // (not `self.diff.run`) is the only follow-up needed here —
                // plus `refresh_expanded` for whichever row (if any) is
                // currently showing its own hunk breakdown, since a hunk
                // stage/unstage changes exactly that view's own data and
                // shifts every later hunk's index.
                Ok(()) => {
                    if let Some(root) = diff_root.clone() {
                        self.git_stage.refresh(root.clone());
                        self.git_stage.refresh_expanded(root);
                    }
                }
                Err(err) => crate::errors::report(&mut self.last_error, msg::git_operation_failed(&err.to_string())),
            }
        }
        if let Some(result) = self.git_stage.poll_expanded()
            && let Err(err) = result
        {
            crate::errors::report(&mut self.last_error, msg::git_diff_failed(&err.to_string()));
        }
        if let Some(result) = self.git_stage.poll_full_diff()
            && let Err(err) = result
        {
            crate::errors::report(&mut self.last_error, msg::git_diff_failed(&err.to_string()));
        }

        // A tab's "Reveal in Tree", raised inside `tabs::show` below and
        // applied to the side panel on the next frame (the panel is drawn
        // before the tab bar, so this frame's own tree is already laid out
        // by the time the request exists).
        let mut reveal_in_tree: Option<PathBuf> = None;
        // Set when the run gutter's ▶ is clicked; acted on below, after the
        // central panel closes, so starting a run borrows `self` freely
        // rather than from inside the editor's own closure.
        let mut run_request: Option<crate::widgets::editor::RunRequest> = None;
        // Set when an expect/actual gutter marker is clicked, to the line it
        // is on; acted on below for the same reason.
        let mut counterpart_request: Option<usize> = None;
        let mut welcome = crate::panels::welcome::WelcomeOutcome::default();
        // Everything but the project already open — reopening that one is
        // not a thing anyone needs offered.
        let recent_to_offer: Vec<PathBuf> = self
            .recent_projects
            .iter()
            .filter(|path| Some(*path) != self.state.project.as_ref().map(|project| &project.root))
            .cloned()
            .collect();
        egui::CentralPanel::default().show(ui, |ui| {
            show_external_change_banner(
                ui,
                &mut self.state,
                &mut self.parsers,
                &mut self.external_conflicts,
                &mut self.externally_deleted,
                &mut self.diff,
            );
            tabs::show(
                ui,
                &mut self.state,
                &mut self.pending_close,
                &mut self.parsers,
                self.editor_font,
                self.font_size,
                self.indent_settings,
                self.view_settings,
                menu_outcome.generate_request,
                &mut self.generate_dialog,
                menu_outcome.generate_method_request,
                &mut self.generate_method_dialog,
                menu_outcome.override_method_request,
                &mut self.override_method_dialog,
                &mut self.completion,
                &mut self.hover,
                &mut self.parameter_info,
                &mut self.goto_definition,
                &mut self.peek,
                crate::widgets::editor::EditorRequests {
                    case_conversion: menu_outcome.case_conversion_request,
                    sort_lines: menu_outcome.sort_lines_request,
                    unique_lines: menu_outcome.unique_lines_request,
                    doc_comment: menu_outcome.generate_doc_comment_request,
                    fold_all: menu_outcome.fold_all_request,
                    expand_all: menu_outcome.expand_all_request,
                    find: menu_outcome.find_request,
                },
                &mut self.last_error,
                &mut self.pending_editor_input,
                &mut self.cached_clipboard_text,
                jump_target.as_ref().map(|(_, char_offset)| *char_offset),
                &self.custom_templates,
                &mut self.config_properties,
                &mut self.lsp,
                &mut self.find_references,
                &mut self.rename_box,
                &mut self.code_action_gutter,
                &self.debug_state,
                &mut self.file_history,
                self.dark_mode,
                &self.save_options,
                &mut reveal_in_tree,
                &mut welcome,
                &mut run_request,
                &mut counterpart_request,
                &recent_to_offer,
            );
            if welcome.open_folder {
                self.side_panel
                    .open_folder_picker(self.state.project.as_ref().map(|p| p.root.clone()));
            }
            if welcome.new_project {
                self.new_project_wizard.open(&self.state.languages);
            }
            if let Some(path) = welcome.open_recent.take()
                && let Err(err) = self.state.open_project(path)
            {
                crate::errors::report(&mut self.last_error, msg::failed_to_open_project(&err.to_string()));
            }
            if let Some(path) = reveal_in_tree.take() {
                // Handled on the *next* frame by the panel itself: the side
                // panel is drawn before the tab bar, so its tree for this
                // frame is already laid out by the time the request exists.
                self.side_panel.request_reveal(path);
                self.side_panel_visible = true;
            }
        });

        // The run gutter's ▶ (`widgets::editor::run_gutter`): launches the
        // clicked entry point through exactly the same compile-then-`java`
        // machinery Run > Run Project uses, by the run configuration of that
        // entry point where there is one (`config_of_marker`).
        //
        // The build tool is looked up among the marker's own extension's
        // tools only: the entry point is in that extension's notation, and
        // another extension's tool claiming the directory first could not
        // launch it.
        if let Some(line) = counterpart_request.take() {
            self.go_to_counterpart_at(line);
        }
        if let Some(crate::widgets::editor::RunRequest { marker: entry, debug }) = run_request.take() {
            match self.state.project.as_ref().map(|p| p.root.clone()) {
                Some(root) => match self.state.languages.detect_build_tool_of(&root, &entry.extension_id) {
                    Some(tool) => {
                        let launch = Launch::Config(self.config_of_marker(&root, &entry.target));
                        self.launch(ui.ctx(), &root, &tool, launch, debug);
                    }
                    None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
                },
                None => crate::errors::report(&mut self.last_error, t().errors.no_project_open.to_string()),
            }
        }

        // Find references (`PLAN.md` Track 20 Phase 6): a row clicked in
        // `find_references`'s own results popup inside `tabs::show` just
        // above hands its target straight back here, rather than owning
        // `pending_navigation`/`open_path` itself — same cross-tab jump
        // primitive Ctrl+Click uses just below, and already a real byte
        // offset (each `ReferenceHit` resolved its own target file's text
        // once, back when the reply first landed), so no further UTF-16
        // conversion is needed the way `goto_definition`'s own `Target::
        // File` still requires below.
        if let Some((path, byte)) = self.find_references.take_navigation() {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            self.pending_navigation = Some((path, byte));
        }

        // Rename symbol (`PLAN.md` Track 20 Phase 7): a confirmed Enter
        // inside `rename_box`'s own popup (`tabs::show` above) fires the
        // actual request here, against the focused tab's own `Document`
        // — the widget itself has no way to reach that other than
        // through this exact `(char_offset, new_name)` handoff.
        if let Some((char_offset, new_name)) = self.rename_box.take_confirmed()
            && let Some(index) = self.state.active_tab
        {
            self.rename
                .request(&mut self.state.open_tabs[index], char_offset, &new_name, &mut self.lsp);
        }
        if let Some(Err(err)) = self.rename.poll(ui.ctx(), &mut self.state, &mut self.parsers) {
            crate::errors::report(&mut self.last_error, msg::failed_to_rename(&err));
        }

        self.formatting
            .start_requested(ui.ctx(), &mut self.state, &mut self.lsp, self.indent_settings, &mut self.last_error);
        let saved = self
            .formatting
            .poll(ui.ctx(), &mut self.state, &mut self.parsers, &mut self.last_error, &self.save_options);
        // Changed and saved within this frame: `check_for_saves` never sees
        // such a file unsaved.
        for path in saved {
            if let Some(root) = diff_root.clone() {
                self.diff.run(path, root);
            }
        }

        // Quick-fix intention actions (`PLAN.md` Track 15 Phase 1): a
        // title picked in `code_action_gutter`'s own popup (`tabs::show`
        // above) hands back the offer's already-resolved `WorkspaceEdit`
        // directly — unlike rename, no further request is needed here,
        // just the same shared `workspace_edit::apply` primitive
        // `rename.rs`'s own `apply_reply` uses.
        // An extension's fix rewrites a project file instead.
        let applied = match self.code_action_gutter.take_confirmed() {
            Some(QuickFix::Edit(edit)) => {
                crate::workspace_edit::apply(ui.ctx(), edit, &mut self.state, &mut self.parsers).map(|_| ())
            }
            Some(QuickFix::Text { path, edits }) => {
                let change = |text: &str| fg_extension::apply_save_edits(text, &edits).ok_or_else(|| t().menu.fix_no_longer_fits.to_string());
                self.linting.check_again(&path);
                crate::workspace_edit::rewrite_file(ui.ctx(), &path, &mut self.state, &mut self.parsers, change).map(|_| ())
            }
            Some(QuickFix::Project { fix, source_file }) => {
                self.apply_project_fix(ui.ctx(), &fix, &source_file).map(|_| ())
            }
            None => Ok(()),
        };
        if let Err(err) = applied {
            crate::errors::report(&mut self.last_error, msg::failed_to_apply_code_action(&err));
        }

        self.linting.update(ui.ctx(), &mut self.state, self.view_settings.show_linter_problems, &mut self.last_error);

        // Go to definition (`PLAN.md` Track 20 Phase 4): a Ctrl+Click inside
        // `tabs::show` just above (this frame, or an earlier one still
        // awaiting a reply) may have just resolved. `open_path` first, same
        // "no buffer to convert a server's line/column against until the
        // target file is actually open" shape `build_click` below already
        // has; a `Target::Ready` decompiled-source file needs no such
        // conversion (its own byte offset was already computed against the
        // exact text just written to it) but still gets marked `read_only`
        // — editing a jdt.ls decompilation and expecting Save to do
        // anything meaningful would be actively misleading.
        if let Some(target) = self.goto_definition.poll(&mut self.lsp, diff_root.as_deref()) {
            let is_decompiled = matches!(target, GotoDefinitionTarget::Ready { .. });
            let (path, byte_offset, range) = match target {
                GotoDefinitionTarget::Ready { path, byte_offset }
                | GotoDefinitionTarget::Source { path, byte_offset } => (path, Some(byte_offset), None),
                GotoDefinitionTarget::File { path, range } => (path, None, Some(range)),
            };
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            // Converted only now that `open_path` has run: a target in a
            // file with no tab yet has no buffer to convert against before.
            let byte = byte_offset.or_else(|| {
                let range = range?;
                self.state
                    .open_tabs
                    .iter()
                    .find(|doc| doc.path() == path.as_path())
                    .and_then(|doc| crate::lsp_state::utf16_range_to_bytes(&doc.buffer.to_string(), range))
                    .map(|range| range.start)
            });
            if let Some(byte) = byte {
                self.pending_navigation = Some((path.clone(), byte));
            }
            if is_decompiled && let Some(doc) = self.state.open_tabs.iter_mut().find(|doc| doc.path() == path.as_path())
            {
                doc.read_only = true;
            }
        }

        // The frame's own `Ctrl+S`/File > Save/close-confirmation-modal
        // Save/right-click Save/auto-save outcomes have all already landed
        // by now (every one of them happens inside `tabs::show` above, or —
        // for auto-save — earlier this same frame) — this is what lets
        // `check_for_saves`'s dirty-transition check see the *post*-save
        // state and fire for whichever of those actually happened, without
        // any of those save call sites needing to know this feature exists.
        self.diff.check_for_saves(&self.state, diff_root.as_deref());

        if let Some(path) = quick_switcher::show(ui, &self.state, &mut self.quick_switcher) {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path,
            );
        }
        if let Some((path, byte)) = crate::panels::counterparts::show(ui, &mut self.counterparts)
            && let Some(root) = diff_root.clone()
        {
            self.open_counterpart(root, path, byte);
        }
        if let Some(path) = go_to_file::show(ui, &self.state, &mut self.go_to_file) {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path,
            );
        }
        if let Some((path, route)) = http_routes::show(ui, &self.state, &mut self.http_routes) {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            let handler_byte = http_routes::handler_byte_in_open_buffer(&self.state, &path, &route);
            self.pending_navigation = Some((path, handler_byte));
        }
        exception_classes::show(ui, &mut self.state, &mut self.exception_classes, &mut self.config_properties);
        if let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) {
            let left_on = run_configs::show(ui, &root, &mut self.run_configs_dialog, &mut self.last_error);
            if let Some(name) = left_on {
                self.state.chosen_run_configs.insert(root.clone(), name);
            }
            let saved = project_settings_ui::show(
                ui,
                &root,
                &mut self.project_settings_ui,
                &self.state.languages.runtimes(),
                &self.runtimes,
            );
            if let Some(Err(err)) = saved {
                crate::errors::report(&mut self.last_error, msg::project_settings_unsaved(&err.to_string()));
            }
        }
        static_analysis::show_settings(
            ui,
            &mut self.static_analysis,
            &mut self.external_tool_paths,
            &self.state.languages.analyzers(),
        );
        lsp_servers::show_settings(ui, &mut self.lsp_servers, &mut self.lsp_settings);
        runtimes_ui::show_settings(ui, &mut self.runtimes_ui, &self.state.languages.runtimes(), &mut self.runtimes);
        extensions_ui::show(ui, &mut self.extensions_ui);
        new_project::show(ui, &mut self.new_project_wizard, &mut self.state);
        // A project opened during this frame is acted on by the next one.
        if self.state.project.as_ref().map(|project| &project.root) != self.last_seen_project.as_ref() {
            ui.ctx().request_repaint();
        }

        self.show_draft_restore_prompt(ui);
        self.discard_settled_drafts();
        drain_errors_into_toasts(&mut self.last_error, &mut self.toasts);
        self.toasts.show(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        persist_session(storage, &self.state, &self.recent_projects);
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
    }
}

#[cfg(test)]
mod app_test;
#[cfg(test)]
mod e2e_test;
