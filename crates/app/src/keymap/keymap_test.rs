use egui::Modifiers;

use super::*;
use crate::panels::command_palette::Command;

fn press(chord: &str) -> Event {
    let chord: Chord = chord.parse().expect("a chord");
    let modifiers = Modifiers { command: chord.command, alt: chord.alt, shift: chord.shift, ..Modifiers::NONE };
    Event::Key { key: chord.key, physical_key: None, pressed: true, repeat: false, modifiers }
}

fn chords(written: &[&str]) -> Vec<Chord> {
    written.iter().map(|chord| chord.parse().expect("a chord")).collect()
}

#[test]
fn every_command_has_an_id_of_its_own_and_keys_that_can_be_read() {
    let mut ids = Vec::new();
    for action in Action::all() {
        let (id, keys) = action.id_and_keys();
        assert!(!ids.contains(&id), "{id} is there twice");
        assert!(!id.contains(['=', ' ', '\n']), "{id} could not be read back");
        ids.push(id);
        assert_eq!(action.default_chords().len(), keys.len(), "{id}: a chord that cannot be read");
        for (chord, written) in action.default_chords().iter().zip(keys) {
            assert_eq!(chord.to_string(), *written, "{id}");
            assert_eq!(chord.refusal(), None, "{id} has keys the user could not choose");
        }
    }
}

#[test]
fn no_two_commands_start_with_the_same_keys() {
    let keymap = Keymap::default();
    for action in Action::all() {
        for chord in keymap.chords(action) {
            assert_eq!(keymap.conflicts(action, *chord).next(), None, "{action:?} {chord}");
        }
    }
}

#[test]
fn ctrl_o_opens_a_folder() {
    let keymap = Keymap::default();
    assert!(keymap.is_press(&press("Ctrl+O"), Command::OpenFolder.into()));
    assert!(!Command::OpenFolder.has_own_key_handler(), "the app answers it as a pick in the palette");
}

#[test]
fn a_chosen_key_takes_the_place_of_the_one_before() {
    let mut keymap = Keymap::default();
    let save = Action::from(Command::Save);
    assert!(keymap.is_press(&press("Ctrl+S"), save));

    keymap.set_chords(save, chords(&["Ctrl+Alt+S", "F6"]));

    assert!(!keymap.is_press(&press("Ctrl+S"), save));
    assert!(keymap.is_press(&press("Ctrl+Alt+S"), save));
    assert!(keymap.is_press(&press("F6"), save));
    assert!(keymap.is_changed(save));

    keymap.set_chords(save, Vec::new());
    assert!(!keymap.is_press(&press("F6"), save), "a command may have no keys");
}

#[test]
fn only_what_was_changed_is_stored_and_read_back() {
    let mut keymap = Keymap::default();
    assert_eq!(keymap.stored(), "");
    keymap.set_chords(Command::Save.into(), chords(&["Ctrl+Alt+S", "Ctrl+\\"]));
    keymap.set_chords(Action::JoinLines, Vec::new());

    let stored = keymap.stored();

    assert_eq!(stored, "file.save=Ctrl+Alt+S Ctrl+\\\nedit.join_lines=\n");
    let read = Keymap::from_stored(&stored);
    assert_eq!(read.bindings, keymap.bindings);
}

#[test]
fn what_cannot_be_read_leaves_the_keys_a_command_starts_with() {
    let keymap = Keymap::from_stored("file.save=Ctrl+Nonsense\nno.such_command=F6\ngarbage\nedit.rename=F6\n");

    assert_eq!(keymap.chords(Command::Save.into()), chords(&["Ctrl+S"]));
    assert_eq!(keymap.chords(Action::Rename), chords(&["F6"]));
}

#[test]
fn commands_with_the_same_keys_are_told() {
    let mut keymap = Keymap::default();
    keymap.set_chords(Action::JoinLines, chords(&["Ctrl+S"]));

    let conflicts: Vec<_> = keymap.conflicts(Action::JoinLines, "Ctrl+S".parse().unwrap()).collect();

    assert_eq!(conflicts, [Command::Save.into()]);
    // A step of the debugger goes first while there is one, so F11 may be both.
    assert_eq!(keymap.conflicts(Action::StepInto, "F11".parse().unwrap()).next(), None);
}

#[test]
fn a_symbol_counts_with_the_shift_some_keyboards_need_for_it() {
    let mut keymap = Keymap::default();
    assert!(keymap.is_press(&press("Ctrl+Shift+/"), Action::ToggleLineComment));
    assert!(!keymap.is_press(&press("Ctrl+Shift+Z"), Action::Undo), "a letter does not");

    keymap.set_chords(Action::JoinLines, chords(&["Ctrl+Shift+/"]));
    assert!(!keymap.is_press(&press("Ctrl+Shift+/"), Action::ToggleLineComment), "it is another command's own");
}

#[test]
fn keys_that_type_or_belong_to_the_system_are_refused() {
    let refusal = |chord: &str| chord.parse::<Chord>().unwrap().refusal();
    assert_eq!(refusal("K"), Some(Refusal::NeedsCtrlOrAlt));
    assert_eq!(refusal("Shift+K"), Some(Refusal::NeedsCtrlOrAlt));
    assert_eq!(refusal("Shift+Home"), Some(Refusal::NeedsCtrlOrAlt));
    assert_eq!(refusal("Shift+Tab"), Some(Refusal::Taken));
    assert_eq!(refusal("Ctrl+Tab"), None);
    assert_eq!(refusal("Ctrl+="), Some(Refusal::Taken));
    assert_eq!(refusal("F7"), None);
    assert_eq!(refusal("Ctrl+K"), None);
    assert_eq!(refusal("Alt+Enter"), None);
}

#[test]
fn a_command_without_keys_can_still_be_asked_for() {
    let mut keymap = Keymap::default();
    keymap.set_chords(Command::NextDiagnostic.into(), Vec::new());
    keymap.asked = Some(Command::NextDiagnostic.into());
    let event = press("F35");

    assert!(keymap.is_press(&event, Command::NextDiagnostic.into()));
    assert!(!keymap.is_press(&event, Action::PreviousDiagnostic));
}

#[test]
fn a_letter_typed_with_alt_is_dropped_only_with_a_command() {
    change(|keymap| keymap.set_chords(Action::JoinLines, chords(&["Alt+K"])));
    let typed_after = |chord: &str, letter: &str| {
        let ctx = egui::Context::default();
        let events = vec![press(chord), Event::Text(letter.to_string()), Event::Text("z".to_string())];
        let mut typed = String::new();
        let _ = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            drop_typed_letters(ui.ctx());
            typed = ui.input(|input| {
                input.events.iter().filter_map(|event| if let Event::Text(text) = event { Some(text.as_str()) } else { None }).collect()
            });
        });
        typed
    };

    assert_eq!(typed_after("Alt+K", "k"), "z");
    assert_eq!(typed_after("Alt+Q", "q"), "qz");
    change(|keymap| *keymap = Keymap::default());
}
