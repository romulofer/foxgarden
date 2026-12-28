//! The run gutter's ▶ (IntelliJ's own "run this `main`" affordance): that
//! it appears exactly on the lines that declare an entry point, and that
//! clicking it reaches the real Run path.
//!
//! The click is deliberately exercised where nothing can be started: the
//! whole wiring — marker, click, request, project lookup, run — runs for real
//! up to the point where a compiler would be spawned, and stops there with the
//! same error a user gets. A test that actually launched a build would depend
//! on a JDK or a Maven install and a network.

use super::common_test::{E2e, MAIN_JAVA};
use super::run_configs_test::tool_run;
use fg_i18n::{msg, t};

const WITH_MAIN: &str =
    "public class App {\n    public static void main(String[] args) {\n        System.out.println(\"hi\");\n    }\n}\n";

#[test]
fn a_class_with_a_main_gets_a_run_marker() {
    let mut app = E2e::launch(&[("App.java", WITH_MAIN)]);
    app.click_tree("App.java");

    assert!(
        app.shows(&msg::run_main_class("App")),
        "the ▶ names the class it would run"
    );
}

#[test]
fn a_class_without_a_main_gets_no_marker() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");

    assert!(
        !app.shows(&msg::run_main_class("Main")),
        "a class with no entry point has nothing to run"
    );
}

#[test]
fn clicking_the_marker_reaches_the_real_run_path() {
    let mut app = E2e::launch(&[("api/App.java", WITH_MAIN), ("api/pom.xml", "<project/>")]);
    app.press(egui::Modifiers::COMMAND, egui::Key::P);
    app.type_text("App.java");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    app.click(&msg::run_main_class("App"));

    assert!(
        app.shows_containing("App belongs to the build in"),
        "the click must reach the same Run machinery the menu uses, which is what reports this"
    );
    assert!(!app.app().build_state.running());
}

/// Under the debugger, which has no server here, so that nothing is compiled.
#[test]
fn a_java_file_runs_in_a_folder_that_no_build_tool_claims() {
    let other = WITH_MAIN.replace("App", "Other");
    let mut app = E2e::launch(&[("App.java", WITH_MAIN), ("Other.java", &other)]);
    app.click_tree("Other.java");

    app.press(egui::Modifiers::NONE, egui::Key::F5);
    assert_eq!(tool_run(&app), Some("java"), "the one on screen, of two with a main");
    let last = app.app().last_launch.as_ref().unwrap();
    let crate::app::running::Launch::Config(config) = &last.what else { panic!("a program") };
    assert_eq!((config.main_class.as_str(), config.file.as_deref()), ("Other", Some(std::path::Path::new("Other.java"))));

    app.click_tree("App.java");
    app.click_secondary(&msg::run_main_class("App"));
    app.click(&msg::debug_main_class("App"));
    assert_eq!(tool_run(&app), Some("java"));
    assert!(!app.shows(&crate::errors::no_build_tool(test_support::languages())));
}

const WITH_TESTS: &str = "class CalcTest {\n    @Test\n    void adds() {}\n\n    void helper() {}\n}\n";

#[test]
fn a_test_class_and_each_test_method_get_a_marker() {
    let mut app = E2e::launch(&[("CalcTest.java", WITH_TESTS)]);
    app.click_tree("CalcTest.java");

    assert!(app.shows(&msg::run_test_class("CalcTest")), "the class marker runs every test in it");
    assert!(app.shows(&msg::run_test("adds")), "the method marker runs that one test");
    assert!(!app.shows(&msg::run_test("helper")), "a method with no test annotation has none");
}

#[test]
fn clicking_a_test_marker_reaches_the_real_test_path() {
    let mut app = E2e::launch(&[("CalcTest.java", WITH_TESTS)]);
    app.click_tree("CalcTest.java");

    app.click(&msg::run_test("adds"));

    assert!(
        app.shows(&crate::errors::no_build_tool(test_support::languages())),
        "the click must reach the build-tool lookup the test run starts from"
    );
}

#[test]
fn a_test_files_tab_runs_all_its_tests_through_the_real_test_path() {
    let mut app = E2e::launch(&[("CalcTest.java", WITH_TESTS)]);
    app.click_tree("CalcTest.java");

    app.click_tab_secondary("CalcTest.java");
    app.click(t().tabs.run_file_tests);

    assert!(
        app.shows(&crate::errors::no_build_tool(test_support::languages())),
        "the menu item must reach the same test run the class marker starts"
    );
}

#[test]
fn a_tab_without_tests_offers_no_test_run() {
    let mut app = E2e::launch(&[("App.java", WITH_MAIN)]);
    app.click_tree("App.java");

    app.click_tab_secondary("App.java");

    assert!(app.shows(t().tabs.reveal_in_tree), "the menu is open");
    assert!(!app.shows(t().tabs.run_file_tests), "a file with only a main has no tests to run");
}

const PYTHON_SCRIPT: &str = "def main():\n    print(\"hi\")\n\n\nif __name__ == \"__main__\":\n    main()\n";

#[test]
fn a_python_file_with_a_main_guard_gets_a_run_marker_naming_the_file() {
    let mut app = E2e::launch(&[("tool.py", PYTHON_SCRIPT)]);
    app.click_tree("tool.py");

    assert!(app.shows(&msg::run_main_class("tool.py")), "the ▶ names the file it would run");
}

#[test]
fn a_python_file_without_a_main_guard_gets_no_marker() {
    let mut app = E2e::launch(&[("lib.py", "def helper():\n    return 1\n")]);
    app.click_tree("lib.py");

    assert!(!app.shows(&msg::run_main_class("lib.py")), "nothing to run from a module with no guard");
}

