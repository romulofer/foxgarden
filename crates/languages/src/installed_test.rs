use super::*;
use fg_extension::Registry;

const MINIMAL: &str = r##"
id = "ini-lang"
name = "INI"
version = "0.1.0"
schema_version = 1

[[languages]]
id = "ini"
display_name = "INI"
file_extensions = ["INI"]
filename_patterns = [{ stem = "Cargo", match = "with_affix" }]
line_comment = "#"
interpreters = ["ini-run"]

[[grammars]]
language_id = "ini"
library = "ini.so"
symbol = "tree_sitter_ini"
highlights = "highlights.scm"
node_kinds = { scopes = ["table"], foldable = ["table"], import = "use" }

[[file_icons]]
language_id = "ini"
glyph = ""

[[snippets]]
language_id = "ini"
trigger = "dep"
body = "name = \"$0\""

[[keywords]]
language_id = "ini"
words = ["true", "false"]
"##;

fn install(root: &Path, dir: &str, manifest: &str) -> PathBuf {
    let dir = root.join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
    dir
}

fn with_query(dir: &Path) {
    std::fs::write(dir.join("highlights.scm"), "(comment) @comment").unwrap();
}

#[test]
fn a_manifest_becomes_the_contributions_it_declares() {
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "ini-lang", MINIMAL);
    with_query(&dir);

    let extension = InstalledExtension::load(&dir).unwrap();
    assert_eq!(extension.manifest().id, "ini-lang");
    let contributions = extension.contributions();

    let language = &contributions.languages[0];
    assert_eq!(language.file_extensions, vec!["ini"], "extensions are matched lowercase");
    assert_eq!(contributions.script_interpreters, [ScriptInterpreters::new("ini", &["ini-run"])]);
    assert!(language.filename_patterns[0].matches("Cargo.lock"));
    assert_eq!(language.comments, fg_extension::CommentTokens::line("#"));

    let grammar = &contributions.grammars[0];
    assert_eq!(grammar.highlight_query.as_deref(), Some("(comment) @comment"));
    assert_eq!(grammar.node_kinds.import.as_deref(), Some("use"));
    let GrammarSource::SharedLibrary { path, symbol } = &grammar.source else {
        panic!("an installed grammar is always a shared library: {:?}", grammar.source);
    };
    assert_eq!(path, &dir.join("ini.so"));
    assert_eq!(symbol, "tree_sitter_ini");

    assert_eq!(contributions.file_icons[0].glyph, '\u{e6b2}');
    assert_eq!(extension.snippets("ini")[0].trigger, "dep");
    assert!(extension.snippets("yaml").is_empty());
    assert_eq!(extension.keywords("ini"), vec!["true", "false"]);
}

#[test]
fn an_unknown_table_is_refused_instead_of_ignored() {
    let root = tempfile::tempdir().unwrap();
    let manifest = format!("{MINIMAL}\n[[build_tools]]\nid = \"cargo\"\n");
    let dir = install(root.path(), "ini-lang", &manifest);
    with_query(&dir);

    let error = InstalledExtension::load(&dir).err().expect("a build tool table is not loadable yet");
    assert!(error.message.contains("build_tools"), "{error}");
}

#[test]
fn a_path_leaving_the_extension_directory_is_refused() {
    let root = tempfile::tempdir().unwrap();
    for escaping in ["../other/ini.so", "/usr/lib/ini.so"] {
        let manifest = MINIMAL.replace("ini.so", escaping);
        let dir = install(root.path(), "ini-lang", &manifest);
        with_query(&dir);
        let error = InstalledExtension::load(&dir).err().expect(escaping);
        assert!(error.message.contains("inside the extension directory"), "{escaping}: {error}");
    }
}

#[test]
fn a_missing_highlight_query_names_the_file() {
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "ini-lang", MINIMAL);
    let error = InstalledExtension::load(&dir).err().expect("highlights.scm was never written");
    assert!(error.message.contains("highlights.scm"), "{error}");
}

