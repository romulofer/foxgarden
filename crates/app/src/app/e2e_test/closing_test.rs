//! Closing the window, and hiding the bottom panel and bringing it back.

use egui::{Key, Modifiers};
use fg_i18n::t;

use super::common_test::{E2e, MAIN_JAVA};
use crate::panels::bottom_dock::BottomTab;

#[test]
fn a_window_nothing_runs_in_closes_at_once() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    assert!(app.close_window());
    assert!(!app.shows(t().closing.title));
}

/// A program that runs until it is stopped.
#[cfg(unix)]
fn running() -> E2e {
    let mut app = E2e::launch(&[("serve", "#!/bin/sh\nsleep 60\n")]);
    app.click_tree("serve");
    app.click(&fg_i18n::msg::run_main_class("serve"));
    assert!(app.app().build_state.is_run_running());
    app
}

#[cfg(unix)]
#[test]
fn a_window_with_a_running_program_asks_before_it_closes() {
    let mut app = running();
    assert!(!app.close_window());
    assert!(app.shows(t().closing.title));

    app.click(t().common.cancel);
    assert!(!app.shows(t().closing.title));
    assert!(app.app().build_state.is_run_running(), "it runs on");

    assert!(!app.close_window(), "and is asked about again");
    app.press(Modifiers::NONE, Key::Escape);
    assert!(!app.shows(t().closing.title));

    app.close_window();
    app.click(t().closing.stop_and_close);
    assert!(app.close_window());
    app.exit();
}

#[test]
fn the_bottom_panel_comes_back_on_the_tab_it_was_closed_on() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::M);
    assert!(app.app().bottom_dock.shows(BottomTab::Problems));

    app.click(t().menu.bottom_panel);
    assert!(!app.app().bottom_dock.is_open());
    app.click(t().menu.bottom_panel);
    assert!(app.app().bottom_dock.shows(BottomTab::Problems), "the button in the status bar");

    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::J);
    assert!(!app.app().bottom_dock.is_open());
    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::J);
    assert!(app.app().bottom_dock.shows(BottomTab::Problems));
}

#[cfg(unix)]
#[test]
fn a_click_on_what_runs_shows_its_output() {
    let mut app = running();
    app.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::J);
    assert!(!app.app().bottom_dock.is_open());
    app.click(t().common.running_run);
    assert!(app.app().bottom_dock.shows(BottomTab::Build));
    app.exit();
}
