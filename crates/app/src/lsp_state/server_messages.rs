//! Reads what the servers send on their own: status, messages, diagnostics.

use std::path::{Path, PathBuf};

use fg_core::{Diagnostic, Document, Severity};
use lsp_types::Uri;
use lsp_types::notification::{Notification as _, PublishDiagnostics};
use lsp_types::request::{Request as _, WorkspaceDiagnosticRefresh};

use super::file_uri::{file_uri, is_same_file, uri_to_path};
use super::positions::utf16_range_to_bytes;
use super::{SessionConfig, Slot};
use crate::lsp_state::project_problems::FileProblem;

/// jdt.ls' own custom `language/status` notification's params — `type` is
/// one of `Starting`/`Started`/`Error`/`ServiceReady`/`ProjectStatus` in
/// practice, none of them part of `lsp_types` since this is jdt.ls-specific,
/// not standard LSP. `kotlin-language-server` never sends this at all, so a
/// Kotlin session's `status_message` simply stays `None` throughout.
#[derive(serde::Deserialize)]
struct LanguageStatusParams {
    #[serde(rename = "type")]
    kind: String,
    message: String,
}

/// The line a `window/showMessage` (or `showMessageRequest`) earns in the
/// error toast: only errors and warnings, since info and log messages
/// arrive throughout normal work and would bury the ones that matter.
pub(super) fn server_message_report(display_name: &str, params: serde_json::Value) -> Option<String> {
    // `ShowMessageRequestParams` adds only `actions`, which serde ignores here.
    let shown = serde_json::from_value::<lsp_types::ShowMessageParams>(params).ok()?;
    let message = shown.message.trim();
    let is_reported = matches!(shown.typ, lsp_types::MessageType::ERROR | lsp_types::MessageType::WARNING);
    (is_reported && !message.is_empty()).then(|| format!("{display_name}: {message}"))
}

/// Whether an extension knows `diagnostic` to be a false positive in this
/// project, as when a server does not understand its source-set layout. Only
/// a diagnostic carrying a code is asked about.
fn is_spurious(project_root: Option<&Path>, file: &Path, diagnostic: &lsp_types::Diagnostic) -> bool {
    let (Some(root), Some(code)) = (project_root, &diagnostic.code) else { return false };
    let code = match code {
        lsp_types::NumberOrString::String(code) => code.clone(),
        lsp_types::NumberOrString::Number(code) => code.to_string(),
    };
    syntax::is_spurious_server_diagnostic(root, file, &code, &diagnostic.message)
}

/// What the server attached to `diagnostic` beyond range, severity and
/// message, kept on the editor's diagnostic for a later `codeAction` request.
pub(super) fn server_fields(diagnostic: &lsp_types::Diagnostic) -> fg_core::ServerDiagnostic {
    fg_core::ServerDiagnostic {
        code: diagnostic.code.as_ref().and_then(|code| serde_json::to_string(code).ok()),
        source: diagnostic.source.clone(),
        data: diagnostic.data.as_ref().map(|data| data.to_string()),
        unnecessary: diagnostic
            .tags
            .as_ref()
            .is_some_and(|tags| tags.contains(&lsp_types::DiagnosticTag::UNNECESSARY)),
    }
}

/// Puts the fields `server_fields` kept back on `diagnostic`.
pub(super) fn with_server_fields(mut diagnostic: lsp_types::Diagnostic, server: &fg_core::ServerDiagnostic) -> lsp_types::Diagnostic {
    diagnostic.code = server.code.as_deref().and_then(|code| serde_json::from_str(code).ok());
    diagnostic.source = server.source.clone();
    diagnostic.data = server.data.as_deref().and_then(|data| serde_json::from_str(data).ok());
    diagnostic.tags = server.unnecessary.then(|| vec![lsp_types::DiagnosticTag::UNNECESSARY]);
    diagnostic
}

fn severity_of(diagnostic: &lsp_types::Diagnostic) -> Severity {
    match diagnostic.severity {
        Some(lsp_types::DiagnosticSeverity::ERROR) => Severity::Error,
        _ => Severity::Warning,
    }
}

/// `uri`'s file as the project tree spells it. `None` for one outside the
/// server's root.
fn project_file(config: &SessionConfig, uri: &Uri) -> Option<PathBuf> {
    let path = uri_to_path(uri)?;
    if path.starts_with(&config.root) {
        return Some(path);
    }
    Some(config.root.join(path.strip_prefix(&config.canonical_root).ok()?))
}

