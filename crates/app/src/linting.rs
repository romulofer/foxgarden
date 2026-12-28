//! Marks what the project's own linters (`fg_extension::Extension::linters`: its
//! ESLint, its Biome, its Ruff) find in the files on screen, and keeps what they offer to
//! mend them, for Alt+Enter. A file is checked when it is opened and again each
//! time it is saved, reloaded or mended; between two checks the marks follow
//! the text. Off until asked for (`ViewSettings::show_linter_problems`), as it
//! runs programs of the project.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use fg_core::{Diagnostic, Document, EditorState, OfferedFix, Severity};
use fg_extension::{LintFinding, LinterHandle, ProblemSeverity, Registry};
use fg_i18n::msg;
use ropey::Rope;
use syntax::InputEdit;

use crate::formatting::project_of;
use crate::piped_program;

/// The `Document::analyzer_diagnostics` key of the marks.
const MARKS: &str = "linter";

/// How long a linter may take before it is stopped: one that reads types reads
/// the whole project first.
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// What a linter found, by its name.
type Answer = (String, Result<Vec<LintFinding>, String>);

struct Running {
    path: PathBuf,
    /// The text that was handed over.
    asked: String,
    /// Of all of the file's linters at once.
    answers: Receiver<Vec<Answer>>,
    is_unwanted: Arc<AtomicBool>,
}

/// Its linters end with it, those of a file that was closed among them.
impl Drop for Running {
    fn drop(&mut self) {
        self.is_unwanted.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct Linting {
    /// What each file had on disk when it was last checked. Every save and
    /// reload gives its document another one.
    checked: HashMap<PathBuf, Rope>,
    /// One for each file at most, and so no more than there are panes.
    running: Vec<Running>,
    /// What went wrong so far. A configuration that is broken is so for every
    /// file, and told of once.
    told: HashSet<String>,
}

impl Linting {
    /// Called once a frame: takes in what was found and has the files on screen
    /// checked that were not yet.
    pub fn update(&mut self, ctx: &egui::Context, state: &mut EditorState, enabled: bool, last_error: &mut Option<String>) {
        if !enabled {
            if !self.checked.is_empty() {
                *self = Self::default();
                state.open_tabs.iter_mut().for_each(clear);
            }
            return;
        }
        self.poll(state, last_error);
        let is_open = |path: &Path| state.open_tabs.iter().any(|doc| doc.path == *path);
        self.checked.retain(|path, _| is_open(path));
        self.running.retain(|running| is_open(&running.path));
        for index in state.shown_tabs() {
            self.check(ctx, state, index);
        }
    }

    /// Has every file checked again, and what is wrong told again, once a
    /// linter's configuration is among the `changed` files.
    pub fn files_changed<'a>(&mut self, registry: &Registry, mut changed: impl Iterator<Item = &'a PathBuf>) {
        if !self.checked.is_empty() && changed.any(|path| registry.is_linter_config(path)) {
            self.checked.clear();
            self.told.clear();
            // They read what the configuration was.
            self.running.clear();
        }
    }

    /// Has the file at `path` checked again, saved or not.
    pub fn check_again(&mut self, path: &Path) {
        self.checked.remove(path);
    }

    fn check(&mut self, ctx: &egui::Context, state: &mut EditorState, index: usize) {
        let Some(doc) = state.open_tabs.get(index) else { return };
        let is_checked = self.checked.get(&doc.path).is_some_and(|checked| checked.is_instance(&doc.saved_buffer));
        if is_checked || doc.read_only || self.running.iter().any(|running| running.path == doc.path) {
            return;
        }
        self.checked.insert(doc.path.clone(), doc.saved_buffer.clone());
        let linters = doc
            .language
            .and_then(|language| Some(state.languages.linters(language.id(), project_of(state, &doc.path)?, &doc.path)))
            .unwrap_or_default();
        let doc = &mut state.open_tabs[index];
        if linters.is_empty() {
            clear(doc);
            return;
        }
        doc.is_linted = true;
        let fixer = |linter: &LinterHandle| Some((linter.linter.name.clone(), linter.linter.fix_all.clone()?));
        doc.lint_fixers = linters.iter().filter_map(fixer).collect();
        // Its positions would be those of another text. The marks there are
        // stay until the file is saved, which has it checked.
        if doc.is_dirty() && linters.iter().any(|linter| linter.linter.reads_saved_file) {
            return;
        }
        let asked = doc.buffer.to_string();
        let is_unwanted = Arc::new(AtomicBool::new(false));
        let answers = run_in_background(ctx, linters, asked.clone(), is_unwanted.clone());
        self.running.push(Running { path: doc.path.clone(), asked, answers, is_unwanted });
    }

    fn poll(&mut self, state: &mut EditorState, last_error: &mut Option<String>) {
        self.running.retain(|running| {
            let answers = match running.answers.try_recv() {
                Ok(answers) => answers,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Vec::new(),
            };
            // Closed in the meantime.
            let Some(index) = state.find_tab(&running.path) else { return false };
            let mut all = Vec::new();
            for (name, found) in answers {
                match found {
                    Ok(found) => all.extend(found),
                    Err(err) => {
                        let err = msg::linter_failed(&name, &err);
                        if self.told.insert(err.clone()) {
                            crate::errors::report(last_error, err);
                        }
                    }
                }
            }
            mark(&mut state.open_tabs[index], all, &running.asked);
            false
        });
    }
}

fn run_in_background(ctx: &egui::Context, linters: Vec<LinterHandle>, text: String, is_unwanted: Arc<AtomicBool>) -> Receiver<Vec<Answer>> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let (text, is_unwanted) = (text.as_str(), &*is_unwanted);
        let answers = std::thread::scope(|scope| {
            let running: Vec<_> = linters.iter().map(|linter| scope.spawn(move || run(linter, text, is_unwanted))).collect();
            let answers = linters.iter().zip(running);
            answers.filter_map(|(linter, run)| Some((linter.linter.name.clone(), run.join().ok()?))).collect()
        });
        let _ = tx.send(answers);
        ctx.request_repaint();
    });
    rx
}

