
use fg_core::CoverageStatus;

use super::*;

use std::path::{Path, PathBuf};

use fg_core::{EditorState, LineCoverage, RunConfig, RunConfigKind};
use fg_extension::DebugTarget;

fn line(n: usize, status: CoverageStatus) -> LineCoverage {
    LineCoverage { line: n, status }
}

#[test]
fn apply_coverage_results_sets_matching_docs_and_clears_the_rest() {
    let (_dir_a, doc_a) = test_support::temp_document("A.java", "class A {}");
    let (_dir_b, doc_b) = test_support::temp_document("B.java", "class B {}");
    let path_a = doc_a.path.clone();
    let mut state = EditorState {
        open_tabs: vec![doc_a, doc_b],
        ..Default::default()
    };

    let results = vec![(path_a, vec![line(0, CoverageStatus::Covered)])];
    apply_coverage_results(&mut state, &results);

    assert_eq!(state.open_tabs[0].coverage_lines.len(), 1);
    assert_eq!(state.open_tabs[0].coverage_lines[0].status, CoverageStatus::Covered);
    assert!(state.open_tabs[1].coverage_lines.is_empty());
}

#[test]
fn apply_coverage_results_replaces_rather_than_accumulates() {
    let (_dir, mut doc) = test_support::temp_document("A.java", "class A {}");
    doc.coverage_lines = vec![line(9, CoverageStatus::Missed)];
    let path = doc.path.clone();
    let mut state = EditorState {
        open_tabs: vec![doc],
        ..Default::default()
    };

    apply_coverage_results(&mut state, &[(path, vec![line(0, CoverageStatus::Covered)])]);

    assert_eq!(state.open_tabs[0].coverage_lines.len(), 1);
    assert_eq!(state.open_tabs[0].coverage_lines[0].line, 0);
}

#[test]
fn a_run_with_no_results_for_a_doc_clears_its_stale_marks() {
    let (_dir, mut doc) = test_support::temp_document("A.java", "class A {}");
    doc.coverage_lines = vec![line(0, CoverageStatus::Covered)];
    let mut state = EditorState {
        open_tabs: vec![doc],
        ..Default::default()
    };

    apply_coverage_results(&mut state, &[]);

    assert!(state.open_tabs[0].coverage_lines.is_empty());
}

/// A launched program that closes its output but keeps running: once both
/// readers finish, the waiter must not sit on the child lock, or Stop (and
/// the per-frame `run_pid`) block the UI thread until the program exits.
#[cfg(unix)]
#[test]
fn stop_is_immediate_for_a_program_that_closed_its_output_but_keeps_running() {
    let mut state = BuildState::default();
    let mut command = std::process::Command::new("sh");
    command.args(["-c", "exec >&- 2>&-; sleep 30"]);
    state.spawn_process(command).expect("sh is always available");
    state.stage = Some(Stage::RunLaunched);
    // Long enough for both readers to hit EOF and the waiter to start.
    std::thread::sleep(std::time::Duration::from_millis(300));

    let started = std::time::Instant::now();
    assert!(state.run_pid().is_some());
    state.stop();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "stop blocked for {:?}",
        started.elapsed()
    );
}

/// Stop ends what the run started too (`mvn spring-boot:run`'s forked
/// application), not only the process FoxGarden launched.
#[cfg(target_os = "linux")]
#[test]
fn stop_ends_the_processes_the_run_started() {
    let dir = test_support::tempdir();
    let pid_file = dir.path().join("app.pid");
    let mut state = BuildState::default();
    let mut command = std::process::Command::new("sh");
    command.arg("-c").arg(format!("sleep 60 & echo $! > '{}'; wait", pid_file.display()));
    state.spawn_process(command).expect("sh is always available");
    let app = test_support::read_pid_file(&pid_file);

    state.stop();

    assert!(test_support::process_dies(app), "the started process {app} outlived Stop");
}

