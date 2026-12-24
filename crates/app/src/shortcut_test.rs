use super::*;

/// A frame in which Ctrl+`key` was pressed, and let go of when `released`.
fn holds_command(key: Key, released: bool) -> bool {
    let event = |pressed| Event::Key { key: Key::S, physical_key: None, pressed, repeat: false, modifiers: Modifiers::COMMAND };
    let input = egui::RawInput {
        events: if released { vec![event(true), event(false)] } else { vec![event(true)] },
        modifiers: if released { Modifiers::NONE } else { Modifiers::COMMAND },
        ..Default::default()
    };
    let mut found = false;
    let _ = egui::Context::default().run_ui(input, |ui| {
        found = ui.input(|i| pressed(i, key, |held| held.command && !held.shift));
    });
    found
}

#[test]
fn a_shortcut_let_go_of_within_the_frame_still_counts() {
    assert!(holds_command(Key::S, false));
    assert!(holds_command(Key::S, true));
    assert!(!holds_command(Key::E, true), "another key");
}
