//! The docked panels the View menu toggles: the terminal at the bottom and
//! Source Control on the right. Both are covered only as far as "opening it
//! shows the panel, closing it takes it away" — what they *do* afterwards
//! runs a real shell or a real `git` subprocess on a background thread, so
//! asserting on their contents from here would be timing-dependent; that
//! logic has its own unit tests in `pty_session`/`panels::git_stage`.

use super::common_test::{E2e, MAIN_JAVA};
use crate::panels::bottom_dock::BottomTab;
use crate::style::fonts::EditorFont;
use fg_i18n::t;

#[test]
fn the_terminal_panel_opens_and_closes_with_its_shortcut() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    assert!(!app.app().bottom_dock.is_open(), "the terminal starts closed");

    app.press(egui::Modifiers::COMMAND, egui::Key::Backtick);
    assert!(
        app.app().bottom_dock.shows(BottomTab::Terminal),
        "Ctrl+` opens the terminal panel"
    );
    assert!(
        !app.app().state.terminal_tabs.is_empty(),
        "opening the panel starts a session rather than showing an empty panel"
    );

    app.press(egui::Modifiers::COMMAND, egui::Key::Backtick);
    assert!(!app.app().bottom_dock.is_open(), "and Ctrl+` again closes it");
}

#[test]
fn the_terminal_panel_can_also_be_toggled_from_the_view_menu() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);

    app.menu(t().menu.view, t().menu.terminal_panel);
    assert!(app.app().bottom_dock.shows(BottomTab::Terminal));

    app.menu(t().menu.view, t().menu.terminal_panel);
    assert!(!app.app().bottom_dock.is_open());
}

/// The dock's whole point (the "Tab-controlled bottom panels" request):
/// asking for a second bottom panel *replaces* what's showing rather than
/// stacking a second one under it, and the strip stays open on the newly
/// picked tab.
#[test]
fn a_second_bottom_panel_switches_tabs_instead_of_stacking() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);

    app.menu(t().menu.view, t().menu.terminal_panel);
    assert!(app.app().bottom_dock.shows(BottomTab::Terminal));

    app.menu(t().menu.view, t().menu.build_output);
    assert!(app.app().bottom_dock.shows(BottomTab::Build));
    assert!(
        !app.app().bottom_dock.shows(BottomTab::Terminal),
        "the terminal must give up the dock rather than stay open underneath"
    );
    assert!(app.shows(t().dock.terminal), "its tab stays reachable in the strip");
}

#[test]
fn the_source_control_panel_opens_from_the_view_menu() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    assert!(!app.shows(t().menu.source_control));

    app.menu(t().menu.view, t().menu.source_control);
    assert!(
        app.shows(t().menu.source_control),
        "the panel shows its heading once open"
    );

    app.click(t().menu.view);
    app.click_checkbox(t().menu.source_control);
    assert!(!app.shows(t().menu.source_control));
}

/// The status bar is chrome, not a toggleable panel: it's simply always
/// there, saying either what the app is doing on its own or that it isn't
/// doing anything. What it says while a job *is* running isn't driven from
/// here — every one of those jobs finishes whenever its own thread finishes
/// (this module's own header) — so `panels::status_bar`'s unit tests cover
/// the wording and this covers that the bar reaches the screen at all.
#[test]
fn the_status_bar_reports_an_idle_app_and_goes_away_in_zen_mode() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    assert!(
        app.shows(t().status_bar.ready),
        "an app with nothing running says so along the bottom"
    );

    app.menu(t().menu.view, t().menu.zen_mode);
    assert!(
        !app.shows(t().status_bar.ready),
        "zen mode hides the status bar along with the rest of the chrome"
    );
}

/// The status bar reports the file being edited, not just background work:
/// caret position, language, indentation. All of it was previously
/// invisible anywhere in the UI.
#[test]
fn the_status_bar_reports_the_active_file_s_position_and_language() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    assert!(
        !app.shows_containing("Ln 1"),
        "with no file open there is nothing to report"
    );

    app.click_tree("Main.java");

    assert!(
        app.shows_containing("Ln 1, Col 1"),
        "a freshly opened file starts at the top"
    );
    assert!(app.shows_containing("Java"), "and says what language it is");
    assert!(app.shows_containing("Espaços: 4"), "and what a Tab inserts");
}

/// A file in a Kotlin Multiplatform module says which source set it is in,
/// next to its language; the same file in an ordinary module does not.
#[test]
fn the_status_bar_names_the_source_set_of_a_multiplatform_file() {
    let mut app = E2e::launch(&[
        ("build.gradle.kts", "plugins { kotlin(\"multiplatform\") }\n"),
        ("src/commonMain/kotlin/Greeter.kt", "class Greeter\n"),
    ]);
    app.click_containing("src/commonMain");
    app.click(&E2e::folder_row("kotlin"));
    app.click_tree("Greeter.kt");

    assert!(app.shows("commonMain"), "the source set is shown beside the language");
}

#[test]
fn an_ordinary_module_shows_no_source_set() {
    let mut app = E2e::launch(&[
        ("build.gradle.kts", "plugins { kotlin(\"jvm\") }\n"),
        ("src/commonMain/kotlin/Greeter.kt", "class Greeter\n"),
    ]);
    app.click_containing("src/commonMain");
    app.click(&E2e::folder_row("kotlin"));
    app.click_tree("Greeter.kt");

    assert!(app.shows_containing("Kotlin"), "the file is open");
    assert!(!app.shows("commonMain"));
}

