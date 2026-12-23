//! `PLAN.md` Track 23: orchestrates one debug session end to end — request
//! a port from the language server (`LspState::request_start_debug_session`),
//! wait for the program the build panel starts to arrive (`debug_relay`),
//! connect `dap_client::DapSession` to the port, and drive the DAP
//! `initialize` / `attach` / `configurationDone` handshake through to a real
//! attached process (Phase 1). The program is the build panel's
//! (`BuildState::start_debug_run`/`start_debug_test`), so it is compiled first
//! and its output is there to read; a test run may start several programs, one
//! after another, each attached to in its turn. Phase 2 adds breakpoints (sent both up front, before
//! the debuggee is ever resumed, and live while attached) and
//! stepping/continue, tracking whether the debuggee is currently paused and
//! where.
//!
//! Every step here is non-blocking (`poll` advances whatever's in flight,
//! called once a frame the same way `LspState::sync` already is) for the
//! same reason every other background op in this app is: a language server
//! indexing a real project, a build and a program starting all take real
//! wall-clock time no UI thread should ever wait on directly.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fg_core::{Breakpoint, Breakpoints};
use fg_extension::{DebugAdapterContribution, DebugAttach, Registry};
use serde_json::{Value, json};

use crate::dap_client::{DapResult, DapSession};
use crate::debug_relay::DebugRelay;
use crate::lsp_client::{ResponseError, Waker};
use crate::lsp_state::LspState;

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
    /// Waiting on the response to the adapter's start command
    /// (`DebugAdapterContribution::start_command`): the port to connect to.
    RequestingPort {
        rx: Receiver<Result<Value, ResponseError>>,
        adapter: DebugAdapterContribution,
    },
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
        initial_breakpoints: Vec<(PathBuf, Breakpoints)>,
    },
    /// `attach` has been sent; waiting for *both* its own response and the
    /// adapter's `initialized` event (order between the two is not fixed by
    /// the DAP spec) before `configurationDone` is safe to send — the
    /// standard generic-DAP-client sequencing, not something java-debug
    /// documents as its own special case. `initial_breakpoints` are sent
    /// (fire-and-forget — `breakpoints_sent` just guards against resending
    /// every frame this phase is polled) the instant `initialized_event_
    /// seen` first flips `true`, deliberately *before* `configurationDone`
    /// — java-debug resumes the JVM as soon as that lands, so a
    /// breakpoint on an early line would otherwise race the debuggee
    /// actually reaching it.
    Attaching {
        session: DapSession,
        attach_rx: Receiver<DapResult>,
        attach_done: bool,
        initialized_event_seen: bool,
        initial_breakpoints: Vec<(PathBuf, Breakpoints)>,
        breakpoints_sent: bool,
    },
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
        stack_trace_rx: Option<(i64, Receiver<DapResult>)>,
        var_fetch: VarFetch,
    },
    Failed(String),
}

/// Where the debuggee stopped. The top frame need not have a source file (a
/// step into a library, or a server still importing the project): it is paused
/// all the same, and only Continue or a step gets it going again. `stack` is
/// empty only when the adapter could not say where. `variables` (Track 23
/// Phase 3) starts empty and fills in once its own background requests
/// resolve — `paused_location`/`is_paused` don't wait on it.
struct PausedFrame {
    thread_id: i64,
    stack: Vec<StackFrameSummary>,
    /// The frame of `stack` whose variables are shown, the top one at first.
    selected: usize,
    variables: Vec<VariableGroup>,
    /// What the variables the user expanded hold, by `VariableEntry::reference`.
    children: HashMap<i64, Children>,
    /// Distinguishes "the `scopes`/`variables` chain hasn't started yet"
    /// from "it finished and genuinely found zero groups" — both leave
    /// `variables` empty, but only the first should trigger a fetch.
    variables_fetched: bool,
    /// What each watched expression came to in the selected frame.
    watched: HashMap<String, Evaluated>,
    /// The watches whose value in `watched` may no longer be right.
    outdated: HashSet<String>,
    /// The expression the user last asked for, and what it came to.
    asked: Option<(String, Option<Evaluated>)>,
    evaluating: Option<Evaluation>,
    /// The expression being typed, up to the caret and after it, whose
    /// completions are still to be asked for.
    to_complete: Option<(String, String)>,
    completing: Option<Completing>,
    completions: Option<Completions>,
    /// Whether `take_new_pause` has handed this pause out.
    shown: bool,
}

impl PausedFrame {
    fn new(thread_id: i64, stack: Vec<StackFrameSummary>) -> Self {
        Self {
            thread_id,
            selected: 0,
            variables: Vec::new(),
            children: HashMap::new(),
            variables_fetched: stack.is_empty(),
            watched: HashMap::new(),
            outdated: HashSet::new(),
            asked: None,
            evaluating: None,
            to_complete: None,
            completing: None,
            completions: None,
            shown: false,
            stack,
        }
    }

    /// Whether the adapter still has something to answer. It is asked one thing
    /// at a time: any of them may run the program's own code (an expression, a
    /// `toString()`, a collection's `size()`), and java-debug holds a step back
    /// until all it was asked for before is over.
    fn is_asking(&self, var_fetch: &VarFetch) -> bool {
        self.evaluating.is_some()
            || self.completing.is_some()
            || !matches!(var_fetch, VarFetch::Idle)
            || self.children.values().any(|children| children.rx.is_some())
    }

    /// Asks the adapter for the next thing there is to show, once it is done
    /// with the last one; `watch`, if any, after everything else.
    fn ask_next(&mut self, session: &mut DapSession, var_fetch: &mut VarFetch, watch: Option<&str>) {
        if self.is_asking(var_fetch) {
            return;
        }
        let Some(frame) = self.stack.get(self.selected) else { return };
        // `variables_fetched` (not `var_fetch == Idle`, which is also true
        // right after the chain finishes) is what tells "not started" apart
        // from "already finished, no more requests needed".
        if !self.variables_fetched {
            match session.send_request("scopes", json!({ "frameId": frame.id })) {
                Ok(rx) => *var_fetch = VarFetch::AwaitingScopes { rx },
                Err(_) => self.variables_fetched = true,
            }
            return;
        }
        if let Some(children) = self.children.values_mut().find(|children| children.wanted) {
            children.ask(session);
            return;
        }
        let asked = self.asked.as_ref().filter(|(_, value)| value.is_none()).map(|(expression, _)| expression);
        if asked.is_none()
            && let Some((typed, rest)) = self.to_complete.take()
        {
            let column = typed.encode_utf16().count() + 1;
            let args = json!({ "text": format!("{typed}{rest}"), "line": 1, "column": column, "frameId": frame.id });
            if let Ok(rx) = session.send_request("completions", args) {
                self.completing = Some(Completing { typed, frame: self.selected, rx });
                return;
            }
        }
        let (expression, context) = match (asked, watch) {
            (Some(expression), _) => (expression.as_str(), "repl"),
            (None, Some(expression)) => (expression, "watch"),
            (None, None) => return,
        };
        let args = json!({ "expression": expression, "frameId": frame.id, "context": context });
        if let Ok(rx) = session.send_request("evaluate", args) {
            self.evaluating = Some(Evaluation {
                expression: expression.to_string(),
                is_watch: asked.is_none(),
                frame: self.selected,
                since: Instant::now(),
                rx,
            });
        }
    }

