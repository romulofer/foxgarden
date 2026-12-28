
use super::*;

fn escape_event() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Runs one frame with `events` queued and `show_modal` called exactly
/// as every real call site does, returning what it returned. `warm_up`
/// runs one prior, event-less frame first — egui's `Modal` only knows
/// it's the topmost modal (`ModalResponse::is_top_modal`, which
/// `escape_pressed` requires) from the *previous* frame's layer
/// bookkeeping, promoted at that frame's end; on a modal's first-ever
/// frame there is no previous frame yet, so it reads as not-topmost and
/// Escape wouldn't register. That's a non-issue for a real dialog
/// (it's already rendered at least once by the time a user reacts to
/// it), but a single-frame test needs the same warm-up to match.
fn run_modal(guard: Option<()>, warm_up: bool, events: Vec<egui::Event>) -> Option<((), bool)> {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let show = |ui: &mut egui::Ui| {
        show_modal(ui, "test_modal", "Title", guard, |ui, ()| {
            ui.label("hello");
        })
    };

    if warm_up {
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            show(ui);
        });
    }

    let raw_input = egui::RawInput {
        events,
        ..Default::default()
    };
    let mut outcome = None;
    let _ = ctx.run_ui(raw_input, |ui| {
        outcome = show(ui);
    });
    outcome
}

#[test]
fn escape_closes_an_already_open_modal() {
    let (_, escape_pressed) = run_modal(Some(()), true, vec![escape_event()]).expect("modal was open");
    assert!(escape_pressed);
}

#[test]
fn no_escape_event_leaves_the_modal_open() {
    let (_, escape_pressed) = run_modal(Some(()), true, vec![]).expect("modal was open");
    assert!(!escape_pressed);
}

#[test]
fn a_closed_modal_guard_short_circuits_to_none_even_with_escape_queued() {
    assert_eq!(run_modal(None, false, vec![escape_event()]), None);
}

/// A tap presses and releases in one frame, which raises the modal and the menu
/// it opens at once.
#[test]
fn a_menu_opened_in_a_modal_shown_again_is_above_it() {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let frame = |open: bool, events: Vec<egui::Event>| {
        let (mut button, mut item) = (egui::Rect::NOTHING, None);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            show_modal(ui, "test_modal", "Title", open.then_some(()), |ui, ()| {
                ui.set_min_size(egui::vec2(300.0, 200.0));
                let menu = ui.menu_button("menu", |ui| ui.button("item").interact_rect);
                button = menu.response.rect;
                item = menu.inner;
            });
        });
        (button, item)
    };
    let tap = |pos: egui::Pos2| {
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), press(true), press(false)]
    };

    for time in ["first", "second"] {
        frame(true, vec![]);
        let (button, _) = frame(true, vec![]);
        frame(true, vec![egui::Event::PointerMoved(button.center())]);
        frame(true, tap(button.center()));
        frame(true, vec![]);
        let (_, item) = frame(true, vec![]);
        let at = item.expect("the menu is open").center();
        let layer = ctx.layer_id_at(at).expect("something is there");
        assert_ne!(layer.id, egui::Id::new("test_modal"), "the {time} time");
        frame(true, tap(button.center()));
        frame(false, vec![]);
        frame(false, vec![]);
    }
}

#[test]
fn a_dialog_with_a_separator_is_no_wider_than_a_form_needs() {
    let width = |is_wide: bool| {
        let ctx = egui::Context::default();
        ctx.set_fonts(egui::FontDefinitions::empty());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2000.0, 1000.0));
        let mut width = 0.0;
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let _ = ctx.run_ui(input, |ui| {
                let body = |ui: &mut egui::Ui, (): &()| ui.separator().rect.width();
                let shown = if is_wide {
                    show_wide_modal(ui, "test_modal", "Title", Some(()), body)
                } else {
                    show_modal(ui, "test_modal", "Title", Some(()), body)
                };
                width = shown.unwrap().0;
            });
        }
        width
    };
    assert_eq!(width(false), MAX_WIDTH);
    assert!(width(true) > 1500.0);
}

/// Runs the dialog and clicks the middle of its button at the top right.
/// Returns whether it was dismissed before and by the click.
fn click_close(title: &str, content: egui::Vec2, screen: egui::Vec2) -> (bool, bool) {
    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let frame = |events: Vec<egui::Event>| {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)), events, ..Default::default() };
        let mut is_dismissed = false;
        let _ = ctx.run_ui(input, |ui| {
            let shown = show_modal(ui, "test_modal", title, Some(()), |ui, ()| ui.allocate_space(content));
            is_dismissed = shown.unwrap().1;
        });
        is_dismissed
    };
    let before = (0..4).any(|_| frame(Vec::new()));
    let edges = ctx.memory(|memory| memory.area_rect(egui::Id::new("test_modal"))).unwrap();
    let at = edges.right_top() + (f32::from(MARGIN) + CLOSE_SIZE / 2.0) * egui::vec2(-1.0, 1.0);
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame(vec![egui::Event::PointerMoved(at)]);
    frame(vec![button(true)]);
    (before, frame(vec![button(false)]))
}

#[test]
fn the_button_at_the_top_right_dismisses_the_dialog() {
    let screen = egui::vec2(1000.0, 700.0);
    assert_eq!(click_close("Title", egui::vec2(300.0, 100.0), screen), (false, true));
    assert_eq!(click_close("Title", egui::vec2(10.0, 10.0), screen), (false, true), "narrower than its title");
    assert_eq!(click_close(&"A long question? ".repeat(20), egui::vec2(100.0, 10.0), screen), (false, true));
}

/// It does not scroll away with what is in the dialog.
#[test]
fn the_button_is_in_sight_where_the_content_is_larger_than_the_window() {
    assert_eq!(click_close("Title", egui::vec2(3000.0, 3000.0), egui::vec2(400.0, 300.0)), (false, true));
}
