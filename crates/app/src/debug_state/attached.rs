//! What an attached adapter tells while the program runs.

use std::path::Path;
use std::sync::mpsc::TryRecvError;

use fg_extension::{DebugAdapterStart, Registry};
use serde_json::{Value, json};

use super::evaluation::Evaluation;
use super::paused_frame::PausedFrame;
use super::replies::{find_source, parse_call_stack, parse_stopped_thread_id};
use super::variables::{VarFetch, poll_children, poll_var_fetch};
use super::{Phase, Run, STEP_TIME_LIMIT, Step, Stopping, Thrown};
use crate::dap_client::{DapSession, START_DEBUGGING};

/// What `poll_attached` leaves for `DebugState`.
pub(super) struct Told<'a> {
    pub(super) notices: &'a mut Vec<String>,
    pub(super) output: &'a mut Vec<String>,
    pub(super) left_running: &'a mut Option<Evaluation>,
    pub(super) stepping: &'a mut Option<Step>,
    pub(super) run: Option<&'a Run>,
    pub(super) explains_exceptions: bool,
    /// What to attach with to the programs that the debugged one started.
    pub(super) children: &'a mut Vec<Value>,
}

pub(super) fn poll_attached(
    registry: &Registry,
    mut session: DapSession,
    mut paused: Option<Box<PausedFrame>>,
    mut stack_trace_rx: Option<Stopping>,
    mut var_fetch: VarFetch,
    told: Told,
) -> Phase {
    let child_event = told.run.and_then(|run| match &run.adapter.start {
        DebugAdapterStart::Process { child_event, .. } => child_event.as_deref(),
        DebugAdapterStart::LanguageServer { .. } | DebugAdapterStart::Server { .. } => None,
    });
    for (event, mut body) in session.poll_events() {
        match event.as_str() {
            START_DEBUGGING => told.children.push(body["configuration"].take()),
            started if Some(started) == child_event => told.children.push(body),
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
