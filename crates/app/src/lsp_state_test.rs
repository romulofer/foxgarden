
use fg_extension::{
    Contributions, Extension, ExtensionManifest, LanguageContribution, LanguageServerContribution,
    Registry, ResolvedServerStart, ServerStartContext, CURRENT_SCHEMA_VERSION,
};

use super::*;
use crate::lsp_manager;

/// A `Waker` for tests that don't assert on wakeups — nothing here runs a
/// UI event loop, so there is nothing to wake.
fn noop_waker() -> Waker {
    Arc::new(|| {})
}

/// A `SessionConfig` for tests that only care about which fields the test
/// sets. `display_name` defaults to `"TestServer"` and `language_ids` to
/// `["java"]` so the common cases need no boilerplate.
fn test_config(root: &Path) -> SessionConfig {
    SessionConfig {
        root: root.to_path_buf(),
        canonical_root: root.to_path_buf(),
        binary: PathBuf::from("jdtls"),
        args: Vec::new(),
        initialization_options: None,
        restart_key: String::new(),
        display_name: "TestServer".to_string(),
        language_ids: vec!["java".to_string()],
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

#[test]
fn desired_config_requires_opt_in_root_language_and_binary() {
    let registry = test_registry("jdtls", "java");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", "jdtls");
    let root = Path::new(".");
    let ctx = ServerStartContext {
        configured_binary: "jdtls".to_string(),
        ..Default::default()
    };

    let server = test_server("jdtls", "java");
    assert!(desired_config(&server, &settings, Some(root), true, &registry, ctx.clone()).is_some());
    assert!(desired_config(&server, &settings, Some(root), false, &registry, ctx.clone()).is_none());

    // No root → None.
    assert!(desired_config(&server, &settings, None, true, &registry, ctx.clone()).is_none());

    // Empty binary → None.
    let ctx_empty = ServerStartContext {
        configured_binary: String::new(),
        ..Default::default()
    };
    assert!(desired_config(&server, &settings, Some(root), true, &registry, ctx_empty.clone()).is_none());

    // ...unless the server declares a binary of its own to look up on `PATH`.
    let declared = LanguageServerContribution {
        binary_name: "jdtls-on-path".to_string(),
        ..server
    };
    assert!(desired_config(&declared, &settings, Some(root), true, &registry, ctx_empty).is_some());
}

/// The project's declared release travels through `restart_key`, so a
/// session started before a `pom.xml` said "Java 8" is replaced by one that
/// knows — `configs_equivalent` compares `restart_key`.
#[test]
fn desired_config_carries_the_projects_declared_java_release_in_restart_key() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("pom.xml"),
        "<project><properties><maven.compiler.source>1.8</maven.compiler.source></properties></project>",
    )
    .unwrap();
    let registry = test_registry("jdtls", "java");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", "jdtls");

    let mut cache = RuntimeReleaseCache::default();
    // The real registry, not this test's fake one: reading a release out of
    // a `pom.xml` is the spring extension's own job now.
    let runtime_release = cache.release_for(dir.path(), test_support::languages());
    let ctx = ServerStartContext {
        configured_binary: "jdtls".to_string(),
        runtime_release,
        ..Default::default()
    };
    let server = test_server("jdtls", "java");
    let config = desired_config(&server, &settings, Some(dir.path()), true, &registry, ctx)
        .expect("a Java session is wanted");

    assert_eq!(config.restart_key, "8");
}

#[test]
fn initialize_params_has_one_root_workspace() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    assert_eq!(params.workspace_folders.as_ref().unwrap().len(), 1);
}

/// A server picks its hover content format from what the client says
/// it prefers; with no `hover` capability declared at all, JDTLS
/// defaults to Markdown and the tooltip paints raw `**`/``` ``` ```
/// punctuation (`HoverState::paint` is a plain label, not a markdown
/// renderer). PlainText must therefore be *first*, not merely present.
#[test]
fn initialize_params_prefers_plain_text_hover_content() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    let hover = params.capabilities.text_document.unwrap().hover.unwrap();
    assert_eq!(
        hover.content_format,
        Some(vec![lsp_types::MarkupKind::PlainText, lsp_types::MarkupKind::Markdown])
    );
}

/// jdtls reads the kinds it may offer from the client's own
/// `codeActionLiteralSupport`; a client that declares none gets an empty
/// reply to every `textDocument/codeAction`, so quick fixes need it.
#[test]
fn initialize_params_declare_code_action_literal_support() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    let code_action = params.capabilities.text_document.unwrap().code_action.unwrap();
    let kinds = code_action.code_action_literal_support.unwrap().code_action_kind.value_set;
    assert!(kinds.iter().any(|kind| kind == "quickfix"));
}

#[test]
fn initialize_params_declare_the_unnecessary_diagnostic_tag() {
    let params = initialize_params("TestServer", &test_config(Path::new("."))).unwrap();
    let publish = params.capabilities.text_document.unwrap().publish_diagnostics.unwrap();
    assert_eq!(
        publish.tag_support.unwrap().value_set,
        [lsp_types::DiagnosticTag::UNNECESSARY]
    );
}

#[test]
fn the_unnecessary_tag_is_kept_and_handed_back_to_the_server() {
    let range = lsp_types::Range::default();
    let tagged = lsp_types::Diagnostic {
        tags: Some(vec![lsp_types::DiagnosticTag::UNNECESSARY]),
        ..lsp_types::Diagnostic::new_simple(range, "The import java.util.List is never used".to_string())
    };
    let kept = server_fields(&tagged);
    assert!(kept.unnecessary);
    let returned = with_server_fields(lsp_types::Diagnostic::new_simple(range, String::new()), &kept);
    assert_eq!(returned.tags, tagged.tags);

    let untagged = lsp_types::Diagnostic::new_simple(range, "plain".to_string());
    assert!(!server_fields(&untagged).unnecessary);
    let deprecated = lsp_types::Diagnostic {
        tags: Some(vec![lsp_types::DiagnosticTag::DEPRECATED]),
        ..untagged
    };
    assert!(!server_fields(&deprecated).unnecessary, "only Unnecessary fades a range");
}

#[test]
fn file_uri_percent_encodes_a_space() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project with space");
    std::fs::create_dir(&root).unwrap();
    assert!(file_uri(&root).unwrap().as_str().contains("project%20with%20space"));
}

#[test]
fn uri_to_path_round_trips_through_file_uri_including_a_percent_encoded_space() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project with space");
    std::fs::create_dir_all(&root).unwrap();
    let canonical = root.canonicalize().unwrap();
    let uri = file_uri(&root).unwrap();
    assert_eq!(uri_to_path(&uri).unwrap(), canonical);
}

#[test]
fn uri_to_path_rejects_a_non_file_scheme() {
    let uri = Uri::from_str("jdt://contents/rt.jar/java.lang/String.class?=x").unwrap();
    assert!(uri_to_path(&uri).is_none());
}

#[test]
fn percent_decode_undoes_file_uris_own_encoding() {
    assert_eq!(percent_decode("project%20with%20space"), "project with space");
}

#[test]
fn percent_decode_leaves_a_malformed_escape_verbatim() {
    assert_eq!(percent_decode("100%_off"), "100%_off");
}

#[test]
fn utf16_range_to_bytes_resolves_a_mid_file_position() {
    let text = "class Foo {\n}\n";
    let range = lsp_types::Range {
        start: lsp_types::Position { line: 1, character: 0 },
        end: lsp_types::Position { line: 1, character: 1 },
    };
    assert_eq!(utf16_range_to_bytes(text, range), Some(12..13));
}

#[test]
fn utf16_range_to_bytes_clamps_an_eof_anchored_position_instead_of_dropping_it() {
    // A trailing-newline-terminated file has exactly 2 `split_inclusive`
    // segments; a diagnostic reported at `{line: 2, character: 0}` is
    // LSP's own legal way to point just past the final line, the shape
    // a real server uses for e.g. an unterminated-block/unexpected-EOF
    // error — it must resolve to the end of the buffer, not `None`.
    let text = "class Foo {\n}\n";
    let range = lsp_types::Range {
        start: lsp_types::Position { line: 2, character: 0 },
        end: lsp_types::Position { line: 2, character: 0 },
    };
    assert_eq!(utf16_range_to_bytes(text, range), Some(text.len()..text.len()));
}

#[test]
fn utf16_range_to_bytes_rejects_a_genuinely_out_of_range_line() {
    let text = "class Foo {\n}\n";
    let range = lsp_types::Range {
        start: lsp_types::Position { line: 5, character: 0 },
        end: lsp_types::Position { line: 5, character: 0 },
    };
    assert_eq!(utf16_range_to_bytes(text, range), None);
}

/// Applies `change` to `old` the way a real server would, so a test can
/// assert the server ends up with exactly `new` instead of only
/// asserting the range arithmetic looks plausible.
fn apply(old: &str, change: &TextDocumentContentChangeEvent) -> String {
    let range = change.range.expect("an incremental change always carries a range");
    let start = utf16_range_to_bytes(old, range).expect("range resolves against the text it was built from");
    format!("{}{}{}", &old[..start.start], change.text, &old[start.end..])
}

#[test]
fn incremental_change_is_none_when_nothing_changed() {
    assert!(incremental_change("class A {}", "class A {}").is_none());
}

