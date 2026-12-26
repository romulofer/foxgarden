
use super::*;

#[test]
fn a_repeated_message_is_only_shown_once() {
    let mut toasts = Toasts::default();
    for _ in 0..5 {
        toasts.push("language server exited".to_string());
    }
    assert_eq!(toasts.messages.len(), 1);
}

#[test]
fn distinct_messages_stack_in_arrival_order() {
    let mut toasts = Toasts::default();
    toasts.push("first".to_string());
    toasts.push("second".to_string());
    let shown: Vec<&str> = toasts.messages.iter().map(|(_, message)| message.as_str()).collect();
    assert_eq!(shown, ["first", "second"]);
}

#[test]
fn what_is_under_way_is_told_until_the_next_word_on_it() {
    let mut toasts = Toasts::default();
    toasts.push("a failure".to_string());
    toasts.push_progress("downloading".to_string());
    toasts.push_progress("recording".to_string());
    assert_eq!(toasts.messages, [(Kind::Failure, "a failure".to_string()), (Kind::Progress, "recording".to_string())]);
    toasts.end_progress();
    assert_eq!(toasts.messages, [(Kind::Failure, "a failure".to_string())]);
}

/// A long message wraps inside the toast instead of growing it leftward past
/// the window edge (the area is anchored bottom-right). Found live with the
/// missing-server message in an 800 px window.
#[test]
fn a_long_message_wraps_and_stays_on_screen() {
    let mut toasts = Toasts::default();
    toasts.push("Jedi Language Server not found: install `jedi-language-server` (on PATH or in the project's environment), or set its path in Settings > Language Servers…".to_string());
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    for _ in 0..3 {
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| toasts.show(ui));
    }

    let rect = ctx.memory(|m| m.area_rect(egui::Id::new("toasts"))).expect("the toast area was shown");
    assert!(rect.width() <= 460.0, "toast is {} px wide", rect.width());
    assert!(rect.min.x >= 0.0, "toast starts off screen at x = {}", rect.min.x);
}
