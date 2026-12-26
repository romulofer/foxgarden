//! `PLAN.md` Track 23: orchestrates one debug session end to end — request
//! a port from the language server (`LspState::request_start_debug_session`),
//! wait for the program the build panel starts to arrive (`debug_relay`),
//! connect `dap_client::DapSession` to the port, and drive the DAP
//! `initialize` / `attach` / `configurationDone` handshake through to a real
//! attached process (Phase 1). The program is the build panel's
//! (`BuildState::start_debug_run`/`start_debug_test`), so it is compiled first
//! and its output is there to read; a test run may start several programs, one
//! after another, each attached to in its turn. An adapter that is a process of
//! its own (`DebugAdapterStart::Process`) is started at once instead, and
//! attached before the program is there, for which it waits. Phase 2 adds breakpoints (sent both up front, before
//! the debuggee is ever resumed, and live while attached) and
//! stepping/continue, tracking whether the debuggee is currently paused and
//! where.
//!
//! Every step here is non-blocking (`poll` advances whatever's in flight,
//! called once a frame the same way `LspState::sync` already is) for the
//! same reason every other background op in this app is: a language server
//! indexing a real project, a build and a program starting all take real
//! wall-clock time no UI thread should ever wait on directly.

mod adapter_server;
mod attached;
mod attaching;
mod evaluation;
mod inspection;
mod paused_frame;
mod programs;
mod replies;
mod statics;
mod variables;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fg_core::{Breakpoints, Language};
use fg_extension::{BuildToolHandle, DebugAdapterAddress, DebugAdapterContribution, DebugAdapterStart, DebugAttach, ExceptionChoice, Registry};
use serde_json::{Value, json};

use crate::dap_client::{DapResult, DapSession};
use crate::debug_relay::DebugRelay;
use crate::debug_stand_ins::StandIns;
use crate::lsp_client::{ResponseError, Waker};
use crate::lsp_state::{DebugServer, LspState};

use adapter_server::AdapterServer;
use attached::{Told, poll_attached};
pub use attaching::files_to_stand_in_for;
use attaching::{
    Adapter, attach_arguments, breakpoints_to_resend, initialize, poll_attaching, poll_awaiting_configuration_done,
    poll_awaiting_initialize, send_exceptions, start_adapter, without_recounted,
};
pub use evaluation::{CompletionTarget, Evaluated, SlowWatch};
use evaluation::{EvaluatedFor, Evaluation};
use paused_frame::PausedFrame;
use programs::{Child, Program};
pub use paused_frame::{Found, SourceLocation, VariableEntry, Wanted};
use replies::parse_exception;
use variables::VarFetch;