fn run(linter: &LinterHandle, text: &str, is_unwanted: &AtomicBool) -> Result<Vec<LintFinding>, String> {
    let output = piped_program::run(&linter.linter.command, text.to_string(), TIME_LIMIT, is_unwanted)?;
    // It ends with an error where it finds something, so what it wrote is all
    // that tells.
    linter.findings(text, &output.stdout_text(), &output.stderr_text())
}

fn clear(doc: &mut Document) {
    doc.is_linted = false;
    doc.lint_fixers.clear();
    clear_marks(doc);
}

fn clear_marks(doc: &mut Document) {
    doc.analyzer_diagnostics.remove(MARKS);
    doc.lint_fixes.clear();
}

/// Puts what was `found` in the text `asked` on `doc`, which may have been
/// edited since.
fn mark(doc: &mut Document, found: Vec<LintFinding>, asked: &str) {
    clear_marks(doc);
    let is_told_already = !doc.diagnostics.is_empty();
    let mut marks = Vec::new();
    for finding in found {
        if finding.is_syntax && is_told_already {
            continue;
        }
        let range = painted_range(asked, &finding.range);
        let rule = finding.rule.as_deref();
        doc.lint_fixes.extend(finding.fixes.into_iter().map(|fix| OfferedFix {
            at: range.clone(),
            title: fix.title.unwrap_or_else(|| msg::fix_lint_problem(rule.unwrap_or(&finding.message))),
            edits: fix.edits,
            is_automatic: fix.is_automatic,
        }));
        marks.push(Diagnostic {
            range,
            severity: match finding.severity {
                ProblemSeverity::Error => Severity::Error,
                ProblemSeverity::Warning => Severity::Warning,
            },
            message: rule.map_or_else(|| finding.message.clone(), |rule| format!("{} ({rule})", finding.message)),
            server: None,
        });
    }
    if marks.is_empty() {
        return;
    }
    doc.analyzer_diagnostics.insert(MARKS.to_string(), marks);
    if *doc.buffer.rope() != asked {
        let now = doc.buffer.to_string();
        move_marks(doc, &syntax::diff_edit(asked, &now));
    }
}