    /// Takes in what the expression being evaluated came to, once it is there.
    fn poll_evaluation(&mut self) {
        let Some(Evaluation { expression, is_watch, frame, rx, .. }) = &self.evaluating else {
            return;
        };
        let value = match rx.try_recv() {
            Ok(reply) => reply.map(|body| parse_evaluated(expression, &body)),
            Err(TryRecvError::Disconnected) => Err("the debug adapter closed the connection".to_string()),
            Err(TryRecvError::Empty) => return,
        };
        if !is_watch && value.is_ok() {
            // It may have changed anything.
            self.variables_fetched = false;
            self.outdated.extend(self.watched.keys().cloned());
        }
        // Another frame may have been selected since, or something else asked.
        let wanted = *frame == self.selected;
        if wanted && *is_watch {
            self.outdated.remove(expression);
            self.watched.insert(expression.clone(), value);
        } else if wanted
            && let Some((asked, shown @ None)) = &mut self.asked
            && asked == expression
        {
            *shown = Some(value);
        }
        self.evaluating = None;
    }

    /// Takes in the completions asked for, once they are there. An error gives
    /// none: they are only an offer.
    fn poll_completions(&mut self) {
        let Some(Completing { rx, .. }) = &self.completing else { return };
        let reply = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            reply => reply,
        };
        let Some(Completing { typed, frame, .. }) = self.completing.take() else { return };
        if frame == self.selected
            && let Ok(Ok(body)) = reply
        {
            self.completions = Some(Completions { typed, targets: parse_completions(&body) });
        }
    }

    fn location(&self) -> Option<&SourceLocation> {
        self.stack.first()?.location.as_ref()
    }
}

/// A line of a file the editor can show. `line` is 0-indexed (converted from
/// DAP's own 1-indexed `line`, matching `Document::breakpoints`' own
/// convention) so it can be compared directly against a `Document`'s own line
/// numbers with no further adjustment at any call site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLocation {
    /// For a library class, the file its source is saved in once fetched
    /// (`goto_definition::virtual_cache_path`): it may not exist yet.
    pub path: PathBuf,
    /// The virtual document `path` holds, for a library class.
    pub virtual_uri: Option<String>,
    pub line: usize,
}

/// One frame of a real `stackTrace` response, for the call-stack panel
/// (`PLAN.md` Track 23 Phase 3) — `location` is `None` for a frame with no
/// source to show (e.g. a synthetic frame).
pub struct StackFrameSummary {
    pub id: i64,
    pub name: String,
    /// The source file's name as the adapter gives it, e.g. `ArrayList.java`.
    pub source_name: String,
    pub location: Option<SourceLocation>,
}

/// One DAP `scopes` entry (e.g. "Locals", "Arguments") together with the
/// real `variables` response fetched for it (`PLAN.md` Track 23 Phase 3).
pub struct VariableGroup {
    pub name: String,
    pub variables: Vec<VariableEntry>,
}

/// One real `variables` response entry — `value`/`kind` are already
/// formatted strings straight from the adapter (java-debug's own `value`/
/// `type` fields), not further parsed here.
#[derive(Debug, Clone)]
pub struct VariableEntry {
    pub name: String,
    pub value: String,
    pub kind: String,
    /// What to ask for its fields or elements with; `0` when it has none.
    pub reference: i64,
    /// How many elements it has, for an array or a collection.
    pub indexed: usize,
    /// `value` does not say much yet: `reference` gives one variable, the same
    /// one with its real value. Getting it runs the program's own code (a
    /// `toString()`), so it is asked for only when the user wants it.
    pub lazy: bool,
}

/// What an expression came to, named after it, or why it has no value.
pub type Evaluated = Result<VariableEntry, String>;

/// What `DebugState::find_variable` came to.
#[derive(Debug)]
pub enum Found<'a> {
    /// The variable, or an object on the way to it whose fields only its
    /// `toString()` gives (`VariableEntry::lazy`): that one takes a click.
    Variable(&'a VariableEntry),
    /// The way goes on through this object, once its fields are here.
    LoadingFieldsOf(&'a VariableEntry),
}

/// An expression the adapter is evaluating.
struct Evaluation {
    expression: String,
    is_watch: bool,
    /// The index in `PausedFrame::stack` of the frame it is evaluated in.
    frame: usize,
    since: Instant,
    rx: Receiver<DapResult>,
}

impl Evaluation {
    fn is_overdue(&self) -> bool {
        self.since.elapsed() >= WATCH_TIME_LIMIT
    }
}

/// How long a watch may take and still be evaluated at every pause. One that
/// takes longer cannot be cut short: a JVM accepts JDWP's `Stop` during an
/// evaluation, but an endless loop runs on.
const WATCH_TIME_LIMIT: Duration = Duration::from_secs(5);

/// Where a watch over `WATCH_TIME_LIMIT` stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlowWatch {
    /// It is not over yet, and the program cannot go on until it is.
    Running,
    /// It is evaluated only when asked for (`DebugState::evaluate_watch`).
    Skipped,
}

/// Completions the adapter is looking for.
struct Completing {
    typed: String,
    /// The index in `PausedFrame::stack` of the frame they are for.
    frame: usize,
    rx: Receiver<DapResult>,
}

/// What may come next in an expression.
pub struct Completions {
    /// The expression up to the caret, as it was when they were asked for.
    pub typed: String,
    pub targets: Vec<CompletionTarget>,
}

/// One DAP `CompletionItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionTarget {
    pub label: String,
    /// What goes in for it.
    pub text: String,
    /// `method`, `field`, `class`, ...; empty when the adapter does not say.
    pub kind: String,
    /// Orders the targets, the likeliest first.
    pub sort_text: String,
}