/// What `poll`'s caller (the debug toolbar, `PLAN.md` Track 23)
/// shows the user right now.
#[derive(Debug, Clone, PartialEq)]
pub enum DebugStatus {
    Idle,
    Starting(&'static str),
    Attached,
    Failed(String),
}

/// One step of the attach handshake in flight. Not `pub` — `DebugState`'s
/// own `status`/`poll` are the only surface a caller needs; the exact
/// sub-step is this module's own bookkeeping, the same "internal enum,
/// public status projection" split `lsp_state::Slot`/`starting_servers`
/// already uses.
enum Phase {
    Idle,
    /// Waiting for the language server that has the adapter, which may have to
    /// be started first (`DebugState::reach_server`).
    AwaitingServer {
        since: Instant,
    },
    /// Waiting on the response to the adapter's start command
    /// (`DebugAdapterStart::LanguageServer`): where to connect to.
    RequestingPort {
        rx: Receiver<Result<Value, ResponseError>>,
        command: String,
        /// The relay's port with the program to attach to, if there is one yet.
        program: Option<u16>,
    },
    /// A program waits on this port of the relay for an adapter in a language
    /// server, which `reach_server` asks for an address.
    ProgramArrived { port: u16 },
    /// The adapter is ready; the program is still being compiled or started,
    /// or the last one ended and the test run may start another. `DebugState::
    /// finish` ends this once the run is over.
    AwaitingProgram,
    /// Connected; waiting on the DAP `initialize` response (adapter
    /// capabilities — unused by Phase 1, but required by the protocol
    /// before any other request is valid).
    AwaitingInitializeResponse {
        session: DapSession,
        rx: Receiver<DapResult>,
        attach_args: Value,
    },
    Attaching(Attaching),
    /// `configurationDone` sent; waiting on its response. The program is
    /// resumed by it — this step just confirms the adapter considers its own
    /// setup finished.
    AwaitingConfigurationDone {
        session: DapSession,
        rx: Receiver<DapResult>,
    },
    /// Attached and running (or paused). Kept polling (`poll_events`) so a
    /// real `terminated`/`exited` event — the debuggee finishing on its own
    /// — is noticed rather than left to look like a still-running session
    /// forever. `paused` is `Some` once a real `"stopped"` event's own top
    /// stack frame has been resolved (`PLAN.md` Track 23 Phase 2);
    /// `stack_trace_rx` is the in-flight `stackTrace` request between
    /// seeing `"stopped"` and that frame actually resolving. `var_fetch`
    /// (Phase 3) is the separate, later `scopes`/`variables` chain kicked
    /// off once `paused` itself resolves — a distinct in-flight receiver
    /// because it depends on the top frame's own `id`, which isn't known
    /// until the `stackTrace` response above has already landed.
    Attached {
        session: DapSession,
        paused: Option<Box<PausedFrame>>,
        stack_trace_rx: Option<Stopping>,
        var_fetch: VarFetch,
    },
    Failed(String),
}

/// A thread that has stopped, until the adapter has said where.
struct Stopping {
    thread_id: i64,
    /// Where it is because an exception was thrown there.
    thrown: Option<Thrown>,
    rx: Receiver<DapResult>,
}

/// The exception a program is paused at.
struct Thrown {
    /// What it is and says, as far as that is known.
    text: String,
    /// The adapter knows more, and is still to be asked. java-debug runs the
    /// exception's `toString()` for it.
    wanted: bool,
    rx: Option<Receiver<DapResult>>,
}

impl Thrown {
    /// Told by a `stopped` event's `body`; `explained` when the adapter answers
    /// `exceptionInfo`.
    fn told_by(body: &Value, explained: bool) -> Option<Self> {
        let text = |key: &str| body.get(key).and_then(Value::as_str);
        (text("reason") == Some("exception")).then(|| Self {
            text: text("text").or_else(|| text("description")).unwrap_or_default().to_string(),
            wanted: explained,
            rx: None,
        })
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(body)) => self.text = parse_exception(&body).unwrap_or(std::mem::take(&mut self.text)),
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => {}
        }
        self.rx = None;
    }
}

/// `attach` has been sent; waiting for *both* its own response and the
/// adapter's `initialized` event (order between the two is not fixed by the DAP
/// spec) before `configurationDone` is sent. An adapter that is a process of its
/// own is not waited on for the response: debugpy answers `attach` only after
/// `configurationDone`.
struct Attaching {
    session: DapSession,
    attach_rx: Receiver<DapResult>,
    attach_done: bool,
    initialized_event_seen: bool,
}

/// The step the user asked for last, while it has not ended on a line to show.
#[derive(Clone, Copy)]
struct Step {
    command: &'static str,
    since: Instant,
}

/// How long a step may go on by itself through inlined code.
const STEP_TIME_LIMIT: Duration = Duration::from_secs(3);

/// How long an adapter in a language server is counted on to listen where it
/// said. java-debug's does for 30 s, and for one program: a build may take
/// longer, and a test run may start several.
const ADDRESS_LIFETIME: Duration = Duration::from_secs(10);

/// How long a server that was asked for may take to begin to start.
const SERVER_GRACE: Duration = Duration::from_secs(1);

/// What a debug session keeps from one attached program to the next.
struct Run {
    relay: DebugRelay,
    adapter: DebugAdapterContribution,
    /// The adapter's process, for one that takes many sessions.
    server: Option<AdapterServer>,
    /// Whether an adapter that runs in a language server has answered.
    adapter_answered: bool,
    /// Where it listens and since when, until a program is attached to there.
    adapter_address: Option<(DebugAdapterAddress, Instant)>,
    stand_ins: StandIns,
    /// Those still being made; the program waits for them.
    making_stand_ins: Option<Receiver<std::io::Result<StandIns>>>,
    /// Called when the adapter sends something, for `poll` to be.
    wake: Waker,
    /// The port on which an adapter that is a process of its own waits for the
    /// program, and for those that one starts, from when it says so.
    adapter_waits_at: Option<u16>,
    /// The project's folder.
    root: PathBuf,
    /// The source file of the program, where that is known.
    file: Option<PathBuf>,
    /// What the server calls the project that `file` is in, once it is asked.
    project: Option<ProjectOfFile>,
}

