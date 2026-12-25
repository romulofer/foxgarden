//! Against a real jdt.ls.

use std::path::Path;
use std::time::{Duration, Instant};

use fg_core::{Document, Severity};

use super::{noop_waker, real_server_binary, sync_until_java_ready};
use crate::file_watch::ChangedFiles;
use crate::lsp_settings::LspSettings;
use crate::lsp_state::project_problems::FileProblem;
use crate::lsp_state::*;
use crate::style::indent::IndentSettings;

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
