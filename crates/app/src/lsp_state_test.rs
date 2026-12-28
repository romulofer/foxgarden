#[path = "lsp_state_test/java_debug_test.rs"]
mod java_debug_test;
#[cfg(unix)]
#[path = "lsp_state_test/python_debug_test.rs"]
mod python_debug_test;
#[cfg(target_os = "linux")]
#[path = "lsp_state_test/node_debug_test.rs"]
mod node_debug_test;
#[path = "lsp_state_test/led_server_test.rs"]
pub(crate) mod led_server_test;
#[path = "lsp_state_test/lombok_project_test.rs"]
pub(crate) mod lombok_project_test;
#[path = "lsp_state_test/config_test.rs"]
mod config_test;
#[path = "lsp_state_test/positions_test.rs"]
mod positions_test;
#[path = "lsp_state_test/roots_test.rs"]
mod roots_test;
#[path = "lsp_state_test/disk_changes_test.rs"]
mod disk_changes_test;
#[path = "lsp_state_test/statuses_test.rs"]
mod statuses_test;
#[path = "lsp_state_test/java_server_test.rs"]
mod java_server_test;
#[path = "lsp_state_test/java_dependencies_test.rs"]
mod java_dependencies_test;
#[path = "lsp_state_test/web_servers_test.rs"]
mod web_servers_test;
#[path = "lsp_state_test/python_server_test.rs"]
mod python_server_test;
#[path = "lsp_state_test/lua_server_test.rs"]
mod lua_server_test;
#[path = "lsp_state_test/installed_servers_test.rs"]
mod installed_servers_test;

use fg_extension::{
    Contributions, Extension, ExtensionManifest, LanguageContribution, LanguageServerContribution,
    Registry, ResolvedServerStart, ServerStartContext, CURRENT_SCHEMA_VERSION,
};

use super::*;
use crate::lsp_manager;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fg_core::Document;
use crate::lsp_client::{LspSession, Waker};
use crate::lsp_settings::LspSettings;
use crate::lsp_state::project_problems::ProjectProblems;
use crate::lsp_state::requests::offers;
use crate::lsp_state::server_messages::{server_fields, with_server_fields};
use crate::lsp_state::slots::start_session;

/// A `Waker` for tests that don't assert on wakeups — nothing here runs a
/// UI event loop, so there is nothing to wake.
pub(crate) fn noop_waker() -> Waker {
    Arc::new(|| {})
}

/// A `SessionConfig` for tests that only care about which fields the test
/// sets. `display_name` defaults to `"TestServer"` and `language_ids` to
/// `["java"]` so the common cases need no boilerplate.
pub(super) fn test_config(root: &Path) -> SessionConfig {
    SessionConfig {
        memory_limit_mb: 0,
        cores: 0,
        root: root.to_path_buf(),
        canonical_root: root.to_path_buf(),
        binary: PathBuf::from("jdtls"),
        args: Vec::new(),
        env: Vec::new(),
        initialization_options: None,
        settings: serde_json::Value::Null,
        restart_key: String::new(),
        display_name: "TestServer".to_string(),
        language_ids: vec!["java".to_string()],
        is_installable: false,
        was_uninstalled: false,
        is_optional: false,
    }
}

/// A minimal fake extension that always resolves its one server successfully,
/// without requiring a real JDK on this machine — so opt-in and restart
/// conditions are testable in isolation.
struct AlwaysOkExtension {
    server_id: String,
    language_id: String,
}

impl Extension for AlwaysOkExtension {
    fn capabilities(&self) -> Vec<fg_extension::Capability> {
        vec![fg_extension::Capability::ProcessExec]
    }

    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: format!("{}-ext", self.server_id),
            name: format!("{} extension", self.server_id),
            version: "0.0.1".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            languages: vec![LanguageContribution {
                id: self.language_id.clone(),
                display_name: self.language_id.clone(),
                file_extensions: vec![self.language_id.clone()],
                filename_patterns: Vec::new(),
                comments: Default::default(),
            }],
            language_servers: vec![LanguageServerContribution {
                id: self.server_id.clone(),
                display_name: format!("{} server", self.server_id),
                language_ids: vec![self.language_id.clone()],
                binary_name: String::new(),
                args: Vec::new(),
                initialization_options: None,
                install: None,
                host_runtime: None,
                virtual_documents: None,
            }],
            ..Default::default()
        }
    }

    fn resolve_server_start(&self, server_id: &str, ctx: &ServerStartContext) -> Option<Result<ResolvedServerStart, String>> {
        if server_id != self.server_id {
            return None;
        }
        Some(Ok(ResolvedServerStart {
            binary: PathBuf::from(ctx.configured_binary.trim()),
            args: Vec::new(),
            env: Vec::new(),
            initialization_options: ctx.configured_binary.trim().contains("debug")
                .then(|| r#"{"bundles":["/cache/java-debug-plugin.jar"]}"#.to_string()),
            restart_key: ctx.runtime_release.map(|r| r.to_string()).unwrap_or_default(),
        }))
    }
}

