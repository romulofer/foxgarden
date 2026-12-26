//! A paused program's frame: its variables and what is asked about them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

use fg_core::Language;
use fg_extension::{DebugVariablePath, DebugVariableStart};
use serde_json::json;

use super::Thrown;
use super::attaching::CLOSED;
use super::evaluation::{Completing, Completions, Evaluated, EvaluatedFor, Evaluation, last_line, names_in};
use super::replies::{parse_completions, parse_evaluated};
use super::statics::Statics;
use super::variables::{Children, VarFetch};
use crate::dap_client::DapSession;

/// Where the debuggee stopped. The top frame need not have a source file (a
/// step into a library, or a server still importing the project): it is paused
/// all the same, and only Continue or a step gets it going again. `stack` is
/// empty only when the adapter could not say where. `variables` (Track 23
/// Phase 3) starts empty and fills in once its own background requests
/// resolve — `paused_location`/`is_paused` don't wait on it.
pub(super) struct PausedFrame {
    pub(super) thread_id: i64,
    pub(super) stack: Vec<StackFrameSummary>,
    /// The frame of `stack` the pause is shown in: the top one, or for an
    /// exception the first in the project's own code.
    shown_in: usize,
    pub(super) thrown: Option<Thrown>,
    /// The frame of `stack` whose variables are shown, `shown_in` at first.
    pub(super) selected: usize,
    pub(super) variables: Vec<VariableGroup>,
    /// What the variables the user expanded hold, by `VariableEntry::reference`.
    pub(super) children: HashMap<i64, Children>,
    /// Distinguishes "the `scopes`/`variables` chain hasn't started yet"
    /// from "it finished and genuinely found zero groups" — both leave
    /// `variables` empty, but only the first should trigger a fetch.
    pub(super) variables_fetched: bool,
    /// What each watched expression came to in the selected frame.
    pub(super) watched: HashMap<String, Evaluated>,
    /// The watches whose value in `watched` may no longer be right.
    pub(super) outdated: HashSet<String>,
    /// The expression the user last asked for, and what it came to.
    pub(super) asked: Option<(String, Option<Evaluated>)>,
    pub(super) evaluating: Option<Evaluation>,
    /// What no scope lists, by the expression that gives it (`load`); `None`
    /// until its turn has come and it is there.
    pub(super) looked_up: HashMap<String, Option<Evaluated>>,
    /// The `static` fields of the class the selected frame's code is in.
    pub(super) statics: Statics,
    /// The expression being typed, up to the caret and after it, whose
    /// completions are still to be asked for.
    pub(super) to_complete: Option<(String, String)>,
    completing: Option<Completing>,
    pub(super) completions: Option<Completions>,
    /// Whether `take_new_pause` has handed this pause out.
    pub(super) shown: bool,
}

impl PausedFrame {
    pub(super) fn new(thread_id: i64, stack: Vec<StackFrameSummary>, thrown: Option<Thrown>, root: &Path) -> Self {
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
            statics: Statics::default(),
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
    pub(super) fn is_asking(&self, var_fetch: &VarFetch) -> bool {
        self.evaluating.is_some()
            || self.statics.is_asking()
            || self.thrown.as_ref().is_some_and(|thrown| thrown.rx.is_some())
            || self.completing.is_some()
            || !matches!(var_fetch, VarFetch::Idle)
            || self.children.values().any(|children| children.rx.is_some())
    }

    /// Asks the adapter for the next thing there is to show, once it is done
    /// with the last one; `watch`, if any, after everything else.
    pub(super) fn ask_next(&mut self, session: &mut DapSession, var_fetch: &mut VarFetch, watch: Option<&str>) {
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
    pub(super) fn find_variable(&self, path: &DebugVariablePath, language: Language, wanted: &mut Wanted, runs_code: bool) -> Option<Found> {
        let (first, fields) = path.steps.split_first()?;
        let listed = self.variables.iter().flat_map(|group| &group.variables);
        if named(listed.clone(), &first.unless_beside).is_some() {
            return None;
        }
        let mut variable = match path.start {
            DebugVariableStart::Listed => named(listed, &first.names)?,
            DebugVariableStart::Evaluated => {
                let expression = first.names.first()?;
                match self.looked_up.get(expression) {
                    Some(Some(value)) => value.as_ref().ok()?,
                    is_wanted => {
                        wanted.expression = is_wanted.is_none().then(|| expression.clone());
                        return Some(Found::Loading(None));
                    }
                }
            }
            // Which class that is, and of which object, the variables tell.
            DebugVariableStart::Static if !self.variables_fetched => return Some(Found::Loading(None)),
            DebugVariableStart::Static => match &self.statics {
                Statics::Known(fields) => named(fields, &first.names)?,
                _ => {
                    wanted.statics = true;
                    return Some(Found::Loading(None));
                }
            },
        };
        let mut written = &first.written;
        let mut fields = fields.iter();
        loop {
            let shown = |variable: &VariableEntry| VariableEntry { name: written.clone(), ..variable.clone() };
            let held = syntax::debug_held_field(&variable.kind, language).filter(|_| variable.reference != 0);
            let runs_code = runs_code || held.as_ref().is_some_and(|held| held.is_plain);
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
            if let Some(held) = held {
                match self.children_of(variable, wanted) {
                    Some(children) => variable = children.iter().find(|child| child.name == held.name)?,
                    None => return Some(Found::Loading(None)),
                }
                continue;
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
            let Some(children) = self.children_of(variable, wanted) else {
                return Some(Found::Loading(Some(shown(variable))));
            };
            if named(children, &field.unless_beside).is_some() {
                return None;
            }
            variable = named(children, &field.names)?;
            written = &field.written;
        }
    }

    /// What `variable` holds; `None` until that is there, asked for in `wanted`.
    fn children_of(&self, variable: &VariableEntry, wanted: &mut Wanted) -> Option<&[VariableEntry]> {
        let children = self.children.get(&variable.reference);
        if children.is_none() {
            wanted.variables.push(variable.clone());
        }
        children.filter(|children| !children.is_loading()).map(|children| children.entries.as_slice())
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
    pub(super) fn poll_evaluation(&mut self) {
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
    pub(super) fn poll_completions(&mut self) {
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

    pub(super) fn location(&self) -> Option<&SourceLocation> {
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
    pub(super) line: Option<usize>,
}

/// One DAP `scopes` entry (e.g. "Locals", "Arguments") together with the
/// real `variables` response fetched for it (`PLAN.md` Track 23 Phase 3).
pub struct VariableGroup {
    pub name: String,
    /// What to ask for its variables with.
    pub reference: i64,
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
    /// The `static` fields of the class the frame's code is in.
    pub statics: bool,
}

/// The first of `variables` called one of `names`, in the order of these.
pub(super) fn named<'a>(variables: impl IntoIterator<Item = &'a VariableEntry> + Clone, names: &[String]) -> Option<&'a VariableEntry> {
    names.iter().find_map(|name| variables.clone().into_iter().find(|variable| variable.name == *name))
}
