//! The folder a server is started on, and the files it serves.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use fg_core::Document;
use fg_extension::Registry;

use super::{AlwaysOkExtension, fake_server_sending, noop_waker, test_config, test_registry};
use crate::lsp_settings::LspSettings;
use crate::lsp_state::document_sync::sync_one_document;
use crate::lsp_state::*;

/// Syncs once with servers whose binaries cannot start, so each slot ends
/// `Failed` holding the config it tried, or `Empty` if none was wanted.
fn sync_unstartable(project: &Path, files: &[&Path], registry: &Registry) -> (LspState, Vec<String>) {
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("fake", "foxgarden-no-such-server")
    .with_binary("other", "foxgarden-no-such-server");
    let mut docs: Vec<Document> = files.iter().map(|file| Document::open(file.to_path_buf(), registry).unwrap()).collect();
    let mut state = LspState::default();
    let errors = state.sync(&settings, Some(project), &mut docs, registry, &noop_waker());
    (state, errors)
}

/// `fake` serves `.fakelang`, `other` serves `.otherlang`.
fn two_server_registry() -> Registry {
    let mut registry = test_registry("fake", "fakelang");
    registry
        .register(Box::new(AlwaysOkExtension {
            server_id: "other".to_string(),
            language_id: "otherlang".to_string(),
        }))
        .unwrap();
    registry
}

fn failed_root(state: &LspState, server: &str) -> PathBuf {
    let Some(Slot::Failed { config }) = state.servers.get(server) else {
        panic!("{server} was not wanted");
    };
    config.root.clone()
}

#[test]
fn servers_start_on_the_chosen_root_folder() {
    let dir = test_support::tempdir();
    let billing = dir.path().join("services").join("billing");
    let file = test_support::write_file(&billing, "Main.fakelang", "");
    let registry = test_registry("fake", "fakelang");
    LspState::default().set_server_root(dir.path(), &ServerRootChange::All(billing.clone())).unwrap();

    let (mut state, errors) = sync_unstartable(dir.path(), &[&file], &registry);
    assert_eq!(errors.len(), 1, "the unstartable server reports once: {errors:?}");
    assert_eq!(failed_root(&state, "fake"), billing);
    let roots = state.tree_marks(dir.path(), &registry).0;
    assert_eq!(roots.shared, Some(billing.clone()));
    assert!(roots.all_at(&billing));
}

#[test]
fn a_server_is_started_to_debug_without_a_file_of_its_language() {
    let dir = test_support::tempdir();
    let registry = test_registry("fake", "fakelang");
    let settings = LspSettings { enabled: true, ..Default::default() }.with_binary("fake", "foxgarden-no-such-server");
    let mut state = LspState::default();
    let sync = |state: &mut LspState, project: &Path| state.sync(&settings, Some(project), &mut [], &registry, &noop_waker());

    assert!(state.debug_server("fakelang") == DebugServer::Absent, "nothing is known before the first sync");
    assert!(sync(&mut state, dir.path()).is_empty());
    assert!(state.debug_server("fakelang") == DebugServer::Stopped, "not needed, but it could run");
    assert!(state.debug_server("otherlang") == DebugServer::Absent);

    state.start_to_debug("fakelang", dir.path());
    let another = test_support::tempdir();
    assert!(sync(&mut state, another.path()).is_empty(), "another project is not debugged");
    assert_eq!(sync(&mut state, dir.path()).len(), 1, "it was started, and cannot be");
    assert_eq!(failed_root(&state, "fake"), dir.path());
    assert!(state.debug_server("fakelang") == DebugServer::Absent);
}

#[test]
fn a_server_that_is_turned_off_cannot_be_started_to_debug() {
    let dir = test_support::tempdir();
    let registry = test_registry("fake", "fakelang");
    let settings = LspSettings::default().with_binary("fake", "foxgarden-no-such-server");
    let mut state = LspState::default();
    state.start_to_debug("fakelang", dir.path());
    assert!(state.sync(&settings, Some(dir.path()), &mut [], &registry, &noop_waker()).is_empty());
    assert!(state.debug_server("fakelang") == DebugServer::Absent);
}

#[test]
fn a_file_outside_the_chosen_root_starts_no_server() {
    let dir = test_support::tempdir();
    let billing = dir.path().join("services").join("billing");
    std::fs::create_dir_all(&billing).unwrap();
    let file = test_support::write_file(&dir.path().join("services").join("orders"), "Main.fakelang", "");
    LspState::default().set_server_root(dir.path(), &ServerRootChange::All(billing)).unwrap();

    let (state, errors) = sync_unstartable(dir.path(), &[&file], &test_registry("fake", "fakelang"));
    assert!(errors.is_empty(), "{errors:?}");
    assert!(matches!(state.servers.get("fake"), Some(Slot::Empty)));
}