/// The fields or elements of an expanded variable.
pub struct Children {
    of: VariableEntry,
    pub entries: Vec<VariableEntry>,
    /// Why the adapter gave no (more) entries.
    pub error: Option<String>,
    /// Still to be asked for: the adapter is busy (`PausedFrame::ask_next`).
    wanted: bool,
    rx: Option<Receiver<DapResult>>,
}

impl Children {
    pub fn is_loading(&self) -> bool {
        self.wanted || self.rx.is_some()
    }

    fn ask(&mut self, session: &mut DapSession) {
        self.wanted = false;
        let mut args = json!({ "variablesReference": self.of.reference });
        if self.of.indexed > ELEMENTS_PER_REQUEST {
            args["start"] = json!(self.entries.len());
            args["count"] = json!(ELEMENTS_PER_REQUEST.min(self.of.indexed.saturating_sub(self.entries.len())));
        }
        self.rx = session.send_request("variables", args).ok();
    }
}

/// How many elements of an array or a collection are asked for at a time: the
/// adapter would otherwise send all of them, however many.
const ELEMENTS_PER_REQUEST: usize = 100;

/// The `scopes`/`variables` fetch chain that follows a paused frame
/// resolving (`PLAN.md` Track 23 Phase 3) — a second, later chain than
/// `stack_trace_rx` because `scopes` needs the top frame's own `id`, which
/// only exists once that first `stackTrace` response has already landed.
/// `Idle` covers both "not paused" and "already fetched for this pause";
/// reset to `Idle` on every fresh `"stopped"`/`"continued"` event so a new
/// pause always re-fetches rather than showing the previous one's stale
/// values.
enum VarFetch {
    Idle,
    AwaitingScopes {
        rx: Receiver<DapResult>,
    },
    AwaitingVariables {
        name: String,
        remaining: Vec<(String, i64)>,
        rx: Receiver<DapResult>,
        collected: Vec<VariableGroup>,
    },
}

/// What a debug session keeps from one attached program to the next.
struct Run {
    relay: DebugRelay,
    adapter: Option<(DebugAdapterContribution, u16)>,
    /// Called when the adapter sends something, for `poll` to be.
    wake: Waker,
}

pub struct DebugState {
    phase: Phase,
    /// `Some` from `start` until the session ends.
    run: Option<Run>,
    /// The last `breakpoints` set actually sent to the adapter for each
    /// file, keyed by path (`PLAN.md` Track 23 Phase 2) — lets
    /// `sync_breakpoints` re-send only files whose set genuinely changed
    /// since the last send, rather than the whole open-tabs list every
    /// frame. Reset to empty on every `start` (a fresh session has told the
    /// adapter nothing yet, even if the previous session had).
    last_sent_breakpoints: HashMap<PathBuf, Breakpoints>,
    /// Whether the adapter answers `completions`.
    completes: bool,
    /// What the adapter asked to tell the user, until `take_notices`.
    notices: Vec<String>,
    /// The lines log points printed, until `take_output`.
    output: Vec<String>,
    /// What was still being evaluated when the user told the program to go on:
    /// java-debug holds that back until it is over.
    left_running: Option<Evaluation>,
    /// The watches that once took longer than `WATCH_TIME_LIMIT`. Kept from one
    /// session to the next, or one that never returns would block them all.
    slow_watches: HashSet<String>,
}

impl Default for DebugState {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            run: None,
            last_sent_breakpoints: HashMap::new(),
            completes: false,
            notices: Vec::new(),
            output: Vec::new(),
            left_running: None,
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
            Phase::RequestingPort { .. } => DebugStatus::Starting("requesting a debug port…"),
            Phase::AwaitingProgram => DebugStatus::Starting("waiting for the program…"),
            Phase::AwaitingInitializeResponse { .. } => DebugStatus::Starting("connected, initializing…"),
            Phase::Attaching { .. } => DebugStatus::Starting("attaching…"),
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
                self.run = None;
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

    /// Kicks off a new debug session and returns the port the program to debug
    /// must connect to (`Extension::debug_command`), which the caller then
    /// starts. `lsp` must have a `Ready` session for the debug adapter's
    /// language — the same precondition `LspState::request_start_debug_session`
    /// already enforces, surfaced here as a real error message instead of a
    /// silent no-op, and before anything is built. `wake` is called whenever
    /// `poll` has something new to read.
    pub fn start(&mut self, lsp: &mut LspState, registry: &Registry, wake: Waker) -> Result<u16, String> {
        if !self.can_start() {
            return Err("a debug session is already starting or running".to_string());
        }
        let adapter = registry
            .debug_adapter()
            .cloned()
            .ok_or_else(|| "no installed extension can debug".to_string())?;
        let relay = DebugRelay::listen().map_err(|error| format!("could not listen for the program to debug: {error}"))?;
        let rx = lsp
            .request_start_debug_session(&adapter.language_id, &adapter.start_command)
            .ok_or_else(|| format!("the {} language server isn't ready yet", adapter.language_id))?;
        let port = relay.port();
        self.last_sent_breakpoints.clear();
        self.run = Some(Run { relay, adapter: None, wake });
        self.phase = Phase::RequestingPort { rx, adapter };
        Ok(port)
    }

