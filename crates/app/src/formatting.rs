//! Format Document, Format Selection and Format on Save. A file is formatted by the program its
//! project asks for (`fg_extension::Extension::formatter`), else by the
//! language server that serves it. Either works on the text it was given, off
//! the UI thread; the answer is taken only while the file still says the same.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use fg_core::{Document, EditorState, FormatRequest, Language, SaveOptions};
use fg_extension::CommandSpec;
use fg_i18n::{msg, t};
use syntax::IncrementalParser;

use crate::lsp_client::ResponseError;
use crate::lsp_state::LspState;
use crate::panels::tabs;
use crate::piped_program;
use crate::style::indent::IndentSettings;

mod selected_lines;

/// How long a formatter may take before it is stopped. The first run of one in
/// a large project reads its whole configuration.
const TIME_LIMIT: Duration = Duration::from_secs(30);

enum Answer {
    Program(Receiver<Result<String, String>>),
    Server(Receiver<Result<serde_json::Value, ResponseError>>),
}

impl Answer {
    /// `asked`, formatted. `None` while there is no answer yet.
    fn poll(&self, asked: &str) -> Option<Result<String, String>> {
        match self {
            Self::Program(rx) => match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Ok(asked.to_string())),
            },
            Self::Server(rx) => match rx.try_recv() {
                Ok(reply) => Some(edited(asked, reply)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Ok(asked.to_string())),
            },
        }
    }

    /// The same, on a thread of its own: waits for the answer.
    fn wait(self, asked: &str) -> Result<String, String> {
        match self {
            Self::Program(rx) => rx.recv().unwrap_or_else(|_| Ok(asked.to_string())),
            Self::Server(rx) => rx.recv().map_or_else(|_| Ok(asked.to_string()), |reply| edited(asked, reply)),
        }
    }
}

/// `asked` with the edits a server replied with.
fn edited(asked: &str, reply: Result<serde_json::Value, ResponseError>) -> Result<String, String> {
    // `null` where there is nothing to change.
    let edits: Option<Vec<lsp_types::TextEdit>> = serde_json::from_value(reply.map_err(|error| error.message)?).unwrap_or_default();
    crate::workspace_edit::apply_text_edits(asked, &edits.unwrap_or_default())
}

struct Running {
    path: PathBuf,
    request: FormatRequest,
    /// The text that was handed over.
    asked: String,
    answer: Answer,
}

#[derive(Default)]
pub struct Formatting {
    running: Vec<Running>,
}

impl Formatting {
    pub fn wants_repaint(&self) -> bool {
        !self.running.is_empty()
    }

    /// Starts formatting every open file that is to be
    /// (`Document::format_request`).
    pub fn start_requested(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        lsp: &mut LspState,
        indent: IndentSettings,
        last_error: &mut Option<String>,
    ) {
        for index in 0..state.open_tabs.len() {
            let Some(request) = state.open_tabs[index].format_request.take() else { continue };
            let formatter = formatter_of(state, index);
            let doc = &mut state.open_tabs[index];
            if doc.read_only {
                continue;
            }
            let asked = doc.buffer.to_string();
            let formatter = match &request {
                FormatRequest::Fixes(command) => Some(Ok(command.clone())),
                _ => formatter,
            };
            let answer = match formatter {
                Some(Ok(command)) => Ok(Answer::Program(run_in_background(ctx, command, asked.clone(), request.clone()))),
                Some(Err(err)) => Err(msg::failed_to_format(&file_name(&doc.path), &err)),
                None => match lsp.request_formatting(doc, indent.for_document(doc)) {
                    Some(rx) => Ok(Answer::Server(rx)),
                    // A file nothing formats is saved like any other.
                    None if request == FormatRequest::Saved => continue,
                    None if lsp.completion_server(doc).is_on_its_way() => Err(msg::formatter_not_ready(&file_name(&doc.path))),
                    None => Err(msg::no_formatter(&file_name(&doc.path))),
                },
            };
            match answer {
                Ok(answer) => {
                    let answer = match &request {
                        FormatRequest::Selection(parts) => keep_to_lines(ctx, answer, asked.clone(), parts.clone(), doc.language),
                        FormatRequest::Asked | FormatRequest::Saved | FormatRequest::Fixes(_) => answer,
                    };
                    self.running.retain(|running| running.path != doc.path);
                    self.running.push(Running { path: doc.path.clone(), request, asked, answer });
                }
                Err(err) => crate::errors::report(last_error, err),
            }
        }
    }