#[test]
fn incremental_change_sends_only_the_inserted_text() {
    let old = "class A {\n    int x;\n}\n";
    let new = "class A {\n    int xy;\n}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(change.text, "y");
    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_sends_an_empty_text_for_a_deletion() {
    let old = "class A {\n    int xy;\n}\n";
    let new = "class A {\n    int x;\n}\n";

    let change = incremental_change(old, new).expect("a change");

    assert!(change.text.is_empty());
    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_handles_a_multi_line_replacement() {
    let old = "class A {\n    int x;\n    int y;\n}\n";
    let new = "class A {\n    long z;\n}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_never_splits_a_multi_byte_character() {
    // The shared prefix ends mid-`ç` byte-wise: "café" and "caçé" share
    // `ca` plus the first byte of the two-byte `f`/`ç`... which is only
    // true for characters that happen to share a lead byte, so this
    // uses two that do.
    let old = "// año\nclass A {}\n";
    let new = "// añô\nclass A {}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_handles_an_edit_at_the_very_end() {
    let old = "class A {}";
    let new = "class A {}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(change.text, "\n");
    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_handles_an_edit_at_the_very_start() {
    let old = "class A {}\n";
    let new = "// hi\nclass A {}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(apply(old, &change), new);
}

#[test]
fn advertised_sync_kind_reads_both_shapes_and_defaults_to_full() {
    let numeric = serde_json::json!({ "capabilities": { "textDocumentSync": 2 } });
    assert_eq!(
        advertised_sync_kind(&numeric),
        lsp_types::TextDocumentSyncKind::INCREMENTAL
    );

    let options = serde_json::json!({ "capabilities": { "textDocumentSync": { "openClose": true, "change": 2 } } });
    assert_eq!(
        advertised_sync_kind(&options),
        lsp_types::TextDocumentSyncKind::INCREMENTAL
    );

    let full = serde_json::json!({ "capabilities": { "textDocumentSync": { "change": 1 } } });
    assert_eq!(advertised_sync_kind(&full), lsp_types::TextDocumentSyncKind::FULL);

    assert_eq!(
        advertised_sync_kind(&serde_json::json!({})),
        lsp_types::TextDocumentSyncKind::FULL
    );
}

#[test]
fn byte_to_utf16_position_at_the_very_start_is_zero_zero() {
    assert_eq!(
        byte_to_utf16_position("class Foo {\n}\n", 0),
        lsp_types::Position { line: 0, character: 0 }
    );
}

#[test]
fn byte_to_utf16_position_mid_line() {
    // byte 4 is the 'F' of "Foo", still line 0.
    assert_eq!(
        byte_to_utf16_position("class Foo {\n}\n", 6),
        lsp_types::Position { line: 0, character: 6 }
    );
}

#[test]
fn byte_to_utf16_position_right_after_a_lines_own_trailing_newline() {
    let text = "class Foo {\n}\n";
    // byte 12 is right after the first '\n', the '}' on line 1.
    assert_eq!(
        byte_to_utf16_position(text, 12),
        lsp_types::Position { line: 1, character: 0 }
    );
}

#[test]
fn byte_to_utf16_position_handles_crlf_line_endings() {
    let text = "ab\r\ncd";
    // byte 5 is the 'd': "ab\r\nc" is 5 bytes, so 5 lands right after 'c'.
    assert_eq!(
        byte_to_utf16_position(text, 5),
        lsp_types::Position { line: 1, character: 1 }
    );
}

#[test]
fn byte_to_utf16_position_counts_utf16_units_not_bytes_across_a_non_bmp_character() {
    // '\u{1F600}' (😀) is 4 UTF-8 bytes but 2 UTF-16 code units (a
    // surrogate pair) — a wrong byte-for-unit conflation here would
    // put every completion request after an emoji at the wrong column.
    let text = "a\u{1F600}b";
    let byte_offset = 'a'.len_utf8() + '\u{1F600}'.len_utf8();
    assert_eq!(
        byte_to_utf16_position(text, byte_offset),
        lsp_types::Position { line: 0, character: 3 }
    );
}

#[test]
fn byte_to_utf16_position_clamps_an_out_of_range_offset_to_the_end_of_text() {
    let text = "ab";
    assert_eq!(
        byte_to_utf16_position(text, 50),
        lsp_types::Position { line: 0, character: 2 }
    );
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
    let session = LspSession::spawn(Path::new("python3"), &["-c".to_string(), script.to_string()], None, noop_waker())
        .expect("python3 is always available");
    let (_dir, mut doc) = test_support::temp_document("Foo.java", "class Foo {}");
    let root = doc.path.parent().unwrap().to_path_buf();
    let mut state = LspState {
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
        server_root: ServerRootCache::default(),
        virtual_documents: HashMap::new(),
        pending_resolves: Default::default(),
        problems: ProjectProblems::default(),
        debugging: None,
        startable: HashSet::new(),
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
fn fake_server_sending(body: &str) -> LspSession {
    let script = format!(
        "printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{body}'; cat > /dev/null",
        body.len()
    );
    LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], None, noop_waker()).expect("sh is always available")
}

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

/// Answers `workspace/didChangeWatchedFiles` by listing what it was told, as
/// an error message, and asking for the diagnostics to be pulled again.
const WATCHING_SERVER: &str = r#"
import json, sys
def send(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
while True:
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line: sys.exit()
        if not line.strip(): break
        if line.lower().startswith(b"content-length"): length = int(line.split(b":")[1])
    message = json.loads(sys.stdin.buffer.read(length))
    if message.get("method") != "workspace/didChangeWatchedFiles": continue
    told = ["%s %d" % (c["uri"].rsplit("/", 1)[1], c["type"]) for c in message["params"]["changes"]]
    send({"id": "r1", "method": "workspace/diagnostic/refresh"})
    send({"method": "window/showMessage", "params": {"type": 1, "message": ", ".join(told)}})
"#;

#[test]
fn a_server_asked_for_diagnostics_is_told_which_unopened_files_changed_on_disk() {
    let dir = test_support::tempdir();
    let root = dir.path().join("app");
    let open = test_support::write_file(&root, "Open.java", "");
    let changed = test_support::write_file(&root, "Changed.java", "");
    let created = test_support::write_file(&root, "Created file.java", "");
    let outside = test_support::write_file(&dir.path().join("other"), "Out.java", "");
    let files = ChangedFiles::from([
        (open.clone(), false),
        (changed, false),
        (created, true),
        (root.join("Gone.java"), false),
        (outside, false),
    ]);
    let slot = |pull_diagnostics| Slot::Ready {
        config: test_config(&root),
        session: LspSession::spawn(Path::new("python3"), &["-c".to_string(), WATCHING_SERVER.to_string()], None, noop_waker())
            .expect("python3 is always available"),
        open_documents: HashMap::from([(open.clone(), String::new())]),
        sync_kind: lsp_types::TextDocumentSyncKind::INCREMENTAL,
        save: SaveNotice::No,
        resolves_completions: false,
        offers_signature_help: true,
        offers_formatting: true,
        pull_diagnostics,
        file_watchers: Default::default(),
        status_message: None,
        service_ready: false,
    };
    let mut state = LspState::default();
    state.servers.insert("pulls".to_string(), slot(Some(Box::default())));
    state.files_changed_on_disk(&files);

    let mut errors = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while errors.is_empty() {
        assert!(Instant::now() < deadline, "the server was told nothing");
        apply_server_messages(state.servers.get_mut("pulls").unwrap(), "Pulls", None, &mut [], &mut errors, &mut Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(errors, ["Pulls: Changed.java 2, Created%20file.java 1, Gone.java 3"]);
}

#[test]
fn a_server_is_told_of_the_changed_files_its_watchers_registered() {
    let dir = test_support::tempdir();
    let root = dir.path().join("app");
    let source = test_support::write_file(&root, "Source.java", "");
    let notes = test_support::write_file(&root, "notes.md", "");
    // `WATCHING_SERVER`, registering a watcher for Java sources first.
    let script = WATCHING_SERVER.replace(
        "while True:\n    length = 0",
        "send({\"id\": \"reg\", \"method\": \"client/registerCapability\", \"params\": {\"registrations\": [\
         {\"id\": \"w\", \"method\": \"workspace/didChangeWatchedFiles\", \
         \"registerOptions\": {\"watchers\": [{\"globPattern\": \"**/*.java\"}]}}]}})\nwhile True:\n    length = 0",
    );
    let mut state = LspState::default();
    state.servers.insert(
        "watches".to_string(),
        Slot::Ready {
            config: test_config(&root),
            session: LspSession::spawn(Path::new("python3"), &["-c".to_string(), script], None, noop_waker())
                .expect("python3 is always available"),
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
    );
    let mut errors = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        apply_server_messages(state.servers.get_mut("watches").unwrap(), "Watches", None, &mut [], &mut errors, &mut Vec::new());
        let Some(Slot::Ready { file_watchers, .. }) = state.servers.get("watches") else { unreachable!() };
        if file_watchers.wants(&source, lsp_types::FileChangeType::CHANGED) {
            break;
        }
        assert!(Instant::now() < deadline, "the registration never arrived");
        std::thread::sleep(Duration::from_millis(2));
    }

    state.files_changed_on_disk(&ChangedFiles::from([(source, false), (notes, false)]));
    while errors.is_empty() {
        assert!(Instant::now() < deadline, "the server was told nothing");
        apply_server_messages(state.servers.get_mut("watches").unwrap(), "Watches", None, &mut [], &mut errors, &mut Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(errors, ["Watches: Source.java 2"], "only what its watchers match");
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

/// What a server publishes about a file no tab has open is handed over under
/// the path the project tree uses, whatever symlink the project was opened
/// through; about a file outside the server's root, not at all.
#[test]
#[cfg(unix)]
fn diagnostics_of_an_unopened_file_are_handed_over_under_the_projects_own_path() {
    let real = test_support::tempdir();
    let links = test_support::tempdir();
    let root = links.path().join("project");
    std::os::unix::fs::symlink(real.path(), &root).unwrap();
    let canonical_root = real.path().canonicalize().unwrap();
    let uri = encode_file_uri(&canonical_root.join("src/A b.java")).unwrap();
    for (uri, expected) in [(uri.as_str(), Some(root.join("src/A b.java"))), ("file:///elsewhere/B.java", None)] {
        let body = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":"{uri}","diagnostics":[{{"range":{{"start":{{"line":3,"character":4}},"end":{{"line":3,"character":9}}}},"severity":1,"message":"broken"}}]}}}}"#
        );
        // A second message, so the first is known to have been read.
        let status = r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Started","message":"done"}}"#;
        let script = format!(
            "printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{body}'; printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{status}'; cat > /dev/null",
            body.len(),
            status.len()
        );
        let session = LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], None, noop_waker()).unwrap();
        let mut slot = ready_slot_around(session);
        if let Slot::Ready { config, .. } = &mut slot {
            config.root = root.clone();
            config.canonical_root = canonical_root.clone();
        }
        let mut published = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !matches!(&slot, Slot::Ready { status_message: Some(_), .. }) {
            assert!(Instant::now() < deadline, "the server's messages never arrived");
            apply_server_messages(&mut slot, "JDTLS", None, &mut [], &mut Vec::new(), &mut published);
            std::thread::sleep(Duration::from_millis(2));
        }
        let problem = FileProblem {
            line: 3,
            column: 4,
            severity: Severity::Error,
            message: "broken".to_string(),
        };
        assert_eq!(published, expected.map(|path| (path, vec![problem])).into_iter().collect::<Vec<_>>());
    }
}

#[test]
fn a_server_is_told_of_a_save_the_way_it_asked_to_be() {
    let asked = |sync: serde_json::Value| SaveNotice::wanted_by(&serde_json::json!({ "capabilities": { "textDocumentSync": sync } }));
    assert_eq!(asked(serde_json::json!(2)), SaveNotice::WithoutText);
    assert_eq!(asked(serde_json::json!({ "change": 2 })), SaveNotice::No);
    assert_eq!(asked(serde_json::json!({ "save": false })), SaveNotice::No);
    assert_eq!(asked(serde_json::json!({ "save": true })), SaveNotice::WithoutText);
    assert_eq!(asked(serde_json::json!({ "save": {} })), SaveNotice::WithoutText);
    assert_eq!(asked(serde_json::json!({ "save": { "includeText": true } })), SaveNotice::WithText);
    assert_eq!(SaveNotice::wanted_by(&serde_json::json!({})), SaveNotice::No);

    let (_dir, mut doc) = test_support::temp_document("Foo.java", "class Foo {}");
    let language = doc.language.unwrap().id().to_string();
    for (save, expected) in [(SaveNotice::WithText, r#""class Bar {}\n""#), (SaveNotice::WithoutText, "null")] {
        // Shows the text of the first `didSave` it is sent.
        let script = r#"
import json, sys
def read():
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if line in (b"\r\n", b""):
            break
        if line.lower().startswith(b"content-length:"):
            length = int(line.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(length))
message = read()
while message["method"] != "textDocument/didSave":
    message = read()
text = json.dumps(message["params"].get("text"))
body = json.dumps({"jsonrpc": "2.0", "method": "window/showMessage", "params": {"type": 1, "message": text}}).encode()
sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
sys.stdout.buffer.flush()
sys.stdin.buffer.read()
"#;
        let session = LspSession::spawn(Path::new("python3"), &["-c".to_string(), script.to_string()], None, noop_waker()).unwrap();
        let mut slot = ready_slot_around(session);
        if let Slot::Ready { config, save: wanted, .. } = &mut slot {
            config.root = doc.path.parent().unwrap().to_path_buf();
            *wanted = save;
        }
        let mut errors = Vec::new();
        doc.buffer.replace("class Bar {}".into());
        doc.save(&Default::default()).unwrap();
        sync_documents(&mut slot, std::slice::from_ref(&language), "Test", std::slice::from_mut(&mut doc), &mut errors);
        assert!(!doc.lsp_save_pending, "told once");
        assert!(errors.is_empty(), "{errors:?}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while errors.is_empty() {
            assert!(Instant::now() < deadline, "the server was never told");
            apply_server_messages(&mut slot, "Test", None, &mut [], &mut errors, &mut Vec::new());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(errors, [format!("Test: {expected}")]);
    }
}

/// jdt.ls builds the whole project, so a file no tab has open reports its
/// errors too: at the start, after a change in another file breaks it, and
/// again as it is on disk once a tab that broke it further closes unsaved.
#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_reports_errors_in_unopened_files_against_a_real_server() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let root = dir.path();
    test_support::write_file(
        root,
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>unopened-problems-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><maven.compiler.release>21</maven.compiler.release></properties>\n",
            "</project>\n",
        ),
    );
    let sources = root.join("src/main/java/com/example");
    std::fs::create_dir_all(&sources).unwrap();
    let open = test_support::write_file(&sources, "Open.java", "package com.example;\npublic class Open {\n    int answer() { return 1; }\n}\n");
    let broken = test_support::write_file(
        &sources,
        "Broken.java",
        "package com.example;\npublic class Broken {\n    int x = \"text\";\n    // TODO later\n}\n",
    );
    let caller = test_support::write_file(
        &sources,
        "Caller.java",
        "package com.example;\npublic class Caller {\n    int run() { return new Open().answer(); }\n}\n",
    );
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut docs = vec![Document::open(open.clone(), test_support::languages()).unwrap()];
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, root, &mut docs[0], test_support::languages());

    let errors = |state: &LspState, file: &Path| -> Vec<String> {
        let found = state.problems().files().find(|(path, _)| *path == file);
        found.map_or_else(Vec::new, |(_, problems)| {
            problems.filter(|p| p.severity == Severity::Error).map(|p| format!("{}: {}", p.line, p.message)).collect()
        })
    };
    let wait = |state: &mut LspState, docs: &mut Vec<Document>, what: &str, done: &dyn Fn(&LspState) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !done(state) {
            let _ = state.sync(&settings, Some(root), docs, test_support::languages(), &noop_waker());
            std::thread::sleep(Duration::from_millis(100));
            let known: Vec<_> = state.problems().files().map(|(path, found)| (path, found.collect::<Vec<_>>())).collect();
            assert!(Instant::now() < deadline, "{what}: {known:?}");
        }
    };
    wait(&mut state, &mut docs, "never reported the closed file", &|state| {
        errors(state, &broken).iter().any(|e| e.starts_with("2: "))
    });
    let known: Vec<&FileProblem> = state.problems().files().flat_map(|(_, found)| found).collect();
    assert!(known.iter().all(|problem| !problem.message.contains("TODO")), "{known:?}");
    assert!(errors(&state, &caller).is_empty());

    // Saved with the method its caller needs gone.
    docs[0].buffer.replace("package com.example;\npublic class Open {\n}\n".into());
    docs[0].lsp_version += 1;
    docs[0].lsp_sync_pending = true;
    docs[0].save(&Default::default()).unwrap();
    wait(&mut state, &mut docs, "never reported the caller", &|state| !errors(state, &caller).is_empty());

    // Opened, broken further, closed without saving.
    let mut doc = Document::open(broken.clone(), test_support::languages()).unwrap();
    doc.buffer.replace("package com.example;\npublic class Broken {\n    int x = \"text\";\n    int y = \"more\";\n}\n".into());
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    docs.push(doc);
    wait(&mut state, &mut docs, "never reported the edit", &|state| errors(state, &broken).len() == 2);
    docs.pop();
    wait(&mut state, &mut docs, "kept the discarded edit's error", &|state| errors(state, &broken).len() == 1);
}

/// A plain (non-`"Error"`, non-`"ServiceReady"`) `language/status` —
/// what jdt.ls sends throughout a project import (`"Starting"`,
/// `"Started"`, `"ProjectStatus"`, ...) — lands as `status_message`,
/// polled until the background reader thread has actually delivered it
/// (same "loop until it shows up" shape `poll_server_messages_receives_
/// a_real_notification_from_a_real_process` in `lsp_client` already
/// uses for a bare notification with no response to block on instead).
#[test]
fn a_language_status_notification_becomes_the_slots_status_message() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Starting","message":"Importing project com.example.app"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    loop {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
        let Slot::Ready { status_message, .. } = &slot else {
            unreachable!()
        };
        if status_message.is_some() {
            assert_eq!(
                status_message.as_deref(),
                Some("Importing project com.example.app")
            );
            assert!(
                errors.is_empty(),
                "a non-Error status must never be reported as a lifecycle failure"
            );
            break;
        }
    }
}

/// `"ServiceReady"` — jdt.ls's own terminal "the import this status was
/// tracking is actually done" signal — clears `status_message` back to
/// `None` rather than leaving the last progress line stuck on screen.
#[test]
fn a_service_ready_status_clears_the_status_message() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"ServiceReady","message":"ServiceReady"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let Slot::Ready { status_message, .. } = &mut slot else {
        unreachable!()
    };
    *status_message = Some("Importing project com.example.app".to_string());
    let mut documents = [];
    let mut errors = Vec::new();
    loop {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
        let Slot::Ready { status_message, .. } = &slot else {
            unreachable!()
        };
        if status_message.is_none() {
            break;
        }
    }
}

/// A progress line overtaken by `"ServiceReady"`, as jdt.ls often sends it,
/// must not put the server back to "indexing" for the rest of the session.
#[test]
fn a_progress_status_after_service_ready_is_ignored() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Starting","message":"1100% Starting Java Language Server"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let Slot::Ready { service_ready, .. } = &mut slot else {
        unreachable!()
    };
    *service_ready = true;
    // Long enough for the reader thread to have delivered it.
    for _ in 0..50 {
        apply_server_messages(&mut slot, "JDTLS", None, &mut [], &mut Vec::new(), &mut Vec::new());
        assert!(matches!(&slot, Slot::Ready { status_message: None, .. }));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `"Error"` — jdt.ls's own report that a project import actually
/// failed (real, observed case: a stale `.project` file referencing an
/// unregistered `org.jetbrains.kotlin.core.filesystem` linked-resource
/// scheme aborts the whole reactor import) — is the one status type
/// that must also reach `errors`, this app's existing one-shot
/// lifecycle-failure channel (`sync`'s own doc comment), or it's
/// invisible: the JSON-RPC handshake still succeeds and the slot stays
/// `Ready` regardless, so nothing else here would ever surface it.
#[test]
fn an_error_status_is_reported_through_errors_too() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Error","message":"Failed to import projects"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    loop {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
        if !errors.is_empty() {
            assert_eq!(errors, vec!["JDTLS: Failed to import projects".to_string()]);
            let Slot::Ready { status_message, .. } = &slot else {
                unreachable!()
            };
            assert_eq!(status_message.as_deref(), Some("Failed to import projects"));
            break;
        }
    }
}

