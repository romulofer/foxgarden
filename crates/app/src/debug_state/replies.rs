//! Reads the bodies of a debug adapter's replies and events.

use std::path::{Path, PathBuf};

use fg_extension::Registry;
use serde_json::Value;

use super::evaluation::CompletionTarget;
use super::paused_frame::{SourceLocation, StackFrameSummary, VariableEntry};
use crate::debug_stand_ins::StandIns;

/// A `"stopped"` event's own `threadId` — pure/no-I/O, mirrors `dap_client::
/// classify`'s own testable-without-a-socket shape.
pub(super) fn parse_stopped_thread_id(body: &Value) -> Option<i64> {
    body.get("threadId").and_then(Value::as_i64)
}

/// A `stackTrace` response's full frame list, for the call-stack panel
/// (`PLAN.md` Track 23 Phase 3). A frame with no source is kept (`location:
/// None`) rather than dropped, since a native/synthetic frame still belongs in
/// the stack the user sees, it just isn't a jump target. A library class's
/// `path` is the URI of a virtual document of the language server's.
pub(super) fn parse_call_stack(body: &Value, registry: &Registry) -> Vec<StackFrameSummary> {
    let Some(frames) = body.get("stackFrames").and_then(Value::as_array) else {
        return Vec::new();
    };
    frames
        .iter()
        .filter_map(|frame| {
            let id = frame.get("id")?.as_i64()?;
            let name = frame.get("name")?.as_str()?.to_string();
            let line = frame.get("line").and_then(Value::as_u64).unwrap_or(0);
            let source = |key: &str| frame.get("source").and_then(|source| source.get(key)).and_then(Value::as_str);
            let location = source("path").and_then(|path| {
                let (path, virtual_uri) = match virtual_document_path(path, registry) {
                    Some(saved_as) => (saved_as, Some(path.to_string())),
                    None => (PathBuf::from(path), None),
                };
                let line = line.saturating_sub(1) as usize;
                path.is_absolute().then_some(SourceLocation { path, virtual_uri, line })
            });
            Some(StackFrameSummary {
                id,
                name,
                source_name: source("name").or_else(|| source("path")).map(file_name).unwrap_or_default().to_string(),
                location,
                language: None,
                is_inlined: false,
                line: line.checked_sub(1).map(|line| line as usize),
            })
        })
        .collect()
}

/// The last part of `path`: debugpy names no source and js-debug names it by its
/// whole path.
fn file_name(path: &str) -> &str {
    Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path)
}

/// Puts `frame` in the file it is in, if that is one of `stand_ins`.
pub(super) fn find_source(frame: &mut StackFrameSummary, stand_ins: &StandIns) {
    let Some(line) = frame.line else { return };
    let Some(found) = stand_ins.find(&frame.name, frame.location.as_ref().map(|location| location.path.as_path()), line) else {
        return;
    };
    frame.source_name = found.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    frame.language = Some(found.language);
    frame.is_inlined = found.is_inlined;
    frame.location = (!found.is_inlined).then_some(SourceLocation { path: found.path, virtual_uri: None, line });
}

/// The file `uri`'s text is saved in once fetched; `None` when no language
/// server has documents of that scheme.
fn virtual_document_path(uri: &str, registry: &Registry) -> Option<PathBuf> {
    let (scheme, _) = uri.split_once("://")?;
    let documents = registry
        .language_servers()
        .iter()
        .filter_map(|server| server.virtual_documents.as_ref())
        .find(|documents| documents.uri_scheme == scheme)?;
    crate::goto_definition::virtual_cache_path(uri, &documents.file_extension).ok()
}

/// A `scopes` response, reduced to `(name, variablesReference)` pairs —
/// deliberately excludes a scope whose `variablesReference` is `0` (the DAP
/// spec's own "this scope has no variables" marker) and any scope reported
/// `expensive: true` (real java-debug reports a synthetic "Static" or
/// "Static Variables" scope this way, matching the real `vscode-java-debug`
/// extension's own "Locals panel skips expensive scopes" behavior) — a
/// static-fields dump is rarely what "local variables" means to a user
/// stepping through code, and can legitimately be large. One that says where in
/// the source it is (js-debug's "Module", but not its "Global") holds the
/// variables written there, however many the adapter fears there are.
pub(super) fn parse_scopes(body: &Value) -> Vec<(String, i64)> {
    let Some(scopes) = body.get("scopes").and_then(Value::as_array) else {
        return Vec::new();
    };
    scopes
        .iter()
        .filter(|scope| !scope.get("expensive").and_then(Value::as_bool).unwrap_or(false) || scope.get("line").is_some())
        .filter_map(|scope| {
            let name = scope.get("name")?.as_str()?.to_string();
            let variables_reference = scope.get("variablesReference")?.as_i64()?;
            if variables_reference == 0 {
                None
            } else {
                Some((name, variables_reference))
            }
        })
        .collect()
}

/// A `variables` response's own entries — `value`/`type` are already
/// adapter-formatted display strings, used as-is (java-debug's own `value`
/// for an object is already e.g. `"Foo@1 (id=2)"`).
pub(super) fn parse_variables(body: &Value) -> Vec<VariableEntry> {
    let Some(variables) = body.get("variables").and_then(Value::as_array) else {
        return Vec::new();
    };
    variables
        .iter()
        .filter_map(|variable| {
            let name = variable.get("name")?.as_str()?.to_string();
            let value = variable
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let kind = variable
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let reference = variable.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
            let indexed = variable.get("indexedVariables").and_then(Value::as_u64).unwrap_or(0) as usize;
            let lazy = variable.pointer("/presentationHint/lazy").and_then(Value::as_bool).unwrap_or(false);
            Some(VariableEntry { name, value, kind, reference, indexed, lazy })
        })
        .collect()
}

pub(super) fn parse_completions(body: &Value) -> Vec<CompletionTarget> {
    let targets = body.get("targets").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    targets
        .iter()
        .filter_map(|target| {
            let text = |key: &str| target.get(key).and_then(Value::as_str);
            let label = text("label")?;
            Some(CompletionTarget {
                label: label.to_string(),
                text: text("text").unwrap_or(label).to_string(),
                kind: text("type").unwrap_or_default().to_string(),
                sort_text: text("sortText").unwrap_or(label).to_string(),
            })
        })
        .collect()
}

/// What an `exceptionInfo` response says the exception is: its class and message.
pub(super) fn parse_exception(body: &Value) -> Option<String> {
    let text = |key: &str| body.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    // java-debug gives the `toString()`, as a literal: `"a.B: message"`.
    let said = text("description").map(|said| said.strip_prefix('"').and_then(|said| said.strip_suffix('"')).unwrap_or(said));
    // debugpy sets a note apart from the class with a run of spaces.
    let id = text("exceptionId").map(|id| id.split_whitespace().collect::<Vec<_>>().join(" "));
    Some(match (id, said) {
        (Some(id), Some(said)) if said.starts_with(&id) => said.to_string(),
        (Some(id), Some(said)) => format!("{id}: {said}"),
        (Some(id), None) => id,
        (None, Some(said)) => said.to_string(),
        (None, None) => return None,
    })
}

/// An `evaluate` response, as the variable to show for it.
pub(super) fn parse_evaluated(expression: &str, body: &Value) -> VariableEntry {
    let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    VariableEntry {
        name: expression.to_string(),
        value: text("result"),
        kind: text("type"),
        reference: body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
        indexed: body.get("indexedVariables").and_then(Value::as_u64).unwrap_or(0) as usize,
        lazy: false,
    }
}