    /// Takes in what was formatted since the last frame: an undo step in the
    /// file's tab, saved again where saving it asked for this. Returns the
    /// files it saved.
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        parsers: &mut [Option<IncrementalParser>],
        last_error: &mut Option<String>,
        save_options: &SaveOptions,
    ) -> Vec<PathBuf> {
        let mut saved = Vec::new();
        self.running.retain(|running| {
            let Some(result) = running.answer.poll(&running.asked) else { return true };
            // Closed in the meantime.
            let Some(index) = state.find_tab(&running.path) else { return false };
            let doc = &mut state.open_tabs[index];
            if *doc.buffer.rope() != running.asked.as_str() {
                // Typed in while it was being formatted: what the user asked
                // for is asked again, a save leaves it to the next one. What
                // was selected went with the typing.
                if running.request == FormatRequest::Asked {
                    doc.format_request = Some(FormatRequest::Asked);
                }
                return false;
            }
            let result = result.and_then(|text| {
                crate::workspace_edit::rewrite_file(ctx, &running.path, state, parsers, |_| Ok(text))
            });
            match result {
                Ok(false) => {}
                Ok(true) => {
                    let doc = &mut state.open_tabs[index];
                    doc.detected_indent = fg_core::detect_indent(&doc.buffer.to_string());
                    if running.request == FormatRequest::Saved {
                        tabs::save_document(ctx, doc, &mut parsers[index], last_error, save_options);
                        saved.push(running.path.clone());
                    }
                }
                // Saving code that is not finished yet is no news.
                Err(_) if running.request == FormatRequest::Saved && !state.open_tabs[index].diagnostics.is_empty() => {}
                Err(err) => {
                    // Prettier says which file it is about, in full.
                    let err = err.replace(&format!("{}: ", running.path.display()), "");
                    crate::errors::report(last_error, msg::failed_to_format(&file_name(&running.path), &err));
                }
            }
            false
        });
        saved
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// The program the project of tab `index` formats it with.
fn formatter_of(state: &EditorState, index: usize) -> Option<Result<CommandSpec, String>> {
    let Document { path, language, .. } = &state.open_tabs[index];
    state.languages.formatter((*language)?.id(), project_of(state, path)?, path)
}

/// The folder of the project the file at `path` goes by: the open one, or its
/// own folder where it is outside of that.
pub fn project_of<'a>(state: &'a EditorState, path: &'a Path) -> Option<&'a Path> {
    let project = state.project.as_ref().map(|project| project.root.as_path());
    project.filter(|root| path.starts_with(root)).or_else(|| path.parent())
}

fn run_in_background(ctx: &egui::Context, command: CommandSpec, text: String, request: FormatRequest) -> Receiver<Result<String, String>> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(run(&command, text, request, TIME_LIMIT));
        ctx.request_repaint();
    });
    rx
}

/// Of what `answer` makes of `asked`, only what becomes of the lines of its
/// `parts` (`FormatRequest::Selection`).
fn keep_to_lines(ctx: &egui::Context, answer: Answer, asked: String, parts: Vec<(usize, usize)>, language: Option<Language>) -> Answer {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = answer.wait(&asked).and_then(|formatted| {
            // From the bottom up: the lines above a part stay where they are.
            let format_part = |text: String, (first, last): &(usize, usize)| selected_lines::format_lines(&text, &formatted, *first..=*last, language);
            parts.iter().rev().try_fold(asked, format_part).ok_or_else(|| t().editor.only_the_whole_file_formats.to_string())
        });
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    Answer::Program(rx)
}

/// What `command` writes when it is given `text`. `Err` is the first line it
/// says about what is wrong.
fn run(command: &CommandSpec, text: String, request: FormatRequest, time_limit: Duration) -> Result<String, String> {
    let program = file_name(&command.program);
    let output = piped_program::run(command, text.clone(), time_limit, &AtomicBool::new(false))?;
    let status = output.status;
    if !status.success() && !status.code().is_some_and(|code| command.fine_exit_codes.contains(&code)) {
        // Biome gives the text back where the project has it leave the file
        // alone. A save goes on without a word then.
        if request == FormatRequest::Saved && !text.is_empty() && output.stdout == text.as_bytes() {
            return Ok(text);
        }
        return Err(first_problem(&output.stderr_text()).unwrap_or_else(|| format!("{program}: {status}")));
    }
    let stderr = output.stderr_text().into_owned();
    let formatted = String::from_utf8(output.stdout).map_err(|err| format!("{program}: {err}"))?;
    if !text.trim().is_empty() && formatted.trim().is_empty() {
        return Err(first_problem(&stderr).unwrap_or_else(|| format!("{program}: {status}")));
    }
    Ok(fg_core::with_lf(formatted))
}

/// The first line of `errors` that says what is wrong, without the marks each
/// formatter puts in front of it. Biome's comes below a ruled line.
fn first_problem(errors: &str) -> Option<String> {
    let mut lines = errors.lines().map(str::trim).filter(|line| !line.is_empty() && !line.ends_with('━'));
    let marks = ["[error] ", "error: ", "× "];
    lines.next().map(|line| marks.iter().fold(line, |line, mark| line.trim_start_matches(mark)).to_string())
}

#[cfg(test)]
#[path = "formatting_test.rs"]
mod formatting_test;
