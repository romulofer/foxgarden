
use super::*;

#[test]
fn open_settings_opens_the_dialog() {
    let mut state = LspServersState::default();
    assert!(!state.settings_open);
    state.open_settings(&LspSettings::default(), None, test_support::languages());
    assert!(state.settings_open);
}

/// Opening with no runtime home configured is what kicks the scan that
/// fills the field in; opening with one already set must not, since that
/// scan's result overwrites the field. A server with no host runtime never
/// scans.
#[test]
fn opening_scans_for_a_runtime_only_when_its_home_is_blank() {
    let mut state = LspServersState::default();
    state.open_settings(&LspSettings::default(), None, test_support::languages());
    assert!(state.manager.detecting_runtime_home("jdtls"));
    assert!(!state.manager.detecting_runtime_home("kotlin-language-server"));

    let mut state = LspServersState::default();
    let mut settings = LspSettings::default();
    *settings.runtime_home_mut("jdtls") = "/usr/lib/jvm/java-21".to_string();
    state.open_settings(&settings, None, test_support::languages());
    assert!(!state.manager.detecting_runtime_home("jdtls"));
}

#[test]
fn a_scan_that_found_nothing_is_what_shows_the_missing_runtime_note() {
    let mut state = LspServersState::default();
    assert!(!state.no_runtime_found.contains("jdtls"));
    state.record_runtime_detection("jdtls".to_string(), false);
    assert!(state.no_runtime_found.contains("jdtls"));
    state.record_runtime_detection("jdtls".to_string(), true);
    assert!(!state.no_runtime_found.contains("jdtls"));
}

#[test]
fn recording_a_check_result_keeps_the_two_servers_separate() {
    let mut state = LspServersState::default();
    state.record_latest_version("jdtls".to_string(), Ok("1.60.0".to_string()));
    assert_eq!(state.latest_version("jdtls"), Some(&Ok("1.60.0".to_string())));
    assert!(state.latest_version("kotlin-language-server").is_none());
}

/// A later check replaces the earlier answer rather than accumulating
/// stale ones — the dialog only ever shows the most recent.
#[test]
fn a_later_check_replaces_the_previous_result() {
    let mut state = LspServersState::default();
    state.record_latest_version("jdtls".to_string(), Err("offline".to_string()));
    state.record_latest_version("jdtls".to_string(), Ok("1.60.0".to_string()));
    assert_eq!(state.latest_version("jdtls"), Some(&Ok("1.60.0".to_string())));
}

#[test]
fn a_bare_name_is_found_on_the_path_and_a_missing_one_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let tool = dir.path().join("jedi-language-server");
    std::fs::write(&tool, "").unwrap();
    let path_var = std::env::join_paths([other.path(), dir.path()]).unwrap();

    assert_eq!(find_program_in(Path::new("jedi-language-server"), Some(&path_var)), Some(tool));
    assert_eq!(find_program_in(Path::new("absent-server"), Some(&path_var)), None);
    assert_eq!(find_program_in(Path::new("jedi-language-server"), None), None);
}

#[test]
fn a_path_to_a_file_is_found_only_when_the_file_exists() {
    let dir = tempfile::tempdir().unwrap();
    let tool = dir.path().join("server");
    std::fs::write(&tool, "").unwrap();

    assert_eq!(find_program_in(&tool, None), Some(tool.clone()));
    assert_eq!(find_program_in(&dir.path().join("missing"), None), None);
}

/// A server that names a program is looked for by the dialog; one that is only
/// ever installed (jdtls, Kotlin) is not.
#[test]
fn opening_looks_for_the_servers_that_name_a_program() {
    let mut state = LspServersState::default();
    state.open_settings(&LspSettings::default(), None, test_support::languages());
    let ids: Vec<&str> = state.provided.iter().map(|p| p.server.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "jedi",
            "typescript-language-server",
            "vscode-html-language-server",
            "vscode-css-language-server",
            "svelte-language-server",
            "lua-language-server",
            "marksman",
            "vscode-json-language-server",
            "bash-language-server"
        ]
    );
    assert_eq!(state.provided[0].default_binary, PathBuf::from("jedi-language-server"));
}