    /// Ends the session when the build panel no longer runs its program: the
    /// build failed, the program ended, or something else was run instead.
    pub fn finish(&mut self) {
        if self.is_running() {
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
        self.run = None;
        self.left_running = None;
        if let Phase::Attached { mut session, .. }
        | Phase::AwaitingConfigurationDone { mut session, .. }
        | Phase::Attaching { mut session, .. }
        | Phase::AwaitingInitializeResponse { mut session, .. } = std::mem::replace(&mut self.phase, Phase::Idle)
        {
            let _ = session.send_request("disconnect", json!({ "terminateDebuggee": true }));
        }
    }

    /// Advances whatever step is currently in flight — called once a frame,
    /// same "poll everything non-blocking" shape `LspState::sync` already
    /// uses for its own handshakes. `breakpoints` are those a program that just
    /// arrived starts with, by file (`EditorState::breakpoints`).
    pub fn poll<'a>(&mut self, registry: &Registry, breakpoints: impl Iterator<Item = (&'a Path, &'a Breakpoints)>) {
        self.phase = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::RequestingPort { rx, adapter } => self.poll_requesting_port(rx, adapter),
            Phase::AwaitingProgram => self.poll_awaiting_program(registry, breakpoints),
            Phase::AwaitingInitializeResponse {
                session,
                rx,
                attach_args,
                initial_breakpoints,
            } => poll_awaiting_initialize(session, rx, attach_args, initial_breakpoints, &mut self.completes),
            Phase::Attaching {
                session,
                attach_rx,
                attach_done,
                initialized_event_seen,
                initial_breakpoints,
                breakpoints_sent,
            } => poll_attaching(
                session,
                attach_rx,
                attach_done,
                initialized_event_seen,
                initial_breakpoints,
                breakpoints_sent,
                &mut self.last_sent_breakpoints,
                &log_message_for(registry, &self.run),
            ),
            Phase::AwaitingConfigurationDone { session, rx } => poll_awaiting_configuration_done(session, rx),
            Phase::Attached {
                session,
                paused,
                stack_trace_rx,
                var_fetch,
            } => {
                let told = Told { notices: &mut self.notices, output: &mut self.output, left_running: &mut self.left_running };
                poll_attached(registry, session, paused, stack_trace_rx, var_fetch, told)
            }
            other @ (Phase::Idle | Phase::Failed(_)) => other,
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
            if evaluation.is_watch && evaluation.is_overdue() && !self.slow_watches.contains(&evaluation.expression) {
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
        adapter: DebugAdapterContribution,
    ) -> Phase {
        match rx.try_recv() {
            // Verified live against a real jdt.ls 1.60.0 + java-debug 0.53.2:
            // `vscode.java.startDebugSession`'s (the Java adapter's start
            // command) response body is a bare JSON number (`33267`), not the
            // quoted string the real `vscode-java-debug` extension's own
            // TypeScript types (`Promise<string>`) implied before this was
            // actually run — `as_u64` first, `as_str` kept as a fallback in
            // case a different server version really does quote it, rather than
            // assuming either shape from docs alone.
            Ok(Ok(body)) => {
                let port = body.as_u64().or_else(|| body.as_str().and_then(|s| s.parse().ok()));
                match (port.and_then(|port| u16::try_from(port).ok()), &mut self.run) {
                    (Some(port), Some(run)) => {
                        run.adapter = Some((adapter, port));
                        Phase::AwaitingProgram
                    }
                    _ => Phase::Failed(format!("the language server returned an unusable debug port: {body}")),
                }
            }
            Ok(Err(error)) => Phase::Failed(format!("{} failed: {}", adapter.start_command, error.message)),
            Err(TryRecvError::Empty) => Phase::RequestingPort { rx, adapter },
            Err(TryRecvError::Disconnected) => Phase::Failed("the language server session ended".to_string()),
        }
    }

    /// Attaches to the next program that has connected to the relay, if any.
    fn poll_awaiting_program<'a>(
        &mut self,
        registry: &Registry,
        breakpoints: impl Iterator<Item = (&'a Path, &'a Breakpoints)>,
    ) -> Phase {
        let Some(Run { relay, adapter: Some((adapter, adapter_port)), wake }) = &self.run else {
            return Phase::Idle;
        };
        let port = match relay.accept_program() {
            Ok(Some(port)) => port,
            Ok(None) => return Phase::AwaitingProgram,
            Err(error) => return Phase::Failed(format!("lost the program to debug: {error}")),
        };
        // This program's adapter session has been told nothing yet.
        self.last_sent_breakpoints.clear();
        let attach = DebugAttach { host: "127.0.0.1".to_string(), port };
        let Some(attach_args) = registry
            .debug_attach_arguments(&adapter.adapter_id, &attach)
            .and_then(|json| serde_json::from_str(&json).ok())
        else {
            return Phase::Failed(format!("the {} debug adapter gave no usable attach arguments", adapter.adapter_id));
        };
        let initial_breakpoints = breakpoints
            .filter(|(_, breakpoints)| !breakpoints.is_empty())
            .map(|(path, breakpoints)| (path.to_path_buf(), breakpoints.clone()))
            .collect();
        match DapSession::connect(*adapter_port, wake.clone()) {
            Ok(mut session) => match session.send_request(
                "initialize",
                json!({ "clientID": "foxgarden", "adapterID": adapter.adapter_id, "linesStartAt1": true, "columnsStartAt1": true, "pathFormat": "path" }),
            ) {
                Ok(rx) => Phase::AwaitingInitializeResponse { session, rx, attach_args, initial_breakpoints },
                Err(error) => Phase::Failed(format!("failed to send the DAP initialize request: {error}")),
            },
            Err(error) => Phase::Failed(format!("failed to connect to the debug adapter on port {adapter_port}: {error}")),
        }
    }

    /// Where the debuggee is currently paused, if it is — `None` while
    /// running, starting, idle, or failed. The caller (`widget.rs`'s
    /// current-line highlight) compares `.0` against its own document's
    /// path itself; this doesn't filter by document since it has no
    /// per-document context to filter with.
    pub fn paused_location(&self) -> Option<(&Path, usize)> {
        match &self.phase {
            Phase::Attached {
                paused: Some(frame), ..
            } => frame.location().map(|location| (location.path.as_path(), location.line)),
            _ => None,
        }
    }

    /// Where the debuggee just paused, once per pause: what the editor should
    /// bring up. `None` for a pause in code with no source to show.
    pub fn take_new_pause(&mut self) -> Option<SourceLocation> {
        let Phase::Attached { paused: Some(frame), .. } = &mut self.phase else {
            return None;
        };
        if std::mem::replace(&mut frame.shown, true) {
            return None;
        }
        frame.location().cloned()
    }

    fn paused_frame(&self) -> Option<&PausedFrame> {
        match &self.phase {
            Phase::Attached { paused, .. } => paused.as_deref(),
            _ => None,
        }
    }

    /// The full call stack of the frame the debuggee is currently paused
    /// at (`PLAN.md` Track 23 Phase 3) — empty while not paused, or while
    /// paused but the `stackTrace` response hasn't resolved yet (both are
    /// the same "nothing to show" case to a caller).
    pub fn call_stack(&self) -> &[StackFrameSummary] {
        self.paused_frame().map_or(&[], |frame| &frame.stack)
    }

    /// Which frame of `call_stack` `variables` belongs to.
    pub fn selected_frame(&self) -> usize {
        self.paused_frame().map_or(0, |frame| frame.selected)
    }

    /// Shows the variables of another frame of `call_stack`.
    pub fn select_frame(&mut self, index: usize) {
        let Phase::Attached { paused: Some(frame), var_fetch, .. } = &mut self.phase else {
            return;
        };
        if index == frame.selected || index >= frame.stack.len() {
            return;
        }
        frame.selected = index;
        frame.variables.clear();
        frame.variables_fetched = false;
        frame.watched.clear();
        frame.outdated.clear();
        frame.asked = None;
        frame.to_complete = None;
        frame.completions = None;
        *var_fetch = VarFetch::Idle;
    }

