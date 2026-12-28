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

    assert!(state.debug_server("fakelang") == DebugServer::Absent(Missing::NotInstalled), "nothing is known before the first sync");
    assert!(sync(&mut state, dir.path()).is_empty());
    assert!(state.debug_server("fakelang") == DebugServer::Stopped, "not needed, but it could run");
    assert!(state.debug_server("otherlang") == DebugServer::Absent(Missing::NotInstalled));

    state.start_to_debug("fakelang", dir.path(), None);
    let another = test_support::tempdir();
    assert!(sync(&mut state, another.path()).is_empty(), "another project is not debugged");
    assert_eq!(sync(&mut state, dir.path()).len(), 1, "it was started, and cannot be");
    assert_eq!(failed_root(&state, "fake"), dir.path());
    assert!(state.debug_server("fakelang") == DebugServer::Absent(Missing::Failed));
}

#[test]
fn a_server_that_is_turned_off_cannot_be_started_to_debug() {
    let dir = test_support::tempdir();
    let registry = test_registry("fake", "fakelang");
    let settings = LspSettings::default().with_binary("fake", "foxgarden-no-such-server");
    let mut state = LspState::default();
    state.start_to_debug("fakelang", dir.path(), None);
    assert!(state.sync(&settings, Some(dir.path()), &mut [], &registry, &noop_waker()).is_empty());
    assert!(state.debug_server("fakelang") == DebugServer::Absent(Missing::TurnedOff));
}

#[test]
fn a_server_without_a_program_is_not_installed_whether_turned_on_or_off() {
    let dir = test_support::tempdir();
    for enabled in [true, false] {
        let settings = LspSettings { enabled, ..Default::default() };
        let mut state = LspState::default();
        state.sync(&settings, Some(dir.path()), &mut [], &test_registry("fake", "fakelang"), &noop_waker());
        assert!(state.debug_server("fakelang") == DebugServer::Absent(Missing::NotInstalled));
    }
}

#[test]
fn a_server_held_back_can_be_started_to_debug() {
    let dir = test_support::tempdir();
    let settings = LspSettings { enabled: true, ..Default::default() }.with_binary("fake", "foxgarden-no-such-server");
    let mut state = LspState::default();
    state.is_held_back = true;
    state.sync(&settings, Some(dir.path()), &mut [], &test_registry("fake", "fakelang"), &noop_waker());
    assert!(state.debug_server("fakelang") == DebugServer::Stopped, "debugging trusts the project");
}

