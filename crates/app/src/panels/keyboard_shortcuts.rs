//! Settings > Keyboard Shortcuts…: every command with its keys, which can be
//! changed, added to and taken away. What is chosen counts at once, in
//! `crate::keymap`, and is stored with the session.

use eframe::egui;
use egui::{Event, Key};
use fg_i18n::{msg, t};

use crate::keymap::{self, Action, Chord, Refusal};
use crate::style::icons;
use crate::widgets::modal::show_modal;

/// Wide enough for the longest command next to two keys and their buttons.
const WIDTH: f32 = 640.0;

#[derive(Default)]
pub struct KeyboardShortcutsDialog {
    is_open: bool,
    /// Whether the filter is to take the focus.
    focuses: bool,
    /// What the list is narrowed down to: a command's name, id or keys.
    filter: String,
    recording: Option<Recording>,
}

/// The next key pressed becomes one of `action`'s.
struct Recording {
    action: Action,
    /// Which of its keys it takes the place of; one more without.
    replaces: Option<usize>,
    /// Why the last key pressed did not do.
    refusal: Option<Refusal>,
}

impl KeyboardShortcutsDialog {
    pub fn open(&mut self) {
        *self = Self { is_open: true, focuses: true, ..Self::default() };
    }

    /// Takes the keys pressed this frame if one is being chosen, so that they
    /// do nothing else.
    pub fn record(&mut self, ctx: &egui::Context) {
        let Some(recording) = &mut self.recording else { return };
        let is_keyboard =
            |event: &Event| matches!(event, Event::Key { .. } | Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_));
        let events: Vec<Event> = ctx.input_mut(|input| input.events.extract_if(.., |event| is_keyboard(event)).collect());
        for event in events {
            let refusal = match event {
                Event::Key { key: Key::Escape, pressed: true, modifiers, .. } if modifiers.is_none() => {
                    self.recording = None;
                    return;
                }
                // On the way to a key held with it.
                Event::Key { key, .. } if keymap::is_modifier(key) => continue,
                Event::Key { key, pressed: true, modifiers, .. } => {
                    let chord = Chord::new(key, modifiers);
                    if chord.refusal().is_none() {
                        recording.finish(chord);
                        self.recording = None;
                        return;
                    }
                    chord.refusal()
                }
                // The system's own keys arrive as what they mean.
                Event::Copy | Event::Cut | Event::Paste(_) => Some(Refusal::Taken),
                _ => continue,
            };
            recording.refusal = refusal;
        }
    }

    pub fn show(&mut self, ui: &egui::Ui) {
        let outcome = show_modal(ui, "keyboard_shortcuts_dialog", self.is_open.then_some(()), |ui, ()| self.body(ui));
        if let Some((close_clicked, escape_pressed)) = outcome
            && (close_clicked || escape_pressed)
        {
            *self = Self::default();
        }
    }

    /// Whether it is to be closed.
    fn body(&mut self, ui: &mut egui::Ui) -> bool {
        let strings = &t().keyboard;
        ui.set_min_width(WIDTH);
        ui.heading(strings.heading);
        ui.weak(strings.help);
        let filter = ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(strings.filter_hint).desired_width(WIDTH));
        if std::mem::take(&mut self.focuses) {
            filter.request_focus();
        }
        ui.separator();
        let filter = self.filter.trim().to_lowercase();
        let listed: Vec<Action> = Action::all().filter(|action| is_listed(*action, &filter)).collect();
        if listed.is_empty() {
            ui.weak(t().common.no_matches);
        }
        egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            for action in listed {
                self.row(ui, action);
            }
        });
        ui.separator();
        let mut closes = false;
        ui.horizontal(|ui| {
            closes = ui.button(t().common.close).clicked();
            let is_changed = keymap::with(|keymap| Action::all().any(|action| keymap.is_changed(action)));
            if ui.add_enabled(is_changed, egui::Button::new(strings.reset_all)).clicked() {
                self.recording = None;
                keymap::change(|keymap| Action::all().for_each(|action| keymap.set_chords(action, action.default_chords())));
            }
        });
        closes
    }

    fn row(&mut self, ui: &mut egui::Ui, action: Action) {
        let strings = &t().keyboard;
        let chords = keymap::with(|keymap| keymap.chords(action).to_vec());
        ui.horizontal(|ui| {
            ui.label(action.label()).on_hover_text(action.id());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let is_changed = keymap::with(|keymap| keymap.is_changed(action));
                let reset = ui.add_enabled(is_changed, egui::Button::new(strings.reset).small());
                if reset.on_hover_text(shown_all(&action.default_chords())).clicked() {
                    self.recording = None;
                    keymap::change(|keymap| keymap.set_chords(action, action.default_chords()));
                }
                let recorded = self.recording.as_ref().filter(|recording| recording.action == action);
                let recorded = recorded.map(|recording| recording.replaces);
                if recorded == Some(None) {
                    ui.strong(strings.press_keys);
                } else if ui.small_button("+").on_hover_text(strings.add).clicked() {
                    self.recording = Some(Recording { action, replaces: None, refusal: None });
                }
                // The layout goes from the right, so the last one first.
                for (index, chord) in chords.iter().enumerate().rev() {
                    if recorded == Some(Some(index)) {
                        ui.strong(strings.press_keys);
                        continue;
                    }
                    if ui.small_button(icons::CLOSE.to_string()).on_hover_text(strings.remove).clicked() {
                        self.recording = None;
                        let mut left = chords.clone();
                        left.remove(index);
                        keymap::change(|keymap| keymap.set_chords(action, left));
                    }
                    if ui.button(chord.to_string()).on_hover_text(strings.change).clicked() {
                        self.recording = Some(Recording { action, replaces: Some(index), refusal: None });
                    }
                }
            });
        });
        let refusal = self.recording.as_ref().filter(|recording| recording.action == action);
        if let Some(refusal) = refusal.and_then(|recording| recording.refusal) {
            let reason = match refusal {
                Refusal::NeedsCtrlOrAlt => strings.needs_ctrl_or_alt,
                Refusal::Taken => strings.taken,
            };
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        for chord in chords {
            let others = keymap::with(|keymap| {
                keymap.conflicts(action, chord).map(Action::label).collect::<Vec<_>>().join(", ")
            });
            if !others.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, msg::shortcut_conflict(&chord.to_string(), &others));
            }
        }
    }
}

impl Recording {
    fn finish(&self, chord: Chord) {
        keymap::change(|keymap| {
            let mut chords = keymap.chords(self.action).to_vec();
            match self.replaces.and_then(|index| chords.get_mut(index)) {
                Some(replaced) => *replaced = chord,
                None => chords.push(chord),
            }
            // The one chosen may be there already.
            let mut seen = Vec::new();
            chords.retain(|chord| !seen.contains(chord) && { seen.push(*chord); true });
            keymap.set_chords(self.action, chords);
        });
    }
}

/// Whether `action` has `filter`, in small letters, in its name, id or keys.
fn is_listed(action: Action, filter: &str) -> bool {
    let keys = keymap::with(|keymap| shown_all(keymap.chords(action)));
    [action.label(), action.id(), keys.as_str()].iter().any(|text| text.to_lowercase().contains(filter))
}

fn shown_all(chords: &[Chord]) -> String {
    chords.iter().map(Chord::to_string).collect::<Vec<_>>().join(", ")
}