#[test]
fn a_pre_freeze_manifest_still_registers_and_an_unknown_version_does_not() {
    let root = tempfile::tempdir().unwrap();
    let old = install(root.path(), "a-old", &MINIMAL.replace("schema_version = 1", "schema_version = 0"));
    with_query(&old);
    let future = install(root.path(), "b-future", &MINIMAL.replace("schema_version = 1", "schema_version = 99").replace("ini-lang", "ini-future").replace("\"ini\"", "\"ini2\"").replace("symbol = \"tree_sitter_ini2\"", "symbol = \"tree_sitter_ini\""));
    with_query(&future);

    let mut registry = Registry::new();
    let problems = crate::register_installed(&mut registry, root.path(), &[]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].message.contains("schema version 99"), "{problems:?}");
    assert!(registry.language("ini").is_some(), "the version 0 extension loads");
}

const WITH_INJECTION: &str = r#"
[[injections]]
language_id = "ini"
query = "injections.scm"
"#;

#[test]
fn an_injection_query_is_read_from_the_extension_directory() {
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "ini-lang", &format!("{MINIMAL}{WITH_INJECTION}"));
    with_query(&dir);
    std::fs::write(dir.join("injections.scm"), "((comment) @injection.content)").unwrap();

    let injections = InstalledExtension::load(&dir).unwrap().contributions().injections;
    assert_eq!(injections.len(), 1);
    assert_eq!((injections[0].language_id.as_str(), injections[0].query.as_str()), ("ini", "((comment) @injection.content)"));
}

#[test]
fn a_missing_or_escaping_injection_query_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "ini-lang", &format!("{MINIMAL}{WITH_INJECTION}"));
    with_query(&dir);
    let error = InstalledExtension::load(&dir).err().expect("injections.scm was never written");
    assert!(error.message.contains("injections.scm"), "{error}");

    let escaping = format!("{MINIMAL}{}", WITH_INJECTION.replace("injections.scm", "../injections.scm"));
    let dir = install(root.path(), "escaping", &escaping);
    with_query(&dir);
    let error = InstalledExtension::load(&dir).err().expect("a path outside the directory");
    assert!(error.message.contains("inside the extension directory"), "{error}");
}

#[test]
fn an_unknown_filename_match_kind_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "ini-lang", &MINIMAL.replace("with_affix", "fuzzy"));
    with_query(&dir);
    let error = InstalledExtension::load(&dir).err().unwrap();
    assert!(error.message.contains("fuzzy"), "{error}");
}

#[test]
fn one_bad_extension_does_not_stop_the_others() {
    let root = tempfile::tempdir().unwrap();
    install(root.path(), "a-broken", "this is not ini = = =");
    let good = install(root.path(), "b-good", MINIMAL);
    with_query(&good);
    std::fs::create_dir(root.path().join("not-an-extension")).unwrap();

    let (loaded, errors) = load_all(root.path());
    assert_eq!(loaded.len(), 1);
    assert_eq!(errors.len(), 1);
    assert!(errors[0].dir.ends_with("a-broken"));
}

#[test]
fn a_missing_extensions_directory_is_no_extensions() {
    let (loaded, errors) = load_all(Path::new("/nonexistent/foxgarden/extensions"));
    assert!(loaded.is_empty() && errors.is_empty());
}

#[test]
fn installed_extensions_register_next_to_the_built_in_ones() {
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "ini-lang", MINIMAL);
    with_query(&dir);

    let mut registry = crate::builtin_registry();
    let problems = crate::register_installed(&mut registry, root.path(), &[]);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(registry.language_for_extension("ini").unwrap().language.id, "ini");
    let handle = registry
        .handles()
        .into_iter()
        .find(|h| &*h.id == "ini-lang")
        .expect("registered");
    assert_eq!(handle.snippets("ini").len(), 1, "the registered extension must answer for its language");
}

#[test]
fn a_disabled_installed_extension_is_not_registered() {
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "ini-lang", MINIMAL);
    with_query(&dir);

    let mut registry = Registry::new();
    let problems = crate::register_installed(&mut registry, root.path(), &["ini-lang".to_string()]);
    assert!(problems.is_empty());
    assert!(registry.language_for_extension("ini").is_none());
}

