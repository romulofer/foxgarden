//! A Maven project using Lombok beside a real jdt.ls, for the tests of what
//! the editor makes of its answers.

use super::*;

/// Needs a real jdtls install, a JDK 21 and `org.projectlombok:lombok:1.18.48`
/// in `~/.m2/repository`.
pub(crate) struct LombokProject {
    dir: tempfile::TempDir,
    settings: LspSettings,
    pub(crate) lsp: LspState,
}

impl LombokProject {
    /// The project and its `Board.java`, holding `source`. No server runs
    /// until the first `sync`.
    pub(crate) fn with_board(source: &str) -> (Self, Document) {
        let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
        let dir = test_support::tempdir();
        let pom = concat!(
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
        );
        test_support::write_file(dir.path(), "pom.xml", pom);
        let package = dir.path().join("src/main/java/com/example");
        std::fs::create_dir_all(&package).unwrap();
        let board = test_support::write_file(&package, "Board.java", source);
        let doc = Document::open(board, test_support::languages()).expect("open the fixture");

        let mut settings = LspSettings { enabled: true, ..Default::default() }.with_binary("jdtls", &binary.display().to_string());
        *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
        (Self { dir, settings, lsp: LspState::default() }, doc)
    }

    /// What the app does on every frame: starts the server and moves it along.
    pub(crate) fn sync(&mut self, doc: &mut Document) {
        let docs = std::slice::from_mut(doc);
        let errors = self.lsp.sync(&self.settings, Some(self.dir.path()), docs, test_support::languages(), &noop_waker());
        assert!(errors.is_empty(), "language server lifecycle errors: {errors:?}");
    }
}