    /// Evaluates `expression` in the selected frame, once: `asked` has what it
    /// comes to.
    pub fn evaluate(&mut self, expression: String) {
        if let Phase::Attached { session, paused: Some(frame), var_fetch, .. } = &mut self.phase {
            frame.asked = Some((expression, None));
            frame.to_complete = None;
            frame.ask_next(session, var_fetch, None);
        }
    }

    /// The expression last given to `evaluate` at this pause, and what it came
    /// to in the selected frame once that is known.
    pub fn asked(&self) -> Option<(&str, Option<&Evaluated>)> {
        let (expression, value) = self.paused_frame()?.asked.as_ref()?;
        Some((expression, value.as_ref()))
    }

    /// Asks for what may come next in the selected frame between `typed` and
    /// `rest`, the two sides of the caret; `completions` has it once it is
    /// there. The last call wins.
    pub fn complete(&mut self, typed: &str, rest: &str) {
        if self.completes
            && let Phase::Attached { session, paused: Some(frame), var_fetch, .. } = &mut self.phase
        {
            frame.to_complete = Some((typed.to_string(), rest.to_string()));
            frame.ask_next(session, var_fetch, None);
        }
    }

    /// The last completions the adapter gave in the selected frame.
    pub fn completions(&self) -> Option<&Completions> {
        self.paused_frame()?.completions.as_ref()
    }

    /// What a watched expression came to in the selected frame, once that is
    /// known.
    pub fn watched(&self, expression: &str) -> Option<&Evaluated> {
        let frame = self.paused_frame()?;
        // A slow one's old value would stay: nothing evaluates it again.
        let is_stale = frame.outdated.contains(expression) && self.slow_watches.contains(expression);
        frame.watched.get(expression).filter(|_| !is_stale)
    }

    /// Whether a watch without a value is one that takes too long to be
    /// evaluated at every pause.
    pub fn slow_watch(&self, expression: &str) -> Option<SlowWatch> {
        self.slow_watches.get(expression)?;
        let evaluating = self.paused_frame()?.evaluating.as_ref();
        let is_running = evaluating.is_some_and(|evaluating| evaluating.is_watch && evaluating.expression == expression);
        Some(if is_running { SlowWatch::Running } else { SlowWatch::Skipped })
    }

    /// Evaluates a watch that took too long once more; it is again one like the
    /// others if it no longer does.
    pub fn evaluate_watch(&mut self, expression: &str) {
        self.slow_watches.remove(expression);
    }

    /// Evaluates those of `watches` whose value is not known yet, one after
    /// another, except the slow ones. Called once a frame, like
    /// `sync_breakpoints`.
    pub fn sync_watches(&mut self, watches: &[String]) {
        if let Phase::Attached { session, paused: Some(frame), var_fetch, .. } = &mut self.phase {
            let is_due = |watch: &&String| {
                (!frame.watched.contains_key(*watch) || frame.outdated.contains(*watch)) && !self.slow_watches.contains(*watch)
            };
            let watch = watches.iter().find(is_due).map(String::as_str);
            frame.ask_next(session, var_fetch, watch);
        }
    }

    /// The selected frame's local variables, grouped by DAP scope (e.g.
    /// "Locals", "Arguments") — `PLAN.md` Track 23 Phase 3. Empty until the
    /// `scopes`/`variables` chain kicked off after the pause itself
    /// resolves finishes fetching.
    pub fn variables(&self) -> &[VariableGroup] {
        self.paused_frame().map_or(&[], |frame| &frame.variables)
    }

    /// Whether `variables` is still being fetched.
    pub fn variables_loading(&self) -> bool {
        self.paused_frame().is_some_and(|frame| !frame.variables_fetched)
    }

    /// What `variable` holds, once `load_children` has asked for it.
    pub fn children(&self, variable: &VariableEntry) -> Option<&Children> {
        self.paused_frame()?.children.get(&variable.reference)
    }

    /// The selected frame's variable `path` leads to, each name but the first a
    /// field of the one before. What has to be there first is added to `wanted`,
    /// for `load_children`.
    pub fn find_variable(&self, path: &[String], wanted: &mut Vec<VariableEntry>) -> Option<Found<'_>> {
        let (first, fields) = path.split_first()?;
        let mut variable = self.variables().iter().flat_map(|group| &group.variables).find(|variable| variable.name == *first)?;
        for field in fields {
            if variable.lazy {
                match self.children(variable).and_then(|value| value.entries.first()) {
                    Some(resolved) => variable = resolved,
                    None => return Some(Found::Variable(variable)),
                }
            }
            if variable.reference == 0 {
                return None;
            }
            let Some(children) = self.children(variable) else {
                wanted.push(variable.clone());
                return Some(Found::LoadingFieldsOf(variable));
            };
            if children.is_loading() {
                return Some(Found::LoadingFieldsOf(variable));
            }
            variable = children.entries.iter().find(|child| child.name == *field)?;
        }
        Some(Found::Variable(variable))
    }

    /// Asks for the fields or elements of `variable`: the first of them, or
    /// those after the ones already there. A no-op while they are on their way.
    pub fn load_children(&mut self, variable: VariableEntry) {
        let Phase::Attached { session, paused: Some(frame), var_fetch, .. } = &mut self.phase else {
            return;
        };
        let children = frame.children.entry(variable.reference).or_insert_with(|| Children {
            of: variable,
            entries: Vec::new(),
            error: None,
            wanted: false,
            rx: None,
        });
        children.wanted = children.rx.is_none();
        frame.ask_next(session, var_fetch, None);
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
    fn send_paused_thread_command(&mut self, command: &str) {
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
        current: impl Iterator<Item = (&'a Path, &'a Breakpoints)>,
    ) {
        let log_message = log_message_for(registry, &self.run);
        let Phase::Attached { session, .. } = &mut self.phase else {
            return;
        };
        for (path, lines) in breakpoints_to_resend(&self.last_sent_breakpoints, current) {
            if let Some(kept) = self.last_sent_breakpoints.get(&path).and_then(|sent| without_recounted(sent, &lines)) {
                let _ = session.send_request("setBreakpoints", set_breakpoints_args(&path, &kept, &log_message));
            }
            let _ = session.send_request("setBreakpoints", set_breakpoints_args(&path, &lines, &log_message));
            self.last_sent_breakpoints.insert(path, lines);
        }
    }
}