#[cfg(unix)]
#[test]
fn a_server_in_the_projects_environment_is_what_the_dialog_reports() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join(".venv/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("python"), "").unwrap();
    std::fs::write(bin.join("jedi-language-server"), "").unwrap();

    let mut state = LspServersState::default();
    state.open_settings(&LspSettings::default(), Some(dir.path()), test_support::languages());
    assert_eq!(state.provided[0].default_binary, bin.join("jedi-language-server"));
}

/// The copy installed in the dialog is what the project starts from, unless the
/// project has its own.
#[cfg(unix)]
#[test]
fn the_dialog_knows_which_servers_are_the_projects_own() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("node_modules/.bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("svelteserver"), "").unwrap();

    let mut state = LspServersState::default();
    state.open_settings(&LspSettings::default(), Some(dir.path()), test_support::languages());
    let own: Vec<&str> = state.provided.iter().filter(|p| p.is_projects_own).map(|p| p.server.id.as_str()).collect();
    assert_eq!(own, ["svelte-language-server"]);
}

/// The state after the web servers were installed into `dir`, and an older
/// version of them before.
fn with_web_servers_installed(dir: &Path) -> (LspServersState, LspSettings, ServerInstallHandle) {
    let mut state = LspServersState::default();
    let mut settings = LspSettings::default();
    state.open_settings(&settings, None, test_support::languages());
    state.manager.servers_dir = Some(dir.to_path_buf());
    let html = state.installers.iter().find(|server| server.id() == "vscode-html-language-server").unwrap().clone();
    let folder = format!("{}-{}", html.folder_name(), html.install.version);
    for server in std::iter::once(&html).chain(&state.companions(&html)) {
        let launcher = test_support::write_file(dir, &format!("{folder}/{}", server.id()), "");
        settings.apply_installed(&crate::lsp_manager::Installed {
            server: server.id().to_string(),
            version: server.install.version.clone(),
            binary: launcher,
            is_found_by_name: true,
        });
    }
    test_support::write_file(dir, &format!("{}-0.0.1/old", html.folder_name()), "");
    (state, settings, html)
}

/// Deletes what is to be deleted and returns the folders that are left.
fn folders_left(state: &mut LspServersState, dir: &Path) -> usize {
    let installers = state.installers.clone();
    while installers.iter().any(|server| state.manager.removing(server)) {
        assert_eq!(state.manager.poll_removals(|_| false), []);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::fs::read_dir(dir).unwrap().count()
}

#[test]
fn uninstalling_takes_every_version_and_the_servers_of_the_same_packages() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut settings, html) = with_web_servers_installed(dir.path());
    assert!(settings.installed_launcher("vscode-css-language-server").is_some());

    let mut gone = state.uninstall(&html, &mut settings);
    gone.sort();
    assert_eq!(gone, ["vscode-css-language-server", "vscode-html-language-server", "vscode-json-language-server"]);
    for id in &gone {
        assert_eq!(settings.servers[id], Default::default());
    }
    assert_eq!(folders_left(&mut state, dir.path()), 0);
}

#[test]
fn an_install_deletes_the_older_versions_no_server_is_set_to() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut settings, html) = with_web_servers_installed(dir.path());
    let old = dir.path().join(format!("{}-0.0.1/old", html.folder_name()));

    *settings.fields_for("jedi").0 = old.display().to_string();
    state.remove_old_versions(html.id(), &settings);
    assert!(!state.manager.removing(&html), "a path in the settings leads there");

    settings.fields_for("jedi").0.clear();
    state.remove_old_versions(html.id(), &settings);
    assert_eq!(folders_left(&mut state, dir.path()), 1);
    assert!(!old.exists());
    assert!(settings.installed_launcher(html.id()).is_some(), "the new one stays");
}