#[test]
fn resetting_the_root_scopes_servers_to_the_project_again() {
    let dir = test_support::tempdir();
    let billing = dir.path().join("services").join("billing");
    std::fs::create_dir_all(&billing).unwrap();
    let registry = test_registry("fake", "fakelang");
    let mut state = LspState::default();
    state.set_server_root(dir.path(), &ServerRootChange::All(billing.clone())).unwrap();
    assert!(state.tree_marks(dir.path(), &registry).0.is_root(&billing));

    state.set_server_root(dir.path(), &ServerRootChange::Reset(billing.clone())).unwrap();
    assert!(!state.tree_marks(dir.path(), &registry).0.is_root(&billing));
    assert_eq!(fg_core::load_project_config(dir.path()).language_server_root, None);
}

#[test]
fn one_server_gets_a_root_of_its_own_and_the_others_keep_the_shared_one() {
    let dir = test_support::tempdir();
    let backend = dir.path().join("backend");
    let web = dir.path().join("web");
    let java = test_support::write_file(&backend, "Main.fakelang", "");
    let script = test_support::write_file(&web, "main.otherlang", "");
    let registry = two_server_registry();
    let mut state = LspState::default();
    state.set_server_root(dir.path(), &ServerRootChange::All(backend.clone())).unwrap();
    state
        .set_server_root(dir.path(), &ServerRootChange::One { server: "other".to_string(), folder: web.clone() })
        .unwrap();

    let (mut state, errors) = sync_unstartable(dir.path(), &[&java, &script], &registry);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_eq!(failed_root(&state, "fake"), backend);
    assert_eq!(failed_root(&state, "other"), web, "outside the shared root, yet inside its own");
    let roots = state.tree_marks(dir.path(), &registry).0;
    assert_eq!(roots.servers_at(&web).collect::<Vec<_>>(), ["other server"]);
    assert_eq!(roots.servers_at(&backend).collect::<Vec<_>>(), ["fake server"]);
    assert!(!roots.all_at(&backend));

    // Reset on the server's own root sends it back to the shared one.
    state.set_server_root(dir.path(), &ServerRootChange::Reset(web.clone())).unwrap();
    assert!(fg_core::load_project_config(dir.path()).language_server_roots.is_empty());
    assert!(state.tree_marks(dir.path(), &registry).0.all_at(&backend));
}

#[test]
fn a_file_outside_one_servers_own_root_starts_only_the_others() {
    let dir = test_support::tempdir();
    let web = dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    let java = test_support::write_file(dir.path(), "Main.fakelang", "");
    let script = test_support::write_file(dir.path(), "tool.otherlang", "");
    LspState::default()
        .set_server_root(dir.path(), &ServerRootChange::One { server: "other".to_string(), folder: web })
        .unwrap();

    let (state, _) = sync_unstartable(dir.path(), &[&java, &script], &two_server_registry());
    assert_eq!(failed_root(&state, "fake"), dir.path(), "the server without a root of its own sees the project");
    assert!(matches!(state.servers.get("other"), Some(Slot::Empty)));
}

#[cfg(unix)]
#[test]
fn a_document_reached_through_the_canonical_root_is_still_served() {
    let dir = test_support::tempdir();
    let real = dir.path().join("real");
    let file = test_support::write_file(&real, "In.java", "class In {}");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let config = SessionConfig {
        canonical_root: real.canonicalize().unwrap(),
        ..test_config(&link)
    };
    assert!(serves_path(&config, &link.join("In.java")));
    assert!(serves_path(&config, &file.canonicalize().unwrap()));
    assert!(!serves_path(&config, &dir.path().join("other").join("In.java")));
}

#[test]
fn a_document_outside_the_servers_root_is_never_opened_on_it() {
    let dir = test_support::tempdir();
    let inside = test_support::write_file(&dir.path().join("billing"), "In.java", "class In {}");
    let outside = test_support::write_file(&dir.path().join("orders"), "Out.java", "class Out {}");
    let mut slot = Slot::Ready {
        config: test_config(&dir.path().join("billing")),
        session: fake_server_sending("{}"),
        open_documents: HashMap::new(),
        sync_kind: lsp_types::TextDocumentSyncKind::INCREMENTAL,
        save: SaveNotice::No,
        resolves_completions: false,
        offers_signature_help: true,
        offers_formatting: true,
        pull_diagnostics: None,
        file_watchers: Default::default(),
        status_message: None,
        service_ready: false,
    };
    let mut documents = [
        Document::open(outside.clone(), test_support::languages()).unwrap(),
        Document::open(inside.clone(), test_support::languages()).unwrap(),
    ];
    let mut errors = Vec::new();

    assert!(!sync_one_document(&mut slot, "java", "Test", &mut documents[0], &mut errors));
    sync_documents(&mut slot, &["java".to_string()], "Test", &mut documents, &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    let Slot::Ready { open_documents, .. } = &slot else { unreachable!() };
    assert_eq!(open_documents.keys().collect::<Vec<_>>(), [&inside]);
}