#[test]
fn a_clash_with_a_built_in_language_is_reported_and_leaves_the_registry_alone() {
    let root = tempfile::tempdir().unwrap();
    let manifest = MINIMAL.replace(r#"id = "ini"
display_name"#, r#"id = "yaml"
display_name"#);
    let dir = install(root.path(), "ini-lang", &manifest);
    with_query(&dir);

    let mut registry = crate::builtin_registry();
    let before = registry.languages().count();
    let problems = crate::register_installed(&mut registry, root.path(), &[]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].dir, dir, "the problem names the extension's folder");
    assert_eq!(registry.languages().count(), before);
}

#[test]
fn declared_capabilities_are_read_and_unknown_ones_refused() {
    let root = tempfile::tempdir().unwrap();
    let declared = format!("capabilities = [\"process_exec\"]\n{MINIMAL}");
    let dir = install(root.path(), "a", &declared);
    with_query(&dir);
    let extension = InstalledExtension::load(&dir).unwrap();
    assert_eq!(extension.capabilities(), vec![Capability::ProcessExec]);

    let unknown = format!("capabilities = [\"root\"]\n{MINIMAL}");
    let dir = install(root.path(), "b", &unknown);
    with_query(&dir);
    let error = InstalledExtension::load(&dir).err().expect("root is not a capability");
    assert!(error.message.contains("\"root\""), "{error}");
}

/// A data-only extension for a language of its own, with a server for it.
fn with_server(extension_id: &str, capabilities: &str) -> String {
    format!(
        r#"
id = "{extension_id}"
name = "Taplo"
version = "0.1.0"
schema_version = 1
capabilities = [{capabilities}]

[[languages]]
id = "{extension_id}"
display_name = "Taplo"
file_extensions = ["{extension_id}"]

[[language_servers]]
id = "taplo"
display_name = "Taplo"
language_ids = ["{extension_id}"]
binary_name = "taplo"
args = ["lsp", "stdio"]
"#
    )
}

#[test]
fn a_declared_language_server_needs_the_process_exec_capability() {
    let root = tempfile::tempdir().unwrap();
    install(root.path(), "a-no-permission", &with_server("nopermission", ""));
    install(root.path(), "b-permitted", &with_server("permitted", "\"process_exec\""));

    let mut registry = Registry::new();
    let problems = crate::register_installed(&mut registry, root.path(), &[]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].message.contains("process_exec") && problems[0].message.contains("a language server"), "{problems:?}");
    assert!(registry.language("nopermission").is_none());

    let servers = registry.language_servers_for("permitted");
    assert_eq!(servers.len(), 1, "the permitted extension's server is registered");
    assert_eq!(servers[0].binary_name, "taplo");
    assert_eq!(servers[0].args, vec!["lsp", "stdio"]);
}

#[cfg(unix)]
mod analyzers {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const MANIFEST: &str = r#"
id = "lint-ext"
name = "Lint"
version = "0.1.0"
schema_version = 1
capabilities = ["process_exec"]

[process]
command = "run.sh"

[[analyzers]]
id = "lint"
display_name = "Lint"
input = "sources"
config_label = "Rules"
"#;

