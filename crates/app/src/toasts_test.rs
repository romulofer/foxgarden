
use super::*;

fn told(toasts: &Toasts) -> Vec<(Kind, &str)> {
    toasts.messages.iter().map(|toast| (toast.kind, toast.message.as_str())).collect()
}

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
    let shown: Vec<&str> = toasts.messages.iter().map(|toast| toast.message.as_str()).collect();
    assert_eq!(shown, ["first", "second"]);
}

#[test]
fn what_is_under_way_is_told_until_the_next_word_on_it() {
    let mut toasts = Toasts::default();
    toasts.push("a failure".to_string());
    toasts.push_progress("downloading".to_string());
    toasts.push_progress("recording".to_string());
    assert_eq!(told(&toasts), [(Kind::Failure, "a failure"), (Kind::Progress, "recording")]);
    toasts.end_progress();
    assert_eq!(told(&toasts), [(Kind::Failure, "a failure")]);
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

#[test]
fn a_failure_stays_and_the_rest_goes_once_read() {
    let mut toasts = Toasts::default();
    toasts.push("it failed".to_string());
    toasts.push_done("installed".to_string());
    let ctx = egui::Context::default();
    let frame_at = |time: f64, toasts: &mut Toasts| {
        let _ = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| toasts.show(ui));
    };
    frame_at(100.0, &mut toasts);
    frame_at(100.0 + READING_TIME / 2.0, &mut toasts);
    assert_eq!(toasts.messages.len(), 2);
    frame_at(101.0 + READING_TIME, &mut toasts);
    assert_eq!(told(&toasts), [(Kind::Failure, "it failed")]);
}

/// Only what is in sight can be read, and the newest is.
#[test]
fn the_newest_are_in_sight() {
    let mut toasts = Toasts::default();
    for number in 0..MAX_VISIBLE + 2 {
        toasts.push(format!("failure {number}"));
    }
    let ctx = egui::Context::default();
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| toasts.show(ui));
    let in_sight: Vec<bool> = toasts.messages.iter().map(|toast| toast.shown_at.is_some()).collect();
    assert_eq!(in_sight, [false, false, true, true, true, true]);
}
