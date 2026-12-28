//! Starts builds, programs, tests and containers.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

use fg_core::{BuildToolHandle, RunConfig, RunConfigKind};
use fg_extension::{CommandSpec, DebugTarget, ProjectTaskHandle};

use super::waking::{EventSender, events};
use super::{BuildEvent, BuildState, DockerTeardown, Stage};
use crate::tied_child::TiedChild;

impl BuildState {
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
            RunConfigKind::Task => self.start_config_task(project_root, tool, &config, debug_port),
        }
    }

    /// The build tool with the configuration's own arguments. What it prints
    /// is read like a build's, relative paths against where it runs.
    fn start_config_task(&mut self, project_root: &Path, tool: &BuildToolHandle, config: &RunConfig, debug_port: Option<u16>) -> std::io::Result<()> {
        self.reset();
        self.debugged = debug_port.is_some();
        let arguments = fg_extension::split_arguments(&config.task);
        let spec = match debug_port {
            Some(port) => tool.debug_command(project_root, DebugTarget::Task(&arguments), port).unwrap_or_else(|| Err(cannot_debug(tool))),
            None => tool.task_command(project_root, &arguments).ok_or_else(|| format!("{} runs no tasks", tool.display_name)),
        };
        let mut spec = spec.map_err(std::io::Error::other)?;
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
    /// A tool that builds no project may compile the program alone
    /// (`Extension::compile_program`), and one with nothing to compile (an
    /// interpreter's) launches at once.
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
        let compile = match tool.command(project_root, fg_core::BuildTask::Compile) {
            Some(spec) => Some((spec, project_root.to_path_buf())),
            None => {
                let alone = tool.compile_program(project_root, &config.to_run_spec(project_root)).transpose();
                alone.map_err(std::io::Error::other)?.map(|spec| {
                    let paths_from = spec.cwd.clone();
                    (spec, paths_from)
                })
            }
        };
        self.output_tool = Some(tool.clone());
        let Some((compile, paths_from)) = compile else {
            let spec = program_command(tool, project_root, &config, debug_port).map_err(std::io::Error::other)?;
            self.output_root = Some(spec.cwd.clone());
            self.spawn_process(spec.to_command())?;
            self.stage = Some(Stage::RunLaunched);
            return Ok(());
        };
        self.output_root = Some(paths_from);
        self.spawn_process(compile.to_command())?;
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
        // First, for the arguments to be added to a variable set here.
        spec = with_env(spec, config);
        let vm_args = fg_extension::split_arguments(&config.vm_args);
        if !vm_args.is_empty() {
            spec = tool
                .with_test_runtime_arguments(spec, &vm_args)
                .unwrap_or_else(|| Err(format!("{} takes no VM arguments for tests", tool.display_name)))
                .map_err(std::io::Error::other)?;
        }
        self.output_tool = Some(tool.clone());
        self.output_root = Some(project_root.to_path_buf());
        self.spawn_process(spec.to_command())?;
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

    pub(super) fn spawn_process(&mut self, mut command: std::process::Command) -> std::io::Result<()> {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = crate::tied_child::spawn_tied(command)?;

        let (tx, rx) = events(&self.wake);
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
}

/// The process launching `config`, waiting for a debugger on `debug_port` when
/// there is one.
pub(super) fn program_command(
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

fn spawn_line_reader<R>(reader: R, tx: EventSender) -> JoinHandle<()>
where
    R: Read + Send + 'static,
{
    std::thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        // By bytes: a program may write in another encoding (`javac` in that of
        // Windows), and one such letter is not to end its output.
        while reader.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
            if tx.send(BuildEvent::Line(text_of_line(&line))).is_err() {
                break;
            }
            line.clear();
        }
    })
}

/// `line` without its line break. What is not UTF-8 is read as Latin-1, the
/// likeliest of the others.
fn text_of_line(line: &[u8]) -> String {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    match std::str::from_utf8(line) {
        Ok(text) => text.to_string(),
        Err(_) => line.iter().map(|byte| char::from(*byte)).collect(),
    }
}
