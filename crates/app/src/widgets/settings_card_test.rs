use super::*;

/// The texts a card paints with `status`, each with where it is.
fn painted(mut status: Option<Status>) -> Vec<(String, egui::Pos2)> {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
    let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        show(ui, "Some Server", "Java", status.take(), |ui| {
            ui.label("the rest");
        });
    });
    let text = |shape: egui::epaint::ClippedShape| match shape.shape {
        egui::Shape::Text(text) => Some((text.galley.text().to_string(), text.pos)),
        _ => None,
    };
    output.shapes.into_iter().filter_map(text).collect()
}

fn place_of(painted: &[(String, egui::Pos2)], wanted: &str) -> egui::Pos2 {
    painted.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{wanted} in {painted:?}")).1
}

#[test]
fn the_state_is_at_the_right_of_the_name_and_the_rest_below() {
    let painted = painted(Some(Status::Ready("Installed: 1.2".to_string())));
    let (name, state) = (place_of(&painted, "Some Server"), place_of(&painted, "Installed: 1.2"));
    assert!(state.x > 450.0, "{state:?}");
    assert!((state.y - name.y).abs() < 6.0, "in one row: {name:?} {state:?}");
    assert!(place_of(&painted, "the rest").y > name.y + 10.0);
    place_of(&painted, &icons::CHECK.to_string());
}

#[test]
fn only_what_is_there_has_the_mark() {
    for status in [None, Some(Status::Missing("Not installed".to_string())), Some(Status::Busy("Installing…".to_string()))] {
        assert!(!painted(status).iter().any(|(text, _)| *text == icons::CHECK.to_string()));
    }
}
