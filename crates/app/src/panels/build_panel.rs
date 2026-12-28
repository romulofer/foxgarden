//! The dockable Build Output panel (`PLAN.md` Track 22 — Build/Run, one
//! shared panel per Phase 1's own "Shared dockable output panel" text):
//! runs whatever compile command the project's own build tool contributes
//! (`BuildToolHandle::command`) on a background thread, streaming its
//! stdout+stderr live into a scrollable log; a row the same tool recognized
//! as a compiler diagnostic is also a click-to-jump entry (`pending_navigation`,
//! the same mechanism the HTTP route map already established — see
//! `app.rs`'s own `jump_to`/`resolve_pending_navigation`).
//!
//! Streaming, not spawn-wait-collect: this codebase's other background-job
//! helpers (`static_analysis`, classpath resolution, ...) all call
//! `Command::output()` and hand back one finished `Result` — fine for a
//! scan with no user-facing progress, wrong for a build/run a user is
//! actively watching. This instead mirrors `pty_session::PtySession`'s own
//! shape (a background reader thread pushing into an `mpsc` channel,
//! drained non-blockingly once a frame) — line-buffered rather than raw
//! bytes (no terminal emulation needed here). What arrives asks for a frame
//! (`waking.rs`): a server that runs for hours and prints nothing costs none.
//!
//! `PLAN.md` Track 22 Phase 2 ("Run") reuses this exact same streaming
//! plumbing rather than growing its own copy: `start_run` spawns the same
//! compile command `start_build` does, and `poll`'s own `Finished` handling
//! chains straight into the launch the same tool assembles
//! (`BuildToolHandle::run_command`) once that compile succeeds — both stages append to the same
//! `rows`, so a Run's own compiler-error and program-output lines share one
//! continuous, scrollable log. `Stop` (Phase 2's own checkpoint) needs a
//! live handle to whichever child is *currently* running to kill it, which
//! `start_build`'s original single-shot design didn't keep around at all —
//! `child` is now an `Arc<Mutex<Option<TiedChild>>>` shared with the
//! completion-waiting thread (which locks it to call `wait()` rather than
//! owning the child outright), so `stop()` can reach in and kill it from
//! the UI thread at any time, mid-compile or mid-run alike.

mod links;
mod output;
mod results;
mod starting;
mod waking;

use std::ops::Range;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use fg_core::{BuildProblem, BuildToolHandle, ProblemSeverity, RunConfig};
use fg_extension::{CommandSpec, LocalizedText, ProjectFix, ProjectTaskHandle};
use fg_i18n::{msg, t};

use super::command_palette::Command;
use crate::keymap::{self, Action};
use crate::tied_child::TiedChild;

use results::CoverageResult;
pub use results::apply_coverage_results;
use starting::program_command;
use waking::{Wake, events};

/// One line of accumulated output, with the `BuildProblem` it parsed to (if
/// any) already computed once, when the line arrived, rather than
/// re-parsed every frame the panel repaints. Always `None` for a Run
/// stage's own program-output lines — a tool only ever recognizes a
/// compiler diagnostic's own line shape.
struct BuildRow {
    text: String,
    problem: Option<BuildProblem>,
    /// The web addresses in the text (`links::links`).
    links: Vec<Range<usize>>,
}

impl BuildRow {
    fn new(text: String, problem: Option<BuildProblem>) -> Self {
        let links = links::links(&text);
        Self { text, problem, links }
    }
}

/// The most rows kept. Past it the oldest go, a tenth at a time: a server left
/// running prints without end.
const MAX_ROWS: usize = 50_000;
/// The longest that one frame takes in output. A program that prints faster than
/// it is read waits, as it does for a terminal, and the editor does not.
const POLL_TIME: Duration = Duration::from_millis(8);

enum BuildEvent {
    Line(String),
    Finished { success: bool },
    /// The compiled program's launch, once worked out (`Stage::RunResolving`).
    Launch(Result<CommandSpec, String>),
}

