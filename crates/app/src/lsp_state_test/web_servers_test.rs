//! Against the real servers of TypeScript, HTML, CSS and Svelte.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fg_core::{Document, Severity};

use super::{completion_labels, noop_waker, sync_until_ready};
use crate::file_watch::ChangedFiles;
use crate::lsp_settings::LspSettings;
use crate::lsp_state::*;
use crate::style::indent::IndentSettings;

/// A scratch project whose `node_modules` is the one at
/// `FOXGARDEN_NODE_MODULES` (an npm install of `typescript`,
/// `typescript-language-server` and `vscode-langservers-extracted`), so the
/// servers are found the way a real project finds them: with no setting.
#[cfg(unix)]
fn project_with_node_modules() -> tempfile::TempDir {
    let node_modules = PathBuf::from(std::env::var("FOXGARDEN_NODE_MODULES").expect("FOXGARDEN_NODE_MODULES names an npm install's node_modules"));
    let dir = test_support::tempdir();
    std::os::unix::fs::symlink(node_modules, dir.path().join("node_modules")).unwrap();
    dir
}

/// Types `text` at the end of `source` in `file`, waits for the server named
/// `server_id`, and returns the completion labels there.
#[cfg(unix)]
fn completions_after_typing(dir: &Path, file: &str, source: &str, server_id: &str) -> Vec<String> {
    let path = test_support::write_file(dir, file, source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    };
    let mut state = LspState::default();
    sync_until_ready(&mut state, server_id, &settings, dir, &mut doc, test_support::languages());
    let rx = state
        .request_completion(&mut doc, source.len(), crate::lsp_state::CompletionTrigger::Character("."))
        .expect("a Ready session accepts the request");
    let value = rx.recv_timeout(Duration::from_secs(60)).expect("the server answers").expect("the server replies");
    completion_labels(value)
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn typescript_completion_against_a_real_server_returns_the_receivers_own_members() {
    let dir = project_with_node_modules();
    let labels = completions_after_typing(
        dir.path(),
        "app.ts",
        "class Greeter {\n  hello() { return 1; }\n  goodbye() { return 2; }\n}\nconst g = new Greeter();\ng.",
        "typescript-language-server",
    );
    for member in ["hello", "goodbye"] {
        assert!(labels.iter().any(|l| l == member), "no `{member}` among {labels:?}");
    }
}

/// The item `label` of the completion at the end of `doc`, asked for until the
/// server offers it.
#[cfg(unix)]
fn completion_item_at_the_end(state: &mut LspState, doc: &mut Document, label: &str) -> lsp_types::CompletionItem {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let end = doc.buffer.len_bytes();
        let value = state
            .request_completion(doc, end, crate::lsp_state::CompletionTrigger::Typing)
            .expect("a Ready session accepts the request")
            .recv_timeout(Duration::from_secs(60))
            .expect("the server answers")
            .expect("the server replies");
        let items = match serde_json::from_value(value).expect("a completion reply") {
            Some(lsp_types::CompletionResponse::Array(items)) => items,
            Some(lsp_types::CompletionResponse::List(list)) => list.items,
            None => Vec::new(),
        };
        if let Some(item) = items.into_iter().find(|item| item.label == label) {
            return item;
        }
        assert!(Instant::now() < deadline, "`{label}` is never offered");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A name exported by another file: the list says where it comes from, and
/// only resolving the accepted item gives its `import`.
#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn a_typescript_auto_import_against_a_real_server_comes_from_resolving_the_item() {
    let dir = project_with_node_modules();
    let root = dir.path();
    test_support::write_file(root, "tsconfig.json", "{}");
    test_support::write_file(root, "api.ts", "export function getTasksFromApi() { return []; }\n");
    let source = "const a = 1;\n\ngetTasksFr";
    let path = test_support::write_file(root, "main.ts", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    };
    let mut state = LspState::default();
    sync_until_ready(&mut state, "typescript-language-server", &settings, root, &mut doc, test_support::languages());
    let deadline = Instant::now() + Duration::from_secs(60);
    let item = completion_item_at_the_end(&mut state, &mut doc, "getTasksFromApi");
    assert!(item.additional_text_edits.is_none(), "the list itself carries no import");

    let before_word = &source[..source.len() - "getTasksFr".len()];
    state.resolve_completion(&doc, &item, before_word);
    let accepted = format!("{before_word}getTasksFromApi()");
    let resolved = loop {
        if let Some(resolved) = state.take_resolved_completion(&doc.path, &accepted) {
            break resolved;
        }
        assert!(Instant::now() < deadline, "the import never arrives");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(resolved.new_text.starts_with("import { getTasksFromApi } from "), "{}", resolved.new_text);
    assert!(resolved.new_text.ends_with(&accepted), "{}", resolved.new_text);
}

/// Two items accepted before either import is in the buffer: both get theirs.
#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn typescript_auto_imports_accepted_in_a_row_against_a_real_server_are_both_kept() {
    let dir = project_with_node_modules();
    let root = dir.path();
    test_support::write_file(root, "tsconfig.json", "{}");
    test_support::write_file(root, "api.ts", "export function getTasksFromApi(n: number) { return n; }\n");
    test_support::write_file(root, "user.ts", "export const currentUserId = 1;\n");
    let before_word = "const a = 1;\n\n";
    let path = test_support::write_file(root, "main.ts", &format!("{before_word}getTasksFr"));
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    };
    let mut state = LspState::default();
    sync_until_ready(&mut state, "typescript-language-server", &settings, root, &mut doc, test_support::languages());

    let first = completion_item_at_the_end(&mut state, &mut doc, "getTasksFromApi");
    state.resolve_completion(&doc, &first, before_word);
    let before_second = format!("{before_word}getTasksFromApi(");
    doc.buffer.replace(ropey::Rope::from_str(&format!("{before_second}currentUs")));
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    let second = completion_item_at_the_end(&mut state, &mut doc, "currentUserId");
    state.resolve_completion(&doc, &second, &before_second);

    let accepted = format!("{before_second}currentUserId)");
    let mut text = accepted.clone();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !(text.contains("import { getTasksFromApi } from ") && text.contains("import { currentUserId } from ")) {
        if let Some(resolved) = state.take_resolved_completion(&doc.path, &text) {
            text = resolved.new_text;
        }
        assert!(Instant::now() < deadline, "an import never arrives: {text}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(text.ends_with(&accepted), "{text}");
    assert_eq!(text.matches("import ").count(), 2, "{text}");
}

/// `PLAN.md`, "Found while testing 0.3.0": a repeated import, constant and
/// function are errors only the server knows about.
#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn typescript_duplicate_declarations_against_a_real_server_are_errors() {
    let dir = project_with_node_modules();
    let root = dir.path();
    test_support::write_file(root, "api.ts", "export const x = 1;\n");
    let source = "import { x } from './api';\nimport { x } from './api';\nconst API_URL = 1;\nconst API_URL = 2;\nfunction getTasks() {}\nfunction getTasks() {}\n";
    let path = test_support::write_file(root, "main.ts", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    };
    let mut state = LspState::default();
    sync_until_ready(&mut state, "typescript-language-server", &settings, root, &mut doc, test_support::languages());
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        state.sync(&settings, Some(root), std::slice::from_mut(&mut doc), test_support::languages(), &noop_waker());
        let mut lines: Vec<usize> = doc
            .lsp_diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| source[..d.range.start].matches('\n').count())
            .collect();
        lines.sort_unstable();
        lines.dedup();
        if lines == [0, 1, 2, 3, 4, 5] {
            break;
        }
        assert!(Instant::now() < deadline, "errors only on lines {lines:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Only a server that is asked for diagnostics needs telling, so this one is
/// for TypeScript 7 (`typescript-language-server` watches the disk itself).
#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of TypeScript 7; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn typescript_errors_from_a_file_changed_on_disk_against_a_real_server_show_without_an_edit() {
    let dir = project_with_node_modules();
    let root = dir.path();
    test_support::write_file(root, "tsconfig.json", r#"{"compilerOptions":{"strict":true},"include":["*.ts"]}"#);
    let util = test_support::write_file(root, "util.ts", "export const x: number = 1;\n");
    let path = test_support::write_file(root, "main.ts", "import { x } from './util';\nexport const y: number = x;\n");
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    };
    let mut state = LspState::default();
    sync_until_ready(&mut state, "typescript-language-server", &settings, root, &mut doc, test_support::languages());
    let sync_until = |doc: &mut Document, state: &mut LspState, done: &dyn Fn(&LspState, &Document) -> bool, what: &str| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(state, doc) {
            assert!(Instant::now() < deadline, "{what}: {:?}", doc.lsp_diagnostics);
            state.sync(&settings, Some(root), std::slice::from_mut(doc), test_support::languages(), &noop_waker());
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let answered = |state: &LspState, _: &Document| {
        matches!(&state.servers["typescript-language-server"],
            Slot::Ready { pull_diagnostics: Some(pull), .. } if pull.has_answered_everything())
    };
    sync_until(&mut doc, &mut state, &answered, "the first answer never came");
    assert!(doc.lsp_diagnostics.is_empty(), "{:?}", doc.lsp_diagnostics);

    std::fs::write(&util, "export const x: string = 'a';\n").unwrap();
    state.files_changed_on_disk(&ChangedFiles::from([(util, false)]));
    sync_until(&mut doc, &mut state, &|_, doc| !doc.lsp_diagnostics.is_empty(), "the new error never showed");
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn css_completion_against_a_real_server_offers_properties() {
    let dir = project_with_node_modules();
    let labels = completions_after_typing(dir.path(), "style.css", ".card {\n  col", "vscode-css-language-server");
    assert!(labels.iter().any(|l| l == "color"), "no `color` among {} completions", labels.len());
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn html_completion_against_a_real_server_offers_tags() {
    let dir = project_with_node_modules();
    let labels = completions_after_typing(dir.path(), "index.html", "<html>\n  <bo", "vscode-html-language-server");
    assert!(labels.iter().any(|l| l == "body"), "no `body` among {} completions", labels.len());
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of svelte-language-server and typescript; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn svelte_completion_against_a_real_server_offers_html_tags() {
    let dir = project_with_node_modules();
    let labels = completions_after_typing(dir.path(), "App.svelte", "<script>\n  let n = 0;\n</script>\n\n<di", "svelte-language-server");
    assert!(labels.iter().any(|l| l == "div"), "no `div` among {} completions", labels.len());
}

/// `source` in `file`, formatted by the server named `server_id`.
#[cfg(unix)]
fn formatted_by(dir: &Path, file: &str, source: &str, server_id: &str) -> String {
    let path = test_support::write_file(dir, file, source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings { enabled: true, ..Default::default() };
    let mut state = LspState::default();
    sync_until_ready(&mut state, server_id, &settings, dir, &mut doc, test_support::languages());
    let indent = IndentSettings { width: 3, ..IndentSettings::default() };
    let rx = state.request_formatting(&mut doc, indent).expect("the server offers to format");
    let reply = rx.recv_timeout(Duration::from_secs(60)).expect("the server answers").expect("the server replies");
    let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(reply).expect("a list of edits");
    crate::workspace_edit::apply_text_edits(source, &edits).unwrap()
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn the_web_servers_format_with_the_indentation_they_are_given() {
    for (file, source, server_id, expected) in [
        ("a.ts", "function a(){\nreturn  1\n}\n", "typescript-language-server", "function a() {\n   return 1\n}\n"),
        ("a.html", "<ul><li>a</li></ul>\n", "vscode-html-language-server", "<ul>\n   <li>a</li>\n</ul>\n"),
        ("a.css", "a{color:red}\n", "vscode-css-language-server", "a {\n   color: red\n}\n"),
        ("a.json", "{\"a\":[1]}\n", "vscode-json-language-server", "{\n   \"a\": [\n      1\n   ]\n}\n"),
        ("A.svelte", "<ul><li   id='a'>a</li></ul>\n", "svelte-language-server", "<ul><li id=\"a\">a</li></ul>\n"),
    ] {
        let dir = project_with_node_modules();
        assert_eq!(formatted_by(dir.path(), file, source, server_id), expected, "{file}");
    }
}

/// What the JSON server marks in `source`, as severity and marked text, once it
/// marks something.
#[cfg(unix)]
fn json_problems(dir: &Path, file: &str, source: &str) -> Vec<(Severity, String)> {
    let path = test_support::write_file(dir, file, source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings { enabled: true, ..Default::default() };
    let mut state = LspState::default();
    let deadline = Instant::now() + Duration::from_secs(60);
    while doc.lsp_diagnostics.is_empty() {
        let errors = state.sync(&settings, Some(dir), std::slice::from_mut(&mut doc), test_support::languages(), &noop_waker());
        assert!(errors.is_empty(), "{errors:?}");
        assert!(Instant::now() < deadline, "{file} is never marked");
        std::thread::sleep(Duration::from_millis(20));
    }
    doc.lsp_diagnostics.iter().map(|d| (d.severity, source[d.range.clone()].to_string())).collect()
}

const SCHEMA: &str = r#"{ "properties": { "port": { "type": "number" }, "mode": { "enum": ["fast", "safe"] } } }"#;

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn a_json_file_is_checked_by_a_real_server_against_the_schema_it_names() {
    let dir = project_with_node_modules();
    test_support::write_file(dir.path(), "schema.json", SCHEMA);
    let problems = json_problems(dir.path(), "app.json", "{\n  \"$schema\": \"./schema.json\",\n  \"port\": \"80\"\n}\n");
    assert_eq!(problems, [(Severity::Warning, "\"80\"".to_string())]);
}

/// A comment is an error in JSON alone.
#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn a_real_json_server_takes_comments_where_the_file_may_have_them() {
    let dir = project_with_node_modules();
    test_support::write_file(dir.path(), "schema.json", SCHEMA);
    let source = "{\n  // why\n  \"$schema\": \"./schema.json\",\n  \"mode\": \"slow\"\n}\n";
    assert_eq!(json_problems(dir.path(), "app.json", source).len(), 2);
    assert_eq!(json_problems(dir.path(), ".vscode/app.json", &source.replace("./", "../")), [(Severity::Warning, "\"slow\"".to_string())]);
}

/// The schemas come from schemastore.org.
#[cfg(unix)]
#[test]
#[ignore = "needs the network and an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn a_real_json_server_knows_the_schemas_of_the_files_the_extension_names() {
    let dir = project_with_node_modules();
    for (file, wanted) in [("package.json", "dependencies"), ("tsconfig.app.json", "compilerOptions"), (".prettierrc.json", "tabWidth")] {
        let labels = completions_after_typing(dir.path(), file, "{ \"", "vscode-json-language-server");
        assert!(labels.iter().any(|label| label == wanted), "{file}: no `{wanted}` among {labels:?}");
    }
    let problems = json_problems(dir.path(), "package.json", "{ \"name\": 1 }");
    assert_eq!(problems, [(Severity::Warning, "1".to_string())]);
}

/// `json.schemas` of the project's own `.vscode/settings.json`.
#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn a_real_json_server_checks_a_file_against_the_schema_the_project_names() {
    let dir = project_with_node_modules();
    test_support::write_file(dir.path(), "schemas/my app.json", SCHEMA);
    let own = r#"{ "json.schemas": [{ "fileMatch": ["conf/*.json"], "url": "./schemas/my app.json" }] }"#;
    test_support::write_file(dir.path(), ".vscode/settings.json", own);
    let problems = json_problems(dir.path(), "conf/app.json", "{ \"port\": \"80\" }\n");
    assert_eq!(problems, [(Severity::Warning, "\"80\"".to_string())]);
}

/// A schema that cannot be downloaded is no mark; one of the project's own that
/// is missing is.
#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn a_real_json_servers_failed_download_is_not_marked() {
    test_support::install_grammars();
    let dir = project_with_node_modules();
    let unreachable = "{ \"$schema\": \"http://127.0.0.1:9/x.json\", }\n";
    let problems = json_problems(dir.path(), "a.json", unreachable);
    assert!(problems.iter().all(|(_, text)| !text.contains("schema") && !text.contains("127")), "{problems:?}");
    let missing = json_problems(dir.path(), "b.json", "{ \"$schema\": \"./gone.json\" }\n");
    assert_eq!(missing.len(), 1, "{missing:?}");
}
