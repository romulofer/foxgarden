//! Which run configuration a plain Run takes, and the keys that run and set
//! breakpoints. No program is started here: a project without a `main` to pick
//! answers with a toast, and so does the debugger, which has no server.

use super::common_test::E2e;
use crate::app::running::Launch;
use egui::{Key, Modifiers};
use fg_core::{Breakpoint, Breakpoints, RunConfigKind};
use fg_i18n::{msg, t};

const CONFIGS: &str = r#"[
  { "name": "dev", "main_class": "a.App", "program_args": "--dev" },
  { "name": "prod", "main_class": "a.App" }
]"#;
const FILE: &str = ".foxgarden/run_configs.json";
const APP: &str = "class App {\n    public static void main(String[] args) {\n    }\n}\n";
const POM: &str = "<project></project>\n";

fn chosen(app: &E2e) -> Option<&str> {
    app.app().state.chosen_run_configs.values().next().map(String::as_str)
}

#[test]
fn the_run_menu_chooses_the_configuration_a_plain_run_takes() {
    let mut app = E2e::launch(&[("App.java", APP), (FILE, CONFIGS)]);

    app.menu(t().menu.run, &msg::configuration("dev"));
    app.click("prod");
    assert_eq!(chosen(&app), Some("prod"));

    app.menu(t().menu.run, &msg::configuration("prod"));
}

#[test]
fn the_dialog_opens_on_the_chosen_configuration_and_chooses_the_one_it_is_left_on() {
    let mut app = E2e::launch(&[("App.java", APP), (FILE, CONFIGS)]);

    app.menu(t().menu.run, t().menu.edit_configurations);
    app.click("prod");
    app.click(t().run_configs.duplicate);
    app.click(t().common.close);
    assert_eq!(chosen(&app), Some("prod (2)"));

    app.menu(t().menu.run, t().menu.edit_configurations);
    app.click(t().common.delete);
    app.click(t().common.close);
    assert!(!app.on_disk(FILE).contains("prod (2)"), "it was the one selected");
    assert_eq!(chosen(&app), Some("prod"));
}

#[test]
fn the_palette_lists_the_configurations_to_run_and_to_debug() {
    let mut app = E2e::launch(&[("App.java", APP), (FILE, CONFIGS)]);

    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
    assert!(app.shows(&msg::run_configuration("dev")));
    app.type_text("prod");
    app.click(&msg::debug_configuration("prod"));

    assert_eq!(chosen(&app), Some("prod"), "running one chooses it");
    let last = app.app().last_launch.as_ref().unwrap();
    assert!(matches!(&last.what, Launch::Config(config) if config.name == "prod"));
}

#[test]
fn a_project_with_two_mains_and_no_configuration_asks_for_one() {
    let other = APP.replace("App", "Other");
    let mut app = E2e::launch(&[("App.java", APP), ("Other.java", &other), ("pom.xml", POM)]);

    app.press(Modifiers::COMMAND, Key::F5);
    assert!(app.shows_containing(t().errors.no_run_config));
}

/// The wrapper may not be executed, so nothing starts, and a toast says so.
#[cfg(unix)]
#[test]
fn the_last_run_starts_again_with_its_configuration_as_it_is_now() {
    use crate::app::running::Launch;

    let mut app = E2e::launch(&[("App.java", APP), (FILE, CONFIGS), ("pom.xml", POM), ("mvnw", "")]);
    let arguments = |app: &E2e| match app.app().last_launch.as_ref().map(|last| &last.what) {
        Some(Launch::Config(config)) => Some(config.program_args.clone()),
        _ => None,
    };
    let failed = msg::failed_to_start_build("");

    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::F5);
    assert!(!app.shows_containing(&failed), "nothing was run yet");

    app.press(Modifiers::COMMAND, Key::F5);
    assert!(app.shows_containing(&failed));
    assert_eq!(arguments(&app).as_deref(), Some("--dev"));

    app.dismiss_toasts();
    std::fs::write(app.path(FILE), CONFIGS.replace("--dev", "--other")).unwrap();
    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::F5);
    assert!(app.shows_containing(&failed));
    assert_eq!(arguments(&app).as_deref(), Some("--other"));

    app.menu(t().menu.run, t().menu.run_tests);
    let all_tests = fg_core::RunConfig::of_tests("", "");
    assert!(matches!(&app.app().last_launch.as_ref().unwrap().what, Launch::Config(config) if *config == all_tests));
}