/// What the currently in-flight process (if any) is for. `Build` stops
/// after that one command; `RunCompiling` chains a second launch (`java` on
/// the JVM) once the compile it's currently streaming succeeds, transitioning
/// to `RunLaunched` for that second process. A tool with nothing to compile
/// goes straight to `RunLaunched`. `Test` also stops after one
/// command (a test task already compiles everything it needs on its own,
/// unlike Run's separate launch) but its own `Finished` handling
/// additionally summarizes the tool's own test report once the process exits, appending that summary (and a
/// clickable row per failing test) to the same log.
enum Stage {
    Build,
    RunCompiling {
        project_root: PathBuf,
        tool: BuildToolHandle,
        config: RunConfig,
        /// Where the program looks for its debugger, when it is debugged.
        debug_port: Option<u16>,
    },
    /// Working out how to launch what was just compiled, on a thread of its
    /// own: resolving the classpath runs Maven or Gradle again.
    RunResolving,
    RunLaunched,
    Test {
        project_root: PathBuf,
        tool: BuildToolHandle,
        /// The class or `class#method` a narrowed run was asked for. The
        /// build tool's report directory can still hold the results of earlier
        /// runs of other classes, so the summary keeps only what matches.
        filter: Option<String>,
    },
    /// A run configuration's command line of the build tool. It may run tests or
    /// not: a summary of those that ran follows it.
    Task {
        project_root: PathBuf,
        tool: BuildToolHandle,
        /// Where it runs.
        dir: PathBuf,
        started: SystemTime,
    },
    /// An extension's own task that runs tests (`ProjectTaskHandle`): on exit
    /// the extension reads the reports the task named, the way `Test` asks the
    /// build tool.
    TaskTests {
        task: ProjectTaskHandle,
    },
    /// Run with Coverage (`PLAN.md` Track 13 Phase 1, Maven-only): one
    /// `mvn` process running `prepare-agent`+`test`+`report` back to back
    /// (`BuildTask::Coverage` — one process, not a chained pair the way
    /// `RunCompiling` chains into a second launch). `poll`'s own `Finished`
    /// handling asks the tool for the resulting report
    /// (`BuildToolHandle::coverage_results`) once this exits successfully.
    Coverage {
        project_root: PathBuf,
        tool: BuildToolHandle,
    },
    /// Docker "Build & Run" (`PLAN.md` Track 14 Phase 1): `docker build`
    /// running against `project_root`'s `Dockerfile`; `poll`'s own
    /// `Finished` handling chains straight into `docker run --rm` of the
    /// image it just built once that succeeds, the same "compile, then
    /// launch" chain `RunCompiling`/`RunLaunched` already establish for
    /// `mvn`/`gradle` + `java`.
    DockerBuild {
        project_root: PathBuf,
    },
    /// The `docker run --rm` launched once `DockerBuild` finishes — no
    /// further chaining, so this needs no fields of its own, same as
    /// `RunLaunched`. The container's own name (for `docker stop`) lives in
    /// `BuildState::docker_teardown`, not here, since it has to outlive the
    /// stage being `take`n in `poll`.
    DockerRun,
    /// Docker Compose "Up" (`PLAN.md` Track 14 Phase 1): one `docker
    /// compose up --build` process covering build-and-start together, no
    /// chained second process — same one-process shape `Coverage` already
    /// uses for a tool that does everything itself.
    DockerCompose,
}

/// What Phase 2 has to tear down for the Docker task currently in flight —
/// the piece killing the local `docker` client `Child` can't do on its own
/// (the container/stack lives on the daemon, not as our child process). Set
/// the moment a `docker run`/`docker compose up` starts, cleared once it
/// ends (either torn down explicitly by `stop`/`shutdown`, or on its own
/// when `poll` sees it finish — a `--rm` container removes itself on exit).
#[derive(Clone)]
enum DockerTeardown {
    /// `docker stop <name>` for a `docker_run_command` container.
    Container(String),
    /// `docker compose -f <file> down` for a `docker_compose_up_command`
    /// stack.
    Compose(PathBuf),
}