/// A server's own `window/showMessage` error (here a failed import, as any
/// server may report one) reaches `errors` under the server's name; it is
/// otherwise invisible, since the slot stays `Ready` either way.
#[test]
fn a_show_message_error_is_reported_through_errors() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"window/showMessage","params":{"type":1,"message":"Project import failed: no build file"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    while errors.is_empty() {
        apply_server_messages(&mut slot, "Pyright", None, &mut documents, &mut errors, &mut Vec::new());
    }
    assert_eq!(errors, vec!["Pyright: Project import failed: no build file".to_string()]);
}

/// The request form carries the same `type`/`message` (plus `actions`, which
/// this client does not offer) and is reported the same way.
#[test]
fn a_show_message_request_warning_is_reported_through_errors() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","id":7,"method":"window/showMessageRequest","params":{"type":2,"message":"SDK not found","actions":[{"title":"Configure"}]}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    while errors.is_empty() {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
    }
    assert_eq!(errors, vec!["JDTLS: SDK not found".to_string()]);
}

/// Info and log messages arrive throughout normal work; only errors and
/// warnings are worth a toast, and a blank message never is.
#[test]
fn only_error_and_warning_show_messages_are_reported() {
    let report = |params: &str| super::server_message_report("S", serde_json::from_str(params).unwrap());
    assert_eq!(report(r#"{"type":1,"message":" boom \n"}"#).as_deref(), Some("S: boom"));
    assert_eq!(report(r#"{"type":2,"message":"careful"}"#).as_deref(), Some("S: careful"));
    assert_eq!(report(r#"{"type":3,"message":"indexing"}"#), None);
    assert_eq!(report(r#"{"type":4,"message":"started"}"#), None);
    assert_eq!(report(r#"{"type":1,"message":"  "}"#), None);
    assert_eq!(report(r#"{"message":"no type"}"#), None);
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

/// `TECHNICAL_DEBT.md` #20: Track 20 Phase 3's own live-verify only ever
/// got a blank `contents` back, for what was almost certainly a JDK
/// type with no sources attached — leaving "hover is genuinely broken"
/// and "this install simply has no Javadoc for `List`" indistinguishable.
/// A symbol the *project itself* declares separates them: jdtls resolves
/// that from its own compiled bindings, no external sources needed, so
/// blank content here would be a real bug in `request_hover`.
///
/// Retries rather than asking once: jdtls answers a hover long before
/// it has finished building the project model, and its early answers
/// are legitimately empty.
///
/// `#[ignore]`d for the same reasons as the Kotlin test above; jdtls
/// additionally needs a JDK 21 (`FOXGARDEN_JDTLS_JAVA_HOME`).
#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_hover_against_a_real_server_documents_a_project_owned_symbol() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let source = concat!(
        "public class Sample {\n",
        "    /** Returns the answer to everything. */\n",
        "    int answer() {\n",
        "        return 42;\n",
        "    }\n",
        "\n",
        "    void run() {\n",
        "        int value = answer();\n",
        "    }\n",
        "}\n",
    );
    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "Sample.java", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();

    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, dir.path(), &mut doc, test_support::languages());

    // The `answer()` *call site*, not its declaration — the ordinary
    // "what is this thing I'm reading" hover, and the one that has to
    // resolve a binding rather than just read the token under the
    // pointer.
    let call_site = source.rfind("answer()").expect("the fixture calls its own method");
    let deadline = Instant::now() + Duration::from_secs(180);
    let content = loop {
        let rx = state
            .request_hover(&mut doc, call_site)
            .expect("a Ready Java session should accept the request");
        let value = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the server answers the hover request")
            .expect("the server replied successfully");
        let text = value["contents"].to_string();
        if text.contains("answer") {
            break text;
        }
        assert!(
            Instant::now() < deadline,
            "jdtls never resolved a project-owned symbol; last hover contents: {text}"
        );
        std::thread::sleep(Duration::from_secs(2));
    };
    assert!(
        content.contains("Returns the answer to everything"),
        "hover resolved the symbol but dropped its Javadoc: {content}"
    );
}

/// A file no tab has open, changed on disk (a `git pull`, a branch
/// switch), reaches jdt.ls through the watchers it registers: the open file
/// calling the method the change removed gets the error. Without the
/// registration (`workspace.didChangeWatchedFiles.dynamicRegistration`)
/// jdt.ls kept compiling against the old file.
#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_sees_an_unopened_file_changed_on_disk_against_a_real_server() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let caller = test_support::write_file(
        dir.path(),
        "Caller.java",
        "public class Caller {\n    int run() {\n        return new Callee().answer();\n    }\n}\n",
    );
    let callee = dir.path().join("Callee.java");
    let mut doc = Document::open(caller, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, dir.path(), &mut doc, test_support::languages());

    let sync = |state: &mut LspState, doc: &mut Document| {
        let _ = state.sync(&settings, Some(dir.path()), std::slice::from_mut(doc), test_support::languages(), &noop_waker());
        std::thread::sleep(Duration::from_millis(100));
    };
    let unresolved = |doc: &Document| doc.lsp_diagnostics.iter().any(|d| d.message.contains("Callee"));
    let deadline = Instant::now() + Duration::from_secs(180);
    while !unresolved(&doc) {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "jdtls never reported the missing class");
    }
    let registered = |state: &LspState| {
        matches!(state.servers.get("jdtls"), Some(Slot::Ready { file_watchers, .. })
            if file_watchers.wants(&callee, lsp_types::FileChangeType::CREATED))
    };
    while !registered(&state) {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "jdtls registered no watcher for Java sources");
    }

    std::fs::write(&callee, "public class Callee {\n    int answer() {\n        return 42;\n    }\n}\n").unwrap();
    state.files_changed_on_disk(&ChangedFiles::from([(callee.clone(), true)]));
    let deadline = Instant::now() + Duration::from_secs(60);
    while unresolved(&doc) {
        sync(&mut state, &mut doc);
        assert!(
            Instant::now() < deadline,
            "jdtls never saw Callee.java appear: {:?}",
            doc.lsp_diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    }
}

/// A dependency added to `pom.xml` while the project is open must reach
/// jdt.ls's classpath by itself, told only that the file changed: the "Add
/// ... to pom.xml" quick fix counts on it.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21 and slf4j-api 2.0.17 in ~/.m2; run with --ignored"]
fn java_sees_a_dependency_added_to_the_pom_against_a_real_server() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let root = dir.path();
    let pom = |dependencies: &str| {
        format!(
            concat!(
                "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
                "  <modelVersion>4.0.0</modelVersion>\n",
                "  <groupId>com.example</groupId>\n",
                "  <artifactId>added-dependency-fixture</artifactId>\n",
                "  <version>1.0.0</version>\n",
                "  <properties><maven.compiler.release>21</maven.compiler.release></properties>\n",
                "{}</project>\n",
            ),
            dependencies
        )
    };
    let pom_path = test_support::write_file(root, "pom.xml", &pom(""));
    let main_dir = root.join("src/main/java/com/example");
    std::fs::create_dir_all(&main_dir).expect("create the fixture's source tree");
    let source = test_support::write_file(
        &main_dir,
        "Logging.java",
        "package com.example;\nimport org.slf4j.Logger;\npublic class Logging {\n    Logger logger;\n    int sentinel = \"not a number\";\n}\n",
    );
    let mut doc = Document::open(source, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, root, &mut doc, test_support::languages());

    let sync = |state: &mut LspState, doc: &mut Document| {
        let _ = state.sync(&settings, Some(root), std::slice::from_mut(doc), test_support::languages(), &noop_waker());
        std::thread::sleep(Duration::from_millis(100));
    };
    let messages = |doc: &Document| doc.lsp_diagnostics.iter().map(|d| d.message.clone()).collect::<Vec<_>>();
    let watches_the_pom = |state: &LspState| {
        matches!(state.servers.get("jdtls"), Some(Slot::Ready { file_watchers, .. })
            if file_watchers.wants(&pom_path, lsp_types::FileChangeType::CHANGED))
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    while !messages(&doc).iter().any(|m| m == "The import org.slf4j cannot be resolved") || !watches_the_pom(&state) {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "jdtls never reported the missing import: {:?}", messages(&doc));
    }

    std::fs::write(
        &pom_path,
        pom(concat!(
            "  <dependencies><dependency>\n",
            "    <groupId>org.slf4j</groupId><artifactId>slf4j-api</artifactId><version>2.0.17</version>\n",
            "  </dependency></dependencies>\n",
        )),
    )
    .unwrap();
    state.files_changed_on_disk(&ChangedFiles::from([(pom_path.clone(), false)]));
    // The sentinel alone: the list is also empty for a moment while jdt.ls
    // rebuilds.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        sync(&mut state, &mut doc);
        let left = messages(&doc);
        if left.len() == 1 && left[0].contains("cannot convert from String to int") {
            break;
        }
        assert!(Instant::now() < deadline, "jdtls never read the pom again: {left:?}");
    }
}

/// The whole of the "Add lombok to pom.xml" quick fix: the diagnostic jdt.ls
/// really sends is answered with it, and the changed `pom.xml` makes every
/// error go away, accessors Lombok generates included.
///
/// The Spring Boot parent matters: its POM takes jdt.ls long enough to read
/// again that the restart for Lombok's agent catches it half-way, and the
/// workspace it leaves behind never sees the dependency
/// (`jdtls_workspace_args` in the spring extension).
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, Spring Boot 4.2.0 and its lombok in ~/.m2; run with --ignored"]
fn java_missing_lombok_is_put_right_by_its_quick_fix_against_a_real_server() {
    test_support::install_grammars();
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let root = dir.path();
    let pom = test_support::write_file(
        root,
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <parent>\n",
            "    <groupId>org.springframework.boot</groupId>\n",
            "    <artifactId>spring-boot-starter-parent</artifactId>\n",
            "    <version>4.2.0</version>\n",
            "  </parent>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>missing-lombok-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><java.version>21</java.version></properties>\n",
            "</project>\n",
        ),
    );
    let main_dir = root.join("src/main/java/com/example");
    std::fs::create_dir_all(&main_dir).expect("create the fixture's source tree");
    let source = test_support::write_file(
        &main_dir,
        "Task.java",
        concat!(
            "package com.example;\n",
            "import lombok.Data;\n",
            "@Data\n",
            "public class Task {\n",
            "    private String title;\n",
            "    static String titleOf(Task task) { return task.getTitle(); }\n",
            "    int sentinel = \"not a number\";\n",
            "}\n",
        ),
    );
    let mut doc = Document::open(source, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, root, &mut doc, test_support::languages());

    let sync = |state: &mut LspState, doc: &mut Document| {
        let _ = state.sync(&settings, Some(root), std::slice::from_mut(doc), test_support::languages(), &noop_waker());
        std::thread::sleep(Duration::from_millis(100));
    };
    let messages = |doc: &Document| doc.lsp_diagnostics.iter().map(|d| d.message.clone()).collect::<Vec<_>>();
    let fixes_of = |doc: &Document, message: &str| {
        let diagnostic = doc.lsp_diagnostics.iter().find(|d| d.message == message)?;
        assert_eq!(diagnostic.severity, Severity::Error);
        let source = doc.buffer.to_string();
        Some(syntax::project_fixes(doc.language?, root, &doc.path, &source, diagnostic.range.start))
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    let fixes = loop {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "jdtls never reported the missing import: {:?}", messages(&doc));
        let on_import = fixes_of(&doc, "The import lombok cannot be resolved");
        let on_use = fixes_of(&doc, "Data cannot be resolved to a type");
        if let (Some(on_import), Some(on_use)) = (on_import, on_use) {
            assert_eq!(on_import, on_use);
            break on_import;
        }
    };
    assert_eq!(fixes.len(), 1);

    let fixed = syntax::apply_project_fix(&fixes[0], &std::fs::read_to_string(&pom).unwrap()).expect("the fix applies");
    std::fs::write(&pom, fixed).unwrap();
    state.files_changed_on_disk(&ChangedFiles::from([(pom, false)]));
    // The sentinel alone: an empty list could be the restarted server not
    // having looked yet.
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        sync(&mut state, &mut doc);
        let left = messages(&doc);
        if left.len() == 1 && left[0].contains("cannot convert from String to int") {
            break;
        }
        assert!(Instant::now() < deadline, "errors left after the fix: {left:?}");
    }
}

/// Names used without any import: `@Data` in a project without Lombok is
/// answered with the dependency and the import, after which its error is
/// gone; `@RestController` with only the server's own import, since the
/// project already has `spring-web` though not the starter it is known by.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, Spring Boot 4.2.0 and its lombok and spring-web in ~/.m2; run with --ignored"]
fn java_names_without_an_import_get_a_missing_dependency_only_against_a_real_server() {
    use crate::widgets::editor::{CodeActionGutter, QuickFix};

    test_support::install_grammars();
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let root = dir.path();
    let pom = test_support::write_file(
        root,
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <parent>\n",
            "    <groupId>org.springframework.boot</groupId>\n",
            "    <artifactId>spring-boot-starter-parent</artifactId>\n",
            "    <version>4.2.0</version>\n",
            "  </parent>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>missing-import-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><java.version>21</java.version></properties>\n",
            "  <dependencies>\n",
            "    <dependency>\n",
            "      <groupId>org.springframework</groupId>\n",
            "      <artifactId>spring-web</artifactId>\n",
            "    </dependency>\n",
            "  </dependencies>\n",
            "</project>\n",
        ),
    );
    let main_dir = root.join("src/main/java/com/example");
    std::fs::create_dir_all(&main_dir).expect("create the fixture's source tree");
    let source = test_support::write_file(
        &main_dir,
        "Task.java",
        "package com.example;\n\n@Data\n@RestController\npublic class Task {\n    private String title;\n}\n",
    );
    let mut doc = Document::open(source.clone(), test_support::languages()).expect("open the fixture");
    doc.project_root = Some(root.to_path_buf());
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, root, &mut doc, test_support::languages());

    let sync = |state: &mut LspState, doc: &mut Document| {
        let _ = state.sync(&settings, Some(root), std::slice::from_mut(doc), test_support::languages(), &noop_waker());
        std::thread::sleep(Duration::from_millis(100));
    };
    let unresolved = |doc: &Document, name: &str| {
        doc.lsp_diagnostics.iter().any(|d| d.message == format!("{name} cannot be resolved to a type"))
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut gutter = CodeActionGutter::default();
    let mut offers_on = |line: usize, name: &str| loop {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "no answer for {name}: {:?}", doc.lsp_diagnostics);
        if !unresolved(&doc, name) {
            continue;
        }
        gutter.update(&mut doc, line, &mut state);
        // Early answers come before the classpath is known.
        if let Some(offers) = gutter.settled_offers().filter(|offers| !offers.is_empty()) {
            break offers.into_iter().map(|(title, fix)| (title.to_string(), fix.clone())).collect::<Vec<_>>();
        }
        if gutter.settled_offers().is_some() {
            gutter.clear();
        }
    };

    let titles = |offers: &[(String, QuickFix)]| offers.iter().map(|(title, _)| title.clone()).collect::<Vec<_>>();
    let offers = offers_on(3, "RestController");
    assert!(!offers.iter().any(|(_, fix)| matches!(fix, QuickFix::Project { .. })), "{:?}", titles(&offers));
    assert!(offers.iter().any(|(title, _)| title.contains("Import 'RestController'")), "{:?}", titles(&offers));

    let offers = offers_on(2, "Data");
    let QuickFix::Project { fix, source_file } = &offers[0].1 else {
        panic!("the dependency comes first: {:?}", titles(&offers))
    };
    assert_eq!(fix.import.as_deref(), Some("lombok.Data"));

    let mut parsers = vec![crate::panels::tabs::open_parser_for(&mut doc)];
    let mut editor = fg_core::EditorState::default();
    editor.open_tabs.push(doc);
    let ctx = egui::Context::default();
    crate::workspace_edit::apply_project_fix(&ctx, fix, &mut editor, &mut parsers, &mut None, &Default::default()).unwrap();
    crate::workspace_edit::add_import_of(&ctx, fix, source_file, &mut editor, &mut parsers).unwrap();
    let mut doc = editor.open_tabs.remove(0);
    assert!(doc.buffer.to_string().starts_with("package com.example;\n\nimport lombok.Data;\n"));
    state.files_changed_on_disk(&ChangedFiles::from([(pom, false)]));
    let deadline = Instant::now() + Duration::from_secs(90);
    // The other name stays unresolved: an empty list could be a restarted
    // server not having looked yet.
    while doc.lsp_diagnostics.len() != 1 || !unresolved(&doc, "RestController") {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "errors left after the fix: {:?}", doc.lsp_diagnostics);
    }
}

