//! Which servers are wanted, and what they are told when they start.

use std::path::Path;

use fg_extension::{LanguageServerContribution, ServerStartContext};

use super::{fake_server_sending, noop_waker, test_config, test_registry, test_server};
use crate::lsp_settings::LspSettings;
use crate::lsp_state::initialize::initialize_params;
use crate::lsp_state::server_messages::{server_fields, with_server_fields};
use crate::lsp_state::*;

#[test]
fn desired_config_requires_opt_in_root_language_and_binary() {
    let registry = test_registry("jdtls", "java");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", "jdtls");
    let root = Path::new(".");
    let ctx = ServerStartContext {
        configured_binary: "jdtls".to_string(),
        ..Default::default()
    };

    let server = test_server("jdtls", "java");
    assert!(desired_config(&server, &settings, Some(root), true, &registry, ctx.clone()).is_some());
    assert!(desired_config(&server, &settings, Some(root), false, &registry, ctx.clone()).is_none());

    // No root → None.
    assert!(desired_config(&server, &settings, None, true, &registry, ctx.clone()).is_none());

    // Empty binary → None.
    let ctx_empty = ServerStartContext {
        configured_binary: String::new(),
        ..Default::default()
    };
    assert!(desired_config(&server, &settings, Some(root), true, &registry, ctx_empty.clone()).is_none());

    // ...unless the server declares a binary of its own to look up on `PATH`.
    let declared = LanguageServerContribution {
        binary_name: "jdtls-on-path".to_string(),
        ..server
    };
    assert!(desired_config(&declared, &settings, Some(root), true, &registry, ctx_empty).is_some());
}

/// The project's declared release travels through `restart_key`, so a
/// session started before a `pom.xml` said "Java 8" is replaced by one that
/// knows — `configs_equivalent` compares `restart_key`.
#[test]
fn desired_config_carries_the_projects_declared_java_release_in_restart_key() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("pom.xml"),
        "<project><properties><maven.compiler.source>1.8</maven.compiler.source></properties></project>",
    )
    .unwrap();
    let registry = test_registry("jdtls", "java");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", "jdtls");

    let mut cache = RuntimeReleaseCache::default();
    // The real registry, not this test's fake one: reading a release out of
    // a `pom.xml` is the spring extension's own job now.
    let runtime_release = cache.release_for(dir.path(), test_support::languages());
    let ctx = ServerStartContext {
        configured_binary: "jdtls".to_string(),
        runtime_release,
        ..Default::default()
    };
    let server = test_server("jdtls", "java");
    let config = desired_config(&server, &settings, Some(dir.path()), true, &registry, ctx)
        .expect("a Java session is wanted");

    assert_eq!(config.restart_key, "8");
}

#[test]
fn initialize_params_has_one_root_workspace() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    assert_eq!(params.workspace_folders.as_ref().unwrap().len(), 1);
}

/// A server picks its hover content format from what the client says
/// it prefers; with no `hover` capability declared at all, JDTLS
/// defaults to Markdown and the tooltip paints raw `**`/``` ``` ```
/// punctuation (`HoverState::paint` is a plain label, not a markdown
/// renderer). PlainText must therefore be *first*, not merely present.
#[test]
fn initialize_params_prefers_plain_text_hover_content() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    let hover = params.capabilities.text_document.unwrap().hover.unwrap();
    assert_eq!(
        hover.content_format,
        Some(vec![lsp_types::MarkupKind::PlainText, lsp_types::MarkupKind::Markdown])
    );
}

/// jdtls reads the kinds it may offer from the client's own
/// `codeActionLiteralSupport`; a client that declares none gets an empty
/// reply to every `textDocument/codeAction`, so quick fixes need it.
#[test]
fn initialize_params_declare_code_action_literal_support() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    let code_action = params.capabilities.text_document.unwrap().code_action.unwrap();
    let kinds = code_action.code_action_literal_support.unwrap().code_action_kind.value_set;
    assert!(kinds.iter().any(|kind| kind == "quickfix"));
}

#[test]
fn initialize_params_declare_the_unnecessary_diagnostic_tag() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    let publish = params.capabilities.text_document.unwrap().publish_diagnostics.unwrap();
    assert_eq!(
        publish.tag_support.unwrap().value_set,
        [lsp_types::DiagnosticTag::UNNECESSARY]
    );
}

#[test]
fn the_unnecessary_tag_is_kept_and_handed_back_to_the_server() {
    let range = lsp_types::Range::default();
    let tagged = lsp_types::Diagnostic {
        tags: Some(vec![lsp_types::DiagnosticTag::UNNECESSARY]),
        ..lsp_types::Diagnostic::new_simple(range, "The import java.util.List is never used".to_string())
    };
    let kept = server_fields(&tagged);
    assert!(kept.unnecessary);
    let returned = with_server_fields(lsp_types::Diagnostic::new_simple(range, String::new()), &kept);
    assert_eq!(returned.tags, tagged.tags);

    let untagged = lsp_types::Diagnostic::new_simple(range, "plain".to_string());
    assert!(!server_fields(&untagged).unnecessary);
    let deprecated = lsp_types::Diagnostic {
        tags: Some(vec![lsp_types::DiagnosticTag::DEPRECATED]),
        ..untagged
    };
    assert!(!server_fields(&deprecated).unnecessary, "only Unnecessary fades a range");
}

