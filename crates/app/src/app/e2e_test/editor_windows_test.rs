//! A tab in a window of its own. Without a real windowing system egui draws
//! such a window inside the main one, which this goes by.

use fg_i18n::t;

use super::common_test::E2e;

fn two_files() -> E2e {
    let mut app = E2e::launch(&[("A.txt", "first"), ("B.txt", "second")]);
    app.click_tree("A.txt");
    app.click_tree("B.txt");
    app
}

fn in_window(app: &E2e) -> Vec<String> {
    let state = &app.app().state;
    let name = |tab: &usize| state.open_tabs[*tab].path.file_name().unwrap().to_string_lossy().into_owned();
    state.windows().iter().map(name).collect()
}

#[test]
fn a_tab_moves_to_a_window_and_is_edited_and_saved_there() {
    let mut app = two_files();

    app.click_tab_secondary("B.txt");
    app.click(t().tabs.move_to_window);
    assert_eq!(in_window(&app), ["B.txt"]);
    assert_eq!(app.active_tab_name().as_deref(), Some("B.txt"));

    app.type_into_active_tab(0, "the ");
    assert_eq!(app.active_tab_text(), "the second");
    app.press(egui::Modifiers::COMMAND, egui::Key::S);
    assert_eq!(app.on_disk("B.txt"), "the second\n");
    assert_eq!(app.on_disk("A.txt"), "first");

    app.click(t().tabs.move_to_main_window);
    assert!(in_window(&app).is_empty());
    assert_eq!(app.active_tab_name().as_deref(), Some("B.txt"));
    // The line break that saving added, then the word.
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), "second", "what was typed there can still be undone");
}

#[test]
fn a_file_with_a_window_is_opened_there_and_closing_it_closes_the_window() {
    let mut app = two_files();
    app.menu(t().menu.view, t().tabs.move_to_window);
    assert_eq!(in_window(&app), ["B.txt"]);

    // By name: the window lies over the tree here.
    let open = |app: &mut E2e, name: &str| {
        app.press(egui::Modifiers::COMMAND, egui::Key::P);
        app.type_text(name);
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
    };
    open(&mut app, "A.txt");
    assert_eq!(app.active_tab_name().as_deref(), Some("A.txt"));
    open(&mut app, "B.txt");
    assert_eq!(app.active_tab_name().as_deref(), Some("B.txt"));
    assert_eq!(in_window(&app), ["B.txt"], "not in the main one as well");

    app.press(egui::Modifiers::COMMAND, egui::Key::F4);
    assert_eq!(app.open_tab_names(), ["A.txt"]);
    assert!(in_window(&app).is_empty());
    assert_eq!(app.active_tab_name().as_deref(), Some("A.txt"));
}

#[test]
fn the_minimap_of_a_window_is_not_painted_over_by_the_main_ones() {
    let mut app = two_files();
    app.menu(t().menu.view, t().menu.minimap);
    app.menu(t().menu.view, t().tabs.move_to_window);

    let names = [0, 2].map(|place| app.file_on_minimap(place).unwrap().file_name().unwrap().to_owned());
    assert_eq!(names, ["A.txt", "B.txt"]);
}