    fn install_lint(root: &Path, manifest: &str) -> PathBuf {
        let dir = install(root, "lint-ext", manifest);
        let program = dir.join("run.sh");
        std::fs::write(
            &program,
            "#!/bin/sh\nread line\necho '{\"result\":[{\"file\":\"/p/A.txt\",\"line\":3,\"column\":2,\"end\":[3,5],\"severity\":\"error\",\"message\":\"bad\"},{\"file\":\"/p/B.txt\",\"line\":1,\"severity\":\"note\",\"message\":\"hm\"}]}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    fn run(binary: &str) -> AnalyzerRun {
        AnalyzerRun {
            binary: PathBuf::from(binary),
            config: String::new(),
            project_root: PathBuf::from("/p"),
            classes_dir: None,
        }
    }

    #[test]
    fn an_analyzer_runs_through_the_extensions_process() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_lint(root.path(), MANIFEST);
        let extension = InstalledExtension::load(&dir).unwrap();

        let analyzer = &extension.contributions().analyzers[0];
        assert_eq!((analyzer.id.as_str(), analyzer.config_label.as_deref()), ("lint", Some("Rules")));

        let findings = extension.run_analyzer("lint", &run("/usr/bin/lint")).unwrap();
        assert_eq!(findings.len(), 2);
        assert_eq!((findings[0].line, findings[0].column, findings[0].end), (3, Some(2), Some((3, 5))));
        assert_eq!(findings[0].severity, ProblemSeverity::Error);
        assert_eq!((findings[1].column, findings[1].severity), (None, ProblemSeverity::Warning), "an unknown severity is a warning");
    }

    const TEMPLATE_MANIFEST: &str = r#"
id = "tpl-ext"
name = "Template"
version = "0.1.0"
schema_version = 1
capabilities = ["process_exec"]

[process]
command = "run.sh"

[[languages]]
id = "toy"
display_name = "Toy"
file_extensions = ["toy"]
"#;

    fn install_template(root: &Path, manifest: &str) -> PathBuf {
        let dir = install(root, "tpl-ext", manifest);
        let program = dir.join("run.sh");
        std::fs::write(&program, "#!/bin/sh\nread line\necho '{\"result\":\"// new toy file\"}'\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    #[test]
    fn a_new_file_template_comes_from_the_extensions_process_for_its_own_language_only() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_template(root.path(), TEMPLATE_MANIFEST);
        let extension = InstalledExtension::load(&dir).unwrap();

        let template = extension.new_file_template("toy", Path::new("/p"), Path::new("/p/a.toy"));
        assert_eq!(template.as_deref(), Some("// new toy file"));
        assert_eq!(extension.new_file_template("java", Path::new("/p"), Path::new("/p/A.java")), None);
    }

    #[test]
    fn a_new_file_template_is_not_asked_without_process_exec() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_template(root.path(), &TEMPLATE_MANIFEST.replace("capabilities = [\"process_exec\"]", ""));
        let extension = InstalledExtension::load(&dir).unwrap();

        assert_eq!(extension.new_file_template("toy", Path::new("/p"), Path::new("/p/a.toy")), None);
    }

    const COMPLETING_MANIFEST: &str = r#"
id = "words-ext"
name = "Words"
version = "0.1.0"
schema_version = 1
capabilities = ["process_exec"]

[process]
command = "run.sh"
persistent = true
completions = ["toy"]

[[languages]]
id = "toy"
display_name = "Toy"
file_extensions = ["toy"]
"#;

    fn install_words(root: &Path, manifest: &str) -> PathBuf {
        let dir = install(root, "words-ext", manifest);
        let program = dir.join("run.sh");
        let reply = r#"{"result":[{"label":"spin","detail":"spin(speed)","kind":"function"},{"label":"spam","insert":"SPAM"}]}"#;
        let script = format!("#!/bin/sh\nwhile read -r line; do\n  case \"$line\" in *'\"byte\":2'*) echo '{reply}' ;; *) echo '{{\"result\":[]}}' ;; esac\ndone\n");
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    #[test]
    fn completions_come_from_the_process_that_stays_for_its_languages_only() {
        let root = tempfile::tempdir().unwrap();
        let extension = InstalledExtension::load(&install_words(root.path(), COMPLETING_MANIFEST)).unwrap();
        assert_eq!(extension.contributions().completion_languages, ["toy"]);

        let ask = |language_id| {
            extension.completions(&CompletionQuestion { language_id, file: Path::new("/p/a.toy"), source: "sp", byte: 2 }).unwrap()
        };
        let offered = ask("toy");
        assert_eq!(offered.len(), 2);
        assert_eq!((offered[0].label.as_str(), offered[0].detail.as_deref(), offered[0].kind), ("spin", Some("spin(speed)"), OfferedKind::Function));
        assert_eq!((offered[1].written.as_deref(), offered[1].kind), (Some("SPAM"), OfferedKind::Word));
        assert!(ask("java").is_empty());
    }

    #[test]
    fn completions_take_a_process_that_stays_and_process_exec() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_words(root.path(), &COMPLETING_MANIFEST.replace("persistent = true\n", ""));
        let error = InstalledExtension::load(&dir).err().unwrap();
        assert!(error.message.contains("persistent = true"), "{error}");

        let root = tempfile::tempdir().unwrap();
        install_words(root.path(), &COMPLETING_MANIFEST.replace("capabilities = [\"process_exec\"]", ""));
        let mut registry = Registry::new();
        let problems = crate::register_installed(&mut registry, root.path(), &[]);
        assert!(!registry.has_completions("toy"));
        assert!(problems.iter().any(|problem| problem.message.contains("completions of its own")), "{problems:?}");
    }