/// A multiplatform test task that fails one test: when the process ends the
/// extension's reports are summarized, and the failing row jumps to the test.
#[cfg(unix)]
#[test]
fn a_test_task_ends_with_the_summary_of_the_reports_it_left() {
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    test_support::write_file(&root, "build.gradle.kts", "plugins { kotlin(\"multiplatform\") }\nkotlin { jvm() }\n");
    let source = test_support::write_file(&root, "src/jvmTest/kotlin/app/GreeterTest.kt", "class GreeterTest\n");
    let report = "<testsuite><testcase name=\"ok\" classname=\"app.GreeterTest\"/>\
        <testcase name=\"bad\" classname=\"app.GreeterTest\"><failure message=\"boom\">at app.GreeterTest.bad(GreeterTest.kt:7)</failure></testcase></testsuite>";
    // The stand-in wrapper writes the report the way Gradle would.
    let wrapper = test_support::write_file(
        &root,
        "gradlew",
        &format!(
            "#!/bin/sh\nmkdir -p build/test-results/jvmTest\ncat > build/test-results/jvmTest/TEST-app.GreeterTest.xml <<'EOF'\n{report}\nEOF\nexit 1\n"
        ),
    );
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let registry = test_support::languages();
    let tool = registry.detect_build_tool(&root).expect("a gradle build");
    let task = registry
        .project_tasks(&root)
        .into_iter()
        .find(|t| t.task.label == "Gradle: jvmTest")
        .expect("the jvm target's test task");

    let mut state = BuildState::default();
    state.start_task(&tool, &task).unwrap();
    while state.running() {
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let texts: Vec<&str> = state.rows.iter().map(|r| r.text.as_str()).collect();
    assert!(texts.contains(&fg_i18n::msg::tests_summary(2, 1, 1, 0, 0).as_str()), "{texts:?}");
    let failed = state.rows.iter().find(|r| r.text == fg_i18n::msg::failed_test("app.GreeterTest.bad")).expect("the failing test is listed");
    let problem = failed.problem.as_ref().expect("and can be jumped to");
    assert_eq!((problem.path.as_path(), problem.line), (source.as_path(), 7));
    assert_eq!(state.last_success, Some(false));
}

/// A launched program names files relative to where it runs (LÖVE's
/// `Error: main.lua:6: ...` is relative to the game folder), so a run's
/// problems resolve against its working directory, not the project root.
#[cfg(unix)]
#[test]
fn a_launched_programs_relative_error_paths_resolve_against_its_working_directory() {
    use fg_extension::{BuildProblem, BuildToolContribution, CommandSpec, Contributions, Extension, ExtensionManifest, RunSpec};

    struct Echo;
    impl Extension for Echo {
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "echo".to_string(),
                name: "Echo".to_string(),
                version: "0".to_string(),
                schema_version: fg_extension::CURRENT_SCHEMA_VERSION,
            }
        }
        fn capabilities(&self) -> Vec<fg_extension::Capability> {
            vec![fg_extension::Capability::ProcessExec]
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                build_tools: vec![BuildToolContribution {
                    id: "echo".to_string(),
                    display_name: "Echo".to_string(),
                    marker_files: vec!["echo.marker".to_string()],
                }],
                ..Contributions::default()
            }
        }
        fn run_command(&self, _: &str, project_root: &Path, _: &RunSpec) -> Option<Result<CommandSpec, String>> {
            Some(Ok(CommandSpec::new("sh", project_root.join("game")).args(["-c", "echo 'boom.lua:3: bad'"])))
        }
        fn parse_build_output_line(&self, _: &str, line: &str) -> Option<BuildProblem> {
            let (path, rest) = line.split_once(':')?;
            let (line, message) = rest.split_once(": ")?;
            Some(BuildProblem {
                path: PathBuf::from(path),
                line: line.parse().ok()?,
                column: 1,
                severity: fg_extension::ProblemSeverity::Error,
                message: message.to_string(),
            })
        }
    }

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("game")).unwrap();
    let mut registry = fg_extension::Registry::new();
    registry.register(Box::new(Echo)).unwrap();
    let tool = registry.build_tool("echo").unwrap();

    let mut state = BuildState::default();
    state.start_config(&root, &tool, RunConfig::default(), None).unwrap();
    while state.running() {
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    state.poll();

    let problem = state.rows.iter().find_map(|row| row.problem.as_ref()).expect("the error line is a problem");
    assert_eq!(problem.path, root.join("game/boom.lua"));
}

