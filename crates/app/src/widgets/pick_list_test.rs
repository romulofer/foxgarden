use super::*;

fn rows() -> Vec<Row> {
    let row = |number: usize| Row { label: format!("row {number}"), detail: String::new(), keys: "Ctrl+K".to_string() };
    (0..60).map(row).collect()
}

struct Shown {
    ctx: egui::Context,
    query: String,
    selected: usize,
}

impl Shown {
    fn press(&mut self, keys: &[egui::Key]) -> Option<Pick> {
        let press = |key: &egui::Key| egui::Event::Key { key: *key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let input = egui::RawInput { screen_rect: Some(screen), events: keys.iter().map(press).collect(), ..Default::default() };
        let mut pick = None;
        let _ = self.ctx.clone().run_ui(input, |ui| pick = show(ui, "list", "Pick", &mut self.query, &mut self.selected, &rows()));
        pick
    }
}

fn shown() -> Shown {
    let mut shown = Shown { ctx: egui::Context::default(), query: String::new(), selected: 0 };
    for _ in 0..3 {
        shown.press(&[]);
    }
    shown
}

#[test]
fn enter_picks_the_row_the_arrows_went_to() {
    let mut list = shown();
    assert_eq!(list.press(&[egui::Key::ArrowDown]), None);
    list.press(&[egui::Key::ArrowDown]);
    list.press(&[egui::Key::ArrowUp]);
    assert_eq!(list.press(&[egui::Key::Enter]), Some(Pick::Row(1)));
    assert_eq!(list.press(&[egui::Key::Escape]), Some(Pick::Closed));
}

#[test]
fn the_selected_row_is_scrolled_into_sight() {
    let mut list = shown();
    for _ in 0..40 {
        list.press(&[egui::Key::ArrowDown]);
    }
    for _ in 0..60 {
        list.press(&[]);
    }
    assert_eq!(list.selected, 40);
    let painted = list.ctx.clone().run_ui(egui::RawInput::default(), |ui| {
        show(ui, "list", "Pick", &mut list.query, &mut list.selected, &rows());
    });
    let is_in_sight = |label: &str| {
        painted.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains(label) && shape.clip_rect.contains(text.pos))
        })
    };
    assert!(is_in_sight("row 40") && !is_in_sight("row 1 "), "scrolled down to it");
}