#[test]
fn turning_servers_on_and_off_takes_effect_at_once() {
    let dir = test_support::tempdir();
    let registry = test_registry("fake", "fakelang");
    let mut settings = LspSettings::default().with_binary("fake", "foxgarden-no-such-server");
    let file = test_support::write_file(dir.path(), "Main.fakelang", "");
    let mut documents = [Document::open(file, &registry).unwrap()];
    let mut state = LspState::default();
    let mut sync = |settings: &LspSettings| {
        let errors = state.sync(settings, Some(dir.path()), &mut documents, &registry, &noop_waker());
        (errors.len(), matches!(state.servers.get("fake"), Some(Slot::Empty)))
    };

    assert_eq!(sync(&settings), (0, true));
    settings.enabled = true;
    assert_eq!(sync(&settings), (1, false), "it was started, and cannot be");
    settings.enabled = false;
    assert_eq!(sync(&settings), (0, true));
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

/// The folder each server of `fake` was to be started on, by its key.
fn fake_roots(state: &LspState) -> Vec<(&str, PathBuf)> {
    let mut roots: Vec<(&str, PathBuf)> = state
        .servers
        .iter()
        .filter_map(|(key, slot)| match slot {
            Slot::Failed { config } => Some((key.as_str(), config.root.clone())),
            _ => None,
        })
        .collect();
    roots.sort();
    roots
}

#[test]
fn a_server_with_several_roots_is_started_for_those_with_an_open_file() {
    let dir = test_support::tempdir();
    let registry = test_registry("fake", "fakelang");
    let module = |name: &str| dir.path().join("services").join(name);
    let files = ["billing", "orders", "users"].map(|name| test_support::write_file(&module(name), "Main.fakelang", ""));
    let mut state = LspState::default();
    for name in ["billing", "orders", "users"] {
        state.set_server_root(dir.path(), &ServerRootChange::Also { server: "fake".to_string(), folder: module(name) }).unwrap();
    }

    let (mut state, errors) = sync_unstartable(dir.path(), &[&files[0], &files[1]], &registry);
    assert_eq!(fake_roots(&state), [("fake", module("billing")), ("fake @ services/orders", module("orders"))]);
    assert!(errors.len() == 2 && errors.iter().any(|error| error.contains("fake server (services/orders)")), "{errors:?}");
    let marks = state.tree_marks(dir.path(), &registry).0.clone();
    assert!(marks.is_root(&module("users")) && marks.all_at(&module("billing")) && !marks.is_root(dir.path()));

    // A file is the business of the one on its root.
    let served_by = |state: &LspState, file: &Path| key_for(&state.server_root.roots, "fake", file).to_string();
    assert_eq!(served_by(&state, &files[0]), "fake");
    assert_eq!(served_by(&state, &files[1]), "fake @ services/orders");

    // Taken away, its server goes, and what it said of an open file with it.
    state.problems.set("fake @ services/orders", module("orders").join("Other.fakelang"), vec![a_problem()]);
    state.set_server_root(dir.path(), &ServerRootChange::Reset(module("orders"))).unwrap();
    let settings = LspSettings { enabled: true, ..Default::default() }.with_binary("fake", "foxgarden-no-such-server");
    let mut docs = [Document::open(files[0].clone(), &registry).unwrap(), Document::open(files[1].clone(), &registry).unwrap()];
    assert!(state.sync(&settings, Some(dir.path()), &mut docs, &registry, &noop_waker()).is_empty());
    assert_eq!(fake_roots(&state), [("fake", module("billing"))]);
    assert_eq!(state.problems().files().count(), 0);
}

fn a_problem() -> FileProblem {
    FileProblem { line: 0, column: 0, severity: fg_core::Severity::Error, message: "wrong".to_string() }
}

#[test]
fn a_root_added_within_another_takes_its_place() {
    let dir = test_support::tempdir();
    let api = dir.path().join("billing").join("api");
    std::fs::create_dir_all(&api).unwrap();
    let also = |folder: &Path| ServerRootChange::Also { server: "fake".to_string(), folder: folder.to_path_buf() };
    let mut state = LspState::default();
    for folder in [api.as_path(), api.parent().unwrap(), &api] {
        state.set_server_root(dir.path(), &also(folder)).unwrap();
        assert_eq!(fg_core::load_project_config(dir.path()).language_server_roots_for(dir.path(), "fake"), [folder]);
    }
}

#[test]
fn only_one_of_a_servers_roots_is_started_to_debug() {
    let dir = test_support::tempdir();
    let registry = test_registry("fake", "fakelang");
    let settings = LspSettings { enabled: true, ..Default::default() }.with_binary("fake", "foxgarden-no-such-server");
    let mut state = LspState::default();
    for name in ["billing", "orders"] {
        let folder = dir.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        state.set_server_root(dir.path(), &ServerRootChange::Also { server: "fake".to_string(), folder }).unwrap();
    }
    state.start_to_debug("fakelang", dir.path(), None);
    assert_eq!(state.sync(&settings, Some(dir.path()), &mut [], &registry, &noop_waker()).len(), 1);
    assert_eq!(fake_roots(&state), [("fake", dir.path().join("billing"))]);

    // The one that has the file of the program, whichever was asked last.
    state.last_asked.insert("fake".to_string(), "fake".to_string());
    state.start_to_debug("fakelang", dir.path(), Some(&dir.path().join("orders").join("Main.fakelang")));
    state.sync(&settings, Some(dir.path()), &mut [], &registry, &noop_waker());
    assert_eq!(fake_roots(&state), [("fake @ orders", dir.path().join("orders"))]);
    assert_eq!(state.debug_key("fake"), "fake @ orders");
    // A file outside of all of them tells nothing.
    state.start_to_debug("fakelang", dir.path(), Some(&dir.path().join("Main.fakelang")));
    assert_eq!(state.debug_key("fake"), "fake");
}

#[test]
fn a_request_goes_to_the_server_on_the_files_root() {
    let dir = test_support::tempdir();
    let registry = test_support::languages();
    let module = |name: &str| dir.path().join(name);
    let files = ["billing", "orders"].map(|name| test_support::write_file(&module(name), "Main.java", "class Main {}"));
    let mut state = LspState::default();
    for name in ["billing", "orders"] {
        state.set_server_root(dir.path(), &ServerRootChange::Also { server: "jdtls".to_string(), folder: module(name) }).unwrap();
    }
    state.server_root.refresh(dir.path(), registry);
    state.lang_to_server.insert("java".to_string(), "jdtls".to_string());
    let mut ready = |key: &str, folder: PathBuf| {
        let Slot::Ready { session, open_documents, sync_kind, save, .. } = super::ready_slot_around(fake_server_sending("{}")) else {
            unreachable!()
        };
        state.servers.insert(key.to_string(), Slot::Ready {
            config: test_config(&folder),
            session,
            open_documents,
            sync_kind,
            save,
            resolves_completions: false,
            offers_signature_help: false,
            offers_formatting: false,
            pull_diagnostics: None,
            file_watchers: Default::default(),
            status_message: None,
            service_ready: false,
        });
    };
    ready("jdtls", module("billing"));
    ready("jdtls @ orders", module("orders"));

    let mut docs = files.map(|file| Document::open(file, registry).unwrap());
    for (doc, key) in docs.iter_mut().zip(["jdtls", "jdtls @ orders"]) {
        assert!(state.serves(doc) && state.completion_server(doc) == CompletionServer::Ready);
        assert!(state.request_hover(doc, 0).is_some());
        assert_eq!(state.last_asked["jdtls"], key, "whose library sources are asked for next, and which debugs");
        let Slot::Ready { open_documents, .. } = &state.servers[key] else { unreachable!() };
        assert_eq!(open_documents.keys().collect::<Vec<_>>(), [&doc.path]);
    }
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