/// `setBreakpoints`' own DAP request arguments for one source file. Each
/// line is sent one-past its own value because `initialize`'s own
/// `linesStartAt1: true` (Phase 1) makes DAP line numbers 1-indexed, while
/// `Document::breakpoints` stays 0-indexed like every other line-number field
/// in this codebase. `log_message` is `log_message_for` the adapter.
fn set_breakpoints_args(path: &Path, breakpoints: &Breakpoints, log_message: &dyn Fn(&str) -> String) -> Value {
    let sent: Vec<Value> = breakpoints
        .iter()
        .map(|(line, breakpoint)| match breakpoint {
            Breakpoint::Always => json!({ "line": line + 1 }),
            Breakpoint::When(condition) => json!({ "line": line + 1, "condition": condition }),
            Breakpoint::OnHit(count) => json!({ "line": line + 1, "hitCondition": count.to_string() }),
            Breakpoint::Log(message) => json!({ "line": line + 1, "logMessage": log_message(message) }),
        })
        .collect();
    json!({ "source": { "path": path.display().to_string() }, "breakpoints": sent })
}

/// How `run`'s adapter must be sent a log point's message.
fn log_message_for<'a>(registry: &'a Registry, run: &'a Option<Run>) -> impl Fn(&str) -> String + 'a {
    let adapter = run.as_ref().and_then(|run| run.adapter.as_ref());
    let adapter_id = adapter.map_or("", |(adapter, _)| adapter.adapter_id.as_str());
    move |message| registry.debug_log_message(adapter_id, message)
}

/// `now` without the breakpoints `sent` had on the same line with another hit
/// count; `None` when there are none. java-debug cannot change the count of a
/// breakpoint it has (JDI takes no filter for a request already enabled), so
/// such a one has to be taken away before it is sent again.
fn without_recounted(sent: &Breakpoints, now: &Breakpoints) -> Option<Breakpoints> {
    let count = |breakpoint: &Breakpoint| match breakpoint {
        Breakpoint::OnHit(count) => Some(*count),
        _ => None,
    };
    let mut kept = now.clone();
    kept.retain(|line, breakpoint| sent.get(line).is_none_or(|sent| count(sent) == count(breakpoint)));
    (kept.len() < now.len()).then_some(kept)
}

/// Pure diffing logic behind `DebugState::sync_breakpoints`, split out so
/// it's directly unit-testable with no real `DapSession` — decides which
/// files actually need a fresh `setBreakpoints` call. A file is included
/// when its current set differs from what was last sent, but a file that
/// has never had breakpoints and still doesn't is deliberately excluded
/// even though `last_sent` has no entry for it either (`None != Some(&
/// empty_set)` would otherwise be true) — sending an empty `setBreakpoints`
/// for every open, breakpoint-free tab every frame would be pure noise the
/// adapter never needed telling.
fn breakpoints_to_resend<'a>(
    last_sent: &HashMap<PathBuf, Breakpoints>,
    current: impl Iterator<Item = (&'a Path, &'a Breakpoints)>,
) -> Vec<(PathBuf, Breakpoints)> {
    current
        .filter(|(path, lines)| {
            let previously_sent = last_sent.get(*path);
            (!lines.is_empty() || previously_sent.is_some()) && previously_sent != Some(*lines)
        })
        .map(|(path, lines)| (path.to_path_buf(), lines.clone()))
        .collect()
}

fn poll_awaiting_initialize(
    session: DapSession,
    rx: Receiver<DapResult>,
    attach_args: Value,
    initial_breakpoints: Vec<(PathBuf, Breakpoints)>,
    completes: &mut bool,
) -> Phase {
    match rx.try_recv() {
        Ok(Ok(capabilities)) => {
            *completes = capabilities.get("supportsCompletionsRequest").and_then(Value::as_bool).unwrap_or(false);
            attach(session, attach_args, initial_breakpoints)
        }
        Ok(Err(message)) => Phase::Failed(format!("DAP initialize failed: {message}")),
        Err(TryRecvError::Empty) => Phase::AwaitingInitializeResponse {
            session,
            rx,
            attach_args,
            initial_breakpoints,
        },
        Err(TryRecvError::Disconnected) => Phase::Failed("the debug adapter closed the connection".to_string()),
    }
}

fn attach(mut session: DapSession, attach_args: Value, initial_breakpoints: Vec<(PathBuf, Breakpoints)>) -> Phase {
    match session.send_request("attach", attach_args) {
        Ok(attach_rx) => Phase::Attaching {
            session,
            attach_rx,
            attach_done: false,
            initialized_event_seen: false,
            initial_breakpoints,
            breakpoints_sent: false,
        },
        Err(error) => Phase::Failed(format!("failed to send the DAP attach request: {error}")),
    }
}

#[allow(clippy::too_many_arguments)]
fn poll_attaching(
    mut session: DapSession,
    attach_rx: Receiver<DapResult>,
    mut attach_done: bool,
    mut initialized_event_seen: bool,
    initial_breakpoints: Vec<(PathBuf, Breakpoints)>,
    mut breakpoints_sent: bool,
    last_sent_breakpoints: &mut HashMap<PathBuf, Breakpoints>,
    log_message: &dyn Fn(&str) -> String,
) -> Phase {
    for (event, _body) in session.poll_events() {
        if event == "initialized" {
            initialized_event_seen = true;
        }
    }
    // Sent the instant `initialized` first arrives — deliberately before
    // `configurationDone` (see `Phase::Attaching`'s own doc comment for
    // why the ordering matters), and only once (`breakpoints_sent` guards
    // against resending on every later poll of this same phase).
    if initialized_event_seen && !breakpoints_sent {
        for (path, lines) in &initial_breakpoints {
            let _ = session.send_request("setBreakpoints", set_breakpoints_args(path, lines, log_message));
            last_sent_breakpoints.insert(path.clone(), lines.clone());
        }
        breakpoints_sent = true;
    }
    match attach_rx.try_recv() {
        Ok(Ok(_)) => attach_done = true,
        Ok(Err(message)) => return Phase::Failed(format!("attach failed: {message}")),
        Err(TryRecvError::Empty) => {}
        // Once the response is in, its channel is closed too: the
        // `initialized` event may still be on its way.
        Err(TryRecvError::Disconnected) if attach_done => {}
        Err(TryRecvError::Disconnected) => return Phase::Failed("the debug adapter closed the connection".to_string()),
    }
    if attach_done && initialized_event_seen {
        return configuration_done(session);
    }
    Phase::Attaching {
        session,
        attach_rx,
        attach_done,
        initialized_event_seen,
        initial_breakpoints,
        breakpoints_sent,
    }
}

