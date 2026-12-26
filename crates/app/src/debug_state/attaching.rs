//! From starting a debug adapter to the program it is attached to: each step's
//! request and its answer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::{Breakpoint, Breakpoints, Language, Project};
use fg_extension::{
    BuildToolHandle, DebugAdapterContribution, DebugAdapterStart, DebugAttach, ExceptionChoice, Registry,
};
use serde_json::{Value, json};

use super::variables::VarFetch;
use super::{Attaching, Capabilities, Phase, Run, Sent};
use crate::dap_client::{DapResult, DapSession};
use crate::debug_stand_ins::StandIns;
use crate::lsp_client::Waker;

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
pub(super) fn set_breakpoints_args(path: &Path, breakpoints: &Breakpoints, log_message: &dyn Fn(&str) -> String) -> Value {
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
pub(super) struct Adapter<'a> {
    registry: &'a Registry,
    contribution: &'a DebugAdapterContribution,
    stand_ins: &'a StandIns,
}

impl<'a> Adapter<'a> {
    pub(super) fn of(registry: &'a Registry, run: &'a Run) -> Self {
        Self { registry, contribution: &run.adapter, stand_ins: &run.stand_ins }
    }

    /// Whether the file at `path` is in a language of the adapter's: a project
    /// may have breakpoints in others too.
    pub(super) fn debugs(&self, path: &Path) -> bool {
        self.registry.language_for_path(path).is_some_and(|found| self.contribution.debugs(&found.language.id))
    }

    pub(super) fn send_breakpoints(&self, session: &mut DapSession, path: &Path, breakpoints: &Breakpoints) {
        // A library's source goes by the name its server knows it by.
        let uri = crate::goto_definition::debuggable_uri(path);
        let path = uri.map_or_else(|| self.stand_ins.to_send(path), PathBuf::from);
        let id = &self.contribution.adapter_id;
        let args = set_breakpoints_args(&path, breakpoints, &|message| self.registry.debug_log_message(id, message));
        let _ = session.send_request("setBreakpoints", args);
    }
}

/// `now` without the breakpoints `sent` had on the same line with another hit
/// count; `None` when there are none. java-debug cannot change the count of a
/// breakpoint it has (JDI takes no filter for a request already enabled), so
/// such a one has to be taken away before it is sent again.
pub(super) fn without_recounted(sent: &Breakpoints, now: &Breakpoints) -> Option<Breakpoints> {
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
pub(super) fn breakpoints_to_resend<'a>(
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
pub(super) fn start_adapter(registry: &Registry, adapter: &DebugAdapterContribution, root: &Path, wake: Waker) -> Result<Phase, String> {
    let command = registry
        .debug_adapter_command(&adapter.adapter_id, root, None)
        .unwrap_or_else(|| Err(format!("the {} debug adapter has no command to start it", adapter.adapter_id)))?;
    let attach = DebugAttach { host: "127.0.0.1".to_string(), port: 0, source_roots: Vec::new(), project: None };
    let attach_args = attach_arguments(registry, adapter, &attach)?;
    let session = DapSession::spawn(command.to_command(), wake).map_err(|error| not_started(adapter, &error.to_string()))?;
    initialize(session, adapter, attach_args)
}

/// Why there is no session with `adapter`: its process ended, or never was.
fn not_started(adapter: &DebugAdapterContribution, error: &str) -> String {
    match &adapter.start {
        DebugAdapterStart::Process { install, .. } => fg_i18n::msg::debug_adapter_not_started(install, error),
        DebugAdapterStart::LanguageServer { .. } | DebugAdapterStart::Server { .. } => error.to_string(),
    }
}

pub(super) fn attach_arguments(
    registry: &Registry,
    adapter: &DebugAdapterContribution,
    attach: &DebugAttach,
) -> Result<Value, String> {
    registry
        .debug_attach_arguments(&adapter.adapter_id, attach)
        .and_then(|json| serde_json::from_str(&json).ok())
        .ok_or_else(|| format!("the {} debug adapter gave no usable attach arguments", adapter.adapter_id))
}

pub(super) fn initialize(mut session: DapSession, adapter: &DebugAdapterContribution, attach_args: Value) -> Result<Phase, String> {
    let mut args = json!({ "clientID": "foxgarden", "adapterID": adapter.adapter_id, "linesStartAt1": true, "columnsStartAt1": true, "pathFormat": "path" });
    if matches!(adapter.start, DebugAdapterStart::Server { .. }) {
        args["supportsStartDebuggingRequest"] = true.into();
    }
    match session.send_request("initialize", args) {
        Ok(rx) => Ok(Phase::AwaitingInitializeResponse { session, rx, attach_args }),
        Err(error) => Err(format!("failed to send the DAP initialize request: {error}")),
    }
}

pub(super) fn poll_awaiting_initialize(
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
pub(super) const CLOSED: &str = "the debug adapter closed the connection";

pub(super) fn attach(mut session: DapSession, attach_args: Value) -> Phase {
    match session.send_request("attach", attach_args) {
        Ok(attach_rx) => Phase::Attaching(Attaching {
            session,
            attach_rx,
            attach_done: false,
            initialized_event_seen: false,
        }),
        Err(error) => Phase::Failed(format!("failed to send the DAP attach request: {error}")),
    }
}

/// Tells the adapter which exceptions to pause on, unless it knows.
pub(super) fn send_exceptions(session: &mut DapSession, registry: &Registry, adapter: &DebugAdapterContribution, chosen: &ExceptionChoice, sent: &mut Sent) {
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
pub(super) fn poll_attaching<'a>(
    mut attaching: Attaching,
    breakpoints: impl Iterator<Item = (&'a Path, &'a Breakpoints)>,
    exceptions: &ExceptionChoice,
    sent: &mut Sent,
    run: &mut Run,
    registry: &Registry,
) -> Phase {
    let waiting_event = match &run.adapter.start {
        DebugAdapterStart::Process { waiting_event, .. } => Some(waiting_event),
        DebugAdapterStart::LanguageServer { .. } | DebugAdapterStart::Server { .. } => None,
    };
    let was_initialized = attaching.initialized_event_seen;
    for (event, body) in attaching.session.poll_events() {
        if event == "initialized" {
            attaching.initialized_event_seen = true;
        } else if waiting_event == Some(&event) {
            let port = body.get("port").and_then(Value::as_u64);
            run.adapter_waits_at = port.and_then(|port| u16::try_from(port).ok());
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
    let answers_attach_first = matches!(run.adapter.start, DebugAdapterStart::LanguageServer { .. });
    if attaching.initialized_event_seen && (attaching.attach_done || !answers_attach_first) {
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

pub(super) fn poll_awaiting_configuration_done(session: DapSession, rx: Receiver<DapResult>) -> Phase {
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