enum ProjectOfFile {
    Asked(Receiver<Result<Value, ResponseError>>),
    Known(Option<String>),
}

/// What the adapter of the program being debugged was told.
#[derive(Default)]
struct Sent {
    /// Each file's last set, so that only a file whose set has changed since is
    /// sent again (`sync_breakpoints`).
    breakpoints: HashMap<PathBuf, Breakpoints>,
    /// The exceptions it pauses on, none until told.
    exceptions: ExceptionChoice,
}

/// What an adapter answers beyond what all do.
#[derive(Default)]
struct Capabilities {
    completions: bool,
    exception_info: bool,
}

/// What the language server that runs the adapter was told of the exceptions to
/// pause on (`Extension::debug_exception_settings`).
struct ServerTold {
    exceptions: ExceptionChoice,
    /// Its answer, still to come.
    rx: Option<Receiver<Result<Value, ResponseError>>>,
}

/// What `DebugState::start` is to debug.
pub struct ToDebug<'a> {
    pub tool: &'a BuildToolHandle,
    /// The project's folder.
    pub root: &'a Path,
    /// The project's files in the languages of
    /// `DebugAdapterContribution::also_debugs`.
    pub files: Vec<(PathBuf, Language)>,
    /// The source file of the program, where that is known.
    pub file: Option<PathBuf>,
    /// The adapter's own program, for one that is downloaded
    /// (`DebugAdapterContribution::archived_tool`).
    pub launcher: Option<PathBuf>,
    /// Called whenever `poll` has something new to read.
    pub wake: Waker,
}

/// The session of one program, the run's first or one that it started, and what
/// belongs to the run. `others` are the sessions of the other programs: the
/// fields here are always those of the program that is shown (`programs.rs`).
pub struct DebugState {
    phase: Phase,
    /// The name of a program that another one started.
    child: Option<Child>,
    others: Vec<Program>,
    /// `Some` from `start` until the session ends.
    run: Option<Run>,
    sent: Sent,
    capabilities: Capabilities,
    /// The exceptions to pause on (`pause_on`).
    exceptions: ExceptionChoice,
    server_told: Option<ServerTold>,
    /// The adapter was told to list `static` fields and not yet told back
    /// (`list_statics`).
    lists_statics: bool,
    /// What the adapter asked to tell the user, until `take_notices`.
    notices: Vec<String>,
    /// The lines log points printed, until `take_output`.
    output: Vec<String>,
    /// What was still being evaluated when the user told the program to go on:
    /// java-debug holds that back until it is over.
    left_running: Option<Evaluation>,
    stepping: Option<Step>,
    /// The watches that once took longer than `WATCH_TIME_LIMIT`. Kept from one
    /// session to the next, or one that never returns would block them all.
    slow_watches: HashSet<String>,
}

impl Default for DebugState {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            child: None,
            others: Vec::new(),
            run: None,
            sent: Sent::default(),
            capabilities: Capabilities::default(),
            exceptions: ExceptionChoice::default(),
            server_told: None,
            lists_statics: false,
            notices: Vec::new(),
            output: Vec::new(),
            left_running: None,
            stepping: None,
            slow_watches: HashSet::new(),
        }
    }
}

impl DebugState {
    /// The current phase, projected down to what a caller can actually act
    /// on (a status line; later, whether `stop` makes sense).
    pub fn status(&self) -> DebugStatus {
        match &self.phase {
            Phase::Idle => DebugStatus::Idle,
            Phase::AwaitingServer { .. } => DebugStatus::Starting("starting the language server…"),
            Phase::RequestingPort { .. } | Phase::ProgramArrived { .. } => DebugStatus::Starting("requesting a debug port…"),
            Phase::AwaitingProgram => DebugStatus::Starting("waiting for the program…"),
            Phase::AwaitingInitializeResponse { .. } => DebugStatus::Starting("connected, initializing…"),
            Phase::Attaching(_) => DebugStatus::Starting("attaching…"),
            Phase::AwaitingConfigurationDone { .. } => DebugStatus::Starting("finishing setup…"),
            Phase::Attached { .. } => DebugStatus::Attached,
            Phase::Failed(message) => DebugStatus::Failed(message.clone()),
        }
    }

