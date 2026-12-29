//! Which keys do what: every command that has an id, the keys it has from the
//! start (`actions.rs`) and those the user gave it instead (Settings >
//! Keyboard Shortcuts…, `panels::keyboard_shortcuts`).
//!
//! Whoever answers a key asks here, by the command: `pressed` where the event
//! may stay in the queue, `take` where nothing after it may see it. The map is
//! the UI thread's own, as `ui.input(|i| ..)` can reach nothing else without a
//! parameter through every layer of the editor, and so that one test's keys
//! are not another's.

mod actions;
mod chord;

use std::cell::RefCell;

use egui::{Event, InputState, Key};

pub use actions::{Action, NUMBERED_TABS};
pub use chord::{Chord, Refusal, is_modifier};

/// The command's name before the `=`, its keys after it, one command a line.
const STORAGE_KEY: &str = "keyboard_shortcuts";

/// Between two chords of one command. No key is written with a space.
const BETWEEN_CHORDS: &str = " ";

/// No keyboard sends it: `press_of` stands for a command by it.
const STAND_IN: Key = Key::F35;

pub struct Keymap {
    /// Every command with its keys, in `Action::all`'s order.
    bindings: Vec<(Action, Vec<Chord>)>,
    /// The command `STAND_IN` stands for.
    asked: Option<Action>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self { bindings: Action::all().map(|action| (action, action.default_chords())).collect(), asked: None }
    }
}

impl Keymap {
    /// The keys of `action`, none where it has none.
    pub fn chords(&self, action: Action) -> &[Chord] {
        self.bindings.iter().find(|(bound, _)| *bound == action).map_or(&[], |(_, chords)| chords)
    }

    pub fn set_chords(&mut self, action: Action, chords: Vec<Chord>) {
        if let Some((_, bound)) = self.bindings.iter_mut().find(|(bound, _)| *bound == action) {
            *bound = chords;
        }
    }

    /// Whether the user changed the keys of `action`.
    pub fn is_changed(&self, action: Action) -> bool {
        self.chords(action) != action.default_chords()
    }

    /// The other commands `chord` stands for at the same time as for `action`.
    /// Those that only count while a program is debugged go before the others,
    /// so the two sorts are not in each other's way.
    pub fn conflicts(&self, action: Action, chord: Chord) -> impl Iterator<Item = Action> {
        self.bindings.iter().filter_map(move |(other, chords)| {
            (*other != action && other.is_of_debugging() == action.is_of_debugging() && chords.contains(&chord))
                .then_some(*other)
        })
    }

    /// Whether `event` is the press of one of the keys of `action`.
    fn is_press(&self, event: &Event, action: Action) -> bool {
        let Event::Key { key, pressed: true, modifiers, .. } = event else { return false };
        if *key == STAND_IN {
            return self.asked == Some(action);
        }
        self.chords(action).iter().any(|chord| {
            chord.is(*key, *modifiers) || chord.is_nearly(*key, *modifiers) && !self.is_exactly_bound(*key, *modifiers)
        })
    }

    fn is_exactly_bound(&self, key: Key, modifiers: egui::Modifiers) -> bool {
        self.bindings.iter().flat_map(|(_, chords)| chords).any(|chord| chord.is(key, modifiers))
    }

    /// Only what differs from the keys the commands have from the start, so
    /// those can change in a later version.
    fn stored(&self) -> String {
        let changed = self.bindings.iter().filter(|(action, _)| self.is_changed(*action));
        changed
            .map(|(action, chords)| {
                let chords: Vec<String> = chords.iter().map(Chord::to_string).collect();
                format!("{}={}\n", action.id(), chords.join(BETWEEN_CHORDS))
            })
            .collect()
    }