/// Two extensions with something to tell the same server, one of them not JSON.
struct Tells(&'static str, &'static str);

impl fg_extension::Extension for Tells {
    fn manifest(&self) -> fg_extension::ExtensionManifest {
        fg_extension::ExtensionManifest {
            id: self.0.to_string(),
            name: self.0.to_string(),
            version: "1.0.0".to_string(),
            schema_version: fg_extension::CURRENT_SCHEMA_VERSION,
        }
    }
    fn contributions(&self) -> fg_extension::Contributions {
        Default::default()
    }
    fn server_settings(&self, server_id: &str, _project_root: &Path) -> Option<String> {
        (server_id == "lua").then(|| self.1.to_string())
    }
}

#[test]
fn what_the_extensions_tell_a_server_is_joined() {
    let mut registry = Registry::new();
    registry.register(Box::new(Tells("a", r#"{"Lua": {"library": ["a"], "version": "5.1"}}"#))).unwrap();
    registry.register(Box::new(Tells("broken", "{"))).unwrap();
    registry.register(Box::new(Tells("b", r#"{"Lua": {"library": ["b"], "version": "5.4", "hint": true}, "files": 1}"#))).unwrap();
    let mut cache = ServerSettingsCache::default();
    assert_eq!(
        cache.settings_for("lua", "lua", Path::new("/p"), &registry),
        serde_json::json!({"Lua": {"library": ["a", "b"], "version": "5.1", "hint": true}, "files": 1})
    );
    assert!(cache.settings_for("jedi", "jedi", Path::new("/p"), &registry).is_null());
    assert!(cache.settings_for("lua", "lua", Path::new("/q"), &Registry::new()).is_null(), "another project is asked for anew");
}

#[test]
fn only_a_server_there_is_something_to_tell_is_told_to_ask() {
    let dir = test_support::tempdir();
    let asks = |settings: serde_json::Value| {
        let config = SessionConfig { settings, ..test_config(dir.path()) };
        initialize_params("Test", &config).unwrap().capabilities.workspace.unwrap().configuration
    };
    assert_eq!(asks(serde_json::Value::Null), None);
    assert_eq!(asks(serde_json::json!({"Lua": {}})), Some(true));
}

/// A missing server is told of with what the user can do about it.
#[test]
fn a_missing_server_that_can_be_installed_is_told_to_be() {
    let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
    let config = test_config(Path::new("/project"));
    let message = |is_installable| slots::spawn_error_message("Jedi", &SessionConfig { is_installable, ..config.clone() }, &missing);
    assert_eq!(message(true), fg_i18n::msg::language_server_not_installed("Jedi", "jdtls"));
    assert_eq!(message(false), fg_i18n::msg::language_server_not_found("Jedi", "jdtls"));
}

/// A server the user has just uninstalled is missing by their own doing.
#[test]
fn an_uninstalled_server_that_is_missing_is_not_told_of() {
    let missing = SessionConfig {
        binary: PathBuf::from("foxgarden-no-such-language-server"),
        was_uninstalled: true,
        ..test_config(Path::new("/"))
    };
    let told = |config: SessionConfig| slots::start_session("test", "Jedi", config, &noop_waker()).err().expect("cannot start");
    assert_eq!(told(missing.clone()), None);
    assert!(told(SessionConfig { was_uninstalled: false, ..missing.clone() }).is_some());
    // One that is there and does not start is news all the same.
    let folder = test_support::tempdir();
    let unusable = test_support::write_file(folder.path(), "server", "not a program");
    assert!(told(SessionConfig { binary: unusable, ..missing }).is_some());
}

/// Nobody who opens some JSON has to be told that JSON has a server.
#[test]
fn an_optional_server_that_is_missing_is_not_told_of() {
    let missing = SessionConfig {
        binary: PathBuf::from("foxgarden-no-such-language-server"),
        is_optional: true,
        ..test_config(Path::new("/"))
    };
    assert_eq!(slots::start_session("test", "JSON", missing, &noop_waker()).err(), Some(None));
}

/// The program of a server, or the script an interpreter is given.
#[test]
fn a_folder_is_in_use_while_a_server_runs_from_it() {
    let retiring = |binary: &str, args: &[&str]| {
        let config = SessionConfig {
            binary: PathBuf::from(binary),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            ..test_config(Path::new("/project"))
        };
        let session = fake_server_sending("{}");
        let (_tx, shutdown_rx) = std::sync::mpsc::channel();
        RetiringSession { config, session, shutdown_rx, started: std::time::Instant::now() }
    };
    let failed = SessionConfig { binary: PathBuf::from("/cache/lua-3.0/lua"), ..test_config(Path::new("/project")) };
    let mut state = LspState::default();
    state.retiring.push(retiring("/cache/jdtls-1.0/bin/jdtls", &[]));
    state.retiring.push(retiring("node", &["/cache/web-2.0/cli.mjs", "--stdio"]));
    state.servers.insert("lua".to_string(), Slot::Failed { config: failed });
    assert!(state.runs_from(Path::new("/cache/jdtls-1.0")));
    assert!(state.runs_from(Path::new("/cache/web-2.0")));
    assert!(!state.runs_from(Path::new("/cache/jdtls-1")), "another folder");
    assert!(!state.runs_from(Path::new("/cache/lua-3.0")), "one that did not start does not run");
}
