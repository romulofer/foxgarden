//! Servers installed the way Settings > Language Servers… does, started in a
//! project that has none of its own.

use std::time::{Duration, Instant};

use fg_core::Document;

use super::{completion_labels, sync_until_ready};
use crate::lsp_manager;
use crate::lsp_settings::LspSettings;
use crate::lsp_state::LspState;

/// Installs `server_id` (from the network) and returns what completes at the
/// end of `source` in `file`.
fn completions_of_an_installed_server(server_id: &str, file: &str, source: &str) -> Vec<String> {
    let install_dir = test_support::tempdir();
    let installers = test_support::languages().server_installs();
    let server = installers.iter().find(|server| server.id() == server_id).expect("can be installed");
    let installed = lsp_manager::install_into(install_dir.path(), server, &[], &|_| {}).expect("installs");
    let mut settings = LspSettings { enabled: true, ..Default::default() };
    installed.iter().for_each(|installed| settings.apply_installed(installed));

    let dir = test_support::tempdir();
    let mut doc = Document::open(test_support::write_file(dir.path(), file, source), test_support::languages()).unwrap();
    let mut state = LspState::default();
    sync_until_ready(&mut state, server_id, &settings, dir.path(), &mut doc, test_support::languages());
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let rx = state
            .request_completion(&mut doc, source.len(), crate::lsp_state::CompletionTrigger::Character("."))
            .expect("a Ready session accepts the request");
        let answer = rx.recv_timeout(Duration::from_secs(60)).expect("the server answers").expect("the server replies");
        // The Lua server answers nothing before it has read the project.
        if !answer.is_null() || Instant::now() > deadline {
            return completion_labels(answer);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn assert_offers(server_id: &str, file: &str, source: &str, wanted: &str) {
    let labels = completions_of_an_installed_server(server_id, file, source);
    assert!(labels.iter().any(|label| label.starts_with(wanted)), "no `{wanted}` among {labels:?}");
}

#[test]
#[ignore = "installs a server from npm"]
fn an_installed_typescript_server_completes_in_a_project_without_one() {
    assert_offers("typescript-language-server", "app.js", "const word = 'a';\nword.", "toUpperCase");
}

#[test]
#[ignore = "installs a server from npm"]
fn an_installed_css_server_completes_in_a_project_without_one() {
    assert_offers("vscode-css-language-server", "site.css", "a { color", "color");
}

#[test]
#[ignore = "installs a server from npm"]
fn an_installed_html_server_completes_in_a_project_without_one() {
    assert_offers("vscode-html-language-server", "index.html", "<sect", "section");
}

#[test]
#[ignore = "installs a server from npm"]
fn an_installed_svelte_server_completes_in_a_project_without_one() {
    assert_offers("svelte-language-server", "App.svelte", "<sect", "section");
}

#[test]
#[ignore = "installs a server from PyPI"]
fn an_installed_jedi_completes_in_a_project_without_one() {
    assert_offers("jedi", "app.py", "word = 'a'\nword.", "upper");
}

#[test]
#[ignore = "downloads the Lua server"]
fn an_installed_lua_server_completes_in_a_project_without_one() {
    assert_offers("lua-language-server", "main.lua", "local t = { width = 1 }\nprint(t.", "width");
}

#[test]
#[ignore = "installs a server from npm"]
fn an_installed_json_server_completes_in_a_project_without_one() {
    assert_offers("vscode-json-language-server", "package.json", "{ \"depend", "dependencies");
}

#[test]
#[ignore = "installs a server from npm"]
fn an_installed_bash_server_completes_a_scripts_functions() {
    assert_offers("bash-language-server", "deploy", "#!/usr/bin/env bash\nbuild_image() {\n  ls\n}\nbuild_im", "build_image");
}

#[test]
#[ignore = "downloads the Markdown server"]
fn an_installed_marksman_completes_the_headings_a_link_may_lead_to() {
    assert_offers("marksman", "notes.md", "# Some title\n\n## Sub part\n\nSee [it](#su", "Sub part");
}

#[test]
#[ignore = "installs a server from npm"]
fn an_installed_css_server_completes_in_a_less_file() {
    assert_offers("vscode-css-language-server", "site.less", ".a { color: dark", "darken");
}
