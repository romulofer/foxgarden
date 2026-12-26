//! The `static` fields of the class a paused frame's code is in. The adapter
//! lists them only if told to, by way of its language server, and then with
//! every object there is, constants of the JDK's collections included. So it is
//! told for one question, and told back.

use std::sync::mpsc::{Receiver, TryRecvError};

use fg_extension::Registry;
use serde_json::json;

use super::paused_frame::{PausedFrame, VariableEntry};
use super::replies::parse_variables;
use super::{DebugState, Phase};
use crate::dap_client::DapResult;
use crate::lsp_client::ResponseError;
use crate::lsp_state::LspState;

type Told = Receiver<Result<serde_json::Value, ResponseError>>;

#[derive(Default)]
pub(super) enum Statics {
    #[default]
    Unknown,
    /// Still to be asked for: the adapter is busy (`PausedFrame::ask_next`).
    Wanted,
    TellingToList {
        rx: Told,
    },
    Asked {
        rx: Receiver<DapResult>,
    },
    TellingNotTo {
        rx: Told,
        fields: Vec<VariableEntry>,
    },
    Known(Vec<VariableEntry>),
}

impl Statics {
    /// Whether the adapter lists them now, or is about to.
    fn are_listed(&self) -> bool {
        matches!(self, Statics::TellingToList { .. } | Statics::Asked { .. })
    }

    pub(super) fn is_asking(&self) -> bool {
        self.are_listed() || matches!(self, Statics::TellingNotTo { .. })
    }
}

fn is_there<T>(rx: &Receiver<T>) -> bool {
    !matches!(rx.try_recv(), Err(TryRecvError::Empty))
}

impl PausedFrame {
    /// What to ask for them with: the object the code is of, else what lists the
    /// variables of a function without one.
    fn statics_reference(&self) -> Option<i64> {
        let mut variables = self.variables.iter().flat_map(|group| &group.variables);
        match variables.find(|variable| variable.name == "this") {
            // What that one gives is its `toString()`.
            Some(this) => (!this.lazy).then_some(this.reference),
            None => self.variables.first().map(|group| group.reference),
        }
        .filter(|reference| *reference != 0)
    }
}

impl DebugState {
    /// Gets the `static` fields that `find_variable` came to need. Called once a
    /// frame, after `pause_on`.
    pub fn list_statics(&mut self, lsp: &mut LspState, registry: &Registry) {
        let Some(run) = &self.run else { return };
        let mut tell = |shown| {
            let command = registry.debug_static_settings(&run.adapter.adapter_id, &self.exceptions, shown)?;
            lsp.request_command(&run.adapter.language_id, &command)
        };
        let mut are_listed = false;
        if let Phase::Attached { session, paused: Some(frame), var_fetch, .. } = &mut self.phase {
            let is_free = !frame.is_asking(var_fetch);
            frame.statics = match std::mem::take(&mut frame.statics) {
                Statics::Wanted if is_free => match frame.statics_reference().and_then(|_| tell(true)) {
                    Some(rx) => {
                        self.lists_statics = true;
                        Statics::TellingToList { rx }
                    }
                    None => Statics::Known(Vec::new()),
                },
                Statics::TellingToList { rx } if is_there(&rx) => {
                    let arguments = json!({ "variablesReference": frame.statics_reference() });
                    match session.send_request("variables", arguments) {
                        Ok(rx) => Statics::Asked { rx },
                        Err(_) => Statics::Known(Vec::new()),
                    }
                }
                Statics::Asked { rx } => match rx.try_recv() {
                    Err(TryRecvError::Empty) => Statics::Asked { rx },
                    answer => {
                        let fields = answer.ok().and_then(Result::ok).map(|body| parse_variables(&body)).unwrap_or_default();
                        self.lists_statics = false;
                        match tell(false) {
                            Some(rx) => Statics::TellingNotTo { rx, fields },
                            None => Statics::Known(fields),
                        }
                    }
                },
                Statics::TellingNotTo { rx, fields } if is_there(&rx) => Statics::Known(fields),
                statics => statics,
            };
            are_listed = frame.statics.are_listed();
        }
        // The program went on, or another frame was selected, before the answer.
        if self.lists_statics && !are_listed {
            self.lists_statics = false;
            tell(false);
        }
    }
}
