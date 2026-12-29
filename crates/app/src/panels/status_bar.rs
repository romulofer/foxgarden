//! The status bar across the bottom of the window: one line reporting
//! whatever the app is doing *on its own initiative* — a language server
//! coming up, a background install, a Checkstyle/PMD run, a classpath scan,
//! a `git` refresh.
//!
//! Every job it reports already runs on its own thread and is polled once
//! per frame from `FoxGardenApp::ui`, so that none of them can ever join
//! the keystroke-to-pixels path (`AGENTS.md`). That discipline is also what
//! made them invisible: opening a `.java` file spawns jdt.ls and then waits
//! out a handshake that takes tens of seconds on a real project, during
//! which the editor looks exactly like one whose language support is simply
//! broken. The bar is the one place that says otherwise.
//!
//! Gathering ([`BackgroundWork::gather`]) is kept apart from labelling
//! ([`activities`]) and from drawing ([`show`]): each subsystem owns its
//! own "am I busy" answer, the mapping from those answers to what the bar
//! actually says is then a pure function over a plain struct, and no test
//! of it has to spawn a real child process to reach a given line.

use fg_i18n::{msg, t};

use crate::keymap;
use crate::panels::command_palette::Command;
use crate::style::icons;
use crate::style::indent::IndentSettings;

use crate::debug_state::{DebugState, DebugStatus};
use crate::lsp_state::LspState;
use crate::panels::build_panel::BuildState;
use crate::panels::git_diff::DiffState;
use crate::panels::git_stage::GitStageState;
use crate::panels::lsp_servers::LspServersState;
use crate::panels::config_properties::ConfigPropertiesState;
use crate::panels::static_analysis::StaticAnalysisState;
use crate::tool_manager::ToolManagerState;
use fg_extension::AnalyzerHandle;

/// The spinner's diameter, in points. Sized to sit inside a body-text line
/// rather than stretch the bar taller than the text it precedes.
const SPINNER_SIZE: f32 = 12.0;

/// Every autonomous job in flight this frame, as reported by whichever
/// subsystem owns it. A plain snapshot with no borrows of its own, so
/// [`activities`] can be exercised against a hand-built one.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct BackgroundWork {
    /// Display names of language servers still inside their `initialize`
    /// handshake (`"JDTLS"`).
    pub starting_servers: Vec<String>,
    /// Display name plus latest `language/status` message of every `Ready`
    /// server still importing its project in the background
    /// (`LspState::indexing_servers`) — the handshake above finishes in
    /// seconds regardless of project size; this is the (often much longer)
    /// import that follows it, with jdt.ls' own progress text.
    pub indexing_servers: Vec<(String, String)>,
    /// Running installs: display name plus the job's own latest progress
    /// line, when it reports one. Language-server installs do (jdt.ls is
    /// built from source and takes minutes — see `lsp_manager`); external
    /// tools are a single download, so they report none.
    pub installing: Vec<(String, Option<String>)>,
    /// Display names of the servers/tools whose "Check for Updates" is
    /// still waiting on the GitHub API.
    pub checking_versions: Vec<String>,
    /// A `detect_runtime_home` scan of this machine's runtime installs.
    pub detecting_runtime: bool,
    /// Display names of the analyzers with a scan in flight.
    pub running_analyzers: Vec<String>,
    /// A `mvn`/`gradle` classpath resolution feeding config
    /// completion.
    pub scanning_classpath: bool,
    /// Any `git` subprocess at all: a `status` refresh, a `diff`/`blame`
    /// scan, or a stage/commit/push. Reported as one line rather than
    /// itemised — they're all "the app is talking to git", and several
    /// routinely overlap after a single save.
    pub running_git: bool,
    /// A debug session's own launch handshake in flight (`PLAN.md` Track 23
    /// Phase 1) — `Some` only while `DebugStatus::Starting`; once `Attached`
    /// the Run menu's own button already reads `Stop`, a persistent enough
    /// signal that this ambient line would just be redundant noise once the
    /// handshake itself is done.
    pub debug_starting: bool,
    /// The build, the tests or the program started last, in the words of the
    /// Run menu. A program may run for hours, and the bar must not ask for a
    /// frame all that time.
    pub running_task: Option<&'static str>,
    pub running_program: bool,
}