/// Names other libraries share, and static methods, in a project with only
/// Spring Data's commons and Mockito. The server's own `@Id` comes before
/// JPA's, `mock` is only imported since Mockito is declared, and `assertThat`
/// is answered with the test starter and an `import static`, after which both
/// errors are gone.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, Spring Boot 4.2.0 and its spring-data-commons, mockito-core and test starter in ~/.m2; run with --ignored"]
fn java_shared_names_and_static_methods_get_a_missing_dependency_against_a_real_server() {
    use crate::widgets::editor::{CodeActionGutter, QuickFix};

    test_support::install_grammars();
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let root = dir.path();
    let pom = test_support::write_file(
        root,
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <parent>\n",
            "    <groupId>org.springframework.boot</groupId>\n",
            "    <artifactId>spring-boot-starter-parent</artifactId>\n",
            "    <version>4.2.0</version>\n",
            "  </parent>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>shared-names-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><java.version>21</java.version></properties>\n",
            "  <dependencies>\n",
            "    <dependency>\n",
            "      <groupId>org.springframework.data</groupId>\n",
            "      <artifactId>spring-data-commons</artifactId>\n",
            "    </dependency>\n",
            "    <dependency>\n",
            "      <groupId>org.mockito</groupId>\n",
            "      <artifactId>mockito-core</artifactId>\n",
            "    </dependency>\n",
            "  </dependencies>\n",
            "</project>\n",
        ),
    );
    let test_dir = root.join("src/test/java/com/example");
    std::fs::create_dir_all(&test_dir).expect("create the fixture's source tree");
    let source = concat!(
        "package com.example;\n",
        "\n",
        "class TaskTest {\n",
        "    @Id\n",
        "    Long id;\n",
        "    void a() {\n",
        "        mock(String.class);\n",
        "        assertThat(id);\n",
        "    }\n",
        "}\n",
    );
    let path = test_support::write_file(&test_dir, "TaskTest.java", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    doc.project_root = Some(root.to_path_buf());
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, root, &mut doc, test_support::languages());

    let sync = |state: &mut LspState, doc: &mut Document| {
        let _ = state.sync(&settings, Some(root), std::slice::from_mut(doc), test_support::languages(), &noop_waker());
        std::thread::sleep(Duration::from_millis(100));
    };
    let reported = |doc: &Document, name: &str| doc.lsp_diagnostics.iter().any(|d| d.message.contains(name));
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut gutter = CodeActionGutter::default();
    // Asked again until `ready`: early answers come before the classpath is
    // known.
    type Ready<'a> = &'a dyn Fn(&[(String, QuickFix)]) -> bool;
    let mut offers_on = |line: usize, name: &str, ready: Ready| loop {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "no answer for {name}: {:?}", doc.lsp_diagnostics);
        if !reported(&doc, name) {
            continue;
        }
        gutter.update(&mut doc, line, &mut state);
        let Some(offers) = gutter.settled_offers() else { continue };
        let offers: Vec<_> = offers.into_iter().map(|(title, fix)| (title.to_string(), fix.clone())).collect();
        if ready(&offers) {
            break offers;
        }
        gutter.clear();
    };
    let is_project = |(_, fix): &(String, QuickFix)| matches!(fix, QuickFix::Project { .. });

    let offers = offers_on(3, "Id", &|offers| offers.iter().any(|(title, _)| title.contains("org.springframework.data")));
    assert!(is_project(offers.last().unwrap()) && !is_project(&offers[0]));
    assert!(offers.last().unwrap().0.ends_with("jakarta.persistence.Id"));

    let offers = offers_on(6, "mock", &|offers| offers.iter().any(|(title, _)| title.contains("Create method 'mock")));
    let QuickFix::Project { fix: mock_import, .. } = &offers[0].1 else {
        panic!("the import comes first: {}", offers[0].0)
    };
    assert_eq!((&mock_import.file, mock_import.import.as_deref()), (&None, Some("org.mockito.Mockito.mock")));
    assert!(!is_project(&offers[1]), "Mockito is declared by itself");
    let mock_import = mock_import.clone();

    let offers = offers_on(7, "assertThat", &|offers| offers.iter().any(is_project));
    let QuickFix::Project { fix, source_file } = &offers[0].1 else {
        panic!("the dependency comes first: {}", offers[0].0)
    };

    let mut parsers = vec![crate::panels::tabs::open_parser_for(&mut doc)];
    let mut editor = fg_core::EditorState::default();
    editor.open_tabs.push(doc);
    let ctx = egui::Context::default();
    for fix in [fix, &mock_import] {
        crate::workspace_edit::apply_project_fix(&ctx, fix, &mut editor, &mut parsers, &mut None, &Default::default()).unwrap();
        crate::workspace_edit::add_import_of(&ctx, fix, source_file, &mut editor, &mut parsers).unwrap();
    }
    let mut doc = editor.open_tabs.remove(0);
    let import = "import static org.assertj.core.api.Assertions.assertThat;\nimport static org.mockito.Mockito.mock;";
    assert!(doc.buffer.to_string().starts_with(&format!("package com.example;\n\n{import}\n")));
    state.files_changed_on_disk(&ChangedFiles::from([(pom, false)]));
    let deadline = Instant::now() + Duration::from_secs(90);
    // `@Id` stays unresolved: an empty list could be a server not having
    // looked yet.
    while ["assertj", "assertThat", "mock"].iter().any(|name| reported(&doc, name)) || !reported(&doc, "Id") {
        sync(&mut state, &mut doc);
        assert!(Instant::now() < deadline, "errors left after the fix: {:?}", doc.lsp_diagnostics);
    }
}