impl DockerTeardown {
    fn command(&self) -> std::process::Command {
        match self {
            DockerTeardown::Container(name) => fg_core::docker_stop_command(name),
            DockerTeardown::Compose(file) => fg_core::docker_compose_down_command(file),
        }
    }
}

#[derive(Default)]
pub struct BuildState {
    rows: Vec<BuildRow>,
    /// How many rows came before the first of `rows` and are gone.
    dropped: usize,
    layout: output::RowLayout,
    /// Asks for a frame when something arrives.
    wake: Arc<Wake>,
    rx: Option<Receiver<BuildEvent>>,
    child: Arc<Mutex<Option<TiedChild>>>,
    stage: Option<Stage>,
    last_success: Option<bool>,
    /// The user ended it: no success, and no failure to tell of either.
    was_stopped: bool,
    /// Set once by `poll`'s own `Coverage` `Finished` handling, drained by
    /// `take_coverage_result` — a getter separate from `show`'s own return
    /// value (which only carries a click target) since growing that
    /// signature for a second, unrelated payload would be a worse fit than
    /// a dedicated drain method.
    coverage_result: Option<CoverageResult>,
    /// The running Docker container/stack this state is responsible for
    /// stopping (`PLAN.md` Track 14 Phase 2), or `None` when no Docker task
    /// is live. Read by `stop` (fire-and-forget teardown) and `shutdown`
    /// (blocking teardown on app close).
    docker_teardown: Option<DockerTeardown>,
    /// Whichever build tool produced the output currently streaming in — the
    /// only thing that can say whether a line names a compiler diagnostic.
    /// Kept beside `stage` rather than inside it because a Docker task has
    /// output but no build tool, and `Stage` would then need the field on
    /// every arm.
    output_tool: Option<BuildToolHandle>,
    /// Whether the running task is a debug session's program.
    debugged: bool,
    /// The project root the running task's tool was started for; a problem whose
    /// file the tool printed relative is taken from it.
    output_root: Option<PathBuf>,
    /// What would make the build that just failed succeed, until one is picked
    /// or something else is started.
    fixes: Vec<ProjectFix>,
    /// The filter that runs the tests again that failed in the last run
    /// (`Extension::failed_tests_filter`), and how many they are.
    failed_tests: Option<(String, usize)>,
}

/// What a click in the panel asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum BuildPanelAction {
    /// To open the file at a line and column, both 1-based, straight from the
    /// compiler: not yet a byte offset.
    Open(PathBuf, usize, usize),
    /// To change a file of the project and build it anew.
    Fix(ProjectFix),
    /// To start what was run last once more.
    RunAgain,
    /// To run the tests this filter names, those that failed.
    RunFailedTests(String),
}

impl BuildState {
    /// One whose every event asks for a frame of `ctx`, so that none has to be
    /// drawn while nothing happens.
    pub fn waking(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        Self { wake: Arc::new(Wake::new(move || ctx.request_repaint())), ..Self::default() }
    }

    pub fn running(&self) -> bool {
        self.rx.is_some()
    }

    /// Whether what ran last failed by itself.
    pub fn has_failed(&self) -> bool {
        !self.running() && !self.was_stopped && self.last_success == Some(false)
    }

    /// Distinguishes which of the two menu actions is currently in flight
    /// (they share this one panel/state, but Run > Build and Run > Run
    /// Project each need their own "am I busy" answer to disable/relabel
    /// only themselves, not both, while the other's job runs).
    pub fn is_build_running(&self) -> bool {
        self.running() && matches!(self.stage, Some(Stage::Build | Stage::Task { .. }))
    }

    pub fn is_run_running(&self) -> bool {
        self.running() && matches!(self.stage, Some(Stage::RunCompiling { .. } | Stage::RunResolving | Stage::RunLaunched))
    }