/// What of `text` to underline for a problem at `range`: no more than its first
/// line, as some are about a whole function, and at least one character.
fn painted_range(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(range.start);
    let end = text.ceil_char_boundary(range.end.clamp(start, text.len()));
    let line_end = text[start..end].find('\n').map_or(end, |at| start + at);
    if line_end > start {
        return start..line_end;
    }
    match text[start..].chars().next().filter(|c| !matches!(c, '\r' | '\n')) {
        Some(next) => start..start + next.len_utf8(),
        // At the end of its line: what is before it.
        None => text[..start].char_indices().next_back().filter(|(_, c)| *c != '\n').map_or(start, |(at, _)| at)..start,
    }
}

/// Keeps the marks of `doc` and the fixes on their code through `edit`. Those it
/// changed something of go.
pub fn move_marks(doc: &mut Document, edit: &InputEdit) {
    if let Some(marks) = doc.analyzer_diagnostics.get_mut(MARKS) {
        marks.retain_mut(|mark| follow(&mut mark.range, edit));
    }
    move_fixes(&mut doc.lint_fixes, edit);
}

/// Keeps `fixes` on their code through `edit`. One whose text it changes goes.
pub fn move_fixes(fixes: &mut Vec<OfferedFix>, edit: &InputEdit) {
    fixes.retain_mut(|fix| {
        follow(&mut fix.at, edit)
            && fix.edits.iter_mut().all(|change| {
                let mut range = change.start..change.end;
                let stays = follow(&mut range, edit);
                (change.start, change.end) = (range.start, range.end);
                stays
            })
    });
}

/// Whether `edit` leaves the text at `range` as it was, which is then where it
/// is after it.
fn follow(range: &mut Range<usize>, edit: &InputEdit) -> bool {
    if range.start >= edit.old_end_byte {
        let moved = |byte: usize| byte - edit.old_end_byte + edit.new_end_byte;
        *range = moved(range.start)..moved(range.end);
        return true;
    }
    range.end < edit.start_byte
}

/// The fixes for the problems that start on `line`, those of an import first.
pub fn fixes_on_line(doc: &Document, line: usize) -> impl Iterator<Item = &OfferedFix> {
    let start = doc.buffer.line_to_byte(line.min(doc.buffer.len_lines()));
    let end = doc.buffer.line_to_byte((line + 1).min(doc.buffer.len_lines()));
    let is_last = line + 1 >= doc.buffer.len_lines();
    doc.import_fixes.iter().chain(&doc.lint_fixes).filter(move |fix| fix.at.start >= start && (is_last || fix.at.start < end))
}

/// What the linter would do by itself to the whole of `doc`, as one change.
/// `None` where that is no more than one fix. Those that overlap one before
/// them wait for the next time, as they do when the linter applies them.
pub fn all_fixes(doc: &Document) -> Option<Vec<fg_extension::SaveEdit>> {
    let mut automatic: Vec<&OfferedFix> = doc.lint_fixes.iter().filter(|fix| fix.is_automatic && !fix.edits.is_empty()).collect();
    if automatic.len() < 2 {
        return None;
    }
    let span = |fix: &OfferedFix| {
        let start = fix.edits.iter().map(|edit| edit.start).min().unwrap_or_default();
        start..fix.edits.iter().map(|edit| edit.end).max().unwrap_or_default()
    };
    automatic.sort_by_key(|fix| span(fix).start);
    let mut changed_to = None;
    let mut edits = Vec::new();
    for fix in automatic {
        let span = span(fix);
        if changed_to.is_none_or(|end| span.start > end) {
            changed_to = Some(span.end);
            edits.extend(fix.edits.iter().cloned());
        }
    }
    Some(edits)
}

#[cfg(test)]
#[path = "linting_test.rs"]
mod linting_test;
