use egui::{Key, Modifiers};

use super::*;

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

#[test]
fn a_window_hands_on_the_apps_keys_and_keeps_the_editors() {
    let ctx = egui::Context::default();
    let mut windows = EditorWindows::default();
    let events = vec![
        press(Key::S, CTRL),
        press(Key::F, CTRL),
        press(Key::D, CTRL),
        press(Key::Enter, Modifiers::NONE),
        Event::Text("a".to_string()),
    ];
    let input = egui::RawInput { events, ..Default::default() };

    let _ = ctx.run_ui(input, |ui| {
        windows.take_input(ui.ctx());
        let left: Vec<Event> = ui.input(|input| input.events.clone());
        assert_eq!(left.len(), 4, "only Ctrl+S is gone: {left:?}");
        assert!(!left.contains(&press(Key::S, CTRL)));
    });
    assert_eq!(windows.take_activity(), (1.0, true));

    // The next frame of the main window answers it, whatever had the focus there.
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.memory_mut(|memory| memory.request_focus(egui::Id::new("terminal")));
        assert!(windows.take_keys(ui.ctx()));
        assert!(ui.input(|input| input.events.contains(&press(Key::S, CTRL))));
        assert_eq!(ui.memory(|memory| memory.focused()), None);
        assert!(!windows.take_keys(ui.ctx()), "once");
    });
}

#[test]
fn the_tab_used_is_that_of_the_window_with_the_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());
    for name in ["a.txt", "b.txt"] {
        state.open_tab(test_support::write_file(dir.path(), name, "x")).unwrap();
    }
    state.move_to_window(1);
    let own = id_of(&state.open_tabs[1].path);
    let ctx = egui::Context::default();
    let mut windows = EditorWindows::default();
    let mut frame = |state: &mut EditorState, focused: ViewportId| {
        let mut input = egui::RawInput::default();
        for id in [ViewportId::ROOT, own] {
            input.viewports.entry(id).or_default().focused = Some(id == focused);
        }
        let mut is_back = false;
        let output = ctx.run_ui(input, |ui| {
            is_back = windows.follow_focus(ui.ctx(), state);
            windows.follow_state(ui.ctx(), state);
        });
        let asks = |id: ViewportId| {
            output.viewport_output.get(&id).is_some_and(|out| out.commands.contains(&egui::ViewportCommand::Focus))
        };
        (is_back, asks(ViewportId::ROOT))
    };

    assert_eq!(frame(&mut state, own), (false, false));
    assert_eq!(state.active_tab, Some(1));
    assert_eq!(frame(&mut state, ViewportId::ROOT), (true, false));
    assert_eq!(state.active_tab, Some(0));
    assert_eq!(frame(&mut state, own), (false, false));
    assert_eq!(state.active_tab, Some(1));

    // Something opened a file of the main window: it gets the keyboard.
    state.focus_tab(0);
    assert_eq!(frame(&mut state, own), (false, true));
    assert_eq!(state.active_tab, Some(0), "not taken back while it is on its way");
}
