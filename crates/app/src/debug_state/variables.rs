//! Reads a frame's variables, scope by scope, and the children of one.

use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::Language;
use serde_json::json;

use super::attaching::CLOSED;
use super::paused_frame::{PausedFrame, VariableEntry, VariableGroup};
use super::replies::{parse_scopes, parse_variables};
use crate::dap_client::{DapResult, DapSession};

/// The fields or elements of an expanded variable.
pub struct Children {
    of: VariableEntry,
    pub entries: Vec<VariableEntry>,
    /// Why the adapter gave no (more) entries.
    pub error: Option<String>,
    /// Still to be asked for: the adapter is busy (`PausedFrame::ask_next`).
    pub(super) wanted: bool,
    pub(super) rx: Option<Receiver<DapResult>>,
}

impl Children {
    pub(super) fn of(variable: VariableEntry) -> Self {
        Self { of: variable, entries: Vec::new(), error: None, wanted: false, rx: None }
    }

    pub fn is_loading(&self) -> bool {
        self.wanted || self.rx.is_some()
    }

    pub(super) fn ask(&mut self, session: &mut DapSession) {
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
pub(super) enum VarFetch {
    Idle,
    AwaitingScopes {
        rx: Receiver<DapResult>,
    },
    AwaitingVariables {
        name: String,
        reference: i64,
        remaining: Vec<(String, i64)>,
        rx: Receiver<DapResult>,
        collected: Vec<VariableGroup>,
    },
}

pub(super) fn poll_children(children: &mut Children) {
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
pub(super) fn poll_var_fetch(session: &mut DapSession, var_fetch: VarFetch, frame: &mut PausedFrame) -> VarFetch {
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
            reference,
            remaining,
            rx,
            mut collected,
        } => match rx.try_recv() {
            Ok(Ok(body)) => {
                collected.push(VariableGroup {
                    name,
                    reference,
                    variables: parse_variables(&body),
                });
                advance_variables_fetch(session, frame, remaining, collected)
            }
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                collected.push(VariableGroup {
                    name,
                    reference,
                    variables: Vec::new(),
                });
                frame.variables = collected;
                frame.variables_fetched = true;
                VarFetch::Idle
            }
            Err(TryRecvError::Empty) => VarFetch::AwaitingVariables {
                name,
                reference,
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
pub(super) fn name_variables(groups: &mut [VariableGroup], language: Language) {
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
    let (name, reference) = remaining.remove(0);
    match session.send_request("variables", json!({ "variablesReference": reference })) {
        Ok(rx) => VarFetch::AwaitingVariables {
            name,
            reference,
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
