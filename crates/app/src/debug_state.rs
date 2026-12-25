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

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fg_core::{Breakpoint, Breakpoints, Language, Project};
use fg_extension::{BuildToolHandle, DebugAdapterContribution, DebugAdapterStart, DebugAttach, DebugVariablePath, ExceptionChoice, Registry};
use serde_json::{Value, json};

use crate::dap_client::{DapResult, DapSession};
use crate::debug_relay::DebugRelay;
use crate::debug_stand_ins::StandIns;
use crate::lsp_client::{ResponseError, Waker};
use crate::lsp_state::{DebugServer, LspState};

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
        adapter: DebugAdapterContribution,
        since: Instant,
    },
    /// Waiting on the response to the adapter's start command
    /// (`DebugAdapterStart::LanguageServer`): the port to connect to.
    RequestingPort {
        rx: Receiver<Result<Value, ResponseError>>,
        command: String,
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
    /// The port the adapter waits for the program on, from when it says so
    /// until the program is there.
    program_expected_at: Option<u16>,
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
    /// The frame of `stack` the pause is shown in: the top one, or for an
    /// exception the first in the project's own code.
    shown_in: usize,
    thrown: Option<Thrown>,
    /// The frame of `stack` whose variables are shown, `shown_in` at first.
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
    /// What no scope lists, by the expression that gives it (`load`); `None`
    /// until its turn has come and it is there.
    looked_up: HashMap<String, Option<Evaluated>>,
    /// The expression being typed, up to the caret and after it, whose
    /// completions are still to be asked for.
    to_complete: Option<(String, String)>,
    completing: Option<Completing>,
    completions: Option<Completions>,
    /// Whether `take_new_pause` has handed this pause out.
    shown: bool,
}

