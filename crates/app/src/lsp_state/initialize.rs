//! The parameters of the `initialize` request.

use lsp_types::{InitializeParams, WorkspaceFolder};

use super::SessionConfig;
use super::file_uri::file_uri;

pub(super) fn initialize_params(display_name: &str, config: &SessionConfig) -> Result<InitializeParams, String> {
    let root = config.root.as_path();
    let uri = file_uri(root)?;
    let init_opts = config
        .initialization_options
        .as_deref()
        .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap_or(serde_json::Value::Null));
    let _ = display_name;
    #[allow(deprecated)]
    let params = InitializeParams {
        process_id: Some(std::process::id()),
        root_uri: Some(uri.clone()),
        workspace_folders: Some(vec![WorkspaceFolder {
            uri,
            name: root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("FoxGarden project")
                .to_string(),
        }]),
        initialization_options: init_opts,
        // `snippet_support: Some(false)` — Phase 5's own completion
        // candidates are inserted as plain text (`completion::
        // bare_label_and_has_params`), never a real tab-stop-navigable
        // snippet; declaring this lets a compliant server send `PlainText`-
        // formatted items itself rather than relying solely on this
        // client's own defensive label-parsing to undo a `Snippet` one.
        //
        // `resolve_support` is left out although `resolve_completion` reads
        // `additionalTextEdits`: naming them makes jdt.ls hold back the
        // imports it otherwise sends with the list, so each would come a
        // round trip late. Servers that only ever give them on resolve
        // (typescript-language-server) do so without being told.
        //
        // `hover.content_format` is `[PlainText, Markdown]` — the order is
        // the client's own stated *preference*, per the protocol, and this
        // client's tooltip is a plain `ui.label` (`hover::HoverState::
        // paint`) with no markdown renderer behind it, so a server left to
        // its own default (JDTLS picks Markdown) would have its `**bold**`
        // and fenced code blocks painted as literal punctuation. Markdown
        // stays listed as the accepted fallback for servers that only
        // speak it.
        capabilities: lsp_types::ClientCapabilities {
            text_document: Some(lsp_types::TextDocumentClientCapabilities {
                synchronization: Some(lsp_types::TextDocumentSyncClientCapabilities {
                    did_save: Some(true),
                    ..Default::default()
                }),
                completion: Some(lsp_types::CompletionClientCapabilities {
                    completion_item: Some(lsp_types::CompletionItemCapability {
                        snippet_support: Some(false),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                code_action: Some(lsp_types::CodeActionClientCapabilities {
                    code_action_literal_support: Some(lsp_types::CodeActionLiteralSupport {
                        code_action_kind: lsp_types::CodeActionKindLiteralSupport {
                            value_set: vec![
                                lsp_types::CodeActionKind::QUICKFIX.as_str().to_string(),
                                lsp_types::CodeActionKind::REFACTOR.as_str().to_string(),
                                lsp_types::CodeActionKind::SOURCE.as_str().to_string(),
                            ],
                        },
                    }),
                    ..Default::default()
                }),
                hover: Some(lsp_types::HoverClientCapabilities {
                    dynamic_registration: Some(false),
                    content_format: Some(vec![lsp_types::MarkupKind::PlainText, lsp_types::MarkupKind::Markdown]),
                }),
                signature_help: Some(lsp_types::SignatureHelpClientCapabilities {
                    dynamic_registration: Some(false),
                    signature_information: Some(lsp_types::SignatureInformationSettings {
                        documentation_format: Some(vec![lsp_types::MarkupKind::PlainText]),
                        parameter_information: Some(lsp_types::ParameterInformationSettings {
                            label_offset_support: Some(true),
                        }),
                        active_parameter_support: Some(true),
                    }),
                    context_support: Some(false),
                }),
                // Servers tag unused code (jdtls: an unused import or
                // variable) only when the client says it reads the tag; the
                // editor paints such a range faded (`TECHNICAL_DEBT.md` #35).
                publish_diagnostics: Some(lsp_types::PublishDiagnosticsClientCapabilities {
                    tag_support: Some(lsp_types::TagSupport {
                        value_set: vec![lsp_types::DiagnosticTag::UNNECESSARY],
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            // Servers register the files they want to hear about when they
            // change on disk (`files_changed_on_disk`); jdt.ls registers
            // none without this.
            workspace: Some(lsp_types::WorkspaceClientCapabilities {
                // Only a server there is something to tell is told to ask.
                configuration: (!config.settings.is_null()).then_some(true),
                did_change_watched_files: Some(lsp_types::DidChangeWatchedFilesClientCapabilities {
                    dynamic_registration: Some(true),
                    relative_pattern_support: Some(true),
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        client_info: Some(lsp_types::ClientInfo {
            name: "FoxGarden".to_string(),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }),
        ..Default::default()
    };
    Ok(params)
}
