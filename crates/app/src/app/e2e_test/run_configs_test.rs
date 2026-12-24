//! Which run configuration a plain Run takes, and the keys that run and set
//! breakpoints. No program is started here: a project without a build file, or
//! without a `main` to pick, answers with a toast.

use super::common_test::E2e;
use egui::{Key, Modifiers};
use fg_core::{Breakpoint, Breakpoints};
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
    assert!(app.shows_containing("pom.xml"), "no build tool to run it with");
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
    use crate::app::Launch;

    let mut app = E2e::launch(&[("App.java", APP), (FILE, CONFIGS), ("pom.xml", POM), ("mvnw", "")]);
    let arguments = |app: &E2e| match app.app().last_launch.as_ref().map(|last| &last.what) {
        Some(Launch::Program(config)) => Some(config.program_args.clone()),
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
    assert!(matches!(app.app().last_launch.as_ref().unwrap().what, Launch::AllTests));
}

#[test]
fn a_key_that_runs_does_nothing_while_a_dialog_is_open() {
    let mut app = E2e::launch(&[("App.java", APP)]);

    app.menu(t().menu.run, t().menu.edit_configurations);
    app.press(Modifiers::NONE, Key::F5);
    assert!(!app.shows_containing("pom.xml"));

    app.click(t().common.close);
    app.press(Modifiers::NONE, Key::F5);
    assert!(app.shows_containing("pom.xml"));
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
