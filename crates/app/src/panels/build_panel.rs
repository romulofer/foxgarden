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
//! bytes (no terminal emulation needed here), and polling `ctx.
//! request_repaint()` from the panel's own `show` (like `git_stage`) rather
//! than from inside the thread (like `pty_session`), since that avoids
//! capturing an `egui::Context` into the reader threads for no real benefit
//! here.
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

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

use fg_core::{BuildProblem, BuildToolHandle, EditorState, LineCoverage, ProblemSeverity, RunConfig, RunConfigKind};
use fg_extension::{CommandSpec, DebugTarget, LocalizedText, ProjectFix, ProjectTaskHandle};
use fg_i18n::t;

use crate::tied_child::TiedChild;

/// One line of accumulated output, with the `BuildProblem` it parsed to (if
/// any) already computed once, when the line arrived, rather than
/// re-parsed every frame the panel repaints. Always `None` for a Run
/// stage's own program-output lines — a tool only ever recognizes a
/// compiler diagnostic's own line shape.
struct BuildRow {
    text: String,
    problem: Option<BuildProblem>,
}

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

/// One coverage run's own outcome: every source file JaCoCo reported data
/// for, paired with its per-line marks — or the error reading/parsing
/// `jacoco.xml` hit. Named alias purely to keep `BuildState`'s own field
/// and `take_coverage_result`'s signature legible (`clippy::
/// type_complexity` otherwise flags the inline nested-generic spelling).
type CoverageResult = Result<Vec<(PathBuf, Vec<LineCoverage>)>, String>;