/// An interpreter that may not be executed, so nothing starts, and a toast says so.
#[cfg(unix)]
const NO_INTERPRETER: (&str, &str) = (".venv/bin/python", "");

#[cfg(unix)]
#[test]
fn a_python_marker_runs_in_a_folder_that_is_no_python_project() {
    let mut app = E2e::launch(&[("tool.py", PYTHON_SCRIPT), NO_INTERPRETER]);
    app.click_tree("tool.py");

    app.click(&msg::run_main_class("tool.py"));

    assert_eq!(tool_run(&app), Some("python"));
    assert!(!app.shows(&crate::errors::no_build_tool(test_support::languages())));
}

#[cfg(unix)]
#[test]
fn a_pytest_marker_runs_in_a_folder_that_is_no_python_project() {
    let mut app = E2e::launch(&[("test_calc.py", "def test_adds():\n    assert True\n"), NO_INTERPRETER]);
    app.click_tree("test_calc.py");

    app.click(&msg::run_test("test_adds"));

    assert_eq!(tool_run(&app), Some("python"));
}

#[test]
fn a_markers_right_click_menu_debugs_and_says_why_it_cannot() {
    let mut app = E2e::launch(&[("CalcTest.java", WITH_TESTS), ("pom.xml", "<project/>")]);
    app.click_tree("CalcTest.java");

    app.click_secondary(&msg::run_test("adds"));
    app.click(&msg::debug_test("adds"));

    assert!(app.shows(t().debug.needs_server), "no server runs in this test");
    assert!(!app.app().build_state.running(), "nothing is built for a session that cannot start");
}

#[test]
fn a_test_files_tab_offers_to_debug_its_tests() {
    let mut app = E2e::launch(&[("CalcTest.java", WITH_TESTS), ("pom.xml", "<project/>")]);
    app.click_tree("CalcTest.java");

    app.click_tab_secondary("CalcTest.java");
    app.click(t().tabs.debug_file_tests);

    assert!(app.shows(t().debug.needs_server));
}

#[test]
fn a_language_no_adapter_debugs_offers_only_to_run() {
    let mut app = E2e::launch(&[("tool.lua", "print('hi')\n")]);
    app.click_tree("tool.lua");

    app.click_secondary(&msg::run_main_class("tool.lua"));

    assert!(!app.shows(&msg::debug_main_class("tool.lua")));
}

#[cfg(unix)]
#[test]
fn a_python_marker_offers_to_debug_without_a_language_server() {
    let mut app = E2e::launch(&[("tool.py", PYTHON_SCRIPT), NO_INTERPRETER]);
    app.click_tree("tool.py");

    app.click_secondary(&msg::run_main_class("tool.py"));
    app.click(&msg::debug_main_class("tool.py"));

    assert_eq!(tool_run(&app), Some("python"));
    assert!(!app.shows(t().debug.needs_server));
}

const MULTIPLATFORM: &str =
    "plugins { alias(libs.plugins.kotlinMultiplatform) }\nkotlin {\n    jvm(\"desktop\")\n    iosArm64()\n}\ntasks.register(\"docs\") { }\n";

/// No language is known for a Gradle script, and a device's target has no tests.
#[test]
fn a_gradle_script_marks_its_targets_and_its_tasks() {
    let mut app = E2e::launch(&[("build.gradle.kts", MULTIPLATFORM)]);
    app.click_tree("build.gradle.kts");

    for task in ["allTests", "desktopTest", "docs"] {
        assert!(app.shows(&msg::run_task(task)), "{task} has a marker");
    }
    assert!(!app.shows(&msg::run_task("iosArm64Test")));
}

/// Through a wrapper that writes down what it is asked, so it needs a shell.
#[cfg(unix)]
#[test]
fn clicking_a_gradle_task_runs_it_in_its_module() {
    use std::os::unix::fs::PermissionsExt;

    let wrapper = "#!/bin/sh\necho \"$PWD $*\" > \"$(dirname \"$0\")/asked.txt\"\n";
    let run = |task: &str| {
        let mut app = E2e::launch(&[
            ("build.gradle.kts", ""),
            ("shared/build.gradle.kts", MULTIPLATFORM),
            ("gradlew", wrapper),
        ]);
        std::fs::set_permissions(app.path("gradlew"), std::fs::Permissions::from_mode(0o755)).unwrap();
        app.press(egui::Modifiers::COMMAND, egui::Key::P);
        app.type_text("shared/build");
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
        app.click(&msg::run_task(task));
        let asked = app.path("asked.txt");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::fs::read_to_string(&asked).unwrap_or_default().is_empty() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::fs::read_to_string(&asked).unwrap_or_default().trim().replace(&app.path("").display().to_string(), "")
    };
    assert!(run("desktopTest").ends_with("--console=plain :shared:desktopTest"));
    let docs = run("docs");
    assert!(docs.contains("shared ") && docs.ends_with("--console=plain docs"), "{docs}");
}

#[cfg(unix)]
#[test]
fn a_script_without_an_extension_runs_with_its_shell() {
    let mut app = E2e::launch(&[("deploy", "#!/bin/sh\ntrue\n"), ("lib.sh", "true\n")]);
    app.click_tree("lib.sh");
    assert!(!app.shows(&msg::run_main_class("lib.sh")), "others read it");

    app.click_tree("deploy");
    app.click(&msg::run_main_class("deploy"));
    assert_eq!(tool_run(&app), Some("shell"));
}