impl BackgroundWork {
    /// Asks every subsystem that owns a background job what it's doing
    /// right now. Cheap enough to call every frame: each answer is an
    /// `Option`/`HashMap` emptiness check, no I/O and no allocation beyond
    /// the handful of names actually collected.
    #[expect(
        clippy::too_many_arguments,
        reason = "each parameter is a distinct subsystem asked what it is doing, not a bundle waiting to be a struct"
    )]
    pub fn gather(
        lsp: &LspState,
        lsp_servers: &LspServersState,
        static_analysis: &StaticAnalysisState,
        analyzers: &[AnalyzerHandle],
        config_properties: &ConfigPropertiesState,
        git_stage: &GitStageState,
        diff: &DiffState,
        debug: &DebugState,
        build: &BuildState,
    ) -> Self {
        let tools = &static_analysis.tool_manager;
        Self {
            starting_servers: lsp.starting_servers(),
            indexing_servers: lsp.indexing_servers(),
            installing: installing_servers(lsp_servers).chain(installing_tools(tools, analyzers)).collect(),
            checking_versions: checking_servers(lsp_servers).chain(checking_tools(tools, analyzers)).collect(),
            detecting_runtime: lsp_servers.manager.detecting_any_runtime_home(),
            running_analyzers: analyzers
                .iter()
                .filter(|analyzer| static_analysis.running(analyzer.id()))
                .map(|analyzer| analyzer.display_name().to_string())
                .collect(),
            scanning_classpath: config_properties.scanning(),
            running_git: diff.running()
                || git_stage.status_running()
                || git_stage.op_running()
                || git_stage.expanded_running()
                || git_stage.full_diff_running(),
            debug_starting: matches!(debug.status(), DebugStatus::Starting(_)),
            running_task: running_task(build),
            running_program: build.is_run_running() || build.is_docker_compose_running(),
        }
    }
}

pub fn running_task(build: &BuildState) -> Option<&'static str> {
    let common = &t().common;
    [
        (build.is_build_running(), common.running_build),
        (build.is_test_running(), common.running_tests),
        (build.is_coverage_running(), common.running_coverage),
        (build.is_docker_build_run_running(), common.running_docker_build),
    ]
    .into_iter()
    .find_map(|(is_running, label)| is_running.then_some(label))
}

fn installing_servers(servers: &LspServersState) -> impl Iterator<Item = (String, Option<String>)> {
    servers
        .installers()
        .iter()
        .filter(|server| servers.manager.was_asked_for(server.id()))
        .map(|server| {
            (
                server.display_name().to_string(),
                servers.manager.status(server.id()).map(str::to_string),
            )
        })
}

fn installing_tools<'a>(
    tools: &'a ToolManagerState,
    analyzers: &'a [AnalyzerHandle],
) -> impl Iterator<Item = (String, Option<String>)> + 'a {
    analyzers
        .iter()
        .filter(|analyzer| tools.installing(analyzer.id()))
        .map(|analyzer| (analyzer.display_name().to_string(), None))
}

fn checking_servers(servers: &LspServersState) -> impl Iterator<Item = String> {
    servers
        .installers()
        .iter()
        .filter(|server| servers.manager.checking(server.id()))
        .map(|server| server.display_name().to_string())
}

fn checking_tools<'a>(
    tools: &'a ToolManagerState,
    analyzers: &'a [AnalyzerHandle],
) -> impl Iterator<Item = String> + 'a {
    analyzers
        .iter()
        .filter(|analyzer| tools.checking(analyzer.id()))
        .map(|analyzer| analyzer.display_name().to_string())
}

/// One job, as the bar words it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// What's running, already localised — `"Iniciando JDTLS…"`.
    pub label: String,
    /// The job's own latest progress line, when it reports one. Comes from
    /// the job itself (`lsp_manager`'s install reports `"Cloning…"`,
    /// `"Building…"`), so unlike `label` it isn't translated.
    pub detail: Option<String>,
    /// Whether it only ends when the user wants it to: a program. No spinner
    /// turns for that one, each turn of which is a frame.
    pub is_lasting: bool,
    /// Whether the Build tab shows its output, which a click then opens.
    pub has_output: bool,
}