    /// Whether a debug session's program is being compiled or running: false
    /// again once it ends, or once anything else is started in its place.
    pub fn is_debug_running(&self) -> bool {
        self.running() && self.debugged
    }

    pub fn is_test_running(&self) -> bool {
        self.running() && matches!(self.stage, Some(Stage::Test { .. }) | Some(Stage::TaskTests { .. }))
    }

    /// The PID of the launched `java` program, once a Run has reached its
    /// `RunLaunched` stage — the profiler (`PLAN.md` Track 26) attaches to
    /// this. `None` during the `RunCompiling` stage (the child is then the
    /// `mvn`/`gradle` compiler, not the user's own JVM worth profiling) and
    /// whenever nothing is running. Reads the shared `child` handle
    /// `spawn_process`/`stop` also hold, so it reflects the process actually
    /// alive right now.
    pub fn run_pid(&self) -> Option<u32> {
        if !matches!(self.stage, Some(Stage::RunLaunched)) {
            return None;
        }
        self.child.lock().ok()?.as_ref().map(|child| child.id())
    }

    pub fn is_coverage_running(&self) -> bool {
        self.running() && matches!(self.stage, Some(Stage::Coverage { .. }))
    }

    /// Distinguishes Docker "Build & Run" from Docker Compose "Up" the same
    /// way `is_build_running`/`is_run_running` distinguish Build from Run —
    /// each menu entry needs its own "am I busy" answer.
    pub fn is_docker_build_run_running(&self) -> bool {
        self.running() && matches!(self.stage, Some(Stage::DockerBuild { .. }) | Some(Stage::DockerRun))
    }

    pub fn is_docker_compose_running(&self) -> bool {
        self.running() && matches!(self.stage, Some(Stage::DockerCompose))
    }

    /// Drains a completed coverage run's parsed result, if any finished
    /// since the last poll — called once a frame from `FoxGardenApp::ui`,
    /// right after `build_panel::show` (the only place `poll` actually
    /// runs).
    pub fn take_coverage_result(&mut self) -> Option<CoverageResult> {
        self.coverage_result.take()
    }

    /// Kills whichever process is currently in flight (the compile, or the
    /// launched `java` run) and what it started (`TiedChild::kill_tree`:
    /// `mvn spring-boot:run`'s forked `java`) — real termination, not just
    /// dropping our own handle to it (which would leave it running,
    /// detached). A no-op if nothing is running.
    pub fn stop(&mut self) {
        self.was_stopped |= self.running();
        // No process to kill yet, only a launch that must not happen.
        if matches!(self.stage, Some(Stage::RunResolving)) {
            self.rx = None;
            self.stage = None;
            self.last_success = Some(false);
        }
        if let Ok(mut guard) = self.child.lock()
            && let Some(child) = guard.as_mut()
        {
            let _ = child.kill_tree();
        }
        // Killing the local `docker` client above doesn't stop the
        // container/stack it launched (Track 14 Phase 2) — that runs on the
        // daemon. Tear it down explicitly, on a background thread so
        // `docker stop`'s own up-to-10s graceful shutdown never freezes the
        // UI. Fire-and-forget: the daemon does the work regardless of
        // whether we wait on the client.
        if let Some(teardown) = self.docker_teardown.take() {
            let mut command = teardown.command();
            command.stdout(Stdio::null()).stderr(Stdio::null());
            std::thread::spawn(move || {
                let _ = command.status();
            });
        }
    }

    /// The app-close counterpart to `stop` (`PLAN.md` Track 14 Phase 2:
    /// "quitting the app stops everything still tracked"): same teardown,
    /// but run to completion rather than fire-and-forget — once the process
    /// exits, a background thread wouldn't survive to finish the `docker
    /// stop`, so this blocks (briefly) to guarantee the container/stack is
    /// actually stopped before FoxGarden goes away, not left orphaned on the
    /// daemon.
    pub fn shutdown(&mut self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(child) = guard.as_mut()
        {
            let _ = child.kill_tree();
        }
        if let Some(teardown) = self.docker_teardown.take() {
            let mut command = teardown.command();
            command.stdout(Stdio::null()).stderr(Stdio::null());
            let _ = command.status();
        }
    }