/// Completing a type the file does not import yet (`ArrayLis`) must come
/// back with the `import` as an additional edit: the popup applies it on
/// accept, and jdt.ls only sends it up front when the client does not ask
/// to resolve it later (`resolveAdditionalTextEditsSupport`, the spring
/// extension's initialization options). Retries for the same reason the
/// hover test does: early answers come before the project is built.
#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_type_completion_against_a_real_server_carries_its_import() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let source = "public class Sample {\n    void run() {\n        ArrayLis\n    }\n}\n";
    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "Sample.java", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, dir.path(), &mut doc, test_support::languages());

    let cursor = source.find("ArrayLis").expect("the fixture types a partial name") + "ArrayLis".len();
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let rx = state
            .request_completion(&mut doc, cursor, crate::lsp_state::CompletionTrigger::Typing)
            .expect("a Ready Java session should accept the request");
        let value = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the server answers the completion request")
            .expect("the server replied successfully");
        let list: Option<lsp_types::CompletionResponse> = serde_json::from_value(value).expect("a completion reply");
        let items = match list {
            Some(lsp_types::CompletionResponse::Array(items)) => items,
            Some(lsp_types::CompletionResponse::List(list)) => list.items,
            None => Vec::new(),
        };
        if let Some(array_list) = items.iter().find(|item| item.label.starts_with("ArrayList ") || item.label == "ArrayList") {
            let imports: Vec<&str> = array_list
                .additional_text_edits
                .iter()
                .flatten()
                .map(|edit| edit.new_text.as_str())
                .collect();
            assert!(
                imports.iter().any(|text| text.contains("import java.util.ArrayList;")),
                "ArrayList came without its import: {array_list:?}"
            );
            break;
        }
        assert!(Instant::now() < deadline, "jdtls never offered ArrayList; last labels: {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// A Maven project using Lombok: jdt.ls must see the constructor and
/// accessors Lombok generates, which it only does with Lombok loaded as a
/// Java agent (the spring extension's `lombok::lombok_agent`, taken from
/// the local Maven repository). Without it jdt.ls reports
/// `The constructor Task(Long, String) is undefined`.
///
/// `#[ignore]`d like the other real-server tests; also needs
/// `org.projectlombok:lombok:1.18.48` in `~/.m2/repository`.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21 and lombok 1.18.48 in ~/.m2; run with --ignored"]
fn java_lombok_generated_members_resolve_against_a_real_server() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let root = dir.path();
    test_support::write_file(
        root,
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>lombok-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><maven.compiler.release>21</maven.compiler.release></properties>\n",
            "  <dependencies><dependency>\n",
            "    <groupId>org.projectlombok</groupId><artifactId>lombok</artifactId>\n",
            "    <version>1.18.48</version><scope>provided</scope>\n",
            "  </dependency></dependencies>\n",
            "</project>\n",
        ),
    );
    let main_dir = root.join("src/main/java/com/example");
    std::fs::create_dir_all(&main_dir).expect("create the fixture's source tree");
    test_support::write_file(
        &main_dir,
        "Task.java",
        concat!(
            "package com.example;\n",
            "import lombok.AllArgsConstructor;\n",
            "import lombok.Data;\n",
            "@Data\n",
            "@AllArgsConstructor\n",
            "public class Task {\n",
            "    private Long id;\n",
            "    private String title;\n",
            "}\n",
        ),
    );
    let user = test_support::write_file(
        &main_dir,
        "Board.java",
        concat!(
            "package com.example;\n",
            "public class Board {\n",
            "    String first() {\n",
            "        Task task = new Task(1L, \"Study Java\");\n",
            "        int sentinel = \"not a number\";\n",
            "        return task.getTitle();\n",
            "    }\n",
            "}\n",
        ),
    );

    let mut doc = Document::open(user, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, root, &mut doc, test_support::languages());

    // Early reports can come before the Maven import has finished (`Task`
    // unresolved, say), so this waits for a report that holds the
    // sentinel and nothing else; without the agent the constructor error
    // never goes away and the deadline fails the test.
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let errors = state.sync(&settings, Some(root), std::slice::from_mut(&mut doc), test_support::languages(), &noop_waker());
        assert!(errors.is_empty(), "language server lifecycle errors: {errors:?}");
        let messages: Vec<String> = doc.lsp_diagnostics.iter().map(|d| d.message.clone()).collect();
        if messages.len() == 1 && messages[0].contains("cannot convert from String to int") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Lombok's generated members never resolved; last diagnostics: {messages:?}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A Spring MVC test is written with static methods (`get`, `status`,