const CALC_TEST: &str = "package a;\n\nimport org.junit.jupiter.api.Test;\n\nclass CalcTest {\n    @Test\n    void adds() {\n    }\n}\n";

#[test]
fn a_configuration_of_an_open_files_tests_is_made_in_the_dialog() {
    let mut app = E2e::launch(&[("CalcTest.java", CALC_TEST), ("pom.xml", POM)]);
    app.click_tree("CalcTest.java");

    app.menu(t().menu.run, t().menu.edit_configurations);
    app.click(t().run_configs.new);
    app.click(t().run_configs.tests);
    app.click(t().run_configs.choose_tests);
    // Indented below its file.
    app.click("    adds");
    assert!(app.shows(t().run_configs.vm_args), "the JVM of the tests takes some too");
    app.click(t().common.close);

    let saved = fg_core::parse_run_configs(&app.on_disk(FILE)).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!((saved[0].kind, saved[0].tests.as_str()), (RunConfigKind::Tests, "a.CalcTest#adds"));
    assert!(saved[0].name.contains("adds"), "{:?}", saved[0]);
}

/// Shown by the toast of a wrapper that may not be executed.
#[cfg(unix)]
#[test]
fn a_task_is_run_by_the_build_tool_and_never_debugged() {
    let task = r#"[{ "name": "Verify", "kind": "task", "task": "clean verify" }]"#;
    let mut app = E2e::launch(&[("App.java", APP), (FILE, task), ("pom.xml", POM), ("mvnw", "")]);

    app.press(Modifiers::NONE, Key::F5);
    assert!(app.shows_containing(t().errors.task_cannot_be_debugged));
    assert!(app.app().last_launch.is_none());

    app.dismiss_toasts();
    app.press(Modifiers::COMMAND, Key::F5);
    assert!(app.shows_containing(&msg::failed_to_start_build("")));
    assert!(app.app().last_launch.is_some());
}

#[test]
fn a_key_that_runs_does_nothing_while_a_dialog_is_open() {
    let mut app = E2e::launch(&[("App.java", APP)]);

    app.menu(t().menu.run, t().menu.edit_configurations);
    app.press(Modifiers::NONE, Key::F5);
    assert_eq!(tool_run(&app), None);

    app.click(t().common.close);
    app.press(Modifiers::NONE, Key::F5);
    assert_eq!(tool_run(&app), Some("java"));
}

#[test]
fn f9_sets_a_breakpoint_on_the_carets_line_and_takes_it_away() {
    let mut app = E2e::launch(&[("App.java", APP)]);
    app.click_tree("App.java");
    app.type_into_active_tab(APP.find("    }").unwrap(), " ");

    app.press(Modifiers::NONE, Key::F9);
    assert_eq!(app.app().state.open_tabs[0].breakpoints, Breakpoints::from([(2, Breakpoint::Always)]));

    app.press(Modifiers::NONE, Key::F9);
    assert!(app.app().state.open_tabs[0].breakpoints.is_empty());
}

#[test]
fn the_run_menu_chooses_the_exceptions_to_pause_on() {
    let mut app = E2e::launch(&[("App.java", APP), ("pom.xml", POM)]);
    let filters = &test_support::languages().debug_adapter_of("maven").unwrap().exception_filters;
    let label = |id: &str| {
        let filter = filters.iter().find(|filter| filter.id == id).unwrap();
        fg_extension::LocalizedText::pick(&filter.labels, fg_i18n::lang().tag()).unwrap()
    };

    app.menu(t().menu.run, t().menu.pause_on_exceptions);
    app.click(label("caught"));
    assert_eq!(app.app().state.exception_filters["java"], ["uncaught", "caught"]);
    // The menu stays open: several may be wanted.
    app.click(label("uncaught"));
    assert_eq!(app.app().state.exception_filters["java"], ["caught"]);
}

#[test]
fn a_project_nothing_debugs_offers_no_exceptions() {
    let mut app = E2e::launch(&[("main.lua", "print(1)\n")]);
    app.click_containing(t().menu.run);
    assert!(!app.shows_containing(t().menu.pause_on_exceptions));
}

fn chosen_classes(app: &E2e, adapter: &str) -> Vec<String> {
    let by_project = app.app().state.exception_classes.get(adapter);
    by_project.and_then(|by_project| by_project.values().next()).cloned().unwrap_or_default()
}