/// A tool that builds no project compiles the program alone, and what that says
/// is read against where it ran; the program is not started if it failed.
#[cfg(unix)]
#[test]
fn a_program_compiled_alone_is_launched_only_if_that_succeeds() {
    use fg_extension::{BuildProblem, BuildToolContribution, CommandSpec, Contributions, Extension, ExtensionManifest, RunSpec};

    struct Alone;
    impl Extension for Alone {
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "alone".to_string(),
                name: "Alone".to_string(),
                version: "0".to_string(),
                schema_version: fg_extension::CURRENT_SCHEMA_VERSION,
            }
        }
        fn capabilities(&self) -> Vec<fg_extension::Capability> {
            vec![fg_extension::Capability::ProcessExec]
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                build_tools: vec![BuildToolContribution { id: "alone".to_string(), display_name: "Alone".to_string(), marker_files: Vec::new() }],
                ..Contributions::default()
            }
        }
        fn compile_program(&self, _: &str, root: &Path, run: &RunSpec) -> Option<Result<CommandSpec, String>> {
            let script = match run.entry_point.as_str() {
                "Lost" => return Some(Err("no source".to_string())),
                "Bad" => "echo Bad.x; exit 1",
                _ => "echo compiling",
            };
            Some(Ok(CommandSpec::new("sh", root.join("src")).args(["-c", script])))
        }
        fn run_command(&self, _: &str, root: &Path, run: &RunSpec) -> Option<Result<CommandSpec, String>> {
            Some(Ok(CommandSpec::new("sh", root).args(["-c".to_string(), format!("echo {} runs", run.entry_point)])))
        }
        fn parse_build_output_line(&self, _: &str, line: &str) -> Option<BuildProblem> {
            let severity = fg_extension::ProblemSeverity::Error;
            line.ends_with(".x").then(|| BuildProblem { path: PathBuf::from(line), line: 1, column: 1, severity, message: line.to_string() })
        }
    }

    let dir = test_support::tempdir();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let mut registry = fg_extension::Registry::new();
    registry.register(Box::new(Alone)).unwrap();
    let tool = registry.build_tool("alone").unwrap();
    let mut state = BuildState::default();
    let mut run = |class: &str| {
        state.start_config(dir.path(), &tool, RunConfig { main_class: class.to_string(), ..RunConfig::default() }, None)?;
        while state.running() {
            state.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let problem = state.rows.iter().find_map(|row| row.problem.as_ref()).map(|problem| problem.path.clone());
        std::io::Result::Ok((state.output(), problem))
    };

    assert_eq!(run("Good").unwrap(), ("compiling\nGood runs\n".to_string(), None));
    assert_eq!(run("Bad").unwrap(), ("Bad.x\n".to_string(), Some(dir.path().join("src/Bad.x"))));
    assert_eq!(run("Lost").unwrap_err().to_string(), "no source");
}

/// Only of a build that failed: not of one that went through, nor of a program
/// that ran and ended badly.
#[cfg(unix)]
#[test]
fn a_failed_build_offers_what_would_make_it_succeed() {
    use egui_kittest::kittest::Queryable;
    use fg_extension::{
        BuildProblem, BuildTask, BuildToolContribution, CommandSpec, Contributions, Extension, ExtensionManifest, LocalizedText,
        ProjectFix, RunSpec,
    };

    struct Echo;
    impl Extension for Echo {
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "echo".to_string(),
                name: "Echo".to_string(),
                version: "0".to_string(),
                schema_version: fg_extension::CURRENT_SCHEMA_VERSION,
            }
        }
        fn capabilities(&self) -> Vec<fg_extension::Capability> {
            vec![fg_extension::Capability::ProcessExec]
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                build_tools: vec![BuildToolContribution {
                    id: "echo".to_string(),
                    display_name: "Echo".to_string(),
                    marker_files: vec!["echo.marker".to_string()],
                }],
                ..Contributions::default()
            }
        }
        fn build_command(&self, _: &str, root: &Path, task: BuildTask) -> Option<CommandSpec> {
            let script = if task == BuildTask::Rebuild { "echo anew" } else { "echo bad; test -f fixed" };
            Some(CommandSpec::new("sh", root).args(["-c", script]))
        }
        fn run_command(&self, _: &str, root: &Path, _: &RunSpec) -> Option<Result<CommandSpec, String>> {
            Some(Ok(CommandSpec::new("sh", root).args(["-c", "echo bad; exit 1"])))
        }
        fn parse_build_output_line(&self, _: &str, line: &str) -> Option<BuildProblem> {
            let (path, severity) = (PathBuf::from("main.c"), fg_extension::ProblemSeverity::Error);
            Some(BuildProblem { path, line: 1, column: 1, severity, message: line.to_string() })
        }
        fn failed_build_fixes(&self, _: &str, root: &Path, problems: &[BuildProblem]) -> Vec<ProjectFix> {
            assert_eq!((problems.len(), &problems[0].path), (1, &root.join("main.c")));
            let title = vec![LocalizedText::new("en-US", "Put it right"), LocalizedText::new("pt-BR", "Put it right")];
            vec![ProjectFix { id: "fix".to_string(), title, file: Some(root.join("fixed")), also: Vec::new(), import: None }]
        }
    }

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    let mut registry = fg_extension::Registry::new();
    registry.register(Box::new(Echo)).unwrap();
    let tool = registry.build_tool("echo").unwrap();
    let finish = |state: &mut BuildState| {
        while state.running() {
            state.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };

    let mut state = BuildState::default();
    state.start_build(&root, &tool).unwrap();
    finish(&mut state);
    let mut harness = egui_kittest::Harness::new_ui_state(
        |ui, (state, clicked): &mut (BuildState, Option<BuildPanelAction>)| {
            if let Some(action) = show(ui, state, false) {
                *clicked = Some(action);
            }
        },
        (state, None),
    );
    let label = fg_i18n::msg::fix_and_rebuild("Put it right");
    harness.get_by_label(&label).click();
    harness.run();
    assert!(matches!(&harness.state().1, Some(BuildPanelAction::Fix(fix)) if fix.file == Some(root.join("fixed"))));
    assert!(harness.query_by_label(&label).is_none(), "picked once");

    std::fs::write(root.join("fixed"), "").unwrap();
    let mut state = BuildState::default();
    state.start_build(&root, &tool).unwrap();
    finish(&mut state);
    assert!(state.fixes.is_empty(), "the build went through");
    state.start_config(&root, &tool, RunConfig::default(), None).unwrap();
    finish(&mut state);
    assert_eq!((state.last_success, state.fixes.len()), (Some(false), 0), "the program failed, not its build");
    state.start_rebuild(&root, &tool).unwrap();
    finish(&mut state);
    assert_eq!(state.rows[0].text, "anew");
}