impl Activity {
    fn new(label: String) -> Self {
        Self { label, detail: None, is_lasting: false, has_output: false }
    }

    /// The single string the bar paints for this job — label plus whatever
    /// progress detail the job last reported.
    pub fn text(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{} {detail}", self.label),
            None => self.label.clone(),
        }
    }
}

/// Words `work` as one [`Activity`] per running job, most worth naming
/// first: the bar only has room to *name* one, so the order decides which
/// job that is when several overlap. Starting servers lead because they
/// block real editing features (no completions, no diagnostics until one is
/// up); version checks and the JDK scan trail because they finish in a
/// second and change nothing the user is waiting on.
pub fn activities(work: &BackgroundWork) -> Vec<Activity> {
    let mut activities = Vec::new();
    if let Some(task) = work.running_task {
        activities.push(Activity { has_output: true, ..Activity::new(task.to_string()) });
    }
    for name in &work.starting_servers {
        activities.push(Activity::new(msg::starting_language_server(name)));
    }
    for (name, message) in &work.indexing_servers {
        activities.push(Activity {
            detail: Some(message.clone()),
            ..Activity::new(msg::indexing_language_server(name))
        });
    }
    for (name, detail) in &work.installing {
        activities.push(Activity {
            detail: detail.clone(),
            ..Activity::new(msg::installing_named(name))
        });
    }
    for name in &work.running_analyzers {
        activities.push(Activity::new(msg::running_analyzer(name)));
    }
    if work.scanning_classpath {
        activities.push(Activity::new(t().status_bar.scanning_classpath.to_string()));
    }
    if work.running_git {
        activities.push(Activity::new(t().status_bar.running_git.to_string()));
    }
    for name in &work.checking_versions {
        activities.push(Activity::new(msg::checking_for_updates_to(name)));
    }
    if work.detecting_runtime {
        activities.push(Activity::new(t().status_bar.detecting_runtime.to_string()));
    }
    if work.debug_starting {
        activities.push(Activity::new(t().common.running_debug.to_string()));
    }
    if work.running_program {
        activities.push(Activity { is_lasting: true, has_output: true, ..Activity::new(t().common.running_run.to_string()) });
    }
    activities
}

/// Draws the bar: a spinner and the first activity's text, plus a `+N`
/// count for however many others are running, all of which the hover text
/// then lists in full. Idle shows a dimmed "Ready" rather than nothing at
/// all — an empty strip along the bottom of the window reads as a bug, and
/// "nothing is running" is itself worth being able to see.
///
/// The spinner requests its own repaints (`egui::Spinner`), which is also
/// what keeps `FoxGardenApp::ui`'s once-per-frame polling of these very
/// jobs running while one is in flight: no user input arrives during a
/// multi-minute install, and none is needed.
/// `has_failed`: whether what was built or run last did, which is said while
/// nothing else is.
pub fn show(
    ui: &mut egui::Ui,
    activities: &[Activity],
    has_failed: bool,
    document: Option<&DocumentStatus>,
    is_panel_open: bool,
) -> Option<StatusClick> {
    let mut clicked = None;
    // The document's own facts sit on the right, where every editor puts
    // them, and are laid out first so the (variable-length) activity text on
    // the left can't push them off screen. The activities go in a
    // left-to-right layout nested *inside* the right-to-left one, which hands
    // them whatever width is left on the left. Laid out after the
    // right-to-left block instead, as siblings, they started at the right edge
    // that block had moved the cursor to, and were clipped away whenever a
    // file was open.
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if show_panel_button(ui, is_panel_open) {
                clicked = Some(StatusClick::BottomPanel);
            }
            if document.is_some_and(|document| show_document_status(ui, document)) {
                clicked = Some(StatusClick::Problems);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                clicked = show_activities(ui, activities, has_failed).or(clicked);
            });
        });
    });
    clicked
}