#[test]
fn the_problems_tab_lists_an_open_files_errors_and_a_click_goes_there() {
    let mut app = E2e::launch(&[("Broken.java", "class Broken {\n    int x = ;\n}\n"), ("Main.java", MAIN_JAVA)]);
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::M);
    assert!(app.app().bottom_dock.shows(BottomTab::Problems));
    assert!(app.shows(t().dock.problems_none), "nothing is open yet");

    app.click_tree("Broken.java");
    app.click_tree("Main.java");
    assert_eq!(app.active_tab_name().as_deref(), Some("Main.java"));
    assert!(!app.shows(t().dock.problems_none));
    let message = app.app().state.open_tabs[0].diagnostics[0].message.clone();
    app.click(message.lines().next().unwrap());
    assert_eq!(app.active_tab_name().as_deref(), Some("Broken.java"));
    let error = app.app().state.open_tabs[0].diagnostics[0].range.start;
    assert_eq!(app.active_selection(), error..error, "the caret is at the error");

    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::M);
    assert!(!app.app().bottom_dock.is_open());
}

#[test]
fn the_status_bars_error_counts_open_the_problems_tab() {
    let mut app = E2e::launch(&[("Broken.java", "class Broken {\n")]);
    app.click_tree("Broken.java");
    app.click_containing(&format!("{} 1  {} 0", crate::style::icons::ERROR, crate::style::icons::WARNING));
    assert!(app.app().bottom_dock.shows(BottomTab::Problems));
}

#[test]
fn the_minimap_is_painted_and_a_press_on_it_scrolls_there() {
    let source: String = (0..2_000).map(|line| format!("// line {line}\n")).collect();
    let mut app = E2e::launch(&[("Long.java", &source)]);
    app.click_tree("Long.java");
    let first_shown = |app: &E2e| app.lines_on_minimap().map(|lines| lines.start);
    assert_eq!(first_shown(&app), None, "off until asked for");

    app.menu(t().menu.view, t().menu.minimap);
    assert_eq!(first_shown(&app), Some(0));
    let screen = app.screen();
    app.click_at(egui::pos2(screen.right() - 20.0, screen.center().y), egui::Modifiers::NONE);
    app.settle();

    assert!(first_shown(&app).is_some_and(|first| first > 50), "{:?}", first_shown(&app));

    // A drag moves on from there, past the window's edge as well.
    app.drag(
        egui::pos2(screen.right() - 20.0, screen.center().y),
        egui::pos2(screen.right() - 20.0, screen.bottom() + screen.height()),
    );
    app.settle();
    assert!(app.lines_on_minimap().is_some_and(|lines| lines.end >= 1_990), "{:?}", app.lines_on_minimap());
}

/// The bottom dock's place on the screen.
fn dock_rect(app: &E2e) -> egui::Rect {
    app.dock_rect().expect("the dock is open")
}

/// Whatever the tab holds: the build output is empty here, which once let go of
/// the height as soon as the mouse was.
#[test]
fn the_bottom_dock_stays_as_high_as_it_is_dragged() {
    for tab in [t().menu.build_output, t().menu.terminal_panel] {
        let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
        app.menu(t().menu.view, tab);
        for target in [300.0, 550.0] {
            let edge = dock_rect(&app).center_top();
            app.drag(edge, egui::pos2(edge.x, target));
            assert!((dock_rect(&app).top() - target).abs() < 2.0, "{tab}: {:?}", dock_rect(&app));
        }
        let height = dock_rect(&app).height();
        app.menu(t().menu.view, t().menu.terminal_panel);
        app.menu(t().menu.view, t().menu.build_output);
        assert_eq!(dock_rect(&app).height(), height, "all tabs share it");
    }
}

#[test]
fn the_bottom_dock_leaves_room_for_the_editor_and_keeps_some_for_itself() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.menu(t().menu.view, t().menu.build_output);

    let edge = dock_rect(&app).center_top();
    app.drag(edge, egui::pos2(edge.x, 0.0));
    let top = dock_rect(&app).top();
    assert!((100.0..200.0).contains(&top), "{top}");

    app.drag(egui::pos2(edge.x, top), egui::pos2(edge.x, app.screen().bottom()));
    assert!(dock_rect(&app).height() >= 99.0, "{:?}", dock_rect(&app));
}

#[test]
fn ctrl_mouse_wheel_over_the_bottom_dock_changes_its_own_font_size() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.menu(t().menu.view, t().menu.build_output);
    let (editor, dock) = (app.app().font_size, app.app().bottom_dock.font_size);

    app.point_at(dock_rect(&app).center());
    app.wheel(egui::Modifiers::COMMAND, 2.0);
    assert_eq!((app.app().font_size, app.app().bottom_dock.font_size), (editor, dock + 2.0));

    app.point_at(dock_rect(&app).center_top() - egui::vec2(0.0, 100.0));
    app.wheel(egui::Modifiers::COMMAND, -1.0);
    assert_eq!((app.app().font_size, app.app().bottom_dock.font_size), (editor - 1.0, dock + 2.0));
}

#[test]
fn the_font_dialog_changes_the_bottom_docks_font_alone() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.menu(t().menu.settings, t().menu.font);
    assert!(app.shows(t().dialogs.font_of_editor) && app.shows(t().dialogs.font_of_bottom_panel));

    app.click_nth(EditorFont::Default.label(), 1);

    assert_eq!((app.app().editor_font, app.app().bottom_dock.font), (EditorFont::JetBrainsMono, EditorFont::Default));
}