#[test]
fn the_classes_of_pythons_own_exceptions_are_offered_by_name() {
    let mut app = E2e::launch(&[("main.py", "print(1)\n")]);
    app.menu(t().menu.run, t().menu.pause_on_exceptions);
    app.click(t().menu.exception_classes);
    app.type_text("keye");
    assert!(app.shows("KeyError"));
    app.press(Modifiers::NONE, Key::Enter);
    assert_eq!(chosen_classes(&app, "debugpy"), ["KeyError"]);
}

#[test]
fn the_classes_of_exceptions_to_pause_on_are_named_in_a_dialog() {
    let lost = "package shop;\n\npublic class OrderLost extends RuntimeException {\n}\n";
    let mut app = E2e::launch(&[("App.java", APP), ("OrderLost.java", lost), ("pom.xml", POM)]);
    app.read_free_members(fg_core::Language::Java);
    let classes = |app: &E2e| chosen_classes(app, "java");

    app.menu(t().menu.run, t().menu.pause_on_exceptions);
    app.click(t().menu.exception_classes);
    app.type_text("orderl");
    assert!(app.shows("shop.OrderLost"));
    app.press(Modifiers::NONE, Key::Enter);
    assert_eq!(classes(&app), ["shop.OrderLost"]);

    // The field has the focus again. One nobody knows is taken by its full name.
    app.type_text("Nowhere");
    app.press(Modifiers::NONE, Key::Enter);
    assert!(app.shows(t().debug.unknown_exception_class));
    assert_eq!(classes(&app).len(), 1);
    app.replace_focused_text("lib.Nowhere");
    app.press(Modifiers::NONE, Key::Enter);
    assert_eq!(classes(&app), ["shop.OrderLost", "lib.Nowhere"]);

    app.press(Modifiers::NONE, Key::Escape);
    assert!(!app.shows(t().debug.exception_classes_help));
    app.menu(t().menu.run, t().menu.pause_on_exceptions);
    app.click(&msg::exception_classes(2));
    assert!(app.shows("lib.Nowhere"));
}

const GAME: &str = "function love.draw()\nend\n";

/// The tool that the last run was handed to. These ask for the debugger, which
/// none of their tools has, so nothing starts.
pub(super) fn tool_run(app: &E2e) -> Option<&str> {
    app.app().last_launch.as_ref().map(|last| last.tool.id)
}

#[test]
fn a_love_game_runs_with_love_whatever_file_is_open() {
    let mut app = E2e::launch(&[("main.lua", GAME), ("src/player.lua", "local Player = {}\nreturn Player\n")]);
    app.press(Modifiers::NONE, Key::F5);
    assert_eq!(tool_run(&app), Some("love"));

    app.click_tree("main.lua");
    app.press(Modifiers::NONE, Key::F5);
    assert_eq!(tool_run(&app), Some("love"), "plain Lua claims the folder too, but the entry point is a game");
}

#[test]
fn a_lua_script_runs_with_lua_in_a_project_that_another_tool_builds() {
    let mut app = E2e::launch(&[("gen.lua", "print('hi')\n"), ("pom.xml", POM)]);
    app.click_tree("gen.lua");
    app.press(Modifiers::NONE, Key::F5);
    assert_eq!(tool_run(&app), Some("lua"));
}

const SCRIPT: &str = "console.log('hi');\n";

fn program_run(app: &E2e) -> Option<String> {
    match &app.app().last_launch.as_ref()?.what {
        Launch::Config(config) => Some(config.name.clone()),
        Launch::Task(_) => None,
    }
}

#[test]
fn a_plain_run_takes_the_script_on_screen_in_a_folder_of_no_tool() {
    let mut app = E2e::launch(&[("a.js", SCRIPT), ("b.js", SCRIPT)]);
    app.click_tree("a.js");
    app.click_tree("b.js");
    app.press(Modifiers::NONE, Key::F5);
    assert_eq!((tool_run(&app), program_run(&app).as_deref()), (Some("node"), Some("b.js")));
}

#[test]
fn a_plain_run_of_a_project_does_not_guess_that_its_open_file_is_a_program() {
    let mut app = E2e::launch(&[("vite.config.js", SCRIPT), ("package.json", "{}")]);
    app.click_tree("vite.config.js");
    app.press(Modifiers::NONE, Key::F5);
    assert_eq!(tool_run(&app), None);
    assert!(app.shows_containing(t().errors.no_run_config));
}