fn test_registry(server_id: &str, language_id: &str) -> Registry {
    let mut r = Registry::new();
    r.register(Box::new(AlwaysOkExtension {
        server_id: server_id.to_string(),
        language_id: language_id.to_string(),
    }))
    .unwrap();
    r
}

fn test_server(server_id: &str, language_id: &str) -> LanguageServerContribution {
    LanguageServerContribution {
        id: server_id.to_string(),
        display_name: server_id.to_uppercase(),
        language_ids: vec![language_id.to_string()],
        binary_name: String::new(),
        args: Vec::new(),
        initialization_options: None,
        install: None,
        host_runtime: None,
        virtual_documents: None,
    }
}

/// The one real fake-server-*process* test this phase's own checkpoint
/// asks for (mirroring `lsp_client`'s own such test): a genuine child
/// process, real stdio pipes end to end, proving `request_completion`'s
/// actual wiring — not just the pure `byte_to_utf16_position` logic
/// already covered in isolation above. Skips simulating `initialize`/
/// `initialized` entirely (already proven by `lsp_client`'s own tests)
/// by constructing `Slot::Ready` directly rather than going through
/// `sync`/`reconcile_slot` — this test's only job is `request_completion`
/// itself: does it flush `didOpen` and send a well-formed completion
/// request, in that order, and does the real response come back
/// through the returned `Receiver` correctly.
#[test]
fn request_completion_round_trips_against_a_real_fake_server_process() {
    // `next_id` starts at 0 on a fresh `LspSession`, and this session
    // never has `initialize()` called on it (per the doc comment
    // above) — so the completion request `request_completion` itself
    // sends is genuinely this session's very first request, id 0.
    // `didOpen` is a notification, so it never consumes an id.
    let script = r#"
import sys

def read_message():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if line in (b"\r\n", b"\n", b""):
            break
        if b":" in line:
            k, v = line.split(b":", 1)
            headers[k.strip()] = v.strip()
    length = int(headers[b"Content-Length"])
    return sys.stdin.buffer.read(length)

def write_message(body):
    header = ("Content-Length: %d\r\n\r\n" % len(body)).encode()
    sys.stdout.buffer.write(header + body)
    sys.stdout.buffer.flush()

read_message()
read_message()
write_message(b'{"jsonrpc":"2.0","id":0,"result":[{"label":"add(E e) : boolean","kind":2}]}')
sys.stdin.buffer.read()
"#;
    let session = LspSession::spawn(Path::new("python3"), &["-c".to_string(), script.to_string()], &[], None, serde_json::Value::Null, 0, noop_waker())
        .expect("python3 is always available");
    let (_dir, mut doc) = test_support::temp_document("Foo.java", "class Foo {}");
    let root = doc.path.parent().unwrap().to_path_buf();
    let mut state = LspState {
        is_held_back: false,
        was_held_back: false,
        servers: HashMap::from([(
            "jdtls".to_string(),
            Slot::Ready {
                config: SessionConfig {
                    binary: PathBuf::from("python3"),
                    ..test_config(&root)
                },
                session,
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
            },
        )]),
        lang_to_server: HashMap::from([("java".to_string(), "jdtls".to_string())]),
        retiring: Vec::new(),
        runtime_release: RuntimeReleaseCache::default(),
        server_settings: ServerSettingsCache::default(),
        server_root: ServerRootCache::default(),
        last_asked: HashMap::new(),
        memory: Default::default(),
        wake: None,
        virtual_documents: HashMap::new(),
        pending_resolves: Default::default(),
        problems: ProjectProblems::default(),
        analyzed: None,
        debugging: None,
        startable: HashMap::new(),
        uninstalled: HashSet::new(),
    };

    let rx = state
        .request_completion(&mut doc, 0, crate::lsp_state::CompletionTrigger::Character("."))
        .expect("a Ready Java session should accept the request");
    let value = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the fake server's response arrives")
        .expect("the fake server replied successfully");
    assert_eq!(value[0]["label"], "add(E e) : boolean");
}