    #[test]
    fn the_analyzer_registers_only_with_process_exec() {
        let root = tempfile::tempdir().unwrap();
        install_lint(root.path(), &MANIFEST.replace("capabilities = [\"process_exec\"]", ""));
        let mut registry = Registry::new();
        let problems = crate::register_installed(&mut registry, root.path(), &[]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].message.contains("an analyzer"), "{problems:?}");
    }

    #[test]
    fn an_analyzer_without_a_process_is_refused_at_load() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_lint(root.path(), &MANIFEST.replace("[process]\ncommand = \"run.sh\"\n", ""));
        let error = InstalledExtension::load(&dir).err().unwrap();
        assert!(error.message.contains("[process]"), "{error}");
    }

    #[test]
    fn a_missing_or_escaping_process_program_is_refused_at_load() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_lint(root.path(), &MANIFEST.replace("run.sh", "gone.sh"));
        assert!(InstalledExtension::load(&dir).err().unwrap().message.contains("not a file"));

        let dir = install_lint(root.path(), &MANIFEST.replace("run.sh", "../run.sh"));
        assert!(InstalledExtension::load(&dir).err().unwrap().message.contains("inside the extension directory"));
    }

    const BUILD_MANIFEST: &str = r#"
id = "make-ext"
name = "Make"
version = "0.1.0"
schema_version = 1
capabilities = ["process_exec"]

[process]
command = "run.sh"

[[build_tools]]
id = "make"
display_name = "Make"
marker_files = ["Makefile"]
"#;

    /// Answers by method: a build command, no test command, and a run that fails.
    const BUILD_SCRIPT: &str = r#"#!/bin/sh
read line
case "$line" in
  *'"method":"build_command"'*) echo '{"result":{"program":"make","args":["all"],"env":[["CI","1"]]}}' ;;
  *'"method":"test_command"'*) echo '{"result":null}' ;;
  *'"method":"task_command"'*'"arguments":["dist","-j2"]'*) echo '{"result":{"program":"make","args":["dist","-j2"]}}' ;;
  *'"arguments":["dist","-j2"]'*'"method":"task_command"'*) echo '{"result":{"program":"make","args":["dist","-j2"]}}' ;;
  *'"method":"run_command"'*) echo '{"error":"no target named main"}' ;;
  *'"method":"test_results"'*) echo '{"result":[{"classname":"a","name":"ok","outcome":"passed"},{"classname":"a","name":"bad","outcome":"failed","detail":"boom"},{"classname":"a","name":"odd","outcome":"flaky"}]}' ;;
  *'"since_ms":5000'*'"method":"task_tests"'*|*'"method":"task_tests"'*'"since_ms":5000'*) echo '{"result":[{"classname":"it","name":"ran","outcome":"passed"}]}' ;;
  *'"method":"runtime_classpath"'*) echo '{"error":"no jar for lib"}' ;;
  *'"method":"analysis_classpath"'*) echo '{"result":["/a.jar","/b.jar"]}' ;;
  *'"method":"classes_dir"'*) echo '{"result":"build/out"}' ;;
