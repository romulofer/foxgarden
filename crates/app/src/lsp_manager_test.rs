
use super::*;

fn server(id: &str) -> ServerInstallHandle {
    test_support::languages()
        .server_installs()
        .into_iter()
        .find(|server| server.id() == id)
        .unwrap_or_else(|| panic!("no installable server {id}"))
}

fn all_servers() -> Vec<ServerInstallHandle> {
    test_support::languages().server_installs()
}

#[test]
fn launcher_paths_match_each_artifacts_real_layout() {
    let launcher = |id: &str| server(id).install.launcher.iter().collect::<PathBuf>();
    assert_eq!(
        launcher("kotlin-language-server"),
        Path::new("server").join("bin").join("kotlin-language-server")
    );
    assert_eq!(launcher("jdtls"), Path::new("bin").join("jdtls"));
}

/// Only the pinned version can actually be installed — asking for
/// anything else must fail loudly rather than silently installing the
/// wrong bytes under the requested version's label.
#[test]
fn install_sync_rejects_a_version_that_is_not_the_pinned_one() {
    let jdtls = server("jdtls");
    let error = install_sync(&jdtls, "0.0.1", &|_| {}).expect_err("not pinned");
    assert!(error.contains(&jdtls.install.version), "{error}");
    assert!(error.contains("0.0.1"), "{error}");
}

#[test]
fn latest_tag_reads_a_release_response() {
    let json = serde_json::json!({ "tag_name": "1.3.13" });
    assert_eq!(latest_tag_from_response(&json).as_deref(), Some("1.3.13"));
}

#[test]
fn latest_tag_reads_a_tag_list_and_strips_the_v_prefix() {
    let json = serde_json::json!([{ "name": "v1.60.0" }, { "name": "v1.59.0" }]);
    assert_eq!(latest_tag_from_response(&json).as_deref(), Some("1.60.0"));
}

#[test]
fn latest_tag_skips_a_leading_non_version_tag() {
    // A real hazard for jdt.ls, whose tag list is not guaranteed to
    // lead with a release tag.
    let json = serde_json::json!([{ "name": "hackathon_zrh" }, { "name": "v1.60.0" }]);
    assert_eq!(latest_tag_from_response(&json).as_deref(), Some("1.60.0"));
}

#[test]
fn latest_tag_on_an_unusable_response_is_none() {
    assert!(latest_tag_from_response(&serde_json::json!({})).is_none());
    assert!(latest_tag_from_response(&serde_json::json!([])).is_none());
}

/// Installing an update must not build into the directory a working
/// install is currently being run out of.
#[test]
fn install_dirs_are_per_server_and_per_version() {
    assert_ne!(install_dir("jdtls", "1.60.0"), install_dir("jdtls", "1.59.0"));
    assert_ne!(install_dir("jdtls", "1.60.0"), install_dir("kotlin-language-server", "1.60.0"));
}