/// A real child process (`sh -c printf`) that writes one canned
/// notification then blocks reading its own stdin — `lsp_client`'s own
/// `fake_server_returning` shape, reimplemented here since that helper
/// is private to `lsp_client`'s test module.
pub(crate) fn fake_server_sending(body: &str) -> LspSession {
    let script = format!(
        "printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{body}'; cat > /dev/null",
        body.len()
    );
    LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, noop_waker()).expect("sh is always available")
}

fn ready_slot_around(session: LspSession) -> Slot {
    Slot::Ready {
        config: test_config(Path::new(".")),
        session,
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
    }
}

/// Where the real-server tests below look for a binary: an environment
/// override first (a developer's own install, wherever it lives), then
/// whatever `lsp_manager` last installed into its own cache directory.
/// Panics rather than silently passing — these tests are `#[ignore]`d,
/// so reaching one at all means a developer explicitly asked for it and
/// deserves to be told why it can't run.
fn real_server_binary(env_var: &str, cache_relative: &str) -> PathBuf {
    if let Some(configured) = std::env::var_os(env_var) {
        return PathBuf::from(configured);
    }
    let cached = lsp_manager::cache_dir()
        .expect("a cache directory")
        .join(cache_relative);
    assert!(
        cached.is_file(),
        "no language server at {} — install one through Settings > Language Servers…, \
             or point {env_var} at your own",
        cached.display()
    );
    cached
}

