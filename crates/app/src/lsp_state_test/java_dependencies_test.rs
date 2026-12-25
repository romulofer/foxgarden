//! Dependencies a Java project lacks, against a real jdt.ls.

use std::time::{Duration, Instant};

use fg_core::{Document, Severity};

use super::{noop_waker, real_server_binary, sync_until_java_ready};
use crate::file_watch::ChangedFiles;
use crate::lsp_settings::LspSettings;
use crate::lsp_state::*;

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