fn configuration_done(mut session: DapSession) -> Phase {
    // `Value::Null`, not an empty object, is what a DAP request with no
    // real arguments would naively send — real java-debug 0.53.2 rejects
    // that outright (verified live: `Expected a JsonObject but was
    // JsonNull; at path $.arguments`, its own server-side Gson deserializer
    // choking on a `null` where its Java model expects an always-present,
    // possibly-empty object). `json!({})` is what actually works.
    match session.send_request("configurationDone", json!({})) {
        Ok(rx) => Phase::AwaitingConfigurationDone { session, rx },
        Err(error) => Phase::Failed(format!("failed to send configurationDone: {error}")),
    }
}

fn poll_awaiting_configuration_done(session: DapSession, rx: Receiver<DapResult>) -> Phase {
    match rx.try_recv() {
        Ok(Ok(_)) => Phase::Attached {
            session,
            paused: None,
            stack_trace_rx: None,
            var_fetch: VarFetch::Idle,
        },
        Ok(Err(message)) => Phase::Failed(format!("configurationDone failed: {message}")),
        Err(TryRecvError::Empty) => Phase::AwaitingConfigurationDone { session, rx },
        Err(TryRecvError::Disconnected) => Phase::Failed("the debug adapter closed the connection".to_string()),
    }
}

/// What `poll_attached` leaves for `DebugState`.
struct Told<'a> {
    notices: &'a mut Vec<String>,
    output: &'a mut Vec<String>,
    left_running: &'a mut Option<Evaluation>,
}

fn poll_attached(
    registry: &Registry,
    mut session: DapSession,
    mut paused: Option<Box<PausedFrame>>,
    mut stack_trace_rx: Option<(i64, Receiver<DapResult>)>,
    mut var_fetch: VarFetch,
    told: Told,
) -> Phase {
    for (event, body) in session.poll_events() {
        match event.as_str() {
            // The program's end, not the run's: a test run may start another.
            "terminated" | "exited" => return Phase::AwaitingProgram,
            "stopped" => {
                if let Some(thread_id) = parse_stopped_thread_id(&body) {
                    // No `levels` field: DAP treats an absent/zero `levels`
                    // as "every remaining frame from `startFrame`", which is
                    // exactly what the Phase 3 call-stack panel needs —
                    // Phase 2 only ever asked for the top frame.
                    let args = json!({ "threadId": thread_id, "startFrame": 0 });
                    if let Ok(rx) = session.send_request("stackTrace", args) {
                        stack_trace_rx = Some((thread_id, rx));
                    }
                    var_fetch = VarFetch::Idle;
                }
            }
            // Covers both an explicit Continue and any step command
            // already having resumed execution — the debuggee is running
            // again either way, so any in-flight stack-trace/variables
            // lookup for the frame it was just paused at is now stale.
            "continued" => {
                if let Some(evaluating) = paused.take().and_then(|frame| frame.evaluating) {
                    *told.left_running = Some(evaluating);
                }
                stack_trace_rx = None;
                var_fetch = VarFetch::Idle;
            }
            "output" if body.get("category").and_then(Value::as_str) != Some("telemetry") => {
                let text = body.get("output").and_then(Value::as_str).unwrap_or_default();
                told.output.extend(text.lines().map(str::to_string));
            }
            // java-debug's own event, not DAP's.
            "usernotification" => told.notices.extend(body.get("message").and_then(Value::as_str).map(str::to_string)),
            _ => {}
        }
    }
    if let Some((thread_id, rx)) = &stack_trace_rx {
        match rx.try_recv() {
            Ok(reply) => {
                let stack = reply.map(|body| parse_call_stack(&body, registry)).unwrap_or_default();
                let last = paused.replace(Box::new(PausedFrame::new(*thread_id, stack)));
                if let Some(evaluating) = last.and_then(|frame| frame.evaluating) {
                    *told.left_running = Some(evaluating);
                }
                stack_trace_rx = None;
            }
            Err(TryRecvError::Disconnected) => stack_trace_rx = None,
            Err(TryRecvError::Empty) => {}
        }
    }
    if let Some(frame) = paused.as_mut() {
        var_fetch = poll_var_fetch(&mut session, var_fetch, frame);
        for children in frame.children.values_mut() {
            poll_children(children);
        }
        frame.poll_evaluation();
        frame.poll_completions();
        frame.ask_next(&mut session, &mut var_fetch, None);
    }
    Phase::Attached {
        session,
        paused,
        stack_trace_rx,
        var_fetch,
    }
}

fn poll_children(children: &mut Children) {
    let Some(rx) = &children.rx else { return };
    children.error = match rx.try_recv() {
        Ok(Ok(body)) => {
            let mut entries = parse_variables(&body);
            if children.of.lazy {
                // java-debug sends only the value again.
                for entry in &mut entries {
                    entry.name.clone_from(&children.of.name);
                    entry.kind.clone_from(&children.of.kind);
                }
            }
            children.entries.extend(entries);
            None
        }
        Ok(Err(message)) => Some(message),
        Err(TryRecvError::Disconnected) => Some("the debug adapter closed the connection".to_string()),
        Err(TryRecvError::Empty) => return,
    };
    children.rx = None;
}

/// Advances the `scopes`/`variables` chain by exactly one step, writing the
/// finished result straight into `frame.variables`/`frame.
/// variables_fetched` the moment the last scope's own `variables` response
/// lands (or the chain gives up early) — pure state-machine plumbing,
/// mirrors every other `poll_*` helper's "take the old state, return the
/// new one" shape.
fn poll_var_fetch(session: &mut DapSession, var_fetch: VarFetch, frame: &mut PausedFrame) -> VarFetch {
    match var_fetch {
        VarFetch::AwaitingScopes { rx } => match rx.try_recv() {
            Ok(Ok(body)) => advance_variables_fetch(session, frame, parse_scopes(&body), Vec::new()),
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                frame.variables_fetched = true;
                VarFetch::Idle
            }
            Err(TryRecvError::Empty) => VarFetch::AwaitingScopes { rx },
        },
        VarFetch::AwaitingVariables {
            name,
            remaining,
            rx,
            mut collected,
        } => match rx.try_recv() {
            Ok(Ok(body)) => {
                collected.push(VariableGroup {
                    name,
                    variables: parse_variables(&body),
                });
                advance_variables_fetch(session, frame, remaining, collected)
            }
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                collected.push(VariableGroup {
                    name,
                    variables: Vec::new(),
                });
                frame.variables = collected;
                frame.variables_fetched = true;
                VarFetch::Idle
            }
            Err(TryRecvError::Empty) => VarFetch::AwaitingVariables {
                name,
                remaining,
                rx,
                collected,
            },
        },
        VarFetch::Idle => VarFetch::Idle,
    }
}

