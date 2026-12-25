use std::time::{Duration, Instant};

use super::*;

fn server(id: &str) -> ServerInstallHandle {
    test_support::languages().server_installs().into_iter().find(|server| server.id() == id).expect("can be installed")
}

fn manager_with(folders: &[&str]) -> (tempfile::TempDir, LspManagerState) {
    let dir = test_support::tempdir();
    for folder in folders {
        test_support::write_file(dir.path(), &format!("{folder}/bin/launcher"), "");
    }
    let manager = LspManagerState { servers_dir: Some(dir.path().to_path_buf()), ..Default::default() };
    (dir, manager)
}

fn names(folders: &[PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = folders.iter().map(|folder| folder.file_name().unwrap().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Polls until nothing is left to delete, and returns what failed.
fn finish(manager: &mut LspManagerState) -> Vec<(String, String)> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut failed = Vec::new();
    while manager.busy() {
        assert!(Instant::now() < deadline, "the removal never ends");
        failed.extend(manager.poll_removals(|_| false));
        std::thread::sleep(Duration::from_millis(5));
    }
    failed
}

#[test]
fn only_the_versions_of_that_server_are_its_folders() {
    let jdtls = server("jdtls");
    let current = format!("jdtls-{}", jdtls.install.version);
    let (dir, manager) = manager_with(&[&current, "jdtls-0.9.0", "jdtls-extras-1.0", "jdtls", "kotlin-language-server-1.3.13"]);
    test_support::write_file(dir.path(), "jdtls-1.0.zip", "");

    let mut both = vec!["jdtls-0.9.0".to_string(), current];
    both.sort();
    assert_eq!(names(&manager.installed_folders(&jdtls)), both);
    assert_eq!(names(&manager.old_folders(&jdtls)), ["jdtls-0.9.0"]);
}

/// `version_folders` tells a version by the digit it begins with.
#[test]
fn every_pinned_version_is_found_again_once_installed() {
    for server in test_support::languages().server_installs() {
        let folder = format!("{}-{}", server.folder_name(), server.install.version);
        let (_dir, manager) = manager_with(&[&folder]);
        assert_eq!(names(&manager.installed_folders(&server)), [folder]);
        assert!(manager.old_folders(&server).is_empty());
    }
}

/// A test that names no folder must not reach the one of whoever runs it.
#[test]
fn a_test_without_a_folder_of_its_own_finds_nothing_to_delete() {
    assert_eq!(LspManagerState::default().servers_dir(), None);
}

#[test]
fn a_folder_is_deleted_only_once_nothing_runs_from_it() {
    let jdtls = server("jdtls");
    let (dir, mut manager) = manager_with(&["jdtls-0.9.0", "jdtls-0.8.0"]);
    let folder = dir.path().join("jdtls-0.9.0");
    manager.remove(&jdtls, vec![folder.clone()]);

    for _ in 0..3 {
        assert!(manager.poll_removals(|used| used == folder).is_empty());
    }
    assert!(folder.exists());
    assert!(manager.removing(&jdtls) && manager.busy());
    assert!(!manager.removing(&server("jedi")));

    assert!(finish(&mut manager).is_empty());
    assert!(!folder.exists());
    assert!(dir.path().join("jdtls-0.8.0").exists(), "only what was asked for goes");
}

/// The install would write into the folder that is being deleted.
#[test]
fn nothing_is_installed_while_its_copy_is_being_deleted() {
    let jdtls = server("jdtls");
    let (dir, mut manager) = manager_with(&["jdtls-0.9.0"]);
    manager.remove(&jdtls, vec![dir.path().join("jdtls-0.9.0")]);
    manager.install(jdtls.clone(), Vec::new(), jdtls.install.version.clone());
    assert!(!manager.installing("jdtls"));
}

#[test]
fn what_cannot_be_deleted_is_told_with_the_servers_name() {
    let jdtls = server("jdtls");
    let (dir, mut manager) = manager_with(&[]);
    manager.remove(&jdtls, vec![dir.path().join("jdtls-0.9.0")]);
    let failed = finish(&mut manager);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, jdtls.display_name());
    assert!(failed[0].1.contains("jdtls-0.9.0"), "{failed:?}");
}
