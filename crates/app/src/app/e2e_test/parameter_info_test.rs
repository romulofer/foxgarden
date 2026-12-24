//! The popup with what the call at the caret takes, without a language server.

use super::common_test::E2e;

const ORDER: &str = "class Order {\n    void add(Line line, int count) { }\n    void add(long id) { }\n}\n";
const SHOP: &str = "class Shop {\n    void run(Order order) {\n\n    }\n    int total(int rate, int days) { return 0; }\n}\n";

/// Where the empty line in `run` starts.
fn body() -> usize {
    SHOP.find("\n\n").unwrap() + 1
}

fn launch() -> E2e {
    let mut app = E2e::launch(&[("Order.java", ORDER), ("Shop.java", SHOP)]);
    app.click_tree("Shop.java");
    app
}

#[test]
fn a_typed_parenthesis_shows_what_the_method_takes() {
    let mut app = launch();
    app.type_into_active_tab(body(), "order.add(");
    assert!(app.shows("add(Line line, int count)"));
    assert!(app.shows("add(long id)"));

    // The inner call's, then the outer one's again.
    app.type_text("null, total(");
    assert!(app.shows("total(int rate, int days)"));
    assert!(!app.shows("add(long id)"));
    app.type_text("1, 2)");
    assert!(app.shows("add(Line line, int count)"));

    app.type_text(")");
    assert!(!app.shows("add(Line line, int count)"), "the call is over");
    assert!(app.active_tab_text().contains("order.add(null, total(1, 2))"), "{}", app.active_tab_text());
}

#[test]
fn escape_closes_it_and_the_shortcut_brings_it_back() {
    let mut app = launch();
    app.type_into_active_tab(body(), "total(1");
    assert!(app.shows("total(int rate, int days)"));
    app.press(egui::Modifiers::NONE, egui::Key::Escape);
    assert!(!app.shows("total(int rate, int days)"));
    app.type_text("2");
    assert!(!app.shows("total(int rate, int days)"));
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Space);
    assert!(app.shows("total(int rate, int days)"));
    assert!(app.active_tab_text().contains("total(12)"), "{}", app.active_tab_text());
}

#[test]
fn an_accepted_method_shows_its_parameters() {
    let mut app = launch();
    app.type_into_active_tab(body(), "this.tot");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("this.total()"), "{}", app.active_tab_text());
    assert!(app.shows("total(int rate, int days)"));
}

#[test]
fn it_is_gone_with_its_tab_and_after_a_click_elsewhere() {
    let mut app = launch();
    app.type_into_active_tab(body(), "total(1");
    assert!(app.shows("total(int rate, int days)"));
    app.click_tree("Order.java");
    assert!(!app.shows("total(int rate, int days)"));
}