    /// Whether a new `start` call is currently valid — anything other than
    /// idle or a previous, already-reported failure means a session is
    /// genuinely in flight or running.
    pub fn can_start(&self) -> bool {
        matches!(self.phase, Phase::Idle | Phase::Failed(_))
    }

    fn end_run(&mut self) {
        if let Some(run) = self.run.take() {
            run.stand_ins.remove_in_background();
        }
    }

    /// Drains a session's own terminal failure exactly once — the same
    /// "returned once, not re-surfaced every frame" contract `LspState::
    /// sync`'s own `Vec<String>` return already holds itself to, needed here
    /// because `poll` runs every frame while `last_error`'s modal is a
    /// one-shot pop-up, not a value it can just read live off `status()`.
    /// Transitions `Failed` back to `Idle` (a state `can_start`/`is_running`
    /// already treat identically) so the Run menu's button isn't left
    /// permanently reading its failed label.
    pub fn take_failure(&mut self) -> Option<String> {
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Failed(message) => {
                self.end_run();
                self.others.clear();
                self.child = None;
                Some(message)
            }
            other => {
                self.phase = other;
                None
            }
        }
    }

    /// What the adapter has asked to tell the user since the last call, such as
    /// a breakpoint's condition it could not evaluate (it pauses there then).
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The lines log points have printed since the last call. The adapter
    /// sends them itself: they are not in the program's own output.
    pub fn take_output(&mut self) -> Vec<String> {
        std::mem::take(&mut self.output)
    }

    /// Whether the Run menu's `Debug Project` button should show as busy
    /// (and every other Run/Test/Build action disable itself) — the
    /// complement of `can_start` except a `Failed` session must still read
    /// as "not running" so the user can retry, matching `BuildState::
    /// is_run_running`'s own "only while genuinely in flight" contract.
    pub fn is_running(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Failed(_))
    }

    /// Whether the exceptions last given to `pause_on` are those the program
    /// pauses on by now.
    #[cfg(test)]
    pub fn knows_what_to_pause_on(&self) -> bool {
        self.sent.exceptions == self.exceptions
    }

    /// The adapter of the session there is.
    pub fn adapter(&self) -> Option<&DebugAdapterContribution> {
        self.run.as_ref().map(|run| &run.adapter)
    }

    /// Kicks off a new debug session and returns the port the program to debug
    /// must connect to (`Extension::debug_command`), which the caller then has
    /// the tool start. The language server that has the adapter is started for the
    /// project at `root` if it does not run (`reach_server`), or the adapter's own
    /// process; an error, before anything is built, when it cannot.
    pub fn start(&mut self, lsp: &mut LspState, registry: &Registry, what: ToDebug) -> Result<u16, String> {
        let ToDebug { tool, root, files, file, launcher, wake } = what;
        if !self.can_start() {
            return Err("a debug session is already starting or running".to_string());
        }
        let adapter = registry
            .debug_adapter_of(tool.id)
            .cloned()
            .ok_or_else(|| format!("{} cannot debug this", tool.display_name))?;
        let is_in_server = matches!(adapter.start, DebugAdapterStart::LanguageServer { .. });
        if is_in_server && lsp.debug_server(&adapter.language_id) == DebugServer::Absent {
            return Err(fg_i18n::t().debug.needs_server.to_string());
        }
        let relay = DebugRelay::listen().map_err(|error| format!("could not listen for the program to debug: {error}"))?;
        let phase = if is_in_server {
            lsp.start_to_debug(&adapter.language_id, root, file.as_deref());
            Phase::AwaitingServer { since: Instant::now() }
        } else if matches!(adapter.start, DebugAdapterStart::Server { .. }) {
            Phase::AwaitingProgram
        } else {
            start_adapter(registry, &adapter, root, wake.clone())?
        };
        let server = match &adapter.start {
            DebugAdapterStart::Server { tool } => {
                let missing = || fg_i18n::msg::debugger_not_installed(&tool.display_name);
                let command = registry.debug_adapter_command(&adapter.adapter_id, root, Some(launcher.as_deref().ok_or_else(missing)?));
                let command = command.unwrap_or_else(|| Err(missing()))?.to_command();
                Some(AdapterServer::start(command, wake.clone()).map_err(|error| fg_i18n::msg::debug_adapter_ended(&error.to_string()))?)
            }
            DebugAdapterStart::LanguageServer { .. } | DebugAdapterStart::Process { .. } => None,
        };
        let making_stand_ins = (!files.is_empty()).then(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = wake.clone();
            std::thread::spawn(move || {
                let _ = tx.send(StandIns::of(files));
                wake();
            });
            rx
        });
        let port = relay.port();
        self.sent = Sent::default();
        self.server_told = None;
        self.lists_statics = false;
        self.run = Some(Run { relay, adapter, server, adapter_answered: false, adapter_address: None, stand_ins: StandIns::default(), making_stand_ins, wake, adapter_waits_at: None, root: root.to_path_buf(), file, project: None });
        self.phase = phase;
        self.reach_server(lsp);
        Ok(port)
    }

    /// Asks the adapter's language server for a debug port once it is ready,
    /// so that one without its debug plugin is told of at once, and again for
    /// a program that the answer is too old for. Called once a frame before
    /// `poll`, after `LspState::sync`.
    pub fn reach_server(&mut self, lsp: &mut LspState) {
        let (since, program) = match &self.phase {
            Phase::AwaitingServer { since } => (*since, None),
            Phase::ProgramArrived { port } => (Instant::now(), Some(*port)),
            _ => return,
        };
        let Some(Run { adapter, file, project, .. }) = &mut self.run else { return };
        let DebugAdapterStart::LanguageServer { command, arguments, projects } = &adapter.start else { return };
        match lsp.debug_server(&adapter.language_id) {
            DebugServer::Ready => {
                let start = fg_extension::ServerCommand { command: command.clone(), arguments: arguments.clone() };
                // By then the server has had the time of a build to learn of the
                // projects there are.
                if program.is_some() && file.is_some() && project.is_none() {
                    let rx = projects.as_ref().and_then(|projects| lsp.request_command(&adapter.language_id, projects));
                    *project = rx.map(ProjectOfFile::Asked);
                }
                if let Some(rx) = lsp.request_command(&adapter.language_id, &start) {
                    self.phase = Phase::RequestingPort { rx, command: command.clone(), program };
                }
            }
            DebugServer::Absent => self.phase = Phase::Failed(fg_i18n::t().debug.needs_server.to_string()),
            DebugServer::Stopped if since.elapsed() >= SERVER_GRACE => {
                self.phase = Phase::Failed(fg_i18n::t().debug.needs_server.to_string());
            }
            DebugServer::Stopped | DebugServer::Starting => {}
        }
    }

    /// Ends the session when the build panel no longer runs its program: the
    /// build failed, the program ended, or something else was run instead.
    pub fn finish(&mut self) {
        // An adapter that has said nothing yet may be about to end for the reason
        // the program did (it is not installed), and tells what to do about it.
        let may_explain = matches!(&self.phase, Phase::AwaitingInitializeResponse { session, .. } if session.is_process());
        if self.is_running() && !may_explain {
            self.stop();
        }
    }

    /// Ends whatever's in flight or running. A `disconnect` request
    /// (`terminateDebuggee: true`, per the DAP spec — without it a real
    /// adapter is allowed to leave the debuggee running detached) is sent
    /// best-effort when a real session exists; dropping the `DapSession`
    /// right after closes the socket once that request is written (see
    /// `DapSession`'s own drop note), so this never leaves a stuck phase
    /// behind even if the adapter never answers.
    pub fn stop(&mut self) {
        self.end_run();
        self.for_each_program(|state| state.disconnect());
        self.others.clear();
        self.child = None;
    }

    fn disconnect(&mut self) {
        self.left_running = None;
        self.stepping = None;
        if let Phase::Attached { mut session, .. }
        | Phase::AwaitingConfigurationDone { mut session, .. }
        | Phase::Attaching(Attaching { mut session, .. })
        | Phase::AwaitingInitializeResponse { mut session, .. } = std::mem::replace(&mut self.phase, Phase::Idle)
        {
            let _ = session.send_request("disconnect", json!({ "terminateDebuggee": true }));
        }
    }

    /// Advances whatever step is currently in flight — called once a frame,
    /// same "poll everything non-blocking" shape `LspState::sync` already
    /// uses for its own handshakes. `breakpoints` are those a program that just
    /// arrived starts with, by file (`EditorState::breakpoints`).
    pub fn poll<'a>(&mut self, registry: &Registry, breakpoints: impl Iterator<Item = (&'a Path, &'a Breakpoints)> + Clone) {
        self.hand_programs_over();
        self.attach_to_arrived(registry);
        let mut started = Vec::new();
        self.for_each_program(|state| {
            let mut asked_for = Vec::new();
            state.poll_program(registry, breakpoints.clone(), &mut asked_for);
            started.extend(asked_for.into_iter().map(|attach_args| (state.child.clone(), attach_args)));
        });
        for (parent, attach_args) in started {
            self.open_child(parent.as_ref(), attach_args);
        }
        self.show_what_paused();
    }

    /// `poll` for the program shown. What it starts goes to `started`.
    fn poll_program<'a>(&mut self, registry: &Registry, breakpoints: impl Iterator<Item = (&'a Path, &'a Breakpoints)>, started: &mut Vec<Value>) {
        self.phase = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::RequestingPort { rx, command, program } => self.poll_requesting_port(rx, command, program, registry),
            Phase::AwaitingProgram => self.poll_awaiting_program(registry),
            Phase::AwaitingInitializeResponse { session, rx, attach_args } => {
                poll_awaiting_initialize(session, rx, attach_args, &mut self.capabilities, &self.run)
            }
            Phase::Attaching(attaching) => match &mut self.run {
                Some(run) => poll_attaching(attaching, breakpoints, &self.exceptions, &mut self.sent, run, registry),
                None => Phase::Idle,
            },
            Phase::AwaitingConfigurationDone { session, rx } => poll_awaiting_configuration_done(session, rx),
            Phase::Attached {
                session,
                paused,
                stack_trace_rx,
                var_fetch,
            } => {
                let told = Told {
                    notices: &mut self.notices,
                    output: &mut self.output,
                    left_running: &mut self.left_running,
                    stepping: &mut self.stepping,
                    run: self.run.as_ref(),
                    explains_exceptions: self.capabilities.exception_info,
                    children: started,
                };
                poll_attached(registry, session, paused, stack_trace_rx, var_fetch, told)
            }
            other @ (Phase::Idle | Phase::AwaitingServer { .. } | Phase::ProgramArrived { .. } | Phase::Failed(_)) => other,
        };
        self.notice_slow_evaluation();
    }

    /// Remembers a watch that takes too long, and says so once an expression
    /// that does keeps the program from going on.
    fn notice_slow_evaluation(&mut self) {
        let in_pause = match &self.phase {
            Phase::Attached { paused: Some(frame), .. } => frame.evaluating.as_ref(),
            _ => None,
        };
        for evaluation in in_pause.into_iter().chain(&self.left_running) {
            if evaluation.purpose == EvaluatedFor::Watch && evaluation.is_overdue() && !self.slow_watches.contains(&evaluation.expression) {
                self.slow_watches.insert(evaluation.expression.clone());
            }
        }
        if let Some(evaluation) = self.left_running.take() {
            if !matches!(evaluation.rx.try_recv(), Err(TryRecvError::Empty)) {
                return;
            }
            if evaluation.is_overdue() {
                self.notices.push(fg_i18n::msg::debug_still_evaluating(&evaluation.expression));
            } else {
                self.left_running = Some(evaluation);
            }
        }
    }

    fn poll_requesting_port(
        &mut self,
        rx: Receiver<Result<Value, ResponseError>>,
        command: String,
        program: Option<u16>,
        registry: &Registry,
    ) -> Phase {
        if let Some(Run { adapter, file: Some(file), project: project @ Some(ProjectOfFile::Asked(_)), .. }) = &mut self.run
            && let Some(ProjectOfFile::Asked(answer)) = project
        {
            match answer.try_recv() {
                Err(TryRecvError::Empty) => return Phase::RequestingPort { rx, command, program },
                answer => {
                    let answer = answer.ok().and_then(Result::ok);
                    let found = answer.and_then(|answer| registry.debug_project_of(&adapter.adapter_id, &answer.to_string(), file));
                    *project = Some(ProjectOfFile::Known(found));
                }
            }
        }
        match rx.try_recv() {
            Ok(Ok(body)) => {
                let Some(run) = &mut self.run else { return Phase::Idle };
                let address = registry.debug_adapter_address(&run.adapter.adapter_id, &body.to_string());
                match (address, program) {
                    (Some(address), Some(program)) => self.attach_to(program, &address, registry),
                    (Some(address), None) => {
                        run.adapter_answered = true;
                        run.adapter_address = Some((address, Instant::now()));
                        Phase::AwaitingProgram
                    }
                    // Not the answer itself: it may hold a secret.
                    (None, _) => Phase::Failed("the language server did not say where its debug adapter listens".to_string()),
                }
            }
            // The server does not know the command of a plugin it did not load.
            Ok(Err(error)) if error.message.contains(&command) => {
                Phase::Failed(fg_i18n::msg::debug_adapter_missing(&error.message))
            }
            Ok(Err(error)) => Phase::Failed(format!("{command} failed: {}", error.message)),
            Err(TryRecvError::Empty) => Phase::RequestingPort { rx, command, program },
            Err(TryRecvError::Disconnected) => Phase::Failed("the language server session ended".to_string()),
        }
    }

    /// Attaches to the next program that has connected to the relay, if any.
    fn poll_awaiting_program(&mut self, registry: &Registry) -> Phase {
        let Some(Run { relay, adapter, adapter_address, stand_ins, making_stand_ins, file, project, .. }) = &mut self.run else {
            return Phase::Idle;
        };
        let has_projects = matches!(&adapter.start, DebugAdapterStart::LanguageServer { projects: Some(_), .. });
        let asks_for_project = has_projects && file.is_some() && project.is_none();
        // Otherwise it could pause on what is to be passed over.
        if self.server_told.as_ref().is_some_and(|told| told.rx.is_some()) {
            return Phase::AwaitingProgram;
        }
        // An adapter that is its own process has debugged its program, or has a
        // session for each: only the end of the run is still to come.
        if !matches!(adapter.start, DebugAdapterStart::LanguageServer { .. }) {
            return Phase::AwaitingProgram;
        }
        match making_stand_ins.as_ref().map(Receiver::try_recv) {
            None => {}
            Some(Err(TryRecvError::Empty)) => return Phase::AwaitingProgram,
            // The adapter's own language can be debugged without them.
            Some(Ok(Err(error))) => self.notices.push(fg_i18n::msg::debug_stand_ins_failed(&error.to_string())),
            Some(Err(TryRecvError::Disconnected)) => {}
            Some(Ok(Ok(made))) => *stand_ins = made,
        }
        *making_stand_ins = None;
        let port = match relay.accept_program() {
            Ok(Some(port)) => port,
            Ok(None) => return Phase::AwaitingProgram,
            Err(error) => return Phase::Failed(format!("lost the program to debug: {error}")),
        };
        let address = adapter_address.take().filter(|(_, since)| since.elapsed() < ADDRESS_LIFETIME);
        match address.filter(|_| !asks_for_project) {
            Some((address, _)) => self.attach_to(port, &address, registry),
            None => Phase::ProgramArrived { port },
        }
    }

    /// Opens a session at `address` for the program on the relay's `port`.
    fn attach_to(&mut self, port: u16, address: &DebugAdapterAddress, registry: &Registry) -> Phase {
        let Some(Run { adapter, stand_ins, wake, project, .. }) = &self.run else { return Phase::Idle };
        // This program's adapter session has been told nothing yet.
        self.sent = Sent::default();
        let project = match project {
            Some(ProjectOfFile::Known(project)) => project.clone(),
            _ => None,
        };
        let attach = DebugAttach { host: "127.0.0.1".to_string(), port, source_roots: stand_ins.roots().to_vec(), project };
        let attach_args = match attach_arguments(registry, adapter, &attach) {
            Ok(attach_args) => attach_args,
            Err(error) => return Phase::Failed(error),
        };
        match DapSession::connect(address, wake.clone()) {
            Ok(session) => initialize(session, adapter, attach_args).unwrap_or_else(Phase::Failed),
            Err(error) => Phase::Failed(format!("failed to connect to the debug adapter on port {}: {error}", address.port)),
        }
    }

    /// Whether the debug toolbar's Continue/Step buttons should be enabled
    /// — only meaningful while genuinely paused at a real stack frame.
    pub fn is_paused(&self) -> bool {
        matches!(self.phase, Phase::Attached { paused: Some(_), .. })
    }

    /// Resumes a paused debuggee (`"continue"`). A no-op outside a paused
    /// `Attached` phase, matching `stop`'s own "harmless when there's
    /// nothing to act on" contract — clears `paused`/`stack_trace_rx`
    /// immediately rather than waiting on the request's own response or a
    /// `"continued"` event, so the current-line highlight disappears the
    /// instant the user clicks, not after a network round-trip.
    pub fn continue_(&mut self) {
        self.send_paused_thread_command("continue");
    }

    /// `"next"` — steps over the current line.
    pub fn step_over(&mut self) {
        self.send_paused_thread_command("next");
    }

    /// `"stepIn"` — steps into a call on the current line.
    pub fn step_into(&mut self) {
        self.send_paused_thread_command("stepIn");
    }

    /// `"stepOut"` — runs until the current function returns.
    pub fn step_out(&mut self) {
        self.send_paused_thread_command("stepOut");
    }

    /// Shared body for `continue_`/`step_over`/`step_into`/`step_out`: all
    /// four are `{"threadId": <paused thread>}` DAP requests that only make
    /// sense while genuinely paused, and all four optimistically clear
    /// `paused` the same way.
    fn send_paused_thread_command(&mut self, command: &'static str) {
        let Phase::Attached {
            session,
            paused,
            stack_trace_rx,
            var_fetch,
        } = &mut self.phase
        else {
            return;
        };
        let Some(frame) = paused.take() else { return };
        *stack_trace_rx = None;
        *var_fetch = VarFetch::Idle;
        self.left_running = frame.evaluating;
        self.stepping = (command != "continue").then(|| Step { command, since: Instant::now() });
        let _ = session.send_request(command, json!({ "threadId": frame.thread_id }));
    }

    /// Re-sends `setBreakpoints` for every file whose breakpoint
    /// set has changed since it was last sent (`PLAN.md` Track 23 Phase
    /// 2) — a no-op outside `Attached` (nothing to send to), and a no-op
    /// per-file when nothing about that file's own set changed
    /// (`breakpoints_to_resend`'s own diffing). Called once a frame from
    /// `app.rs`, same "cheap enough to recompute every frame, no dirty
    /// flag needed" shape `folding`'s own fresh-every-frame recomputation
    /// already establishes.
    pub fn sync_breakpoints<'a>(
        &mut self,
        registry: &Registry,
        current: impl Iterator<Item = (&'a Path, &'a Breakpoints)> + Clone,
    ) {
        self.for_each_program(|state| state.sync_breakpoints_of_program(registry, current.clone()));
    }

    fn sync_breakpoints_of_program<'a>(&mut self, registry: &Registry, current: impl Iterator<Item = (&'a Path, &'a Breakpoints)>) {
        let (Phase::Attached { session, .. }, Some(run)) = (&mut self.phase, &self.run) else {
            return;
        };
        let adapter = Adapter::of(registry, run);
        let current = current.filter(|(path, _)| adapter.debugs(path));
        for (path, lines) in breakpoints_to_resend(&self.sent.breakpoints, current) {
            if let Some(kept) = self.sent.breakpoints.get(&path).and_then(|sent| without_recounted(sent, &lines)) {
                adapter.send_breakpoints(session, &path, &kept);
            }
            adapter.send_breakpoints(session, &path, &lines);
            self.sent.breakpoints.insert(path, lines);
        }
    }

    /// Has the program pause on the exceptions `chosen`, this one and those the
    /// run still starts. Called once a frame before `poll`, so a change in the
    /// middle of a session counts at once.
    pub fn pause_on(&mut self, lsp: &mut LspState, registry: &Registry, chosen: ExceptionChoice) {
        let Some(run) = &self.run else { return };
        self.exceptions = chosen;
        // The server is ready from when it gave the adapter's port.
        if run.adapter_answered && self.server_told.as_ref().is_none_or(|told| told.exceptions != self.exceptions) {
            let settings = registry.debug_exception_settings(&run.adapter.adapter_id, &self.exceptions);
            let rx = settings.and_then(|settings| lsp.request_command(&run.adapter.language_id, &settings));
            self.server_told = Some(ServerTold { exceptions: self.exceptions.clone(), rx });
        }
        if let Some(told) = &mut self.server_told
            && told.rx.as_ref().is_some_and(|rx| !matches!(rx.try_recv(), Err(TryRecvError::Empty)))
        {
            told.rx = None;
        }
        if self.server_told.as_ref().is_none_or(|told| told.rx.is_none()) {
            self.for_each_program(|state| {
                if let (Phase::Attached { session, .. }, Some(run)) = (&mut state.phase, &state.run) {
                    send_exceptions(session, registry, &run.adapter, &state.exceptions, &mut state.sent);
                }
            });
        }
    }
}

#[cfg(test)]
#[path = "debug_state_test.rs"]
pub(crate) mod debug_state_test;