impl PausedFrame {
    fn new(thread_id: i64, stack: Vec<StackFrameSummary>, thrown: Option<Thrown>, root: &Path) -> Self {
        let is_projects = |frame: &StackFrameSummary| frame.location.as_ref().is_some_and(|location| location.is_in(root));
        let shown_in = thrown.as_ref().and_then(|_| stack.iter().position(is_projects)).unwrap_or(0);
        Self {
            thread_id,
            shown_in,
            thrown,
            selected: shown_in,
            variables: Vec::new(),
            children: HashMap::new(),
            variables_fetched: stack.is_empty(),
            watched: HashMap::new(),
            outdated: HashSet::new(),
            asked: None,
            evaluating: None,
            looked_up: HashMap::new(),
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
            || self.thrown.as_ref().is_some_and(|thrown| thrown.rx.is_some())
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
        if let Some(thrown) = self.thrown.as_mut().filter(|thrown| thrown.wanted) {
            thrown.wanted = false;
            thrown.rx = session.send_request("exceptionInfo", json!({ "threadId": self.thread_id })).ok();
            if thrown.rx.is_some() {
                return;
            }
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
        if let Some((expression, _)) = self.looked_up.iter().find(|(_, value)| value.is_none()) {
            self.evaluating = Evaluation::ask(session, expression, EvaluatedFor::Pointer, self.selected, frame.id);
            if self.evaluating.is_none() {
                self.looked_up.clear();
            }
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
        let (expression, purpose) = match (asked, watch) {
            (Some(expression), _) => (expression.as_str(), EvaluatedFor::User),
            (None, Some(expression)) => (expression, EvaluatedFor::Watch),
            (None, None) => return,
        };
        if let Some(language) = frame.language {
            let mut wanted = Wanted::default();
            let value = match self.find_expression(expression, language, &mut wanted) {
                Some(Found::Variable(variable)) => Some(VariableEntry { name: expression.to_string(), ..variable }),
                Some(Found::Loading(_)) => {
                    for variable in wanted.variables {
                        self.children.entry(variable.reference).or_insert_with(|| Children::of(variable)).ask(session);
                    }
                    return;
                }
                None => None,
            };
            if let Some(value) = value {
                let expression = expression.to_string();
                self.keep_value(&expression, purpose, self.selected, Ok(value));
                return;
            }
        }
        self.evaluating = Evaluation::ask(session, expression, purpose, self.selected, frame.id);
    }

    /// The variable `path` leads to, as for `DebugState::find_variable`. With
    /// `runs_code`, the value of a lazy one is asked for too.
    fn find_variable(&self, path: &DebugVariablePath, language: Language, wanted: &mut Wanted, runs_code: bool) -> Option<Found> {
        let (first, fields) = path.steps.split_first()?;
        let mut variable = if path.is_evaluated {
            let expression = first.names.first()?;
            match self.looked_up.get(expression) {
                Some(Some(value)) => value.as_ref().ok()?,
                is_wanted => {
                    wanted.expression = is_wanted.is_none().then(|| expression.clone());
                    return Some(Found::Loading(None));
                }
            }
        } else {
            named(self.variables.iter().flat_map(|group| &group.variables), &first.names)?
        };
        let mut written = &first.written;
        let mut fields = fields.iter();
        loop {
            let shown = |variable: &VariableEntry| VariableEntry { name: written.clone(), ..variable.clone() };
            if variable.lazy {
                match self.children.get(&variable.reference) {
                    Some(value) if !value.entries.is_empty() => variable = &value.entries[0],
                    None if runs_code => {
                        wanted.variables.push(variable.clone());
                        return Some(Found::Loading(Some(shown(variable))));
                    }
                    Some(value) if runs_code && value.is_loading() => return Some(Found::Loading(Some(shown(variable)))),
                    _ => return Some(Found::Variable(shown(variable))),
                }
            }
            let Some(field) = fields.next() else { return Some(Found::Variable(shown(variable))) };
            if fields.len() == 0
                && let Some(kind) = syntax::debug_element_count(language, &variable.kind, variable.indexed, &field.written)
            {
                let value = variable.indexed.to_string();
                return Some(Found::Variable(VariableEntry { name: field.written.clone(), value, kind, reference: 0, indexed: 0, lazy: false }));
            }
            if variable.reference == 0 {
                return None;
            }
            let children = self.children.get(&variable.reference);
            if children.is_none() {
                wanted.variables.push(variable.clone());
            }
            let Some(children) = children.filter(|children| !children.is_loading()) else {
                return Some(Found::Loading(Some(shown(variable))));
            };
            if field.unless_beside.as_ref().is_some_and(|other| children.entries.iter().any(|child| child.name == *other)) {
                return None;
            }
            variable = named(&children.entries, &field.names)?;
            written = &field.written;
        }
    }

    /// What `expression` comes to in a frame whose language the adapter does not
    /// read, from the variables themselves: `order.id`, or `orders` of `this`.
    /// `None` when it is something else or has no value.
    fn find_expression(&self, expression: &str, language: Language, wanted: &mut Wanted) -> Option<Found> {
        let names = names_in(expression)?;
        let is_listed = self.variables.iter().any(|group| group.variables.iter().any(|variable| variable.name == names[0]));
        let this = (!is_listed).then_some("this");
        let path = DebugVariablePath::listed(this.into_iter().chain(names.iter().map(String::as_str)));
        self.find_variable(&path, language, wanted, true)
    }

    /// Keeps what `expression` came to, asked for in frame number `frame`.
    fn keep_value(&mut self, expression: &str, purpose: EvaluatedFor, frame: usize, value: Evaluated) {
        // Another frame may have been selected since, or something else asked.
        if frame != self.selected {
            return;
        }
        match purpose {
            EvaluatedFor::Watch => {
                self.outdated.remove(expression);
                self.watched.insert(expression.to_string(), value);
            }
            EvaluatedFor::User => {
                if let Some((asked, shown @ None)) = &mut self.asked
                    && asked == expression
                {
                    *shown = Some(value);
                }
            }
            EvaluatedFor::Pointer => {
                if let Some(shown) = self.looked_up.get_mut(expression) {
                    *shown = Some(value);
                }
            }
        }
    }

    /// Takes in what the expression being evaluated came to, once it is there.
    fn poll_evaluation(&mut self) {
        let Some(Evaluation { expression, purpose, frame, rx, .. }) = &self.evaluating else {
            return;
        };
        let value = match rx.try_recv() {
            Ok(reply) => reply.map(|body| parse_evaluated(expression, &body)),
            Err(TryRecvError::Disconnected) => Err(CLOSED.to_string()),
            Err(TryRecvError::Empty) => return,
        };
        if *purpose == EvaluatedFor::User && value.is_ok() {
            // It may have changed anything.
            self.variables_fetched = false;
            self.looked_up.clear();
            self.outdated.extend(self.watched.keys().cloned());
        }
        let (expression, purpose, frame) = (expression.clone(), *purpose, *frame);
        // The adapter's own error is about code it made up.
        let is_read = self.stack.get(frame).is_none_or(|frame| frame.language.is_none());
        let value = value.map_err(|error| if is_read { last_line(error) } else { fg_i18n::t().debug.only_variables.to_string() });
        self.keep_value(&expression, purpose, frame, value);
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
        self.stack.get(self.shown_in)?.location.as_ref()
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

impl SourceLocation {
    /// Whether it is in a file of the project at `root`, not in what is
    /// installed there (`.venv`).
    fn is_in(&self, root: &Path) -> bool {
        self.virtual_uri.is_none()
            && self.path.strip_prefix(root).is_ok_and(|inside| !inside.iter().any(|part| part.to_string_lossy().starts_with('.')))
    }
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
    /// The language of the file it is in, for one the adapter does not read.
    pub language: Option<Language>,
    /// It is in a library's function that was compiled into the file, on none of
    /// the file's lines.
    pub is_inlined: bool,
    /// 0-indexed; `None` for code that is on no line.
    line: Option<usize>,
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
pub enum Found {
    /// The variable, or an object on the way to it whose fields only its
    /// `toString()` gives (`VariableEntry::lazy`): that one takes a click. Named
    /// as in the source.
    Variable(VariableEntry),
    /// The way goes on through this object, once its fields are here; `None`
    /// while where it starts is being evaluated.
    Loading(Option<VariableEntry>),
}

/// What has to be there first to show or find a variable, for
/// `DebugState::load`.
#[derive(Debug, Default)]
pub struct Wanted {
    /// Those whose fields or elements are needed.
    pub variables: Vec<VariableEntry>,
    /// What to evaluate, for a variable that no scope lists.
    pub expression: Option<String>,
}

/// The first of `variables` called one of `names`, in the order of these.
fn named<'a>(variables: impl IntoIterator<Item = &'a VariableEntry> + Clone, names: &[String]) -> Option<&'a VariableEntry> {
    names.iter().find_map(|name| variables.clone().into_iter().find(|variable| variable.name == *name))
}

/// An expression the adapter is evaluating.
struct Evaluation {
    expression: String,
    purpose: EvaluatedFor,
    /// The index in `PausedFrame::stack` of the frame it is evaluated in.
    frame: usize,
    since: Instant,
    rx: Receiver<DapResult>,
}

/// Who wants to know what an expression comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EvaluatedFor {
    /// The user typed it in the panel's field: it may be there to change something.
    User,
    Watch,
    /// The pointer rests on what it gives (`DebugVariablePath::is_evaluated`).
    Pointer,
}

impl Evaluation {
    /// Asks for `expression` in frame number `frame`, `frame_id` to the adapter.
    fn ask(session: &mut DapSession, expression: &str, purpose: EvaluatedFor, frame: usize, frame_id: i64) -> Option<Self> {
        let context = match purpose {
            EvaluatedFor::User => "repl",
            EvaluatedFor::Watch => "watch",
            EvaluatedFor::Pointer => "hover",
        };
        let args = json!({ "expression": expression, "frameId": frame_id, "context": context });
        let rx = session.send_request("evaluate", args).ok()?;
        Some(Self { expression: expression.to_string(), purpose, frame, since: Instant::now(), rx })
    }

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

/// The names in `expression` if it is nothing but a variable and its properties:
/// `order.id`, `order?.id`.
fn names_in(expression: &str) -> Option<Vec<String>> {
    let names = expression.trim().split('.').map(|name| name.strip_suffix('?').unwrap_or(name));
    let is_name = |name: &&str| {
        !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '@'))
    };
    names.map(|name| Some(name).filter(is_name).map(str::to_string)).collect()
}

/// What `error` ends in: debugpy sends an exception with its whole traceback, the
/// last line of which says what it is.
fn last_line(error: String) -> String {
    error.lines().rev().find(|line| !line.trim().is_empty()).map(str::to_string).unwrap_or(error)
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
    fn of(variable: VariableEntry) -> Self {
        Self { of: variable, entries: Vec::new(), error: None, wanted: false, rx: None }
    }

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

/// The step the user asked for last, while it has not ended on a line to show.
#[derive(Clone, Copy)]
struct Step {
    command: &'static str,
    since: Instant,
}

/// How long a step may go on by itself through inlined code.
const STEP_TIME_LIMIT: Duration = Duration::from_secs(3);

/// How long a server that was asked for may take to begin to start.
const SERVER_GRACE: Duration = Duration::from_secs(1);

/// What a debug session keeps from one attached program to the next.
struct Run {
    relay: DebugRelay,
    adapter: DebugAdapterContribution,
    /// Where an adapter that runs in a language server listens, once it does.
    adapter_port: Option<u16>,
    stand_ins: StandIns,
    /// Those still being made; the program waits for them.
    making_stand_ins: Option<Receiver<std::io::Result<StandIns>>>,
    /// Called when the adapter sends something, for `poll` to be.
    wake: Waker,
    /// The project's folder.
    root: PathBuf,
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

pub struct DebugState {
    phase: Phase,
    /// `Some` from `start` until the session ends.
    run: Option<Run>,
    sent: Sent,
    capabilities: Capabilities,
    /// The exceptions to pause on (`pause_on`).
    exceptions: ExceptionChoice,
    server_told: Option<ServerTold>,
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
            run: None,
            sent: Sent::default(),
            capabilities: Capabilities::default(),
            exceptions: ExceptionChoice::default(),
            server_told: None,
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
            Phase::RequestingPort { .. } => DebugStatus::Starting("requesting a debug port…"),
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
    /// `tool` start. The language server that has the adapter is started for the
    /// project at `root` if it does not run (`reach_server`), or the adapter's own
    /// process; an error, before anything is built, when it cannot. `files` are the
    /// project's in the languages of `DebugAdapterContribution::also_debugs`.
    /// `wake` is called whenever `poll` has something new to read.
    pub fn start(
        &mut self,
        lsp: &mut LspState,
        registry: &Registry,
        tool: &BuildToolHandle,
        root: &Path,
        files: Vec<(PathBuf, Language)>,
        wake: Waker,
    ) -> Result<u16, String> {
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
            lsp.start_to_debug(&adapter.language_id, root);
            Phase::AwaitingServer { adapter: adapter.clone(), since: Instant::now() }
        } else {
            start_adapter(registry, &adapter, root, wake.clone())?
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
        self.run = Some(Run { relay, adapter, adapter_port: None, stand_ins: StandIns::default(), making_stand_ins, wake, root: root.to_path_buf() });
        self.phase = phase;
        self.reach_server(lsp);
        Ok(port)
    }

    /// Asks the adapter's language server for a debug port once it is ready.
    /// Called once a frame before `poll`, after `LspState::sync`.
    pub fn reach_server(&mut self, lsp: &mut LspState) {
        let Phase::AwaitingServer { adapter, since } = &self.phase else { return };
        let DebugAdapterStart::LanguageServer { command } = &adapter.start else { return };
        match lsp.debug_server(&adapter.language_id) {
            DebugServer::Ready => {
                if let Some(rx) = lsp.request_start_debug_session(&adapter.language_id, command) {
                    self.phase = Phase::RequestingPort { rx, command: command.clone() };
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
    pub fn poll<'a>(&mut self, registry: &Registry, breakpoints: impl Iterator<Item = (&'a Path, &'a Breakpoints)>) {
        self.phase = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::RequestingPort { rx, command } => self.poll_requesting_port(rx, command),
            Phase::AwaitingProgram => self.poll_awaiting_program(registry),
            Phase::AwaitingInitializeResponse { session, rx, attach_args } => {
                poll_awaiting_initialize(session, rx, attach_args, &mut self.capabilities, &self.run)
            }
            Phase::Attaching(attaching) => match &self.run {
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
                };
                poll_attached(registry, session, paused, stack_trace_rx, var_fetch, told)
            }
            other @ (Phase::Idle | Phase::AwaitingServer { .. } | Phase::Failed(_)) => other,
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
                        run.adapter_port = Some(port);
                        Phase::AwaitingProgram
                    }
                    _ => Phase::Failed(format!("the language server returned an unusable debug port: {body}")),
                }
            }
            // The server does not know the command of a plugin it did not load.
            Ok(Err(error)) if error.message.contains(&command) => {
                Phase::Failed(fg_i18n::msg::debug_adapter_missing(&error.message))
            }
            Ok(Err(error)) => Phase::Failed(format!("{command} failed: {}", error.message)),
            Err(TryRecvError::Empty) => Phase::RequestingPort { rx, command },
            Err(TryRecvError::Disconnected) => Phase::Failed("the language server session ended".to_string()),
        }
    }

    /// Attaches to the next program that has connected to the relay, if any.
    fn poll_awaiting_program(&mut self, registry: &Registry) -> Phase {
        let Some(Run { relay, adapter, adapter_port, stand_ins, making_stand_ins, wake, .. }) = &mut self.run else {
            return Phase::Idle;
        };
        // Otherwise it could pause on what is to be passed over.
        if self.server_told.as_ref().is_some_and(|told| told.rx.is_some()) {
            return Phase::AwaitingProgram;
        }
        // An adapter that is its own process has debugged its program: only the
        // end of the run is still to come.
        let Some(adapter_port) = adapter_port else { return Phase::AwaitingProgram };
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
        // This program's adapter session has been told nothing yet.
        self.sent = Sent::default();
        let attach_args = match attach_arguments(registry, adapter, port, stand_ins.roots().to_vec()) {
            Ok(attach_args) => attach_args,
            Err(error) => return Phase::Failed(error),
        };
        match DapSession::connect(*adapter_port, wake.clone()) {
            Ok(session) => initialize(session, adapter, attach_args).unwrap_or_else(Phase::Failed),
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

    /// What the exception the program is paused at is and says; empty while
    /// that is not known.
    pub fn exception(&self) -> Option<&str> {
        self.paused_frame()?.thrown.as_ref().map(|thrown| thrown.text.as_str())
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
        frame.looked_up.clear();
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
        if self.capabilities.completions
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
        let is_running = evaluating.is_some_and(|evaluating| evaluating.purpose == EvaluatedFor::Watch && evaluating.expression == expression);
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

    /// The selected frame's variable `path` leads to, in code in `language`. What
    /// has to be there first is added to `wanted`, for `load`.
    pub fn find_variable(&self, path: &DebugVariablePath, language: Language, wanted: &mut Wanted) -> Option<Found> {
        self.paused_frame()?.find_variable(path, language, wanted, false)
    }

    /// Asks for what `find_variable` needs to go on.
    pub fn load(&mut self, wanted: Wanted) {
        for variable in wanted.variables {
            self.load_children(variable);
        }
        if let Some(expression) = wanted.expression
            && let Phase::Attached { session, paused: Some(frame), var_fetch, .. } = &mut self.phase
        {
            frame.looked_up.entry(expression).or_insert(None);
            frame.ask_next(session, var_fetch, None);
        }
    }

    /// Asks for the fields or elements of `variable`: the first of them, or
    /// those after the ones already there. A no-op while they are on their way.
    pub fn load_children(&mut self, variable: VariableEntry) {
        let Phase::Attached { session, paused: Some(frame), var_fetch, .. } = &mut self.phase else {
            return;
        };
        let children = frame.children.entry(variable.reference).or_insert_with(|| Children::of(variable));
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
        current: impl Iterator<Item = (&'a Path, &'a Breakpoints)>,
    ) {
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
        if run.adapter_port.is_some() && self.server_told.as_ref().is_none_or(|told| told.exceptions != self.exceptions) {
            let settings = registry.debug_exception_settings(&run.adapter.adapter_id, &self.exceptions);
            let rx = settings.and_then(|settings| lsp.request_command(&run.adapter.language_id, &settings));
            self.server_told = Some(ServerTold { exceptions: self.exceptions.clone(), rx });
        }
        if let Some(told) = &mut self.server_told
            && told.rx.as_ref().is_some_and(|rx| !matches!(rx.try_recv(), Err(TryRecvError::Empty)))
        {
            told.rx = None;
        }
        if let Phase::Attached { session, .. } = &mut self.phase
            && self.server_told.as_ref().is_none_or(|told| told.rx.is_none())
        {
            send_exceptions(session, registry, &run.adapter, &self.exceptions, &mut self.sent);
        }
    }
}

/// The files of `project` that the debug adapter for what `tool` runs does not
/// read itself.
pub fn files_to_stand_in_for(project: &Project, registry: &Registry, tool: &BuildToolHandle) -> Vec<(PathBuf, Language)> {
    let languages = registry.debug_adapter_of(tool.id).map_or(&[][..], |adapter| &adapter.also_debugs);
    let languages = languages.iter().filter_map(|id| Some(Language::new(registry.language(id)?.static_id)));
    languages
        .flat_map(|language| crate::free_members::source_files(language, project).into_iter().map(move |path| (path, language)))
        .collect()
}

/// `setBreakpoints`' own DAP request arguments for one source file. Each
/// line is sent one-past its own value because `initialize`'s own
/// `linesStartAt1: true` (Phase 1) makes DAP line numbers 1-indexed, while
/// `Document::breakpoints` stays 0-indexed like every other line-number field
/// in this codebase. `log_message` writes one as the adapter must be sent it.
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

/// How a run's adapter must be sent breakpoints.
struct Adapter<'a> {
    registry: &'a Registry,
    contribution: &'a DebugAdapterContribution,
    stand_ins: &'a StandIns,
}

impl<'a> Adapter<'a> {
    fn of(registry: &'a Registry, run: &'a Run) -> Self {
        Self { registry, contribution: &run.adapter, stand_ins: &run.stand_ins }
    }

    /// Whether the file at `path` is in a language of the adapter's: a project
    /// may have breakpoints in others too.
    fn debugs(&self, path: &Path) -> bool {
        self.registry.language_for_path(path).is_some_and(|found| {
            let id = &found.language.id;
            *id == self.contribution.language_id || self.contribution.also_debugs.contains(id)
        })
    }

    fn send_breakpoints(&self, session: &mut DapSession, path: &Path, breakpoints: &Breakpoints) {
        let path = self.stand_ins.to_send(path);
        let id = &self.contribution.adapter_id;
        let args = set_breakpoints_args(&path, breakpoints, &|message| self.registry.debug_log_message(id, message));
        let _ = session.send_request("setBreakpoints", args);
    }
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

/// Starts an adapter that is a process of its own and opens a session with it.
fn start_adapter(registry: &Registry, adapter: &DebugAdapterContribution, root: &Path, wake: Waker) -> Result<Phase, String> {
    let command = registry
        .debug_adapter_command(&adapter.adapter_id, root)
        .unwrap_or_else(|| Err(format!("the {} debug adapter has no command to start it", adapter.adapter_id)))?;
    let attach_args = attach_arguments(registry, adapter, 0, Vec::new())?;
    let session = DapSession::spawn(command.to_command(), wake).map_err(|error| not_started(adapter, &error.to_string()))?;
    initialize(session, adapter, attach_args)
}

/// Why there is no session with `adapter`: its process ended, or never was.
fn not_started(adapter: &DebugAdapterContribution, error: &str) -> String {
    match &adapter.start {
        DebugAdapterStart::Process { install, .. } => fg_i18n::msg::debug_adapter_not_started(install, error),
        DebugAdapterStart::LanguageServer { .. } => error.to_string(),
    }
}

fn attach_arguments(
    registry: &Registry,
    adapter: &DebugAdapterContribution,
    port: u16,
    source_roots: Vec<PathBuf>,
) -> Result<Value, String> {
    let attach = DebugAttach { host: "127.0.0.1".to_string(), port, source_roots };
    registry
        .debug_attach_arguments(&adapter.adapter_id, &attach)
        .and_then(|json| serde_json::from_str(&json).ok())
        .ok_or_else(|| format!("the {} debug adapter gave no usable attach arguments", adapter.adapter_id))
}

fn initialize(mut session: DapSession, adapter: &DebugAdapterContribution, attach_args: Value) -> Result<Phase, String> {
    let args = json!({ "clientID": "foxgarden", "adapterID": adapter.adapter_id, "linesStartAt1": true, "columnsStartAt1": true, "pathFormat": "path" });
    match session.send_request("initialize", args) {
        Ok(rx) => Ok(Phase::AwaitingInitializeResponse { session, rx, attach_args }),
        Err(error) => Err(format!("failed to send the DAP initialize request: {error}")),
    }
}

fn poll_awaiting_initialize(
    session: DapSession,
    rx: Receiver<DapResult>,
    attach_args: Value,
    capable_of: &mut Capabilities,
    run: &Option<Run>,
) -> Phase {
    match rx.try_recv() {
        Ok(Ok(capabilities)) => {
            let supports = |request: &str| capabilities.get(request).and_then(Value::as_bool).unwrap_or(false);
            *capable_of = Capabilities {
                completions: supports("supportsCompletionsRequest"),
                exception_info: supports("supportsExceptionInfoRequest"),
            };
            attach(session, attach_args)
        }
        Ok(Err(message)) => Phase::Failed(format!("DAP initialize failed: {message}")),
        Err(TryRecvError::Empty) => Phase::AwaitingInitializeResponse { session, rx, attach_args },
        Err(TryRecvError::Disconnected) => Phase::Failed(match run {
            Some(run) if session.is_process() => not_started(&run.adapter, &session.last_error()),
            _ => CLOSED.to_string(),
        }),
    }
}

/// The adapter is gone without having said so.
const CLOSED: &str = "the debug adapter closed the connection";

fn attach(mut session: DapSession, attach_args: Value) -> Phase {
    match session.send_request("attach", attach_args) {
        Ok(attach_rx) => Phase::Attaching(Attaching {
            session,
            attach_rx,
            attach_done: false,
            initialized_event_seen: false,
            program_expected_at: None,
        }),
        Err(error) => Phase::Failed(format!("failed to send the DAP attach request: {error}")),
    }
}

/// Tells the adapter which exceptions to pause on, unless it knows.
fn send_exceptions(session: &mut DapSession, registry: &Registry, adapter: &DebugAdapterContribution, chosen: &ExceptionChoice, sent: &mut Sent) {
    if sent.exceptions != *chosen {
        let own = registry.debug_exception_arguments(&adapter.adapter_id, chosen).and_then(|json| serde_json::from_str(&json).ok());
        let _ = session.send_request("setExceptionBreakpoints", own.unwrap_or_else(|| json!({ "filters": chosen.filters })));
        sent.exceptions = chosen.clone();
    }
}

/// `breakpoints` and `exceptions` are sent the instant `initialized`
/// arrives, deliberately *before* `configurationDone`: the adapter resumes the program as soon as that
/// lands, so a breakpoint on an early line would otherwise race the program
/// actually reaching it.
fn poll_attaching<'a>(
    mut attaching: Attaching,
    breakpoints: impl Iterator<Item = (&'a Path, &'a Breakpoints)>,
    exceptions: &ExceptionChoice,
    sent: &mut Sent,
    run: &Run,
    registry: &Registry,
) -> Phase {
    let waiting_event = match &run.adapter.start {
        DebugAdapterStart::Process { waiting_event, .. } => Some(waiting_event),
        DebugAdapterStart::LanguageServer { .. } => None,
    };
    let was_initialized = attaching.initialized_event_seen;
    for (event, body) in attaching.session.poll_events() {
        if event == "initialized" {
            attaching.initialized_event_seen = true;
        } else if waiting_event == Some(&event) {
            let port = body.get("port").and_then(Value::as_u64);
            attaching.program_expected_at = port.and_then(|port| u16::try_from(port).ok());
        }
    }
    if let Some(port) = attaching.program_expected_at {
        match run.relay.hand_program_to(port) {
            Ok(true) => attaching.program_expected_at = None,
            Ok(false) => {}
            Err(error) => return Phase::Failed(format!("lost the program to debug: {error}")),
        }
    }
    if attaching.initialized_event_seen && !was_initialized {
        let adapter = Adapter::of(registry, run);
        for (path, lines) in breakpoints.filter(|(path, lines)| !lines.is_empty() && adapter.debugs(path)) {
            adapter.send_breakpoints(&mut attaching.session, path, lines);
            sent.breakpoints.insert(path.to_path_buf(), lines.clone());
        }
        send_exceptions(&mut attaching.session, registry, &run.adapter, exceptions, sent);
    }
    match attaching.attach_rx.try_recv() {
        Ok(Ok(_)) => attaching.attach_done = true,
        Ok(Err(message)) => return Phase::Failed(format!("attach failed: {message}")),
        Err(TryRecvError::Empty) => {}
        // Once the response is in, its channel is closed too: the
        // `initialized` event may still be on its way.
        Err(TryRecvError::Disconnected) if attaching.attach_done => {}
        Err(TryRecvError::Disconnected) => return Phase::Failed(CLOSED.to_string()),
    }
    if attaching.initialized_event_seen && (attaching.attach_done || waiting_event.is_some()) {
        return configuration_done(attaching.session);
    }
    Phase::Attaching(attaching)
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
        Err(TryRecvError::Disconnected) => Phase::Failed(CLOSED.to_string()),
    }
}

/// What `poll_attached` leaves for `DebugState`.
struct Told<'a> {
    notices: &'a mut Vec<String>,
    output: &'a mut Vec<String>,
    left_running: &'a mut Option<Evaluation>,
    stepping: &'a mut Option<Step>,
    run: Option<&'a Run>,
    explains_exceptions: bool,
}

fn poll_attached(
    registry: &Registry,
    mut session: DapSession,
    mut paused: Option<Box<PausedFrame>>,
    mut stack_trace_rx: Option<Stopping>,
    mut var_fetch: VarFetch,
    told: Told,
) -> Phase {
    for (event, body) in session.poll_events() {
        match event.as_str() {
            // The program's end, not the run's: a test run may start another.
            "terminated" | "exited" => return Phase::AwaitingProgram,
            "stopped" => {
                if body.get("reason").and_then(Value::as_str) != Some("step") {
                    *told.stepping = None;
                }
                if let Some(thread_id) = parse_stopped_thread_id(&body) {
                    // No `levels` field: DAP treats an absent/zero `levels`
                    // as "every remaining frame from `startFrame`", which is
                    // exactly what the Phase 3 call-stack panel needs —
                    // Phase 2 only ever asked for the top frame.
                    let args = json!({ "threadId": thread_id, "startFrame": 0 });
                    if let Ok(rx) = session.send_request("stackTrace", args) {
                        stack_trace_rx = Some(Stopping { thread_id, thrown: Thrown::told_by(&body, told.explains_exceptions), rx });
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
    if let Some(Stopping { thread_id, thrown, rx }) = &mut stack_trace_rx {
        match rx.try_recv() {
            Ok(reply) => {
                let mut stack = reply.map(|body| parse_call_stack(&body, registry)).unwrap_or_default();
                if let Some(run) = told.run {
                    stack.iter_mut().for_each(|frame| find_source(frame, &run.stand_ins));
                }
                let step = told.stepping.filter(|step| step.since.elapsed() < STEP_TIME_LIMIT);
                if let Some(step) = step.filter(|_| stack.first().is_some_and(|frame| frame.is_inlined)) {
                    // There is no line to show: on to the next one.
                    let _ = session.send_request(step.command, json!({ "threadId": thread_id }));
                    return Phase::Attached { session, paused: None, stack_trace_rx: None, var_fetch: VarFetch::Idle };
                }
                *told.stepping = None;
                let root = told.run.map_or(Path::new(""), |run| &run.root);
                let last = paused.replace(Box::new(PausedFrame::new(*thread_id, stack, thrown.take(), root)));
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
        if let Some(thrown) = &mut frame.thrown {
            thrown.poll();
        }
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
        Err(TryRecvError::Disconnected) => Some(CLOSED.to_string()),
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

/// Gives compiled variables the names they have in `language`, without those
/// that are in no source.
fn name_variables(groups: &mut [VariableGroup], language: Language) {
    for group in groups {
        group.variables.retain_mut(|variable| {
            let name = syntax::debug_variable_name(std::mem::take(&mut variable.name), language);
            variable.name = name.unwrap_or_default();
            !variable.name.is_empty()
        });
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
        if let Some(language) = frame.stack.get(frame.selected).and_then(|frame| frame.language) {
            name_variables(&mut frame.variables, language);
        }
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
                source_name: source("name").or_else(|| source("path").and_then(file_name)).unwrap_or_default().to_string(),
                location,
                language: None,
                is_inlined: false,
                line: line.checked_sub(1).map(|line| line as usize),
            })
        })
        .collect()
}

/// The last part of `path`, for an adapter that names no source (debugpy).
fn file_name(path: &str) -> Option<&str> {
    Path::new(path).file_name()?.to_str()
}

/// Puts `frame` in the file it is in, if that is one of `stand_ins`.
fn find_source(frame: &mut StackFrameSummary, stand_ins: &StandIns) {
    let Some(line) = frame.line else { return };
    let Some(found) = stand_ins.find(&frame.name, frame.location.as_ref().map(|location| location.path.as_path()), line) else {
        return;
    };
    frame.source_name = found.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    frame.language = Some(found.language);
    frame.is_inlined = found.is_inlined;
    frame.location = (!found.is_inlined).then_some(SourceLocation { path: found.path, virtual_uri: None, line });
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

/// What an `exceptionInfo` response says the exception is: its class and message.
fn parse_exception(body: &Value) -> Option<String> {
    let text = |key: &str| body.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    // java-debug gives the `toString()`, as a literal: `"a.B: message"`.
    let said = text("description").map(|said| said.strip_prefix('"').and_then(|said| said.strip_suffix('"')).unwrap_or(said));
    // debugpy sets a note apart from the class with a run of spaces.
    let id = text("exceptionId").map(|id| id.split_whitespace().collect::<Vec<_>>().join(" "));
    Some(match (id, said) {
        (Some(id), Some(said)) if said.starts_with(&id) => said.to_string(),
        (Some(id), Some(said)) => format!("{id}: {said}"),
        (Some(id), None) => id,
        (None, Some(said)) => said.to_string(),
        (None, None) => return None,
    })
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