    /// Adds a line the running program did not print itself, such as a log
    /// point's.
    pub fn push_line(&mut self, text: String) {
        self.push_row(BuildRow::new(text, None));
    }

    fn push_row(&mut self, row: BuildRow) {
        if self.rows.len() >= MAX_ROWS {
            let count = MAX_ROWS / 10;
            self.rows.drain(..count);
            self.dropped += count;
            self.layout.drop_first(count);
        }
        self.rows.push(row);
    }

    /// Everything the panel shows, one row a line.
    #[cfg(test)]
    pub fn output(&self) -> String {
        self.rows.iter().map(|row| format!("{}\n", row.text)).collect()
    }

    fn reset(&mut self) {
        self.stop();
        self.rows.clear();
        self.dropped = 0;
        self.layout = output::RowLayout::default();
        self.rx = None;
        self.stage = None;
        self.debugged = false;
        self.last_success = None;
        self.was_stopped = false;
        self.coverage_result = None;
        self.output_tool = None;
        self.output_root = None;
        self.fixes.clear();
        self.failed_tests = None;
    }

    /// Takes in what the running task printed and starts what follows it (the
    /// program after its compile). Called every frame, by the app as well as by
    /// the panel: a run goes on while another tab of the dock is on screen.
    pub fn poll(&mut self) {
        let Some(rx) = self.rx.take() else { return };
        self.wake.rest();
        let started = Instant::now();
        let mut still_running = true;
        loop {
            if started.elapsed() > POLL_TIME {
                self.wake.ask();
                break;
            }
            match rx.try_recv() {
                Ok(BuildEvent::Line(text)) => {
                    let problem = self.output_tool.as_ref().and_then(|tool| tool.parse_output_line(&text)).map(|mut problem| {
                        if problem.path.is_relative()
                            && let Some(root) = &self.output_root
                        {
                            problem.path = root.join(&problem.path);
                        }
                        problem
                    });
                    self.push_row(BuildRow::new(text, problem));
                }
                Ok(BuildEvent::Launch(launch)) => {
                    still_running = false;
                    self.stage = None;
                    let failure = match launch {
                        Ok(spec) => match self.spawn_process(spec.to_command()) {
                            Ok(()) => {
                                // The program's own errors name files relative to
                                // where it runs, not to the project.
                                self.output_root = Some(spec.cwd.clone());
                                self.stage = Some(Stage::RunLaunched);
                                None
                            }
                            Err(err) => Some(msg::program_not_launched(&err.to_string())),
                        },
                        Err(err) => Some(msg::classpath_not_resolved(&err.to_string())),
                    };
                    if let Some(text) = failure {
                        self.push_row(BuildRow::new(text, None));
                        self.last_success = Some(false);
                    }
                    break;
                }
                Ok(BuildEvent::Finished { success }) => {
                    still_running = false;
                    if !success {
                        self.look_for_fixes();
                    }
                    match self.stage.take() {
                        Some(Stage::RunCompiling {
                            project_root,
                            tool,
                            config,
                            debug_port,
                        }) if success => {
                            let (tx, rx) = events(&self.wake);
                            std::thread::spawn(move || {
                                let launch = program_command(&tool, &project_root, &config, debug_port);
                                let _ = tx.send(BuildEvent::Launch(launch));
                            });
                            self.rx = Some(rx);
                            self.stage = Some(Stage::RunResolving);
                        }
                        Some(Stage::Test { project_root, tool, filter }) => {
                            self.last_success = Some(success);
                            self.append_test_summary(&project_root, &tool, filter.as_deref());
                        }
                        Some(Stage::Task { project_root, tool, dir, started }) => {
                            self.last_success = Some(success);
                            self.append_task_summary(&project_root, &tool, &dir, started);
                        }
                        Some(Stage::TaskTests { task }) => {
                            self.last_success = Some(success);
                            let results = task.test_results();
                            let cases: Vec<_> = results.iter().map(|r| r.case.clone()).collect();
                            self.push_test_rows(&cases, |case| {
                                let at = results.iter().find(|r| r.case == *case)?.at.clone()?;
                                Some((at.path, at.line))
                            });
                        }
                        Some(Stage::Coverage { project_root, tool }) => {
                            self.last_success = Some(success);
                            if success {
                                self.finish_coverage(&project_root, &tool);
                            } else {
                                self.push_row(BuildRow::new(t().dock.coverage_failed.into(), None));
                            }
                        }
                        Some(Stage::DockerBuild { project_root }) if success => {
                            let name = fg_core::container_name(&project_root);
                            match self.spawn_process(fg_core::docker_run_command(&project_root, &name)) {
                                Ok(()) => {
                                    self.stage = Some(Stage::DockerRun);
                                    // The container is now (being) started under
                                    // `name`, so `stop`/`shutdown` owe it a
                                    // `docker stop`.
                                    self.docker_teardown = Some(DockerTeardown::Container(name));
                                }
                                Err(err) => {
                                    self.push_row(BuildRow::new(msg::container_not_run(&err.to_string()), None));
                                    self.last_success = Some(false);
                                }
                            }
                        }
                        // A Docker container/stack that finished on its own —
                        // a `--rm` container removes itself on exit, and a
                        // `compose up` that returns has already stopped — so
                        // there's nothing left to tear down.
                        Some(Stage::DockerRun) | Some(Stage::DockerCompose) => {
                            self.docker_teardown = None;
                            self.last_success = Some(success);
                        }
                        _ => self.last_success = Some(success),
                    }
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    still_running = false;
                    break;
                }
            }
        }
        if still_running {
            self.rx = Some(rx);
        }
    }
}

