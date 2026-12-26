use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::super::show;
use super::*;
use crate::pinned_download::sha256_hex;

fn manifest(version: &str) -> String {
    format!(
        "id = \"ini-lang\"\nname = \"INI files\"\nversion = \"{version}\"\nschema_version = 1\n\n\
         [[languages]]\nid = \"ini\"\ndisplay_name = \"INI\"\nfile_extensions = [\"ini\"]\n"
    )
}

/// The extension in an archive, as a project's download has it.
fn archive(version: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("ini-lang-main/extension.toml", zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(manifest(version).as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

/// Serves an index at `/index.json` that offers `archive` by `sha256`, and the
/// archive at any other path. Returns the index's address.
fn served(version: &str, archive: Vec<u8>, sha256: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let index = format!(
        r#"{{"extensions": [{{"id": "ini-lang", "name": "INI files", "version": "{version}",
            "description": "Colors for INI", "url": "{base}/ini.zip", "sha256": "{sha256}"}}, {{"id": "torn"}}]}}"#
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap();
            let wants_index = String::from_utf8_lossy(&request[..read]).starts_with("GET /index.json");
            let body = if wants_index { index.as_bytes() } else { &archive };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body)).unwrap();
        }
    });
    format!("{base}/index.json")
}

type Dialog = Harness<'static, ExtensionsState>;

fn dialog(root: &std::path::Path, address: String) -> Dialog {
    let installed = fg_languages::installed_extensions(root);
    let mut state = ExtensionsState::new(Vec::new(), installed, &[], Vec::new(), Some(root.to_path_buf()));
    state.offered.address = address;
    state.open();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .build_ui_state(|ui, state: &mut ExtensionsState| show(ui, state), state);
    harness.run();
    harness
}

/// Clicks `label` and waits for what that has started.
fn click(dialog: &mut Dialog, label: &str) {
    dialog.get_by_label(label).click();
    dialog.step();
    let end = Instant::now() + Duration::from_secs(20);
    while (dialog.state().offered.loading.is_some() || dialog.state().offered.installing.is_some()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
        dialog.step();
    }
    dialog.run();
}

#[test]
fn an_extension_of_the_index_is_found_and_installed() {
    let root = tempfile::tempdir().unwrap();
    let archive = archive("0.2.0");
    let sha256 = sha256_hex(&archive);
    let mut dialog = dialog(root.path(), served("0.2.0", archive, &sha256));
    assert!(dialog.query_by_label("INI files").is_none(), "nothing is asked for before a click");

    click(&mut dialog, t().extensions.load_index);
    assert!(dialog.query_by_label(&msg::extension_index_left_out(1)).is_some());
    click(&mut dialog, "INI files");
    assert!(dialog.query_by_label("Colors for INI").is_some());
    click(&mut dialog, t().extensions.install);

    assert_eq!(dialog.state().notice, None);
    assert!(root.path().join("ini-lang").join(fg_languages::MANIFEST_FILE).is_file());
    assert!(dialog.query_by_label(t().extensions.pending_install).is_some());
    assert!(dialog.query_by_label(t().extensions.install).is_none());
    assert!(dialog.state().restart_required());
}

#[test]
fn a_later_version_replaces_the_installed_one() {
    let root = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join(fg_languages::MANIFEST_FILE), manifest("0.1.0")).unwrap();
    fg_languages::install_from(source.path(), root.path()).unwrap();
    let archive = archive("0.2.0");
    let sha256 = sha256_hex(&archive);
    let mut dialog = dialog(root.path(), served("0.2.0", archive, &sha256));

    click(&mut dialog, t().extensions.load_index);
    click(&mut dialog, &msg::update_extension("0.2.0"));

    assert_eq!(dialog.state().entries.len(), 1);
    assert!(dialog.query_by_label("ini-lang · 0.2.0").is_some());
    assert!(dialog.query_by_label(&msg::update_extension("0.2.0")).is_none());
}

#[test]
fn an_archive_with_another_checksum_is_not_installed() {
    let root = tempfile::tempdir().unwrap();
    let mut dialog = dialog(root.path(), served("0.2.0", archive("0.2.0"), &"0".repeat(64)));

    click(&mut dialog, t().extensions.load_index);
    click(&mut dialog, "INI files");
    click(&mut dialog, t().extensions.install);

    assert!(dialog.state().notice.as_ref().is_some_and(|notice| notice.contains("checksum")));
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    assert!(!dialog.state().restart_required());
}

#[test]
fn an_address_that_is_no_index_says_so_and_a_built_in_extension_is_not_offered() {
    let root = tempfile::tempdir().unwrap();
    let mut dialog = dialog(root.path(), "http://example.org/index.json".to_string());
    click(&mut dialog, t().extensions.load_index);
    assert!(dialog.state().notice.as_ref().is_some_and(|notice| notice.contains("https")));

    let mut state = ExtensionsState::new(fg_languages::shipped_extensions(), Vec::new(), &[], Vec::new(), None);
    let text = format!(
        r#"{{"extensions": [{{"id": "spring", "version": "99.0", "url": "https://x/s.zip", "sha256": "{}"}}]}}"#,
        "0".repeat(64)
    );
    state.offered.extensions = fg_languages::read_index(&text).unwrap().0;
    assert_eq!(state.offered.extensions.len(), 1);
    assert!(state.installable("spring").is_none());
}