#[derive(Default)]
pub struct BuildState {
    rows: Vec<BuildRow>,
    rx: Option<Receiver<BuildEvent>>,
    child: Arc<Mutex<Option<TiedChild>>>,
    stage: Option<Stage>,
    last_success: Option<bool>,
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
    pub fn running(&self) -> bool {
        self.rx.is_some()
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

    /// Starts a plain Build: the project's own compile command, stopping
    /// once it finishes either way.
    pub fn start_build(&mut self, project_root: &Path, tool: &BuildToolHandle) -> std::io::Result<()> {
        self.reset();
        self.spawn_task(project_root, tool, fg_core::BuildTask::Compile)?;
        self.stage = Some(Stage::Build);
        Ok(())
    }

    /// Starts a Build that does not go by what the ones before it left, where
    /// `tool` has one.
    pub fn start_rebuild(&mut self, project_root: &Path, tool: &BuildToolHandle) -> std::io::Result<()> {
        if tool.command(project_root, fg_core::BuildTask::Rebuild).is_none() {
            return self.start_build(project_root, tool);
        }
        self.reset();
        self.spawn_task(project_root, tool, fg_core::BuildTask::Rebuild)?;
        self.stage = Some(Stage::Build);
        Ok(())
    }

    /// Starts one of the project's extra tasks (`Registry::project_tasks`) as a
    /// plain build: its output streams into the panel, read for problems by
    /// `tool`, and nothing chains after it.
    pub fn start_task(&mut self, tool: &BuildToolHandle, task: &ProjectTaskHandle) -> std::io::Result<()> {
        self.reset();
        self.output_tool = Some(tool.clone());
        self.output_root = Some(task.task.command.cwd.clone());
        self.spawn_process(task.task.command.to_command())?;
        self.stage = Some(if task.task.report_dirs.is_empty() {
            Stage::Build
        } else {
            Stage::TaskTests { task: task.clone() }
        });
        Ok(())
    }

    /// Starts what `config` runs: the program, the tests or the build tool's
    /// task, waiting for a debugger on `debug_port` when there is one.
    pub fn start_config(
        &mut self,
        project_root: &Path,
        tool: &BuildToolHandle,
        config: RunConfig,
        debug_port: Option<u16>,
    ) -> std::io::Result<()> {
        match config.kind {
            RunConfigKind::Program => self.start_program(project_root, tool, config, debug_port),
            RunConfigKind::Tests => self.start_tests(project_root, tool, &config, debug_port),
            RunConfigKind::Task => self.start_config_task(project_root, tool, &config),
        }
    }

    /// The build tool with the configuration's own arguments. What it prints
    /// is read like a build's, relative paths against where it runs.
    fn start_config_task(&mut self, project_root: &Path, tool: &BuildToolHandle, config: &RunConfig) -> std::io::Result<()> {
        self.reset();
        let mut spec = tool
            .task_command(project_root, &fg_extension::split_arguments(&config.task))
            .ok_or_else(|| std::io::Error::other(format!("{} runs no tasks", tool.display_name)))?;
        if let Some(dir) = config.working_dir_in(project_root) {
            spec.cwd = dir;
        }
        let dir = spec.cwd.clone();
        let started = SystemTime::now();
        self.output_tool = Some(tool.clone());
        self.output_root = Some(dir.clone());
        self.spawn_process(with_env(spec, config).to_command())?;
        self.stage = Some(Stage::Task { project_root: project_root.to_path_buf(), tool: tool.clone(), dir, started });
        Ok(())
    }

    /// Starts a Run: the same compile command `start_build` uses, but
    /// `poll`'s own `Finished` handling chains into launching `config` via
    /// the tool's own launch command once (and only if) that compile succeeds —
    /// matching every mainstream IDE's own "Run always builds first"
    /// behavior, and matching Track 22's own inter-phase framing (Run
    /// "reusing `RunConfig`" on top of the same Build this phase already
    /// established).
    ///
    /// A tool with nothing to compile (an interpreter's) launches at once.
    /// Relative paths in a launched program's output are read against its
    /// working directory.
    fn start_program(
        &mut self,
        project_root: &Path,
        tool: &BuildToolHandle,
        config: RunConfig,
        debug_port: Option<u16>,
    ) -> std::io::Result<()> {
        self.reset();
        self.debugged = debug_port.is_some();
        if tool.command(project_root, fg_core::BuildTask::Compile).is_none() {
            let spec = program_command(tool, project_root, &config, debug_port).map_err(std::io::Error::other)?;
            self.output_tool = Some(tool.clone());
            self.output_root = Some(spec.cwd.clone());
            self.spawn_process(spec.to_command())?;
            self.stage = Some(Stage::RunLaunched);
            return Ok(());
        }
        self.spawn_task(project_root, tool, fg_core::BuildTask::Compile)?;
        self.stage = Some(Stage::RunCompiling {
            project_root: project_root.to_path_buf(),
            tool: tool.clone(),
            config,
            debug_port,
        });
        Ok(())
    }

    /// Starts a Test: the tool's own test task (which already compiles
    /// everything it needs, unlike Run — no chained second process here), or
    /// where `config` names some tests its filtered one, which fails when the
    /// tool cannot narrow a test run.
    /// `poll`'s own `Finished` handling summarizes the tool's own test
    /// report once this exits, regardless of exit status (a test
    /// failure makes the process itself exit non-zero, but the report is
    /// still written and is what actually answers "which tests failed",
    /// not the exit code).
    fn start_tests(
        &mut self,
        project_root: &Path,
        tool: &BuildToolHandle,
        config: &RunConfig,
        debug_port: Option<u16>,
    ) -> std::io::Result<()> {
        self.reset();
        self.debugged = debug_port.is_some();
        let filter = Some(config.tests.trim()).filter(|tests| !tests.is_empty());
        let mut spec = match (debug_port, filter) {
            (Some(port), _) => tool
                .debug_command(project_root, filter.map_or(DebugTarget::AllTests, DebugTarget::Tests), port)
                .unwrap_or_else(|| Err(cannot_debug(tool))),
            (None, Some(filter)) => tool
                .test_command(project_root, filter)
                .ok_or_else(|| format!("{} cannot run a single test", tool.display_name)),
            (None, None) => tool
                .command(project_root, fg_core::BuildTask::Test)
                .ok_or_else(|| does_not_support(tool)),
        }
        .map_err(std::io::Error::other)?;
        let vm_args = fg_extension::split_arguments(&config.vm_args);
        if !vm_args.is_empty() {
            spec = tool
                .with_test_runtime_arguments(spec, &vm_args)
                .unwrap_or_else(|| Err(format!("{} takes no VM arguments for tests", tool.display_name)))
                .map_err(std::io::Error::other)?;
        }
        self.output_tool = Some(tool.clone());
        self.output_root = Some(project_root.to_path_buf());
        self.spawn_process(with_env(spec, config).to_command())?;
        self.stage = Some(Stage::Test {
            project_root: project_root.to_path_buf(),
            tool: tool.clone(),
            filter: filter.map(str::to_string),
        });
        Ok(())
    }

    /// Starts "Run with Coverage" (`PLAN.md` Track 13 Phase 1, Maven-only):
    /// one process covering instrumentation, test run and report conversion
    /// together — no chained second process, unlike Run's compile-then-launch.
    /// Only tools that contribute a `Coverage` task can start this.
    pub fn start_coverage(&mut self, project_root: &Path, tool: &BuildToolHandle) -> std::io::Result<()> {
        self.reset();
        self.spawn_task(project_root, tool, fg_core::BuildTask::Coverage)?;
        self.stage = Some(Stage::Coverage {
            project_root: project_root.to_path_buf(),
            tool: tool.clone(),
        });
        Ok(())
    }

    /// Starts Docker "Build & Run" (`PLAN.md` Track 14 Phase 1):
    /// `docker build`, chaining into `docker run --rm` of the built image
    /// once that succeeds (`poll`'s own `Finished` handling).
    pub fn start_docker_build_and_run(&mut self, project_root: &Path) -> std::io::Result<()> {
        self.reset();
        self.spawn_process(fg_core::docker_build_command(project_root))?;
        self.stage = Some(Stage::DockerBuild {
            project_root: project_root.to_path_buf(),
        });
        Ok(())
    }

    /// Starts Docker Compose "Up" (`PLAN.md` Track 14 Phase 1): one
    /// `docker compose up --build` process, no chaining.
    pub fn start_docker_compose_up(&mut self, compose_file: &Path) -> std::io::Result<()> {
        self.reset();
        self.spawn_process(fg_core::docker_compose_up_command(compose_file))?;
        self.stage = Some(Stage::DockerCompose);
        // The stack is now (being) brought up, so `stop`/`shutdown` owe it a
        // `docker compose down` — set before returning, not on first output,
        // so even an immediate Stop tears it down.
        self.docker_teardown = Some(DockerTeardown::Compose(compose_file.to_path_buf()));
        Ok(())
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
        self.rows.push(BuildRow { text, problem: None });
    }

    /// Everything the panel shows, one row a line.
    #[cfg(test)]
    pub fn output(&self) -> String {
        self.rows.iter().map(|row| format!("{}\n", row.text)).collect()
    }

    fn reset(&mut self) {
        self.stop();
        self.rows.clear();
        self.rx = None;
        self.stage = None;
        self.debugged = false;
        self.last_success = None;
        self.coverage_result = None;
        self.output_tool = None;
        self.output_root = None;
        self.fixes.clear();
        self.failed_tests = None;
    }

    /// Spawns `command` with both stdout and stderr piped, one reader
    /// thread per stream (a real, found-not-assumed detail: Maven's own
    /// `[ERROR]` lines land on **stdout**, Gradle's plain javac ones land
    /// on **stderr** — verified against real `mvn`/`gradle` runs, so both
    /// streams genuinely need reading, not just one merged into the other).
    /// A third thread joins both readers (guaranteeing every already-
    /// buffered line is drained before `Finished` is sent, not just that
    /// the process itself exited) and then waits on the child, through the
    /// shared `Arc<Mutex<..>>` `stop()` also reaches into, for the real
    /// exit status.
    /// Spawns `task` as `tool` describes it, remembering the tool so every
    /// output line can be parsed by whoever produced it. A task the tool
    /// doesn't support surfaces as an ordinary `io::Error`, the same way a
    /// missing binary already does.
    fn spawn_task(
        &mut self,
        project_root: &Path,
        tool: &BuildToolHandle,
        task: fg_core::BuildTask,
    ) -> std::io::Result<()> {
        let spec = tool.command(project_root, task).ok_or_else(|| std::io::Error::other(does_not_support(tool)))?;
        self.output_tool = Some(tool.clone());
        self.output_root = Some(project_root.to_path_buf());
        self.spawn_process(spec.to_command())
    }

    fn spawn_process(&mut self, mut command: std::process::Command) -> std::io::Result<()> {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = crate::tied_child::spawn_tied(command)?;

        let (tx, rx) = channel();
        let stdout_thread = child.stdout.take().map(|s| spawn_line_reader(s, tx.clone()));
        let stderr_thread = child.stderr.take().map(|s| spawn_line_reader(s, tx.clone()));

        let child_slot = Arc::new(Mutex::new(Some(child)));
        self.child = child_slot.clone();

        std::thread::spawn(move || {
            if let Some(t) = stdout_thread {
                let _ = t.join();
            }
            if let Some(t) = stderr_thread {
                let _ = t.join();
            }
            let success = wait_without_holding_the_lock(&child_slot);
            let _ = tx.send(BuildEvent::Finished { success });
        });

        self.rx = Some(rx);
        Ok(())
    }

    /// Asks `tool` for its last test run's results and appends a pass/fail
    /// summary line plus one clickable row per
    /// failing/errored test to the log — reusing `BuildRow`'s own
    /// `BuildProblem` shape (`column: 1`, since a test failure's own
    /// "where" is a line, the same as Gradle's own column-less compiler
    /// errors already use) rather than growing a second, parallel
    /// click-to-jump row type just for this.
    fn append_test_summary(&mut self, project_root: &Path, tool: &BuildToolHandle, filter: Option<&str>) {
        let mut cases = tool.test_results(project_root);
        if let Some(filter) = filter {
            cases.retain(|case| tool.test_case_matches(case, filter));
        }
        self.append_cases(project_root, tool, &cases, filter, true);
    }

    /// The same for the tests a task ran, if it did. Those that failed are
    /// offered to be run again only if the tool's own test run is where they
    /// are from, which knows no integration tests.
    fn append_task_summary(&mut self, project_root: &Path, tool: &BuildToolHandle, dir: &Path, started: SystemTime) {
        let cases = tool.task_tests(dir, started);
        let mut failed = cases.iter().filter(|case| has_failed(case)).peekable();
        let can_run_again = failed.peek().is_some() && {
            let of_a_test_run = tool.test_results(project_root);
            failed.all(|case| of_a_test_run.contains(case))
        };
        self.append_cases(project_root, tool, &cases, None, can_run_again);
    }

    fn append_cases(
        &mut self,
        project_root: &Path,
        tool: &BuildToolHandle,
        cases: &[fg_core::TestCase],
        filter: Option<&str>,
        can_run_again: bool,
    ) {
        // A run that left no report (pytest prints its own summary) has
        // nothing to add to its output.
        if cases.is_empty() {
            return;
        }
        let failed: Vec<&fg_core::TestCase> = cases.iter().filter(|case| has_failed(case)).collect();
        if can_run_again && !failed.is_empty() {
            self.failed_tests = tool.failed_tests_filter(project_root, &failed, filter).map(|filter| (filter, failed.len()));
        }
        self.push_test_rows(cases, |case| {
            tool.test_failure_location(project_root, case).map(|at| (at.path, at.line))
        });
    }

    /// Appends the pass/fail summary line and one clickable row per failing
    /// case. `locate` says where a case's failure lives, when it is known.
    fn push_test_rows(
        &mut self,
        cases: &[fg_core::TestCase],
        locate: impl Fn(&fg_core::TestCase) -> Option<(PathBuf, usize)>,
    ) {
        let summary = fg_core::summarize(cases);
        self.rows.push(BuildRow {
            text: String::new(),
            problem: None,
        });
        self.rows.push(BuildRow {
            text: format!(
                "Tests: {} total, {} passed, {} failed, {} errored, {} skipped",
                summary.total,
                summary.passed(),
                summary.failed,
                summary.errored,
                summary.skipped
            ),
            problem: None,
        });
        for case in cases.iter().filter(|case| has_failed(case)) {
            let label = if case.classname.is_empty() { case.name.clone() } else { format!("{}.{}", case.classname, case.name) };
            let problem = locate(case).map(|(path, line)| BuildProblem {
                path,
                line,
                column: 1,
                severity: ProblemSeverity::Error,
                message: label.clone(),
            });
            self.rows.push(BuildRow {
                text: format!("FAILED  {label}"),
                problem,
            });
        }
    }

    /// Asks `tool` for the coverage its last run recorded, already resolved
    /// to real files, and appends a one-line summary to the log either way — same "summarize the batch result into the log"
    /// pattern `append_test_summary` already established for `Stage::
    /// Test`.
    fn finish_coverage(&mut self, project_root: &Path, tool: &BuildToolHandle) {
        let result = tool
            .coverage_results(project_root)
            .unwrap_or_else(|| Err(format!("{} reports no coverage data", tool.display_name)));
        self.rows.push(BuildRow {
            text: String::new(),
            problem: None,
        });
        match &result {
            Ok(files) => self.rows.push(BuildRow {
                text: format!("Coverage: {} source file(s) with data", files.len()),
                problem: None,
            }),
            Err(err) => self.rows.push(BuildRow {
                text: format!("Coverage report couldn't be read: {err}"),
                problem: None,
            }),
        }
        self.coverage_result = Some(result);
    }

    /// Takes in what the running task printed and starts what follows it (the
    /// program after its compile). Called every frame, by the app as well as by
    /// the panel: a run goes on while another tab of the dock is on screen.
    /// Asks the build tool what would make the build that failed succeed. Not
    /// for a program that ran and failed.
    fn look_for_fixes(&mut self) {
        let is_build = matches!(
            self.stage,
            Some(Stage::Build | Stage::Task { .. } | Stage::RunCompiling { .. } | Stage::Test { .. } | Stage::TaskTests { .. } | Stage::Coverage { .. })
        );
        if let (true, Some(tool), Some(root)) = (is_build, &self.output_tool, &self.output_root) {
            let problems: Vec<BuildProblem> = self.rows.iter().filter_map(|row| row.problem.clone()).collect();
            self.fixes = tool.failed_build_fixes(root, &problems);
        }
    }

    pub fn poll(&mut self) {
        let Some(rx) = self.rx.take() else { return };
        let mut still_running = true;
        loop {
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
                    self.rows.push(BuildRow { text, problem });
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
                            Err(err) => Some(format!("Failed to launch: {err}")),
                        },
                        Err(err) => Some(format!("Failed to resolve run classpath: {err}")),
                    };
                    if let Some(text) = failure {
                        self.rows.push(BuildRow { text, problem: None });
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
                            let (tx, rx) = channel();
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
                                self.rows.push(BuildRow {
                                    text: "Coverage run failed to complete — see log above.".into(),
                                    problem: None,
                                });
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
                                    self.rows.push(BuildRow {
                                        text: format!("Failed to run container: {err}"),
                                        problem: None,
                                    });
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

/// The process launching `config`, waiting for a debugger on `debug_port` when
/// there is one.
fn program_command(
    tool: &BuildToolHandle,
    project_root: &Path,
    config: &RunConfig,
    debug_port: Option<u16>,
) -> Result<CommandSpec, String> {
    let run = config.to_run_spec(project_root);
    match debug_port {
        Some(port) => tool
            .debug_command(project_root, DebugTarget::Program(&run), port)
            .unwrap_or_else(|| Err(cannot_debug(tool))),
        None => tool
            .run_command(project_root, &run)
            .unwrap_or_else(|| Err(format!("{} cannot launch a program", tool.display_name))),
    }
}

/// `spec` with the configuration's environment variables, which win over the
/// tool's own.
fn with_env(mut spec: CommandSpec, config: &RunConfig) -> CommandSpec {
    spec.env.extend(config.env.iter().cloned());
    spec
}

fn does_not_support(tool: &BuildToolHandle) -> String {
    format!("{} does not support this task", tool.display_name)
}

fn cannot_debug(tool: &BuildToolHandle) -> String {
    format!("{} cannot debug this", tool.display_name)
}

/// Waits for the child in `slot` to exit and reports whether it succeeded.
///
/// Polls `try_wait`, taking the lock only for each check. A blocking `wait`
/// inside the lock kept it for the child's whole remaining life, and
/// `stop`, `shutdown` and the per-frame `run_pid` all lock the same slot on
/// the UI thread — so a program that closed its output but kept running
/// (a daemonizing server) froze the editor, and Stop could never kill it.
fn wait_without_holding_the_lock(slot: &Mutex<Option<TiedChild>>) -> bool {
    loop {
        let status = match slot.lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(child) => child.try_wait(),
                None => return false,
            },
            Err(_) => return false,
        };
        match status {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => return false,
        }
    }
}

fn spawn_line_reader<R>(reader: R, tx: Sender<BuildEvent>) -> JoinHandle<()>
where
    R: Read + Send + 'static,
{
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            match line {
                Ok(text) => {
                    if tx.send(BuildEvent::Line(text)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    })
}

/// Draws the panel and polls its background job for this frame. Returns what
/// was clicked. For a problem row, `app.rs`'s own
/// call site opens that path and converts through its now-live buffer
/// before setting `pending_navigation`, the same deferred-conversion shape
/// the HTTP route map's own call site already uses. `can_run_again` says
/// whether there is something to start once more.
pub fn show(ui: &mut egui::Ui, state: &mut BuildState, can_run_again: bool) -> Option<BuildPanelAction> {
    state.poll();
    if state.running() {
        ui.ctx().request_repaint();
    }

    let mut clicked = None;
    if state.running() || can_run_again {
        ui.horizontal(|ui| {
            if state.running() && ui.button(t().common.stop).on_hover_text("Shift+F5").clicked() {
                state.stop();
            }
            if can_run_again && ui.button(t().common.run_again).on_hover_text("Ctrl+Shift+F5").clicked() {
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
    egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
        for row in &state.rows {
            let Some(problem) = &row.problem else {
                ui.monospace(&row.text);
                continue;
            };
            let color = match problem.severity {
                ProblemSeverity::Error => ui.visuals().error_fg_color,
                ProblemSeverity::Warning => ui.visuals().warn_fg_color,
            };
            let response = ui.add(
                egui::Label::new(egui::RichText::new(&row.text).monospace().color(color)).sense(egui::Sense::click()),
            );
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if response.clicked() {
                clicked = Some(BuildPanelAction::Open(problem.path.clone(), problem.line, problem.column));
            }
        }
    });
    clicked
}

/// Applies a completed "Run with Coverage" run's per-file results to every
/// currently open tab, keyed by path — same wholesale-replace-including-
/// to-empty shape `static_analysis::apply_results` already established for
/// Checkstyle/PMD/SpotBugs. Only open tabs get results (the same
/// "this is the squiggle-pipeline's own existing scope" rule those three
/// already follow) — a file opened *after* this run simply has no marks
/// until the next "Run with Coverage."
pub fn apply_coverage_results(state: &mut EditorState, results: &[(PathBuf, Vec<LineCoverage>)]) {
    for doc in &mut state.open_tabs {
        doc.coverage_lines = results
            .iter()
            .find(|(path, _)| *path == doc.path)
            .map(|(_, lines)| lines.clone())
            .unwrap_or_default();
    }
}

#[cfg(test)]
#[path = "build_panel_test.rs"]
mod build_panel_test;