/// Drives `sync` until this state's Kotlin session finishes its
/// handshake, the same way the app's own update loop would across
/// frames. Any lifecycle error is a hard failure: a real-server test
/// that quietly proceeds with no session would "pass" by asserting
/// nothing.
fn sync_until_kotlin_ready(state: &mut LspState, settings: &LspSettings, root: &Path, doc: &mut Document, registry: &fg_extension::Registry) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while !state.servers.get("kotlin-language-server").is_some_and(|s| matches!(s, Slot::Ready { .. })) {
        let errors = state.sync(settings, Some(root), std::slice::from_mut(doc), registry, &noop_waker());
        assert!(errors.is_empty(), "language server lifecycle errors: {errors:?}");
        assert!(
            Instant::now() < deadline,
            "kotlin-language-server never finished its handshake"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `sync_until_kotlin_ready`'s Java counterpart — same loop, same
/// hard-failure stance, just the other slot.
fn sync_until_java_ready(state: &mut LspState, settings: &LspSettings, root: &Path, doc: &mut Document, registry: &fg_extension::Registry) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while !state.servers.get("jdtls").is_some_and(|s| matches!(s, Slot::Ready { .. })) {
        let errors = state.sync(settings, Some(root), std::slice::from_mut(doc), registry, &noop_waker());
        assert!(errors.is_empty(), "language server lifecycle errors: {errors:?}");
        assert!(Instant::now() < deadline, "jdtls never finished its handshake");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `TECHNICAL_DEBT.md` #18: a raw JSON-RPC probe already proved
/// `kotlin-language-server` itself answers a `list.` completion with
/// the receiver's own members, but the same action through the real
/// GUI showed generic top-level candidates instead — leaving it
/// unknown whether *this codebase's* own client path (URI encoding,
/// `didOpen`/`didChange` ordering, `byte_to_utf16_position`) was at
/// fault. This drives exactly that path — no GUI, no raw probe — so
/// the answer is attributable to one side or the other.
///
/// `#[ignore]`d: needs a real server binary on disk and takes tens of
/// seconds of real handshake/indexing time. Run it with
/// `cargo test -p foxgarden --bin foxgarden -- --ignored kotlin_completion`.
#[test]
#[ignore = "needs a real kotlin-language-server install; run with --ignored"]
fn kotlin_completion_against_a_real_server_returns_the_receivers_own_members() {
    let binary = real_server_binary(
        "FOXGARDEN_KOTLIN_LANGUAGE_SERVER",
        "kotlin-language-server-1.3.13/server/bin/kotlin-language-server",
    );
    let before_dot = "fun main() {\n    val list = mutableListOf<String>()\n    list\n}\n";
    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "src/main/kotlin/Sample.kt", before_dot);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("kotlin-language-server", &binary.display().to_string());

    let mut state = LspState::default();
    // The handshake (and the `didOpen` `sync` sends with it) completes
    // *before* the dot is typed — the GUI's own ordering, and the one
    // that makes the `didChange` below a real mid-session edit rather
    // than part of the document's very first `didOpen`.
    sync_until_kotlin_ready(&mut state, &settings, dir.path(), &mut doc, test_support::languages());

    let typed = before_dot.replace("    list\n", "    list.\n");
    // Exactly what `widgets::editor::widget::apply_edit` does for a
    // typed character, minus the tree-sitter reparse this doesn't need.
    doc.buffer.replace(ropey::Rope::from_str(&typed));
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    let anchor = typed.find("list.").expect("the fixture contains the receiver") + "list.".len();

    let rx = state
        .request_completion(&mut doc, anchor, crate::lsp_state::CompletionTrigger::Character("."))
        .expect("a Ready Kotlin session should accept the request");
    let value = rx
        .recv_timeout(Duration::from_secs(120))
        .expect("the server answers the completion request")
        .expect("the server replied successfully");
    let labels: Vec<String> = serde_json::from_value::<lsp_types::CompletionResponse>(value)
        .map(|response| match response {
            lsp_types::CompletionResponse::Array(items) => items,
            lsp_types::CompletionResponse::List(list) => list.items,
        })
        .expect("a well-formed completion response")
        .into_iter()
        .map(|item| item.label)
        .collect();

    // `MutableList<String>`'s own members, not the bare-keyword set a
    // server falls back to when it can't resolve the receiver at the
    // requested position — that fallback (`by`/`out`/`set`/…) is
    // precisely the degraded result #18 recorded from the GUI.
    for member in ["add", "get", "size", "clear"] {
        assert!(
            labels.iter().any(|label| label.split('(').next() == Some(member)),
            "no `{member}` among {} completions: {labels:?}",
            labels.len()
        );
    }
}

/// Drives `sync` until the session of server `server_id` is `Ready`, with the
/// same hard-failure stance as `sync_until_kotlin_ready`.
fn sync_until_ready(state: &mut LspState, server_id: &str, settings: &LspSettings, root: &Path, doc: &mut Document, registry: &fg_extension::Registry) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !state.servers.get(server_id).is_some_and(|s| matches!(s, Slot::Ready { .. })) {
        let errors = state.sync(settings, Some(root), std::slice::from_mut(doc), registry, &noop_waker());
        assert!(errors.is_empty(), "language server lifecycle errors: {errors:?}");
        assert!(Instant::now() < deadline, "{server_id} never finished its handshake");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The labels of a completion reply, either shape of it.
fn completion_labels(value: serde_json::Value) -> Vec<String> {
    serde_json::from_value::<lsp_types::CompletionResponse>(value)
        .map(|response| match response {
            lsp_types::CompletionResponse::Array(items) => items,
            lsp_types::CompletionResponse::List(list) => list.items,
        })
        .expect("a well-formed completion response")
        .into_iter()
        .map(|item| item.label)
        .collect()
}

#[test]
fn a_server_is_asked_to_format_only_where_it_offers_to() {
    let provider = |provider: serde_json::Value| serde_json::json!({ "capabilities": { "documentFormattingProvider": provider } });
    assert!(offers(&provider(serde_json::json!(true)), "documentFormattingProvider"));
    assert!(offers(&provider(serde_json::json!({ "workDoneProgress": true })), "documentFormattingProvider"));
    assert!(!offers(&provider(serde_json::json!(false)), "documentFormattingProvider"));
    assert!(!offers(&serde_json::json!({ "capabilities": {} }), "documentFormattingProvider"));
}

/// jdtls finds a diagnostic's quick fixes by its `code` and answers a
/// `codeAction` request with nothing when it is missing, so what the server
/// published has to survive the trip through the editor's own `Diagnostic`.
#[test]
fn server_diagnostic_fields_round_trip_through_the_editor_diagnostic() {
    let published: lsp_types::Diagnostic = serde_json::from_value(serde_json::json!({
        "range": { "start": { "line": 0, "character": 7 }, "end": { "line": 0, "character": 21 } },
        "severity": 2,
        "code": "268435844",
        "source": "Java",
        "data": { "id": 7 },
        "message": "The import java.util.List is never used"
    }))
    .unwrap();

    let kept = server_fields(&published);
    let sent = with_server_fields(lsp_types::Diagnostic::default(), &kept);

    assert_eq!(sent.code, published.code);
    assert_eq!(sent.source, published.source);
    assert_eq!(sent.data, published.data);
}

#[test]
fn numeric_diagnostic_codes_round_trip_as_numbers() {
    let published: lsp_types::Diagnostic = serde_json::from_value(serde_json::json!({
        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } },
        "code": 42,
        "message": "m"
    }))
    .unwrap();

    let sent = with_server_fields(lsp_types::Diagnostic::default(), &server_fields(&published));

    assert_eq!(sent.code, Some(lsp_types::NumberOrString::Number(42)));
}

/// The lightbulb column is reserved on this answer, so a document no server
/// serves must not get one.
#[test]
fn no_server_serves_a_document_before_one_is_ready() {
    let state = LspState::default();
    let (_dir, doc) = test_support::temp_document("A.java", "class A {}");
    assert!(!state.serves(&doc));
}

/// A server that analyzes every source set of a multiplatform module as one
/// compilation reports each `actual` as a conflicting overload; that is
/// dropped, while the genuine type error beside it is kept.
#[test]
fn published_diagnostics_drop_the_ones_an_extension_knows_are_spurious() {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    test_support::write_file(dir.path(), "build.gradle.kts", "plugins { kotlin(\"multiplatform\") }");
    let file = test_support::write_file(dir.path(), "src/jvmMain/kotlin/A.kt", "actual fun a(): Int = 1\nval b: Int = \"s\"\n");
    let mut documents = [fg_core::Document::open(file.clone(), test_support::languages()).unwrap()];
    let uri = file_uri(&file).unwrap();
    let range = r#"{"start":{"line":0,"character":0},"end":{"line":0,"character":6}}"#;
    let body = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":"{}","diagnostics":[{{"range":{range},"severity":1,"code":"CONFLICTING_OVERLOADS","message":"Conflicting overloads in /p/src/jvmMain/kotlin/A.kt and /p/src/linuxX64Main/kotlin/B.kt"}},{{"range":{range},"severity":1,"code":"TYPE_MISMATCH","message":"Type mismatch"}}]}}}}"#,
        uri.as_str()
    );
    let mut slot = ready_slot_around(fake_server_sending(&body));
    let mut errors = Vec::new();
    while documents[0].lsp_diagnostics.is_empty() {
        apply_server_messages(&mut slot, "KLS", Some(dir.path()), &mut documents, &mut errors, &mut Vec::new());
    }
    let messages: Vec<&str> = documents[0].lsp_diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(messages, ["Type mismatch"]);
}

