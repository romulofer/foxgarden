//! The programs that the debugged one starts, each with a session of its own:
//! the workers of a pool, or the server that a watcher starts anew on each change.
//! One is shown at a time, the one that paused.

use serde_json::Value;

use super::evaluation::Evaluation;
use super::{Capabilities, DebugAdapterAddress, DebugState, Phase, STEP_TIME_LIMIT, Sent, Step, initialize};
use crate::dap_client::DapSession;

/// A program that another one started, or that an adapter of many sessions was
/// told of.
#[derive(Debug, Clone)]
pub(super) struct Child {
    pub(super) name: String,
    /// The session never pauses itself: the adapter asks for another one, for the
    /// same program.
    pub(super) only_leads_on: bool,
}

/// What `DebugState` holds of a program that is not the one shown.
pub(super) struct Program {
    phase: Phase,
    child: Option<Child>,
    sent: Sent,
    capabilities: Capabilities,
    left_running: Option<Evaluation>,
    stepping: Option<Step>,
}

impl Program {
    /// How much there is to see of it.
    fn interest(phase: &Phase) -> u8 {
        match phase {
            Phase::Failed(_) => 3,
            Phase::Attached { paused: Some(_), .. } => 2,
            Phase::Attached { .. } => 1,
            _ => 0,
        }
    }

    /// Whether a program that another one started has nothing more to come. What
    /// went wrong with it is no reason to end the others.
    fn is_over(child: &Option<Child>, phase: &Phase) -> bool {
        child.is_some() && matches!(phase, Phase::AwaitingProgram | Phase::Failed(_) | Phase::Idle)
    }
}

impl DebugState {
    /// Shows `others[index]`, and puts the one shown in its place.
    fn swap_with(&mut self, index: usize) {
        let other = &mut self.others[index];
        std::mem::swap(&mut self.phase, &mut other.phase);
        std::mem::swap(&mut self.child, &mut other.child);
        std::mem::swap(&mut self.sent, &mut other.sent);
        std::mem::swap(&mut self.capabilities, &mut other.capabilities);
        std::mem::swap(&mut self.left_running, &mut other.left_running);
        std::mem::swap(&mut self.stepping, &mut other.stepping);
    }

    /// Does `what` to each program as if it was the one shown.
    pub(super) fn for_each_program(&mut self, mut what: impl FnMut(&mut Self)) {
        what(self);
        for index in 0..self.others.len() {
            self.swap_with(index);
            what(self);
            self.swap_with(index);
        }
    }

    /// Ends the run for `message`, whichever program is shown.
    pub(super) fn fail_run(&mut self, message: String) {
        self.for_each_program(|state| {
            if state.child.is_none() {
                state.phase = Phase::Failed(message.clone());
            }
        });
    }

    /// Joins the programs that have connected to the adapter that waits for them.
    pub(super) fn hand_programs_over(&mut self) {
        let Some(run) = &self.run else { return };
        let Some(port) = run.adapter_waits_at else { return };
        loop {
            match run.relay.hand_program_to(port) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => return self.fail_run(format!("lost the program to debug: {error}")),
            }
        }
    }

    /// Opens the session that `parent`'s adapter asks for: for a program that the
    /// debugged one started, which waits for it.
    pub(super) fn open_child(&mut self, parent: Option<&Child>, attach_args: Value) {
        let name = match parent {
            Some(parent) if parent.only_leads_on => parent.name.clone(),
            _ => attach_args.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
        };
        self.open_session(Child { name, only_leads_on: false }, attach_args);
    }

    pub(super) fn open_session(&mut self, child: Child, attach_args: Value) {
        let Some(run) = &self.run else { return };
        let address = match &run.server {
            Some(server) => server.address.clone(),
            None => {
                let port = attach_args.pointer("/connect/port").and_then(Value::as_u64).and_then(|port| u16::try_from(port).ok());
                port.map(|port| DebugAdapterAddress { port, greeting: String::new() })
            }
        };
        let Some(address) = address else { return };
        let session = DapSession::connect(&address, run.wake.clone()).map_err(|error| error.to_string());
        match session.and_then(|session| initialize(session, &run.adapter, attach_args)) {
            Ok(phase) => self.others.push(Program {
                phase,
                child: Some(child),
                sent: Sent::default(),
                capabilities: Capabilities::default(),
                left_running: None,
                stepping: None,
            }),
            Err(error) => self.notices.push(error),
        }
    }

    /// Forgets the programs that have ended, and shows one that is paused where
    /// the one shown is not.
    pub(super) fn show_what_paused(&mut self) {
        let is_shown_over = Program::is_over(&self.child, &self.phase);
        self.others.retain(|program| !Program::is_over(&program.child, &program.phase));
        // A step ends in this program, at most a moment later.
        let is_stepping = self.stepping.is_some_and(|step| step.since.elapsed() < STEP_TIME_LIMIT);
        let shown = match is_shown_over {
            true => None,
            false if is_stepping => return,
            false => Some(Program::interest(&self.phase)),
        };
        // The first of those that interest most, so that they take turns in order.
        let interests = self.others.iter().enumerate().map(|(index, program)| (Program::interest(&program.phase), std::cmp::Reverse(index)));
        let Some((interest, std::cmp::Reverse(index))) = interests.max() else { return };
        // While the first program starts there is nothing else to see.
        let is_shown_worth = shown.is_some_and(|shown| shown >= interest);
        if !is_shown_worth {
            self.swap_with(index);
            if is_shown_over {
                self.others.remove(index);
            }
        }
    }

    /// The program shown, where it is one that another started: its name.
    pub fn child_program(&self) -> Option<&str> {
        self.child.as_ref().map(|child| child.name.as_str())
    }

    /// How many other programs wait at a pause of their own.
    pub fn others_paused(&self) -> usize {
        self.others.iter().filter(|program| Program::interest(&program.phase) == 2).count()
    }
}