/// `diagnostics` of the file at `path`, open or not. Not the hints and remarks
/// a server also makes: jdt.ls sends every `TODO` of the project as one.
fn file_problems(project_root: Option<&Path>, path: &Path, diagnostics: &[lsp_types::Diagnostic]) -> Vec<FileProblem> {
    diagnostics
        .iter()
        .filter(|diagnostic| {
            use lsp_types::DiagnosticSeverity as Level;
            !matches!(diagnostic.severity, Some(Level::INFORMATION | Level::HINT)) && !is_spurious(project_root, path, diagnostic)
        })
        .map(|diagnostic| FileProblem {
            line: diagnostic.range.start.line,
            column: diagnostic.range.start.character,
            severity: severity_of(diagnostic),
            message: diagnostic.message.clone(),
        })
        .collect()
}

/// Takes `diagnostics`, counted from `doc`'s current text, as everything its
/// language server has to say about it.
pub(super) fn set_server_diagnostics(doc: &mut Document, project_root: Option<&Path>, diagnostics: Vec<lsp_types::Diagnostic>) {
    let text = doc.buffer.to_string();
    doc.lsp_diagnostics = diagnostics
        .into_iter()
        .filter(|diagnostic| !is_spurious(project_root, &doc.path, diagnostic))
        .filter_map(|diagnostic| {
            utf16_range_to_bytes(&text, diagnostic.range).map(|range| Diagnostic {
                range,
                severity: severity_of(&diagnostic),
                server: Some(server_fields(&diagnostic)),
                message: diagnostic.message,
            })
        })
        .collect();
}

pub(super) fn apply_server_messages(
    slot: &mut Slot,
    display_name: &str,
    project_root: Option<&Path>,
    documents: &mut [Document],
    errors: &mut Vec<String>,
    published_problems: &mut Vec<(PathBuf, Vec<FileProblem>)>,
) {
    let Slot::Ready {
        config,
        session,
        status_message,
        service_ready,
        pull_diagnostics,
        file_watchers,
        ..
    } = slot
    else {
        return;
    };
    for (method, params) in session.poll_server_messages() {
        match method.as_str() {
            m if m == PublishDiagnostics::METHOD => {
                let Ok(published) = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(params) else {
                    errors.push("language server sent malformed publishDiagnostics params".to_string());
                    continue;
                };
                let doc = documents
                    .iter_mut()
                    .find(|doc| file_uri(&doc.path).is_ok_and(|uri| is_same_file(&uri, &published.uri)));
                if let Some(doc) = &doc
                    && published.version.is_some_and(|version| version < doc.lsp_version)
                {
                    continue;
                }
                if let Some(path) = project_file(config, &published.uri) {
                    let problems = file_problems(project_root, &path, &published.diagnostics);
                    published_problems.push((path, problems));
                }
                if let Some(doc) = doc {
                    set_server_diagnostics(doc, project_root, published.diagnostics);
                }
            }
            m if m == WorkspaceDiagnosticRefresh::METHOD => {
                if let Some(pull) = pull_diagnostics {
                    pull.refresh();
                }
            }
            // Already answered by the reader thread; what is kept here is
            // which files the server wants to hear about.
            "client/registerCapability" => file_watchers.register(&params),
            "client/unregisterCapability" => file_watchers.unregister(&params),
            "language/status" => {
                let Ok(status) = serde_json::from_value::<LanguageStatusParams>(params) else {
                    continue;
                };
                match status.kind.as_str() {
                    // The project import this message was tracking is done
                    // (successfully or not — a prior `"Error"` status
                    // already reported the failure) — nothing left to show.
                    "ServiceReady" => *service_ready = true,
                    "Error" => {
                        errors.push(format!("{}: {}", display_name, status.message));
                        *status_message = Some(status.message);
                    }
                    _ => *status_message = Some(status.message),
                }
                if *service_ready {
                    *status_message = None;
                }
            }
            // The standard way any server reports what went wrong on its
            // side (a failed project import, a missing SDK, a crashed
            // worker); without it such a failure only shows as features
            // that silently stop resolving (`TECHNICAL_DEBT.md` #30). The
            // request form was already answered `null` by the reader
            // thread, which the spec reads as "dismissed".
            "window/showMessage" | "window/showMessageRequest" => {
                errors.extend(server_message_report(display_name, params));
            }
            _ => {}
        }
    }
}