#[test]
fn a_server_whose_program_is_missing_says_how_to_get_it_instead_of_the_os_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = test_config(dir.path());
    config.binary = PathBuf::from("foxgarden-no-such-language-server");

    let Err(Some(message)) = start_session("test", "Jedi Language Server", config, &noop_waker()) else {
        panic!("a missing program cannot start");
    };

    assert!(message.contains("Jedi Language Server"), "{message}");
    assert!(message.contains("`foxgarden-no-such-language-server`"), "{message}");
    assert!(!message.contains("os error"), "{message}");
}

/// They are of a project, not of a server that starts and ends.
#[test]
fn an_analyzers_findings_are_listed_until_its_next_run_or_another_project() {
    let mut state = LspState::default();
    let problem = |message: &str| FileProblem { line: 0, column: 0, severity: fg_core::Severity::Error, message: message.to_string() };
    let listed = |state: &LspState| state.problems().files().flat_map(|(_, problems)| problems.map(|p| p.message.clone()).collect::<Vec<_>>()).collect::<Vec<_>>();
    let root = PathBuf::from("/p");
    state.set_analyzer_problems("tsc", root.clone(), vec![(root.join("a.ts"), problem("one")), (root.join("b.ts"), problem("two"))]);
    state.set_analyzer_problems("tsc", root.clone(), vec![(root.join("b.ts"), problem("three")), (root.join("b.ts"), problem("four"))]);
    let settings = LspSettings::default();
    state.sync(&settings, Some(&root), &mut [], test_support::languages(), &noop_waker());
    assert_eq!(listed(&state), ["three", "four"]);
    state.sync(&settings, Some(Path::new("/other")), &mut [], test_support::languages(), &noop_waker());
    assert!(listed(&state).is_empty());
}