/// `containsString`) that live in classes the file never names, so jdt.ls
/// offers them, with their `import static`, only for the classes the spring
/// extension lists (`java.completion.favoriteStaticMembers`).
///
/// `#[ignore]`d like the other real-server tests; also needs
/// `spring-boot-starter-webmvc-test` 4.2.0 and what it brings in
/// `~/.m2/repository`.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21 and spring-boot-starter-webmvc-test 4.2.0 in ~/.m2; run with --ignored"]
fn java_test_completions_against_a_real_server_carry_their_static_imports() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    let root = dir.path();
    test_support::write_file(
        root,
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <parent>\n",
            "    <groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId>\n",
            "    <version>4.2.0</version><relativePath/>\n",
            "  </parent>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>mvc-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><java.version>21</java.version></properties>\n",
            "  <dependencies><dependency>\n",
            "    <groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-webmvc-test</artifactId>\n",
            "    <scope>test</scope>\n",
            "  </dependency></dependencies>\n",
            "</project>\n",
        ),
    );
    let test_dir = root.join("src/test/java/com/example");
    std::fs::create_dir_all(&test_dir).expect("create the fixture's source tree");
    let path = test_support::write_file(&test_dir, "HomeTest.java", "package com.example;\n\nclass HomeTest {\n}\n");
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, root, &mut doc, test_support::languages());

    let in_class = |body: &str| format!("package com.example;\n\nclass HomeTest {{\n    {body}\n}}\n");
    let in_method = |body: &str| {
        in_class(&format!(
            "org.springframework.test.web.servlet.MockMvc mvc;\n    void home() throws Exception {{\n        {body}\n    }}"
        ))
    };
    let cases = [
        ("package com.example;\n\n@WebMvcT|\nclass HomeTest {\n}\n".to_string(), "org.springframework.boot.webmvc.test.autoconfigure.WebMvcTest"),
        (in_class("MockMv|"), "org.springframework.test.web.servlet.MockMvc"),
        (in_method("mvc.perform(get|)"), "static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get"),
        (in_method("mvc.perform(null).andExpect(stat|)"), "static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status"),
        (in_method("mvc.perform(null).andExpect(vie|)"), "static org.springframework.test.web.servlet.result.MockMvcResultMatchers.view"),
        (in_method("mvc.perform(null).andExpect(cont|)"), "static org.springframework.test.web.servlet.result.MockMvcResultMatchers.content"),
        (in_method("Object o = containsStr|"), "static org.hamcrest.Matchers.containsString"),
        (in_method("assertTh|"), "static org.assertj.core.api.Assertions.assertThat"),
        (in_method("assertEq|"), "static org.junit.jupiter.api.Assertions.assertEquals"),
        (in_method("whe|"), "static org.mockito.Mockito.when"),
    ];
    // Early answers come before the Maven import has finished, so each case
    // is retried until the one shared deadline.
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut missing: Vec<String> = Vec::new();
    for (marked, import) in &cases {
        let cursor = marked.find('|').expect("a caret marker");
        doc.buffer.replace(ropey::Rope::from_str(&marked.replacen('|', "", 1)));
        doc.lsp_version += 1;
        doc.lsp_sync_pending = true;
        let wanted = format!("import {import};");
        let patience = if missing.is_empty() { deadline } else { Instant::now() + Duration::from_secs(10) };
        loop {
            let value = state
                .request_completion(&mut doc, cursor, crate::lsp_state::CompletionTrigger::Typing)
                .expect("a Ready Java session should accept the request")
                .recv_timeout(Duration::from_secs(60))
                .expect("the server answers the completion request")
                .expect("the server replied successfully");
            let items = match serde_json::from_value(value).expect("a completion reply") {
                Some(lsp_types::CompletionResponse::Array(items)) => items,
                Some(lsp_types::CompletionResponse::List(list)) => list.items,
                None => Vec::new(),
            };
            if items.iter().flat_map(|item| item.additional_text_edits.iter().flatten()).any(|edit| edit.new_text.contains(&wanted)) {
                break;
            }
            if Instant::now() >= patience {
                missing.push(format!("{wanted} among {:?}", items.iter().map(|item| &item.label).take(8).collect::<Vec<_>>()));
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    assert!(missing.is_empty(), "completions without their import:\n{}", missing.join("\n"));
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

/// The Python extension's Jedi server answers a completion on a class instance
/// with the class's own members. `#[ignore]`d: needs `jedi-language-server`
/// (`pip install jedi-language-server`); point `FOXGARDEN_JEDI_LANGUAGE_SERVER`
/// at it and run `cargo test -p foxgarden --bin foxgarden -- --ignored jedi`.
#[test]
#[ignore = "needs jedi-language-server; set FOXGARDEN_JEDI_LANGUAGE_SERVER and run with --ignored"]
fn jedi_completion_against_a_real_server_returns_the_receivers_own_members() {
    let binary = std::env::var("FOXGARDEN_JEDI_LANGUAGE_SERVER").expect("FOXGARDEN_JEDI_LANGUAGE_SERVER names the server");
    let before_dot = "class Greeter:\n    def hello(self):\n        return 1\n\n    def goodbye(self):\n        return 2\n\n\ng = Greeter()\ng\n";
    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "app.py", before_dot);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jedi", &binary);

    let mut state = LspState::default();
    sync_until_ready(&mut state, "jedi", &settings, dir.path(), &mut doc, test_support::languages());

    let typed = before_dot.replacen("\ng\n", "\ng.\n", 1);
    doc.buffer.replace(ropey::Rope::from_str(&typed));
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    let anchor = typed.rfind("g.").expect("the fixture contains the receiver") + "g.".len();

    let rx = state
        .request_completion(&mut doc, anchor, crate::lsp_state::CompletionTrigger::Character("."))
        .expect("a Ready Python session should accept the request");
    let value = rx
        .recv_timeout(Duration::from_secs(30))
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
    for member in ["hello", "goodbye"] {
        assert!(labels.iter().any(|l| l == member), "no `{member}` among {labels:?}");
    }
}

/// With no path configured, the server is found in the project's own virtual
/// environment and handed that environment's interpreter, and the handshake
/// still completes. `#[ignore]`d like the test above: it links the server
/// named by `FOXGARDEN_JEDI_LANGUAGE_SERVER` and its interpreter into a
/// `.venv` of a scratch project.
#[cfg(unix)]
#[test]
#[ignore = "needs jedi-language-server; set FOXGARDEN_JEDI_LANGUAGE_SERVER and run with --ignored"]
fn jedi_is_started_from_the_projects_virtual_environment_without_any_setting() {
    let server = PathBuf::from(std::env::var("FOXGARDEN_JEDI_LANGUAGE_SERVER").expect("FOXGARDEN_JEDI_LANGUAGE_SERVER names the server"));
    let dir = test_support::tempdir();
    let bin = dir.path().join(".venv/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(&server, bin.join("jedi-language-server")).unwrap();
    std::os::unix::fs::symlink(server.with_file_name("python"), bin.join("python")).unwrap();
    let path = test_support::write_file(dir.path(), "app.py", "import os\nos.pa\n");
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings {
        enabled: true,
        ..Default::default()
    };

    let mut state = LspState::default();
    sync_until_ready(&mut state, "jedi", &settings, dir.path(), &mut doc, test_support::languages());
    let anchor = "import os\nos.pa".len();
    let rx = state.request_completion(&mut doc, anchor, crate::lsp_state::CompletionTrigger::Character(".")).expect("a Ready Python session accepts the request");
    let value = rx.recv_timeout(Duration::from_secs(30)).expect("answers").expect("replies");
    let labels: Vec<String> = serde_json::from_value::<lsp_types::CompletionResponse>(value)
        .map(|response| match response {
            lsp_types::CompletionResponse::Array(items) => items,
            lsp_types::CompletionResponse::List(list) => list.items,
        })
        .expect("a well-formed completion response")
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert!(labels.iter().any(|l| l == "path"), "no `path` among {labels:?}");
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
        ("A.svelte", "<ul><li   id='a'>a</li></ul>\n", "svelte-language-server", "<ul><li id=\"a\">a</li></ul>\n"),
    ] {
        let dir = project_with_node_modules();
        assert_eq!(formatted_by(dir.path(), file, source, server_id), expected, "{file}");
    }
}

#[test]
fn a_server_is_asked_to_format_only_where_it_offers_to() {
    let provider = |provider: serde_json::Value| serde_json::json!({ "capabilities": { "documentFormattingProvider": provider } });
    assert!(offers(&provider(serde_json::json!(true)), "documentFormattingProvider"));
    assert!(offers(&provider(serde_json::json!({ "workDoneProgress": true })), "documentFormattingProvider"));
    assert!(!offers(&provider(serde_json::json!(false)), "documentFormattingProvider"));
    assert!(!offers(&serde_json::json!({ "capabilities": {} }), "documentFormattingProvider"));
}

/// One past the end of an LF-terminated line is not a column on that line;
/// it used to resolve to the start of the next one.
#[test]
fn utf16_range_to_bytes_rejects_a_column_past_an_lf_lines_end() {
    let text = "abc\ndef\n";
    let past_end = lsp_types::Range {
        start: lsp_types::Position { line: 0, character: 4 },
        end: lsp_types::Position { line: 0, character: 4 },
    };
    assert_eq!(utf16_range_to_bytes(text, past_end), None);
    let at_end = lsp_types::Range {
        start: lsp_types::Position { line: 0, character: 3 },
        end: lsp_types::Position { line: 0, character: 3 },
    };
    assert_eq!(utf16_range_to_bytes(text, at_end), Some(3..3));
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

    let Err(message) = start_session("test", "Jedi Language Server", config, &noop_waker()) else {
        panic!("a missing program cannot start");
    };

    assert!(message.contains("Jedi Language Server"), "{message}");
    assert!(message.contains("`foxgarden-no-such-language-server`"), "{message}");
    assert!(!message.contains("os error"), "{message}");
}

/// `TECHNICAL_DEBT.md` #35: jdtls reports an unused import as a warning,
/// and tags it `Unnecessary` (painted faded) only when the client declares
/// `publishDiagnostics.tagSupport`. A Maven layout, as in a Spring project.
#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_unused_import_against_a_real_server_is_tagged_unnecessary() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    test_support::write_file(
        dir.path(),
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>unused-import-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><maven.compiler.release>21</maven.compiler.release></properties>\n",
            "</project>\n",
        ),
    );
    let src = dir.path().join("src/main/java/com/example");
    std::fs::create_dir_all(&src).expect("create the fixture's source tree");
    let source = "package com.example;\n\nimport java.util.List;\n\npublic class Sample {\n}\n";
    let path = test_support::write_file(&src, "Sample.java", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, dir.path(), &mut doc, test_support::languages());

    let deadline = Instant::now() + Duration::from_secs(180);
    let import = source.find("java.util.List").expect("the fixture imports List");
    loop {
        let errors = state.sync(&settings, Some(dir.path()), std::slice::from_mut(&mut doc), test_support::languages(), &noop_waker());
        assert!(errors.is_empty(), "language server lifecycle errors: {errors:?}");
        if let Some(unused) = doc.lsp_diagnostics.iter().find(|d| d.range.start == import) {
            assert_eq!(unused.severity, fg_core::Severity::Warning, "{unused:?}");
            assert!(
                unused.server.as_ref().is_some_and(|server| server.unnecessary),
                "the unused import must come tagged Unnecessary: {unused:?}"
            );
            break;
        }
        assert!(Instant::now() < deadline, "jdtls never reported the unused import: {:?}", doc.lsp_diagnostics);
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Settings > Project Settings reach jdt.ls: the POM says Java 21, the project
/// settings Java 17, so a Java 21 construct is an error until the setting is
/// taken back, which restarts the server.
#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_language_level_of_the_project_settings_reaches_a_real_server() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let dir = test_support::tempdir();
    test_support::write_file(
        dir.path(),
        "pom.xml",
        concat!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n",
            "  <modelVersion>4.0.0</modelVersion>\n",
            "  <groupId>com.example</groupId>\n",
            "  <artifactId>project-settings-fixture</artifactId>\n",
            "  <version>1.0.0</version>\n",
            "  <properties><maven.compiler.release>21</maven.compiler.release></properties>\n",
            "</project>\n",
        ),
    );
    let src = dir.path().join("src/main/java/com/example");
    std::fs::create_dir_all(&src).expect("create the fixture's source tree");
    let source = concat!(
        "package com.example;\n\npublic class Sample {\n    static String name(Object value) {\n",
        "        return switch (value) { case Integer i -> \"int\"; default -> \"other\"; };\n    }\n}\n",
    );
    let path = test_support::write_file(&src, "Sample.java", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings {
        enabled: true,
        ..Default::default()
    }
    .with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
    let mut project = fg_core::ProjectConfig::default();
    project.settings.insert("java.language_level".to_owned(), "17".to_owned());
    fg_core::save_project_config(dir.path(), &project).expect("save the project settings");

    let mut state = LspState::default();
    let mut sync_until = |doc: &mut Document, what: &str, done: &dyn Fn(&Document) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            let errors =
                state.sync(&settings, Some(dir.path()), std::slice::from_mut(doc), test_support::languages(), &noop_waker());
            assert!(errors.is_empty(), "language server lifecycle errors: {errors:?}");
            if done(doc) {
                break;
            }
            assert!(Instant::now() < deadline, "{what}: {:?}", doc.lsp_diagnostics);
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    let refused = |doc: &Document| doc.lsp_diagnostics.iter().any(|d| d.message.contains("source level 21"));
    sync_until(&mut doc, "jdtls never compiled at the project's level", &refused);

    project.settings.clear();
    fg_core::save_project_config(dir.path(), &project).expect("save the project settings");
    sync_until(&mut doc, "jdtls never went back to the level of the POM", &|doc| !refused(doc));
}