esac
"#;

    fn install_build(root: &Path, manifest: &str) -> PathBuf {
        let dir = install(root, "make-ext", manifest);
        let program = dir.join("run.sh");
        std::fs::write(&program, BUILD_SCRIPT).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    #[test]
    fn a_build_tool_is_declared_and_its_commands_come_from_the_process() {
        let root = tempfile::tempdir().unwrap();
        let extension = InstalledExtension::load(&install_build(root.path(), BUILD_MANIFEST)).unwrap();

        let tool = &extension.contributions().build_tools[0];
        assert_eq!((tool.id.as_str(), tool.marker_files.clone()), ("make", vec!["Makefile".to_string()]));

        let project = Path::new("/p");
        let build = extension.build_command("make", project, BuildTask::Compile).unwrap();
        assert_eq!(build.program, PathBuf::from("make"));
        assert_eq!(build.args, vec!["all".to_string()]);
        assert_eq!(build.cwd, project, "the working directory defaults to the project root");
        assert_eq!(build.env, vec![("CI".to_string(), "1".to_string())]);

        assert_eq!(extension.test_command("make", project, "t"), None, "null is no command");
        let arguments = ["dist".to_string(), "-j2".to_string()];
        assert_eq!(extension.task_command("make", project, &arguments).unwrap().args, arguments);
        assert_eq!(extension.task_command("maven", project, &arguments), None, "another extension's tool");
        let run = extension.run_command("make", project, &RunSpec::default());
        assert_eq!(run, Some(Err("no target named main".to_string())), "a failed run says why");
    }

    #[test]
    fn test_results_and_classes_dir_come_from_the_process() {
        let root = tempfile::tempdir().unwrap();
        let extension = InstalledExtension::load(&install_build(root.path(), BUILD_MANIFEST)).unwrap();
        let project = Path::new("/p");

        let cases = extension.test_results("make", project);
        let seen: Vec<_> = cases.iter().map(|c| (c.name.as_str(), c.outcome, c.detail.as_deref())).collect();
        assert_eq!(
            seen,
            vec![("ok", TestOutcome::Passed, None), ("bad", TestOutcome::Failed, Some("boom"))],
            "an unknown outcome drops the case instead of passing it"
        );
        assert_eq!(extension.classes_dir("make", project), Some(PathBuf::from("/p/build/out")));
        assert!(extension.test_results("maven", project).is_empty());
        let since = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(5);
        let of_a_task: Vec<String> = extension.task_tests("make", project, since).into_iter().map(|case| case.name).collect();
        assert_eq!(of_a_task, ["ran"]);
        assert!(extension.task_tests("maven", project, since).is_empty());
        assert_eq!(extension.classes_dir("maven", project), None);
    }

    #[test]
    fn classpaths_come_from_the_process_strict_for_run_and_tolerant_for_analysis() {
        let root = tempfile::tempdir().unwrap();
        let extension = InstalledExtension::load(&install_build(root.path(), BUILD_MANIFEST)).unwrap();
        let project = Path::new("/p");

        assert_eq!(extension.runtime_classpath("make", project), Some(Err("no jar for lib".to_string())));
        assert_eq!(extension.analysis_classpath("make", project).entries, vec![PathBuf::from("/a.jar"), PathBuf::from("/b.jar")]);
        assert_eq!(extension.runtime_classpath("maven", project), None);
        assert!(extension.analysis_classpath("maven", project).entries.is_empty());
    }

    #[test]
    fn a_classes_dir_outside_the_project_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_build(root.path(), BUILD_MANIFEST);
        let script = std::fs::read_to_string(dir.join("run.sh")).unwrap().replace("build/out", "../elsewhere");
        std::fs::write(dir.join("run.sh"), script).unwrap();
        let extension = InstalledExtension::load(&dir).unwrap();
        assert_eq!(extension.classes_dir("make", Path::new("/p")), None);
    }

    #[test]
    fn a_build_tool_is_asked_only_for_its_own_tool_and_only_with_process_exec() {
        let root = tempfile::tempdir().unwrap();
        let extension = InstalledExtension::load(&install_build(root.path(), BUILD_MANIFEST)).unwrap();
        assert_eq!(extension.build_command("maven", Path::new("/p"), BuildTask::Compile), None);

        let other = tempfile::tempdir().unwrap();
        let silent = install_build(other.path(), &BUILD_MANIFEST.replace("capabilities = [\"process_exec\"]", ""));
        let extension = InstalledExtension::load(&silent).unwrap();
        assert_eq!(extension.build_command("make", Path::new("/p"), BuildTask::Compile), None);

        let mut registry = Registry::new();
        let problems = crate::register_installed(&mut registry, other.path(), &[]);
        assert!(problems.iter().any(|p| p.message.contains("a build tool")), "{problems:?}");
    }

    #[test]
    fn a_build_tool_without_a_process_is_refused_at_load() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_build(root.path(), &BUILD_MANIFEST.replace("[process]\ncommand = \"run.sh\"\n", ""));
        let error = InstalledExtension::load(&dir).err().unwrap();
        assert!(error.message.contains("[process]"), "{error}");
    }

    const PATTERN: &str = r"^(?<file>[^:\s]+):(?<line>\d+):(?:(?<column>\d+):)? (?<severity>\w+): (?<message>.+)$";

    fn with_pattern(pattern: &str) -> String {
        format!("{BUILD_MANIFEST}output_pattern = '{pattern}'\n")
    }

    #[test]
    fn a_build_tools_output_pattern_finds_a_problem_without_a_process() {
        let root = tempfile::tempdir().unwrap();
        let dir = install_build(root.path(), &with_pattern(PATTERN));
        // The process leaves a mark if it is ever started: the host matches the line itself.
        let mark = dir.join("started");
        std::fs::write(dir.join("run.sh"), format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
        let extension = InstalledExtension::load(&dir).unwrap();

        let error = extension.parse_build_output_line("make", "src/main.c:12:7: error: unknown name").unwrap();
        assert_eq!(
            (error.path, error.line, error.column, error.severity, error.message.as_str()),
            (PathBuf::from("src/main.c"), 12, 7, ProblemSeverity::Error, "unknown name")
        );
        let warning = extension.parse_build_output_line("make", "a.c:3: Warning: unused").unwrap();
        assert_eq!((warning.column, warning.severity), (1, ProblemSeverity::Warning));
        assert!(!mark.exists(), "no process is started per output line");
    }

    #[test]
    fn an_output_pattern_names_nothing_for_other_lines_and_other_tools() {
        let root = tempfile::tempdir().unwrap();
        let extension = InstalledExtension::load(&install_build(root.path(), &with_pattern(PATTERN))).unwrap();
        assert_eq!(extension.parse_build_output_line("make", "make: Entering directory"), None);
        assert_eq!(extension.parse_build_output_line("make", "a.c:99999999999999999999: error: huge"), None);
        assert_eq!(extension.parse_build_output_line("cargo", "a.c:1: error: x"), None);
    }

    #[test]
    fn a_bad_output_pattern_is_refused_at_load() {
        let root = tempfile::tempdir().unwrap();
        let error = InstalledExtension::load(&install_build(root.path(), &with_pattern("(unclosed"))).err().unwrap();
        assert!(error.message.contains("output_pattern"), "{error}");

        let root = tempfile::tempdir().unwrap();
        let error = InstalledExtension::load(&install_build(root.path(), &with_pattern(r"^(?<file>\S+):(?<line>\d+)$")))
            .err()
            .unwrap();
        assert!(error.message.contains("message"), "{error}");
    }
}

#[test]
fn a_language_may_declare_only_a_block_comment() {
    let root = tempfile::tempdir().unwrap();
    let manifest = MINIMAL.replace("line_comment = \"#\"", "block_comment = [\"(*\", \"*)\"]");
    let dir = install(root.path(), "ini-lang", &manifest);
    with_query(&dir);

    let extension = InstalledExtension::load(&dir).unwrap();
    let language = &extension.contributions().languages[0];
    assert_eq!(language.comments, fg_extension::CommentTokens::block("(*", "*)"));
}
