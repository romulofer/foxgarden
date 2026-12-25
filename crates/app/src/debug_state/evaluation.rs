//! Expressions evaluated in a paused frame, watches among them, and their
//! completion.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use serde_json::json;

use super::paused_frame::VariableEntry;
use crate::dap_client::{DapResult, DapSession};

/// What an expression came to, named after it, or why it has no value.
pub type Evaluated = Result<VariableEntry, String>;

/// An expression the adapter is evaluating.
pub(super) struct Evaluation {
    pub(super) expression: String,
    pub(super) purpose: EvaluatedFor,
    /// The index in `PausedFrame::stack` of the frame it is evaluated in.
    pub(super) frame: usize,
    pub(super) since: Instant,
    pub(super) rx: Receiver<DapResult>,
}

/// Who wants to know what an expression comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EvaluatedFor {
    /// The user typed it in the panel's field: it may be there to change something.
    User,
    Watch,
    /// The pointer rests on what it gives (`DebugVariablePath::is_evaluated`).
    Pointer,
}

impl Evaluation {
    /// Asks for `expression` in frame number `frame`, `frame_id` to the adapter.
    pub(super) fn ask(session: &mut DapSession, expression: &str, purpose: EvaluatedFor, frame: usize, frame_id: i64) -> Option<Self> {
        let context = match purpose {
            EvaluatedFor::User => "repl",
            EvaluatedFor::Watch => "watch",
            EvaluatedFor::Pointer => "hover",
        };
        let args = json!({ "expression": expression, "frameId": frame_id, "context": context });
        let rx = session.send_request("evaluate", args).ok()?;
        Some(Self { expression: expression.to_string(), purpose, frame, since: Instant::now(), rx })
    }

    pub(super) fn is_overdue(&self) -> bool {
        self.since.elapsed() >= WATCH_TIME_LIMIT
    }
}

/// How long a watch may take and still be evaluated at every pause. One that
/// takes longer cannot be cut short: a JVM accepts JDWP's `Stop` during an
/// evaluation, but an endless loop runs on.
pub(super) const WATCH_TIME_LIMIT: Duration = Duration::from_secs(5);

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
pub(super) fn names_in(expression: &str) -> Option<Vec<String>> {
    let names = expression.trim().split('.').map(|name| name.strip_suffix('?').unwrap_or(name));
    let is_name = |name: &&str| {
        !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '@'))
    };
    names.map(|name| Some(name).filter(is_name).map(str::to_string)).collect()
}

/// What `error` ends in: debugpy sends an exception with its whole traceback, the
/// last line of which says what it is.
pub(super) fn last_line(error: String) -> String {
    error.lines().rev().find(|line| !line.trim().is_empty()).map(str::to_string).unwrap_or(error)
}

/// Completions the adapter is looking for.
pub(super) struct Completing {
    pub(super) typed: String,
    /// The index in `PausedFrame::stack` of the frame they are for.
    pub(super) frame: usize,
    pub(super) rx: Receiver<DapResult>,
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