/// A Python project has nothing to compile, so a run launches the file at once
/// with the project's own interpreter. A stand-in `.venv/bin/python` echoes
/// what it was asked to run.
#[cfg(unix)]
#[test]
fn a_run_with_no_compile_step_launches_the_file_through_the_projects_interpreter() {
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    test_support::write_file(&root, "pyproject.toml", "[project]\nname = \"demo\"\n");
    test_support::write_file(&root, "app.py", "print('hi')\n");
    let python = test_support::write_file(&root, ".venv/bin/python", "#!/bin/sh\necho \"interpreter ran $@\"\n");
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();

    let registry = test_support::languages();
    let tool = registry.detect_build_tool(&root).expect("a Python project");
    let config = RunConfig {
        main_class: root.join("app.py").display().to_string(),
        program_args: "--fast".to_string(),
        ..RunConfig::default()
    };

    let mut state = BuildState::default();
    state.start_config(&root, &tool, config, None).unwrap();
    assert!(state.is_run_running() || state.last_success.is_some());
    while state.running() {
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    state.poll();

    let expected = format!("interpreter ran {} --fast", root.join("app.py").display());
    let texts: Vec<&str> = state.rows.iter().map(|r| r.text.as_str()).collect();
    assert!(texts.contains(&expected.as_str()), "{texts:?}");
    assert_eq!(state.last_success, Some(true));
}

/// A Python test marker runs pytest through the project's interpreter on the
/// marker's node id and asks it for a JUnit report, which the run ends with the
/// summary of, a failing row jumping to its traceback's test frame. The stand-in interpreter writes one where it is asked to.
#[cfg(unix)]
#[test]
fn a_python_test_runs_pytest_on_its_node_id_and_ends_with_the_summary_of_its_report() {
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    test_support::write_file(&root, "pyproject.toml", "[project]\nname = \"demo\"\n");
    let source = test_support::write_file(&root, "test_calc.py", "");
    let python = test_support::write_file(&root, ".venv/bin/python", concat!(
            "#!/bin/sh\n",
            "for a in \"$@\"; do case \"$a\" in --junitxml=*) report=\"${a#--junitxml=}\";; esac; done\n",
            "echo \"interpreter ran $@\"\n",
            "printf '<testsuite><testcase classname=\"test_calc.TestCalc\" name=\"test_adds\"/>",
            "<testcase classname=\"test_calc.TestCalc\" name=\"test_bad\"><failure message=\"boom\">test_calc.py:7: AssertionError</failure></testcase></testsuite>' > \"$report\"\n",
        ));
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();

    let registry = test_support::languages();
    let tool = registry.detect_build_tool(&root).expect("a Python project");

    let mut state = BuildState::default();
    state.start_config(&root, &tool, RunConfig::of_tests("", "/p/test_calc.py::TestCalc::test_adds"), None).unwrap();
    while state.running() {
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    state.poll();

    let texts: Vec<&str> = state.rows.iter().map(|r| r.text.as_str()).collect();
    assert!(texts.iter().any(|t| t.starts_with("interpreter ran -m pytest /p/test_calc.py::TestCalc::test_adds --junitxml=")), "{texts:?}");
    assert!(texts.contains(&fg_i18n::msg::tests_summary(2, 1, 1, 0, 0).as_str()), "{texts:?}");
    let failed = state.rows.iter().find(|r| r.text == fg_i18n::msg::failed_test("test_calc.TestCalc.test_bad")).expect("the failing test is listed");
    let problem = failed.problem.as_ref().expect("and can be jumped to");
    assert_eq!((problem.path.as_path(), problem.line), (source.as_path(), 7));
    assert_eq!(state.last_success, Some(true));
}

/// A JavaScript test marker runs the project's own test runner on the marker's
/// file and group path, and asks it for a JUnit report beside its console
/// output; the run ends with the summary of that report, a failing row jumping
/// to the first stack frame in the project. The stand-in `vitest` writes one
/// where it is asked to.
#[cfg(unix)]
#[test]
fn a_javascript_test_ends_with_the_summary_of_the_report_its_runner_wrote() {
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    test_support::write_file(&root, "package.json", "{\"devDependencies\":{\"vitest\":\"^2\"}}\n");
    let source = test_support::write_file(&root, "calc.test.js", "");
    let vitest = test_support::write_file(&root, "node_modules/.bin/vitest", concat!(
        "#!/bin/sh\n",
        "for a in \"$@\"; do case \"$a\" in --outputFile.junit=*) report=\"${a#--outputFile.junit=}\";; esac; done\n",
        "echo \"runner ran $@\"\n",
        "printf '<testsuites><testsuite name=\"calc.test.js\"><testcase classname=\"calc.test.js\" name=\"Calc > adds\"/>",
        "<testcase classname=\"calc.test.js\" name=\"Calc > bad\"><failure message=\"boom\">AssertionError: boom\\n \\xe2\\x9d\\xaf calc.test.js:7:11</failure></testcase></testsuite></testsuites>' > \"$report\"\n",
    ));
    std::fs::set_permissions(&vitest, std::fs::Permissions::from_mode(0o755)).unwrap();

    let registry = test_support::languages();
    let tool = registry.detect_build_tool(&root).expect("a Node project");

    let mut state = BuildState::default();
    state.start_config(&root, &tool, RunConfig::of_tests("", "/p/calc.test.js::Calc::adds"), None).unwrap();
    while state.running() {
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    state.poll();

    let texts: Vec<&str> = state.rows.iter().map(|r| r.text.as_str()).collect();
    assert!(texts.iter().any(|t| t.starts_with("runner ran run /p/calc.test.js -t Calc adds --reporter=default --reporter=junit --outputFile.junit=")), "{texts:?}");
    assert!(texts.contains(&fg_i18n::msg::tests_summary(2, 1, 1, 0, 0).as_str()), "{texts:?}");
    let failed = state.rows.iter().find(|r| r.text == fg_i18n::msg::failed_test("calc.test.js.Calc > bad")).expect("the failing test is listed");
    let problem = failed.problem.as_ref().expect("and can be jumped to");
    assert_eq!((problem.path.as_path(), problem.line), (source.as_path(), 7));
}

/// A debugged program is compiled like any run, then launched through the
/// tool's debug command, and is over for the debugger when it ends or when
/// something else takes the panel.
#[cfg(unix)]
#[test]
fn a_debugged_program_is_compiled_first_and_told_where_its_debugger_is() {
    use fg_extension::{BuildTask, BuildToolContribution, Contributions, Extension, ExtensionManifest};

    struct Shell;
    impl Extension for Shell {
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "shell".to_string(),
                name: "Shell".to_string(),
                version: "0".to_string(),
                schema_version: fg_extension::CURRENT_SCHEMA_VERSION,
            }
        }
        fn capabilities(&self) -> Vec<fg_extension::Capability> {
            vec![fg_extension::Capability::ProcessExec]
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                build_tools: vec![BuildToolContribution {
                    id: "shell".to_string(),
                    display_name: "Shell".to_string(),
                    marker_files: vec!["shell.marker".to_string()],
                }],
                ..Contributions::default()
            }
        }
        fn build_command(&self, _: &str, root: &Path, _: BuildTask) -> Option<CommandSpec> {
            Some(CommandSpec::new("sh", root).args(["-c", "echo compiling"]))
        }
        fn debug_command(&self, _: &str, root: &Path, target: DebugTarget<'_>, port: u16) -> Option<Result<CommandSpec, String>> {
            let DebugTarget::Program(run) = target else { return None };
            if run.entry_point == "Slow" {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            Some(Ok(CommandSpec::new("sh", root).args(["-c".to_string(), format!("echo {} dials {port}", run.entry_point)])))
        }
    }

    let dir = test_support::tempdir();
    let mut registry = fg_extension::Registry::new();
    registry.register(Box::new(Shell)).unwrap();
    let tool = registry.build_tool("shell").unwrap();
    let config = RunConfig { main_class: "Main".to_string(), ..RunConfig::default() };

    let mut state = BuildState::default();
    state.start_config(dir.path(), &tool, config, Some(45871)).unwrap();
    assert!(state.is_debug_running());
    while state.running() {
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(state.output(), "compiling\nMain dials 45871\n");
    assert!(!state.is_debug_running());

    // Working out the launch (Maven again, for a real one) must not hold up the
    // frame, and Stop meanwhile must keep the program from starting.
    let config = RunConfig { main_class: "Slow".to_string(), ..RunConfig::default() };
    state.start_config(dir.path(), &tool, config, Some(45871)).unwrap();
    while !matches!(state.stage, Some(Stage::RunResolving)) {
        let polled = std::time::Instant::now();
        state.poll();
        assert!(polled.elapsed() < std::time::Duration::from_millis(250), "poll waited for the launch");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(state.is_debug_running() && state.is_run_running());
    state.stop();
    assert!(!state.running());
    std::thread::sleep(std::time::Duration::from_millis(600));
    state.poll();
    assert_eq!(state.output(), "compiling\n", "the stopped program never started");

    assert!(state.start_config(dir.path(), &tool, RunConfig::of_tests("", "a.B"), Some(45871)).is_err(), "this tool debugs no tests");
    state.start_build(dir.path(), &tool).unwrap();
    assert!(!state.is_debug_running(), "a build is not the debugger's program");
}

/// Against a Maven project's report files, with `mvnw` standing in for Maven.
#[cfg(unix)]
#[test]
fn a_test_run_with_failures_offers_to_run_those_again() {
    use egui_kittest::kittest::Queryable;
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    test_support::write_file(&root, "pom.xml", "<project/>");
    // Its first run has a failure; with a file `broken` it does not compile.
    let script = r#"#!/bin/sh
echo "$@"
test -f broken && exit 1
mkdir -p target/surefire-reports
cat > target/surefire-reports/TEST-a.CalcTest.xml <<END
<testsuite><testcase name="fine" classname="a.CalcTest"/><testcase name="adds" classname="a.CalcTest">
<failure>at a.CalcTest.adds(CalcTest.java:3)</failure></testcase></testsuite>
END
exit 1
"#;
    let maven = test_support::write_file(&root, "mvnw", script);
    std::fs::set_permissions(&maven, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tool = fg_languages::builtin_registry().detect_build_tool(&root).unwrap();
    let finish = |state: &mut BuildState| {
        while state.running() {
            state.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };

    let mut state = BuildState::default();
    state.start_config(&root, &tool, RunConfig::of_tests("", ""), None).unwrap();
    finish(&mut state);
    let mut harness = egui_kittest::Harness::new_ui_state(
        |ui, (state, clicked): &mut (BuildState, Option<BuildPanelAction>)| {
            if let Some(action) = show(ui, state, true) {
                *clicked = Some(action);
            }
        },
        (state, None),
    );
    harness.get_by_label(&fg_i18n::msg::run_failed_tests(1)).click();
    harness.run();
    let action = harness.state().1.as_ref();
    assert_eq!(action, Some(&BuildPanelAction::RunFailedTests("a.CalcTest#adds".to_string())));
    harness.get_by_label(t().common.run_again).click();
    harness.run();
    assert_eq!(harness.state().1, Some(BuildPanelAction::RunAgain));

    let state = &mut harness.state_mut().0;
    state.start_config(&root, &tool, RunConfig::of_tests("", "a.CalcTest#adds"), None).unwrap();
    finish(state);
    assert!(state.output().contains(&fg_i18n::msg::tests_summary(1, 0, 1, 0, 0)), "{}", state.output());

    std::fs::write(root.join("broken"), "").unwrap();
    state.start_config(&root, &tool, RunConfig::of_tests("", ""), None).unwrap();
    finish(state);
    assert!(!state.output().contains("Tests:"), "no results of an earlier run: {}", state.output());
    harness.run();
    assert!(harness.query_by_label(&fg_i18n::msg::run_failed_tests(1)).is_none());
}

/// The report of a test outside of any group names neither the file nor a
/// group: the filter of the run tells the file, and the row shows the name alone.
#[cfg(unix)]
#[test]
fn failed_tests_whose_report_does_not_name_their_file_run_again_in_the_one_that_ran() {
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    test_support::write_file(&root, "package.json", r#"{"devDependencies":{"jest":"^30"}}"#);
    let test = test_support::write_file(&root, "calc.test.js", "");
    // Jest's report, at the path of the `--outputFile=` it is given.
    let script = r#"#!/bin/sh
for arg in "$@"; do case "$arg" in --outputFile=*) out="${arg#--outputFile=}";; esac; done
echo '{"testResults":[{"name":"","assertionResults":[{"title":"adds","status":"failed","ancestorTitles":[]}]}]}' > "$out"
exit 1
"#;
    let jest = test_support::write_file(&root, "node_modules/.bin/jest", script);
    std::fs::set_permissions(&jest, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tool = fg_languages::builtin_registry().detect_build_tool(&root).unwrap();
    let mut state = BuildState::default();
    state.start_config(&root, &tool, RunConfig::of_tests("", test.display().to_string()), None).unwrap();
    while state.running() {
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(state.output().contains(&fg_i18n::msg::failed_test("adds")), "{}", state.output());
    let (filter, count) = state.failed_tests.clone().unwrap();
    assert_eq!(count, 1);
    assert!(filter.starts_with(&format!("{}\n", test.display())), "{filter}");
}

/// With `mvnw` standing in for Maven.
#[cfg(unix)]
#[test]
fn a_configuration_of_a_task_or_of_tests_reaches_the_build_tool_with_its_variables() {
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().canonicalize().unwrap();
    test_support::write_file(&root, "pom.xml", "<project/>");
    std::fs::create_dir(root.join("api")).unwrap();
    let maven = test_support::write_file(&root, "mvnw", "#!/bin/sh\necho \"$PROFILE in $PWD: $@\"\n");
    std::fs::set_permissions(&maven, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tool = fg_languages::builtin_registry().detect_build_tool(&root).unwrap();
    let env = vec![("PROFILE".to_string(), "ci".to_string())];
    let output = |config: RunConfig| {
        let mut state = BuildState::default();
        state.start_config(&root, &tool, config, None).unwrap();
        while state.running() {
            state.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(state.last_success, Some(true));
        state.output()
    };

    let task = RunConfig {
        kind: RunConfigKind::Task,
        task: "verify -Dgreeting='hi there'".to_string(),
        env: env.clone(),
        working_dir: Some(PathBuf::from("api")),
        ..RunConfig::default()
    };
    assert_eq!(output(task), format!("ci in {}: -B verify -Dgreeting=hi there\n", root.join("api").display()));

    let all = RunConfig { env: env.clone(), ..RunConfig::of_tests("", " ") };
    assert_eq!(output(all), format!("ci in {}: -B --fail-at-end test\n", root.display()));
    let one = output(RunConfig { env, vm_args: "-Xmx300m".to_string(), ..RunConfig::of_tests("", "a.B#c") });
    assert!(one.starts_with("ci in ") && one.contains("-Dtest=a.B#c") && one.contains("=-Xmx300m"), "{one}");
}

#[test]
fn vm_arguments_are_refused_for_tests_of_a_tool_that_takes_none() {
    let dir = test_support::tempdir();
    test_support::write_file(dir.path(), ".luarc.json", "{}");
    let tool = fg_languages::builtin_registry().detect_build_tool(dir.path()).unwrap();
    let config = RunConfig { vm_args: "-joff".to_string(), ..RunConfig::of_tests("", "/p/spec/calc_spec.lua::adds") };
    let error = BuildState::default().start_config(dir.path(), &tool, config, None).unwrap_err().to_string();
    assert!(error.contains("takes no VM arguments for tests"), "{error}");
}

/// `mvnw` stands in for `mvn verify`: unit tests, then integration tests.
#[cfg(unix)]
#[test]
fn a_task_that_ran_tests_ends_with_their_summary() {
    use std::os::unix::fs::PermissionsExt;

    let dir = test_support::tempdir();
    let root = dir.path().to_path_buf();
    test_support::write_file(&root, "pom.xml", "<project/>");
    let source = test_support::write_file(&root, "src/it/java/a/CalcIT.java", "class CalcIT {}\n");
    let script = r#"#!/bin/sh
case "$*" in *package*) exit 0;; esac
report() {
  mkdir -p target/$1-reports
  echo "<testsuite><testcase name='fine' classname='$2'/>$3</testsuite>" > target/$1-reports/TEST-$2.xml
}
failure() { echo "<testcase name='adds' classname='$1'><failure>at $1.adds(${1#a.}.java:7)</failure></testcase>"; }
case "$*" in *-Punit*) report surefire a.CalcTest "$(failure a.CalcTest)"; exit 1;; esac
report surefire a.CalcTest ''
report failsafe a.CalcIT "$(failure a.CalcIT)"
exit 1
"#;
    let maven = test_support::write_file(&root, "mvnw", script);
    std::fs::set_permissions(&maven, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tool = fg_languages::builtin_registry().detect_build_tool(&root).unwrap();
    let run = |task: &str| {
        let mut state = BuildState::default();
        let config = RunConfig { kind: RunConfigKind::Task, task: task.to_string(), ..RunConfig::default() };
        // The reports of the run before are then older than this one, by the
        // clock files go by too.
        std::thread::sleep(std::time::Duration::from_millis(100));
        state.start_config(&root, &tool, config, None).unwrap();
        while state.running() {
            state.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        state
    };

    let state = run("verify");
    assert!(state.output().contains(&fg_i18n::msg::tests_summary(3, 2, 1, 0, 0)), "{}", state.output());
    let failed = state.rows.iter().find(|row| row.text == fg_i18n::msg::failed_test("a.CalcIT.adds")).and_then(|row| row.problem.as_ref());
    assert_eq!(failed.map(|problem| (problem.path.as_path(), problem.line)), Some((source.as_path(), 7)));
    assert_eq!(state.failed_tests, None, "a test run has no integration tests to run again");

    let state = run("verify -Punit");
    assert_eq!(state.failed_tests, Some(("a.CalcTest#adds".to_string(), 1)));

    assert_eq!(run("package").output(), "", "it ran no tests");
}

/// `sh` stands in for a program.
#[cfg(unix)]
fn sh(script: &str) -> std::process::Command {
    let mut command = std::process::Command::new("sh");
    command.args(["-c", script]);
    command
}

#[cfg(unix)]
#[test]
fn a_program_that_prints_without_end_leaves_the_editor_its_frames() {
    let mut state = BuildState::default();
    state.spawn_process(sh("exec yes")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    for _ in 0..20 {
        let started = std::time::Instant::now();
        state.poll();
        assert!(started.elapsed() < std::time::Duration::from_millis(500), "{:?}", started.elapsed());
    }
    assert!(state.running());
    assert!(!state.rows.is_empty() && state.rows.len() <= MAX_ROWS);
    state.stop();
    let started = std::time::Instant::now();
    while state.running() {
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "it is still running");
        state.poll();
    }
}

/// Without a frame for each moment that it runs: only what it prints and its end
/// ask for one.
#[cfg(unix)]
#[test]
fn a_run_asks_for_a_frame_when_something_happens() {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    let mut state = BuildState {
        wake: Arc::new(Wake::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })),
        ..BuildState::default()
    };
    let wait_for = |times: usize| {
        let started = std::time::Instant::now();
        while asked.load(std::sync::atomic::Ordering::SeqCst) < times {
            assert!(started.elapsed() < std::time::Duration::from_secs(20), "no frame was asked for");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Whatever else it might ask for.
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), times);
    };
    state.spawn_process(sh("echo one; echo two; exec sleep 60")).unwrap();
    wait_for(1);
    state.poll();
    state.stop();
    wait_for(2);
    state.poll();
    assert!(!state.running());
}

/// A console that is not UTF-8 (`Opção` in Latin-1) still shows, and what comes
/// after it too.
#[cfg(unix)]
#[test]
fn output_that_is_not_utf_8_is_shown() {
    let mut state = BuildState::default();
    state.spawn_process(sh(r"printf 'Op\347\343o\r\nnext\n'")).unwrap();
    run_to_the_end(&mut state);
    let texts: Vec<&str> = state.rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["Opção", "next"]);
}

/// What the status bar says of the last run: not of one the user ended.
#[cfg(unix)]
#[test]
fn a_run_that_was_stopped_has_not_failed() {
    let mut state = BuildState::default();
    assert!(!state.has_failed());

    state.spawn_process(sh("exit 3")).unwrap();
    run_to_the_end(&mut state);
    assert!(state.has_failed());

    state.reset();
    assert!(!state.has_failed(), "something else is started");
    state.spawn_process(sh("exec sleep 60")).unwrap();
    state.stop();
    run_to_the_end(&mut state);
    assert!(!state.has_failed());
}

#[cfg(unix)]
fn run_to_the_end(state: &mut BuildState) {
    let started = std::time::Instant::now();
    while state.running() {
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "it never ends");
        state.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
