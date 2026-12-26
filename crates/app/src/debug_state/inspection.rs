//! What the panels ask of the paused program.

use std::path::Path;

use fg_core::Language;
use fg_extension::DebugVariablePath;

use super::evaluation::{Completions, Evaluated, EvaluatedFor, SlowWatch};
use super::paused_frame::{
    Found, PausedFrame, SourceLocation, StackFrameSummary, VariableEntry, VariableGroup, Wanted,
};
use super::statics::Statics;
use super::variables::{Children, VarFetch};
use super::{DebugState, Phase};

impl DebugState {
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
        frame.statics = Statics::default();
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
        if wanted.statics
            && let Phase::Attached { paused: Some(frame), .. } = &mut self.phase
            && matches!(frame.statics, Statics::Unknown)
        {
            // `list_statics` goes on from here.
            frame.statics = Statics::Wanted;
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
}