/// Hides the bottom panel and brings it back, always in the same place.
fn show_panel_button(ui: &mut egui::Ui, is_panel_open: bool) -> bool {
    let icon = if is_panel_open { icons::BOTTOM_PANEL } else { icons::BOTTOM_PANEL_HIDDEN };
    let button = ui.add(egui::Button::new(icon.to_string()).small().frame_when_inactive(false));
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t().menu.bottom_panel));
    button.on_hover_text(keymap::hint(t().menu.bottom_panel, Command::ToggleBottomPanel)).clicked()
}

/// What was clicked in the bar, by what there is to see of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusClick {
    BottomPanel,
    Problems,
    Build,
}

fn show_activities(ui: &mut egui::Ui, activities: &[Activity], has_failed: bool) -> Option<StatusClick> {
    let Some((first, rest)) = activities.split_first() else {
        if !has_failed {
            ui.weak(t().status_bar.ready);
            return None;
        }
        let text = egui::RichText::new(format!("{} {}", icons::ERROR, t().status_bar.run_failed)).color(ui.visuals().error_fg_color);
        let label = ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
        return label.on_hover_text(t().status_bar.run_failed_hint).clicked().then_some(StatusClick::Build);
    };
    if first.is_lasting {
        ui.label(icons::RUN.to_string());
    } else {
        ui.add(egui::Spinner::new().size(SPINNER_SIZE));
    }
    let mut clicked = None;
    let response = if first.has_output {
        let label = ui.add(egui::Label::new(first.text()).sense(egui::Sense::click()));
        clicked = label.clicked().then_some(StatusClick::Build);
        label.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t().status_bar.run_failed_hint)
    } else {
        ui.label(first.text())
    };
    if rest.is_empty() {
        return clicked;
    }
    let response = response | ui.weak(format!("+{}", rest.len()));
    let all: Vec<String> = activities.iter().map(Activity::text).collect();
    response.on_hover_text(all.join("\n"));
    clicked
}

/// What the bar reports about the file currently being edited. Everything
/// here was previously invisible: the caret position, what language the
/// editor thinks the file is, what a Tab key inserts, and whether the file
/// has problems in it — all of which a user has to be able to check
/// without hunting through menus.
pub struct DocumentStatus {
    /// 1-based, as every editor displays them (and as compiler output
    /// refers to them), not the 0-based indices the buffer uses.
    pub line: usize,
    pub column: usize,
    /// The language's display name, already resolved. `None` for a file
    /// no registered extension claims — worth saying explicitly, since
    /// that's also why it has no highlighting or completion.
    ///
    /// Resolved by the caller rather than here because a display name now
    /// comes from whichever extension contributed the language (`PLAN.md`
    /// Track 24 Phase 2), and the status bar has no business holding a
    /// registry just to render one word.
    pub language_name: Option<String>,
    /// The file's source set (`commonMain`), when its project has them.
    pub source_set: Option<String>,
    pub indent: IndentSettings,
    pub errors: usize,
    pub warnings: usize,
}

fn show_document_status(ui: &mut egui::Ui, document: &DocumentStatus) -> bool {
    // Right-to-left layout: added last renders leftmost.
    let indent = if document.indent.use_tabs {
        msg::status_indent_tabs(document.indent.width)
    } else {
        msg::status_indent_spaces(document.indent.width)
    };
    ui.weak(indent);
    ui.weak("·");
    ui.weak(match &document.language_name {
        Some(name) => name.clone(),
        None => t().status_bar.plain_text.to_string(),
    });
    if let Some(source_set) = &document.source_set {
        ui.weak("·");
        ui.weak(source_set).on_hover_text(t().status_bar.source_set_hint);
    }
    ui.weak("·");
    ui.weak(msg::status_line_column(document.line, document.column));

    if document.errors == 0 && document.warnings == 0 {
        return false;
    }
    ui.weak("·");
    let counts = format!(
        "{} {}  {} {}",
        icons::ERROR,
        document.errors,
        icons::WARNING,
        document.warnings
    );
    ui.add(egui::Label::new(counts).sense(egui::Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(t().status_bar.diagnostics_hint)
        .clicked()
}

#[cfg(test)]
mod status_bar_test;