#[path = "lsp_state_test/java_debug_test.rs"]
mod java_debug_test;

#[cfg(unix)]
#[path = "lsp_state_test/python_debug_test.rs"]
mod python_debug_test;

#[path = "lsp_state_test/led_server_test.rs"]
pub(crate) mod led_server_test;

#[path = "lsp_state_test/lombok_project_test.rs"]
pub(crate) mod lombok_project_test;

#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_is_formatted_by_a_real_server_with_the_indentation_it_is_given() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let source = "public class Sample{\nint  size( ){return 1;}\n}\n";
    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "Sample.java", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings { enabled: true, ..Default::default() }.with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();

    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, dir.path(), &mut doc, test_support::languages());
    let indent = IndentSettings { width: 3, ..IndentSettings::default() };
    let reply = state.request_formatting(&mut doc, indent).expect("the server offers to format").recv_timeout(Duration::from_secs(60));
    let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(reply.unwrap().unwrap()).unwrap();
    let formatted = crate::workspace_edit::apply_text_edits(source, &edits).unwrap();
    assert_eq!(formatted, "public class Sample {\n   int size() {\n      return 1;\n   }\n}\n");
}

/// What jdt.ls itself says a call takes reads as `parameter_info` expects.
#[test]
#[ignore = "needs a real jdtls install and a JDK 21; run with --ignored"]
fn java_signature_help_against_a_real_server_lists_the_overloads() {
    let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
    let source = "public class Sample {\n    void run() {\n        \"a\".substring(1, );\n    }\n}\n";
    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "Sample.java", source);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let mut settings = LspSettings { enabled: true, ..Default::default() }.with_binary("jdtls", &binary.display().to_string());
    *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();

    let mut state = LspState::default();
    sync_until_java_ready(&mut state, &settings, dir.path(), &mut doc, test_support::languages());
    let caret = source.find(", )").unwrap() + 2;
    let deadline = Instant::now() + Duration::from_secs(60);
    let reply = loop {
        state.sync(&settings, Some(dir.path()), std::slice::from_mut(&mut doc), test_support::languages(), &noop_waker());
        let reply = state.request_signature_help(&mut doc, caret).map(|rx| rx.recv_timeout(Duration::from_secs(60)));
        if let Some(Ok(Ok(reply))) = reply
            && reply["signatures"].as_array().is_some_and(|signatures| !signatures.is_empty())
        {
            break reply;
        }
        assert!(Instant::now() < deadline, "jdtls never told of the call");
        std::thread::sleep(Duration::from_secs(1));
    };
    println!("{reply:#}");
    assert_eq!(reply["signatures"].as_array().unwrap().len(), 2, "{reply:#}");
    assert!(reply["signatures"][0]["parameters"][0]["label"].is_string() || reply["signatures"][0]["parameters"][0]["label"].is_array());
}