fn has_failed(case: &fg_core::TestCase) -> bool {
    matches!(case.outcome, fg_core::TestOutcome::Failed | fg_core::TestOutcome::Errored)
}

/// Draws the panel and polls its background job for this frame. Returns what
/// was clicked. For a problem row, `app.rs`'s own
/// call site opens that path and converts through its now-live buffer
/// before setting `pending_navigation`, the same deferred-conversion shape
/// the HTTP route map's own call site already uses. `can_run_again` says
/// whether there is something to start once more.
pub fn show(ui: &mut egui::Ui, state: &mut BuildState, can_run_again: bool) -> Option<BuildPanelAction> {
    state.poll();

    let mut clicked = None;
    if state.running() || can_run_again {
        ui.horizontal(|ui| {
            if state.running() && ui.button(t().common.stop).on_hover_text(keymap::hint(t().common.stop, Action::Stop)).clicked() {
                state.stop();
            }
            if can_run_again && ui.button(t().common.run_again).on_hover_text(keymap::hint(t().common.run_again, Command::RunAgain)).clicked() {
                clicked = Some(BuildPanelAction::RunAgain);
            }
            if let Some((filter, count)) = &state.failed_tests
                && ui.button(fg_i18n::msg::run_failed_tests(*count)).clicked()
            {
                clicked = Some(BuildPanelAction::RunFailedTests(filter.clone()));
            }
        });
        ui.separator();
    }

    if !state.fixes.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for fix in &state.fixes {
                if let Some(title) = LocalizedText::pick(&fix.title, fg_i18n::lang().tag())
                    && ui.button(fg_i18n::msg::fix_and_rebuild(title)).clicked()
                {
                    clicked = Some(BuildPanelAction::Fix(fix.clone()));
                }
            }
        });
        ui.separator();
    }
    if clicked.is_some() {
        state.fixes.clear();
    }
    if state.rows.is_empty() && !state.running() {
        ui.weak(t().dock.build_empty);
    }
    clicked.or(output::show(ui, &state.rows, state.dropped, &mut state.layout))
}

#[cfg(test)]
#[path = "build_panel_test.rs"]
mod build_panel_test;