/// Sends the next pending scope's own `variables` request, or — once
/// `remaining` is empty — writes the finished `collected` groups straight
/// into `frame` and reports the chain as idle again.
fn advance_variables_fetch(
    session: &mut DapSession,
    frame: &mut PausedFrame,
    mut remaining: Vec<(String, i64)>,
    collected: Vec<VariableGroup>,
) -> VarFetch {
    if remaining.is_empty() {
        frame.variables = collected;
        frame.variables_fetched = true;
        return VarFetch::Idle;
    }
    let (name, variables_reference) = remaining.remove(0);
    match session.send_request("variables", json!({ "variablesReference": variables_reference })) {
        Ok(rx) => VarFetch::AwaitingVariables {
            name,
            remaining,
            rx,
            collected,
        },
        Err(_) => {
            frame.variables = collected;
            frame.variables_fetched = true;
            VarFetch::Idle
        }
    }
}

/// A `"stopped"` event's own `threadId` — pure/no-I/O, mirrors `dap_client::
/// classify`'s own testable-without-a-socket shape.
fn parse_stopped_thread_id(body: &Value) -> Option<i64> {
    body.get("threadId").and_then(Value::as_i64)
}

/// A `stackTrace` response's full frame list, for the call-stack panel
/// (`PLAN.md` Track 23 Phase 3). A frame with no source is kept (`location:
/// None`) rather than dropped, since a native/synthetic frame still belongs in
/// the stack the user sees, it just isn't a jump target. A library class's
/// `path` is the URI of a virtual document of the language server's.
fn parse_call_stack(body: &Value, registry: &Registry) -> Vec<StackFrameSummary> {
    let Some(frames) = body.get("stackFrames").and_then(Value::as_array) else {
        return Vec::new();
    };
    frames
        .iter()
        .filter_map(|frame| {
            let id = frame.get("id")?.as_i64()?;
            let name = frame.get("name")?.as_str()?.to_string();
            let line = frame.get("line").and_then(Value::as_u64).unwrap_or(0);
            let source = |key: &str| frame.get("source").and_then(|source| source.get(key)).and_then(Value::as_str);
            let location = source("path").and_then(|path| {
                let (path, virtual_uri) = match virtual_document_path(path, registry) {
                    Some(saved_as) => (saved_as, Some(path.to_string())),
                    None => (PathBuf::from(path), None),
                };
                let line = line.saturating_sub(1) as usize;
                path.is_absolute().then_some(SourceLocation { path, virtual_uri, line })
            });
            Some(StackFrameSummary {
                id,
                name,
                source_name: source("name").unwrap_or_default().to_string(),
                location,
            })
        })
        .collect()
}

/// The file `uri`'s text is saved in once fetched; `None` when no language
/// server has documents of that scheme.
fn virtual_document_path(uri: &str, registry: &Registry) -> Option<PathBuf> {
    let (scheme, _) = uri.split_once("://")?;
    let documents = registry
        .language_servers()
        .iter()
        .filter_map(|server| server.virtual_documents.as_ref())
        .find(|documents| documents.uri_scheme == scheme)?;
    crate::goto_definition::virtual_cache_path(uri, &documents.file_extension).ok()
}

/// A `scopes` response, reduced to `(name, variablesReference)` pairs —
/// deliberately excludes a scope whose `variablesReference` is `0` (the DAP
/// spec's own "this scope has no variables" marker) and any scope reported
/// `expensive: true` (real java-debug reports a synthetic "Static" or
/// "Static Variables" scope this way, matching the real `vscode-java-debug`
/// extension's own "Locals panel skips expensive scopes" behavior) — a
/// static-fields dump is rarely what "local variables" means to a user
/// stepping through code, and can legitimately be large.
fn parse_scopes(body: &Value) -> Vec<(String, i64)> {
    let Some(scopes) = body.get("scopes").and_then(Value::as_array) else {
        return Vec::new();
    };
    scopes
        .iter()
        .filter(|scope| !scope.get("expensive").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|scope| {
            let name = scope.get("name")?.as_str()?.to_string();
            let variables_reference = scope.get("variablesReference")?.as_i64()?;
            if variables_reference == 0 {
                None
            } else {
                Some((name, variables_reference))
            }
        })
        .collect()
}

/// A `variables` response's own entries — `value`/`type` are already
/// adapter-formatted display strings, used as-is (java-debug's own `value`
/// for an object is already e.g. `"Foo@1 (id=2)"`).
fn parse_variables(body: &Value) -> Vec<VariableEntry> {
    let Some(variables) = body.get("variables").and_then(Value::as_array) else {
        return Vec::new();
    };
    variables
        .iter()
        .filter_map(|variable| {
            let name = variable.get("name")?.as_str()?.to_string();
            let value = variable
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let kind = variable
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let reference = variable.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
            let indexed = variable.get("indexedVariables").and_then(Value::as_u64).unwrap_or(0) as usize;
            let lazy = variable.pointer("/presentationHint/lazy").and_then(Value::as_bool).unwrap_or(false);
            Some(VariableEntry { name, value, kind, reference, indexed, lazy })
        })
        .collect()
}

fn parse_completions(body: &Value) -> Vec<CompletionTarget> {
    let targets = body.get("targets").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    targets
        .iter()
        .filter_map(|target| {
            let text = |key: &str| target.get(key).and_then(Value::as_str);
            let label = text("label")?;
            Some(CompletionTarget {
                label: label.to_string(),
                text: text("text").unwrap_or(label).to_string(),
                kind: text("type").unwrap_or_default().to_string(),
                sort_text: text("sortText").unwrap_or(label).to_string(),
            })
        })
        .collect()
}

/// An `evaluate` response, as the variable to show for it.
fn parse_evaluated(expression: &str, body: &Value) -> VariableEntry {
    let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    VariableEntry {
        name: expression.to_string(),
        value: text("result"),
        kind: text("type"),
        reference: body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
        indexed: body.get("indexedVariables").and_then(Value::as_u64).unwrap_or(0) as usize,
        lazy: false,
    }
}

#[cfg(test)]
#[path = "debug_state_test.rs"]
pub(crate) mod debug_state_test;