#[test]
fn debug_file_runs_the_open_file_without_a_marker_in_it() {
    let mut app = E2e::launch(&[("seed.js", SCRIPT), ("pom.xml", POM)]);
    app.click_tree("seed.js");
    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
    app.type_text(t().tabs.debug_file);
    app.press(Modifiers::NONE, Key::Enter);
    assert_eq!((tool_run(&app), program_run(&app).as_deref()), (Some("node"), Some("seed.js")));
}

#[test]
fn a_file_that_is_no_program_says_so_and_its_tab_does_not_offer_to_run_it() {
    let mut app = E2e::launch(&[("notes.json", "{}"), ("seed.js", SCRIPT)]);
    app.click_tree("notes.json");
    app.menu(t().menu.run, t().tabs.run_file);
    assert!(app.shows_containing(t().errors.file_does_not_run));

    app.click_tab_secondary("notes.json");
    assert!(app.shows(t().tabs.reveal_in_tree), "the menu is open");
    assert!(!app.shows(t().tabs.run_file));
    app.press(Modifiers::NONE, Key::Escape);

    app.click_tree("seed.js");
    app.click_tab_secondary("seed.js");
    assert!(app.shows(t().tabs.run_file));
    assert!(app.shows(t().tabs.debug_file));
}

/// The task, and where it runs, of the last run. `npm` may be there or not: a
/// run that could not start is the last one too.
fn task_run(app: &E2e) -> Option<(String, Option<std::path::PathBuf>)> {
    match &app.app().last_launch.as_ref()?.what {
        Launch::Config(config) => Some((config.task.clone(), config.working_dir.clone())),
        Launch::Task(_) => None,
    }
}

#[test]
fn a_plain_run_of_a_node_project_runs_the_script_that_starts_it() {
    let package = r#"{ "scripts": { "dev": "echo up", "build": "echo built" } }"#;
    let guarded = "if (require.main === module) {\n  console.log('hi');\n}\n";
    let mut app = E2e::launch(&[("seed.js", guarded), ("package.json", package)]);
    app.click_tree("seed.js");
    app.press(Modifiers::COMMAND, Key::F5);
    assert_eq!((tool_run(&app), task_run(&app)), (Some("node"), Some(("run dev".to_string(), None))));

    app.press(Modifiers::NONE, Key::F5);
    // A test has no folder to install into, which takes the first notice away.
    let is_asked_for = app.shows_containing(&msg::debugger_installing("vscode-js-debug")) || app.shows_containing("cache directory");
    assert!(is_asked_for, "it is installed first");
}

#[test]
fn a_workspace_that_runs_two_programs_asks_for_a_configuration_and_the_dialog_offers_them() {
    let web = r#"{ "name": "web", "scripts": { "dev": "echo web" } }"#;
    let api = r#"{ "name": "api", "scripts": { "start": "echo api" } }"#;
    let mut app = E2e::launch(&[
        ("apps/api/package.json", api),
        ("apps/web/package.json", web),
        ("package.json", r#"{ "workspaces": ["apps/*"] }"#),
    ]);
    app.press(Modifiers::COMMAND, Key::F5);
    assert_eq!(task_run(&app), None);
    assert!(app.shows_containing(t().errors.no_run_config));
    app.dismiss_toasts();

    app.menu(t().menu.run, t().menu.edit_configurations);
    app.menu(t().run_configs.new, t().run_configs.task);
    app.click(t().common.close);
    app.press(Modifiers::COMMAND, Key::F5);
    assert_eq!(task_run(&app), Some(("run start".to_string(), Some("apps/api".into()))));
}

#[test]
fn a_targets_tests_become_a_configuration_picked_from_the_projects_tasks() {
    let build = "plugins { kotlin(\"multiplatform\") }\nkotlin { jvm(\"desktop\"); linuxX64() }\n";
    let mut app = E2e::launch(&[("settings.gradle.kts", ""), ("shared/build.gradle.kts", build)]);
    app.menu(t().menu.run, t().menu.edit_configurations);
    app.menu(t().run_configs.new, t().run_configs.task);
    app.menu(t().run_configs.choose_tests, "Gradle: :shared:linuxX64Test");
    app.click(t().common.close);

    let saved = fg_core::parse_run_configs(&app.on_disk(FILE)).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!((saved[0].kind, saved[0].task.as_str(), &saved[0].working_dir), (RunConfigKind::Task, ":shared:linuxX64Test", &None));
    assert_eq!(saved[0].name, "Gradle: :shared:linuxX64Test");
}
