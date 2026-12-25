//! Events of keys and clicks.

pub fn key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

pub fn shift_key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    }
}

pub fn alt_key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            alt: true,
            ..egui::Modifiers::NONE
        },
    }
}

pub fn alt_shift_key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            alt: true,
            shift: true,
            ..egui::Modifiers::NONE
        },
    }
}

pub fn command_key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }
}

pub fn alt_click_events(pos: egui::Pos2) -> Vec<egui::Event> {
    let modifiers = egui::Modifiers {
        alt: true,
        ..egui::Modifiers::NONE
    };
    vec![
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        },
    ]
}

/// `count` press/release pairs at the same `pos`, all in one input batch —
/// enough to make egui's own click-counting (`PointerState::begin_pass`,
/// which compares `time` deltas between clicks to decide double/triple)
/// register the *last* release as a double/triple click: every event in one
/// `RawInput` shares that pass's single `time` value, so back-to-back pairs
/// at the same position always land inside the double-click window — no
/// need to drive separate frames with real elapsed time between them, same
/// one-event-batch shape `alt_click_events` already uses for a single click.
pub fn multi_click_events(pos: egui::Pos2, count: usize) -> Vec<egui::Event> {
    let mut events = Vec::with_capacity(count * 2);
    for _ in 0..count {
        events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
    events
}

pub fn command_shift_key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            command: true,
            shift: true,
            ..egui::Modifiers::NONE
        },
    }
}

pub fn command_shift_u_event() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::U,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            command: true,
            shift: true,
            ..egui::Modifiers::NONE
        },
    }
}

pub fn command_shift_l_event() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::L,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            command: true,
            shift: true,
            ..egui::Modifiers::NONE
        },
    }
}