    /// Reads what `stored` wrote. A line that says nothing this version knows
    /// is left out, and its command keeps the keys it has from the start.
    fn from_stored(stored: &str) -> Self {
        let mut keymap = Self::default();
        for (id, chords) in stored.lines().filter_map(|line| line.split_once('=')) {
            let Some(action) = Action::all().find(|action| action.id() == id) else { continue };
            let chords: Option<Vec<Chord>> = chords.split_whitespace().map(|chord| chord.parse().ok()).collect();
            if let Some(chords) = chords {
                keymap.set_chords(action, chords);
            }
        }
        keymap
    }
}

thread_local! {
    static KEYMAP: RefCell<Keymap> = RefCell::default();
}

pub fn with<R>(read: impl FnOnce(&Keymap) -> R) -> R {
    KEYMAP.with_borrow(read)
}

pub fn change<R>(change: impl FnOnce(&mut Keymap) -> R) -> R {
    KEYMAP.with_borrow_mut(change)
}

/// Takes the keys the user chose from `storage`.
pub fn restore(storage: Option<&dyn eframe::Storage>) {
    let stored = storage.and_then(|storage| storage.get_string(STORAGE_KEY)).unwrap_or_default();
    change(|keymap| *keymap = Keymap::from_stored(&stored));
}

pub fn persist(storage: &mut dyn eframe::Storage) {
    storage.set_string(STORAGE_KEY, with(Keymap::stored));
}

/// Whether a key of `action` was pressed this frame, by what was held at that
/// moment (see `shortcut::pressed`).
pub fn pressed(input: &InputState, action: Action) -> bool {
    input.events.iter().any(|event| is_press(event, action))
}

pub fn is_press(event: &Event, action: Action) -> bool {
    matches!(event, Event::Key { pressed: true, .. }) && with(|keymap| keymap.is_press(event, action))
}

/// Whether a key of `action` was pressed this frame; nothing else sees it then.
pub fn take(ui: &egui::Ui, action: Action) -> bool {
    ui.input_mut(|input| {
        let position = input.events.iter().position(|event| is_press(event, action));
        position.map(|position| input.events.remove(position)).is_some()
    })
}

/// The command a key press stands for. The text area leaves such a press alone.
pub fn action_of(event: &Event) -> Option<Action> {
    if !matches!(event, Event::Key { pressed: true, .. }) {
        return None;
    }
    with(|keymap| keymap.bindings.iter().map(|(action, _)| *action).find(|action| keymap.is_press(event, *action)))
}

/// A key press that is `action`'s whatever keys it has, for a menu or the
/// command palette to hand to the editor.
pub fn press_of(action: Action) -> Event {
    change(|keymap| keymap.asked = Some(action));
    Event::Key { key: STAND_IN, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

/// The first of the keys of `action` as a menu shows it, empty where it has none.
pub fn shown(action: impl Into<Action>) -> String {
    with(|keymap| keymap.chords(action.into()).first().map(Chord::to_string).unwrap_or_default())
}

/// The menu item called `label` that does what `action` does, with its keys at
/// the right where it has any.
pub fn menu_button(label: &str, action: impl Into<Action>) -> egui::Button<'_> {
    let button = egui::Button::new(label);
    let keys = shown(action);
    if keys.is_empty() { button } else { button.shortcut_text(keys) }
}

/// `text`, with the keys of `action` in parentheses behind it where it has any.
pub fn hint(text: &str, action: impl Into<Action>) -> String {
    let keys = shown(action);
    if keys.is_empty() { text.to_string() } else { format!("{text} ({keys})") }
}

/// Alt with a letter also types that letter: takes it out where the press
/// stands for a command.
pub fn drop_typed_letters(ctx: &egui::Context) {
    ctx.input_mut(|input| {
        let mut is_a_command = false;
        input.events.retain(|event| {
            let is_its_letter = is_a_command && matches!(event, Event::Text(_));
            is_a_command =
                matches!(event, Event::Key { modifiers, .. } if modifiers.alt) && action_of(event).is_some();
            !is_its_letter
        });
    });
}

#[cfg(test)]
#[path = "keymap/keymap_test.rs"]
mod keymap_test;
