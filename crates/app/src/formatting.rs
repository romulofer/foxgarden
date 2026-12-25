//! Format Document and Format on Save. A file is formatted by the program its
//! project asks for (`fg_extension::Extension::formatter`), else by the
//! language server that serves it. Either works on the text it was given, off
//! the UI thread; the answer is taken only while the file still says the same.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use fg_core::{Document, EditorState, FormatRequest, SaveOptions};
use fg_extension::CommandSpec;
use fg_i18n::msg;
use syntax::IncrementalParser;

use crate::lsp_client::ResponseError;
use crate::lsp_state::LspState;
use crate::panels::tabs;
use crate::piped_program;
use crate::style::indent::IndentSettings;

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
                Ok(Ok(reply)) => {
                    // `null` where there is nothing to change.
                    let edits: Option<Vec<lsp_types::TextEdit>> = serde_json::from_value(reply).unwrap_or_default();
                    Some(crate::workspace_edit::apply_text_edits(asked, &edits.unwrap_or_default()))
                }
                Ok(Err(error)) => Some(Err(error.message)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Ok(asked.to_string())),
            },
        }
    }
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
            let answer = match formatter {
                Some(Ok(command)) => Ok(Answer::Program(run_in_background(ctx, command, asked.clone()))),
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
                // for is asked again, a save leaves it to the next one.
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

fn run_in_background(ctx: &egui::Context, command: CommandSpec, text: String) -> Receiver<Result<String, String>> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(run(&command, text, TIME_LIMIT));
        ctx.request_repaint();
    });
    rx
}

/// What `command` writes when it is given `text`. `Err` is the first line it
/// says about what is wrong.
fn run(command: &CommandSpec, text: String, time_limit: Duration) -> Result<String, String> {
    let program = file_name(&command.program);
    let has_text = !text.trim().is_empty();
    let output = piped_program::run(command, text, time_limit)?;
    let status = output.status;
    if !status.success() {
        let errors = output.stderr_text();
        let said = errors.lines().map(|line| line.trim().trim_start_matches("[error] ").trim_start_matches("error: "));
        return Err(said.into_iter().find(|line| !line.is_empty()).map_or_else(|| format!("{program}: {status}"), str::to_string));
    }
    let formatted = String::from_utf8(output.stdout).map_err(|err| format!("{program}: {err}"))?;
    if has_text && formatted.trim().is_empty() {
        return Err(format!("{program}: {status}"));
    }
    Ok(formatted)
}

#[cfg(test)]
#[path = "formatting_test.rs"]
mod formatting_test;
