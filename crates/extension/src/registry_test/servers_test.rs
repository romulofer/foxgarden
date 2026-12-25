//! Language servers.

use std::path::PathBuf;

use super::{FakeExtension, lang};
use crate::registry::*;
use crate::{
    ArchiveKind, Contributions, InstallMethod, LanguageServerContribution, LatestVersionSource, ServerInstall,
    ServerStartContext,
};

#[test]
fn a_language_server_is_findable_by_the_language_it_serves() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("rivendell", || Contributions {
            languages: vec![lang("elvish", &["elv"]), lang("khuzdul", &["khz"])],
            language_servers: vec![LanguageServerContribution {
                id: "elvish-ls".to_string(),
                display_name: "Elvish Language Server".to_string(),
                language_ids: vec!["elvish".to_string(), "khuzdul".to_string()],
                binary_name: "elvish-language-server".to_string(),
                args: Vec::new(),
                initialization_options: Some(r#"{"verbose":true}"#.to_string()),
                install: None,
                host_runtime: None,
                virtual_documents: None,
            }],
            ..Default::default()
        })))
        .unwrap();

    // One server serving two languages is found under both — the case a
    // per-language slot (what `lsp_state` has today) cannot express.
    assert_eq!(registry.language_servers_for("elvish").len(), 1);
    assert_eq!(registry.language_servers_for("khuzdul").len(), 1);
    assert!(registry.language_servers_for("westron").is_empty());
}

pub(super) fn elvish_servers() -> Contributions {
    let server = |id: &str, install: Option<ServerInstall>| LanguageServerContribution {
        id: id.to_string(),
        display_name: format!("{id} server"),
        language_ids: vec!["elvish".to_string()],
        binary_name: String::new(),
        args: Vec::new(),
        initialization_options: None,
        install,
        host_runtime: None,
        virtual_documents: None,
    };
    Contributions {
        languages: vec![lang("elvish", &["elv"])],
        language_servers: vec![
            server("hand-installed", None),
            server(
                "bundled",
                Some(ServerInstall {
                    version: "1.0.0".to_string(),
                    method: InstallMethod::Archive {
                        download_url: "https://example.invalid/bundled-1.0.0.tar.gz".to_string(),
                        sha256: "0".repeat(64),
                        kind: ArchiveKind::TarGz,
                        companions: Vec::new(),
                    },
                    launcher: vec!["bin".to_string(), "bundled".to_string()],
                    github_repo: "rivendell/bundled".to_string(),
                    latest_version_source: LatestVersionSource::Releases,
                    note: String::new(),
                }),
            ),
        ],
        ..Default::default()
    }
}

#[test]
fn only_a_server_with_an_installer_is_offered_for_installation() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish_servers))).unwrap();

    let installs = registry.server_installs();
    assert_eq!(installs.len(), 1);
    assert_eq!(installs[0].id(), "bundled");
    // An extension that does not override the prerequisite check has none.
    assert_eq!(installs[0].check_prerequisites(), Ok(()));
}

/// A server whose extension does not override `resolve_server_start`
/// starts exactly as declared, from the configured path or, with none,
/// from its declared binary name on `PATH`.
#[test]
fn a_server_with_no_custom_start_starts_as_declared() {
    let with_server = || Contributions {
        languages: vec![lang("elvish", &["elv"])],
        language_servers: vec![LanguageServerContribution {
            id: "elvish-ls".to_string(),
            display_name: "Elvish LS".to_string(),
            language_ids: vec!["elvish".to_string()],
            binary_name: "elvish-ls".to_string(),
            args: vec!["--stdio".to_string()],
            initialization_options: Some("{}".to_string()),
            install: None,
            host_runtime: None,
            virtual_documents: None,
        }],
        ..Default::default()
    };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", with_server))).unwrap();

    let unconfigured = registry
        .resolve_server_start("elvish-ls", &ServerStartContext::default())
        .unwrap()
        .unwrap();
    assert_eq!(unconfigured.binary, PathBuf::from("elvish-ls"));
    assert_eq!(unconfigured.args, ["--stdio"]);

    let context = ServerStartContext {
        configured_binary: " /opt/elvish-ls ".to_string(),
        ..Default::default()
    };
    let configured = registry.resolve_server_start("elvish-ls", &context).unwrap().unwrap();
    assert_eq!(configured.binary, PathBuf::from("/opt/elvish-ls"));
    assert!(registry.resolve_server_start("nobody", &context).is_none());
}

/// The copy FoxGarden installed goes before the name looked up on `PATH`, and
/// a path the user typed before both.
#[test]
fn an_installed_copy_starts_unless_a_path_is_configured() {
    let with_server = || {
        let mut contributions = elvish_servers();
        contributions.language_servers[0].binary_name = "elvish-ls".to_string();
        contributions
    };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", with_server))).unwrap();
    let started = |configured: &str| {
        let context = ServerStartContext {
            configured_binary: configured.to_string(),
            installed_launcher: Some(PathBuf::from("/cache/elvish-ls")),
            ..Default::default()
        };
        registry.resolve_server_start("hand-installed", &context).unwrap().unwrap().binary
    };

    assert_eq!(started(""), PathBuf::from("/cache/elvish-ls"));
    assert_eq!(started("/opt/elvish-ls"), PathBuf::from("/opt/elvish-ls"));
}