fn zip_with(entry: &str, contents: &[u8]) -> Vec<u8> {
    use std::io::Write;

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file(entry, zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(contents).unwrap();
    zip.finish().unwrap().into_inner()
}

fn companion(zip_entry: Option<&str>) -> CompanionFile {
    CompanionFile {
        download_url: "https://example.invalid/plugin.vsix".to_string(),
        sha256: String::new(),
        zip_entry: zip_entry.map(str::to_string),
        file_name: "plugin.jar".to_string(),
    }
}

/// java-debug ships inside a `.vsix`: the companion is one entry of the
/// download, not the download itself.
#[test]
fn a_companion_named_by_zip_entry_is_taken_out_of_its_download() {
    let vsix = zip_with("extension/server/plugin.jar", b"the jar");
    let bytes = companion_bytes(&companion(Some("extension/server/plugin.jar")), vsix).expect("has the entry");
    assert_eq!(bytes, b"the jar");
}

#[test]
fn a_companion_without_a_zip_entry_is_the_download_itself() {
    let bytes = companion_bytes(&companion(None), b"the jar".to_vec()).expect("as is");
    assert_eq!(bytes, b"the jar");
}

#[test]
fn a_missing_companion_entry_names_what_was_missing() {
    let vsix = zip_with("extension/other.jar", b"x");
    let error = companion_bytes(&companion(Some("extension/server/plugin.jar")), vsix).expect_err("no such entry");
    assert!(error.contains("extension/server/plugin.jar"), "{error}");
}

/// Every server must pin a checksum: an empty one would make
/// `fetch_verified` refuse every download.
#[test]
fn every_installable_server_pins_its_download_and_companions() {
    for server in all_servers() {
        let install = &server.install;
        assert!(install.download_url.starts_with("https://"), "{}", server.id());
        assert_eq!(install.sha256.len(), 64, "{}", server.id());
        for companion in &install.companions {
            assert!(companion.download_url.starts_with("https://"), "{}", companion.file_name);
            assert_eq!(companion.sha256.len(), 64, "{}", companion.file_name);
        }
    }
}

/// End-to-end against the real pinned downloads (network, ~140 MB, hence
/// `#[ignore]`): each verifies against its pin, extracts with the launcher
/// exactly where the contribution claims, and its companions land beside it.
/// Goes through `install_pinned`'s parts rather than `install_sync`, which
/// would also need a JDK 21 for jdt.ls' prerequisite check.
#[test]
#[ignore = "downloads every pinned server"]
fn pinned_downloads_verify_and_extract_with_the_launcher_at_its_documented_path() {
    for server in all_servers() {
        let dir = test_support::tempdir();
        let install = &server.install;
        let archive = fetch_verified(server.display_name(), &install.download_url, &install.sha256).expect("verifies");
        match install.archive {
            ArchiveKind::TarGz => extract_tar_gz(&archive, dir.path()),
            ArchiveKind::Zip => extract_zip(&archive, dir.path()),
        }
        .expect("extracts");

        let launcher = dir.path().join(install.launcher.iter().collect::<PathBuf>());
        assert!(launcher.is_file(), "{}", launcher.display());
        for companion in &install.companions {
            let downloaded =
                fetch_verified(&companion.file_name, &companion.download_url, &companion.sha256).expect("verifies");
            let bytes = companion_bytes(companion, downloaded).expect("has the entry");
            assert!(bytes.starts_with(b"PK"), "{} must be a jar", companion.file_name);
        }
    }
}

#[test]
fn state_starts_idle() {
    let state = LspManagerState::default();
    assert!(!state.busy());
    for server in all_servers() {
        assert!(!state.installing(server.id()));
        assert!(!state.checking(server.id()));
        assert!(state.status(server.id()).is_none());
    }
}

/// A second click while an install is already running must be ignored,
/// not start a competing job over the same directory. The already-
/// running job is faked (a channel nobody sends on) rather than started
/// for real — the point under test is the guard, and a real install
/// would clone from the network.
#[test]
fn install_ignores_a_second_click_while_one_is_already_running() {
    let mut state = LspManagerState::default();
    let (tx, rx) = channel::<InstallEvent>();
    state.installs.insert(
        "jdtls".to_string(),
        InstallJob {
            rx,
            status: "Building…".to_string(),
        },
    );

    state.install(server("jdtls"), "1.60.0".to_string());

    assert_eq!(state.installs.len(), 1);
    assert_eq!(state.status("jdtls"), Some("Building…"));
    drop(tx);
}

#[test]
fn poll_installs_reports_progress_in_place_and_only_removes_a_finished_job() {
    let mut state = LspManagerState::default();
    let (tx, rx) = channel();
    state.installs.insert(
        "jdtls".to_string(),
        InstallJob {
            rx,
            status: "Starting…".to_string(),
        },
    );

    tx.send(InstallEvent::Progress("Cloning…".to_string())).unwrap();
    assert!(state.poll_installs().is_empty());
    assert_eq!(state.status("jdtls"), Some("Cloning…"));

    let installed = Installed {
        server: "jdtls".to_string(),
        version: "1.60.0".to_string(),
        binary: PathBuf::from("/tmp/jdtls"),
    };
    tx.send(InstallEvent::Progress("Building…".to_string())).unwrap();
    tx.send(InstallEvent::Finished(Ok(installed.clone()))).unwrap();

    assert_eq!(state.poll_installs(), vec![("jdtls".to_string(), Ok(installed))]);
    assert!(!state.installing("jdtls"));
    assert!(!state.busy());
}
