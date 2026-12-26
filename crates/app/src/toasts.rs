//! Non-blocking failure notices, stacked in the bottom-right corner.
//!
//! Every failure used to be a modal: a language server that died while the
//! user was mid-word, a background install that couldn't reach GitHub, a
//! `git` refresh that failed — each one stole focus and had to be
//! dismissed before typing could continue. None of those are decisions;
//! they're news. A modal is for a question ("this file changed on disk —
//! reload or keep yours?"), and that's what the remaining modals are for.
//!
//! A toast stays until it's read (no auto-dismiss on a fixed timer would be
//! long enough for a message the user glanced away from), can be dismissed
//! individually, and stacks oldest-first so a burst of failures doesn't
//! hide the first — usually most explanatory — one.
//!
//! What is under way is told here too (`push_progress`), without the error icon,
//! and only until the next word on it.

use fg_i18n::t;

use crate::style::icons;

/// How many toasts are shown at once. Past a handful the stack covers the
/// editor, which is worse than not showing the overflow: the count of
/// what's hidden is shown instead.
const MAX_VISIBLE: usize = 4;

/// What a toast tells, by the icon it gets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Failure,
    Done,
    /// Neither: how things stand.
    News,
    /// Something under way, until the next `push_progress` or `end_progress`.
    Progress,
}

#[derive(Default)]
pub struct Toasts {
    messages: Vec<(Kind, String)>,
}

impl Toasts {
    /// Adds `message`, unless the same text is already showing — a failure
    /// re-reported every frame (a server that stays down) should read as
    /// one problem, not hundreds.
    pub fn push(&mut self, message: String) {
        self.add(Kind::Failure, message);
    }

    fn add(&mut self, kind: Kind, message: String) {
        if !self.messages.iter().any(|(_, shown)| *shown == message) {
            self.messages.push((kind, message));
        }
    }

    /// Adds a message saying something was done, shown without the error icon.
    pub fn push_done(&mut self, message: String) {
        self.add(Kind::Done, message);
    }

    /// Adds a message that is no failure, such as a search without a result.
    pub fn push_news(&mut self, message: String) {
        self.add(Kind::News, message);
    }

    /// Tells what is under way, in place of what was told so before.
    pub fn push_progress(&mut self, message: String) {
        self.end_progress();
        self.add(Kind::Progress, message);
    }

    /// Takes away what was told to be under way: it is over.
    pub fn end_progress(&mut self) {
        self.messages.retain(|(kind, _)| *kind != Kind::Progress);
    }

    /// Draws the stack over the bottom-right of `ui`'s own area. Called
    /// once per frame, after the panels, so toasts sit above everything.
    pub fn show(&mut self, ui: &egui::Ui) {
        if self.messages.is_empty() {
            return;
        }
        let mut dismissed = None;
        let hidden = self.messages.len().saturating_sub(MAX_VISIBLE);

        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -32.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                ui.vertical(|ui| {
                    if hidden > 0 {
                        ui.weak(format!("+{hidden}"));
                    }
                    for (index, (kind, message)) in self.messages.iter().enumerate().take(MAX_VISIBLE) {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.horizontal(|ui| {
                                match kind {
                                    Kind::Failure => ui.colored_label(ui.visuals().error_fg_color, icons::ERROR.to_string()),
                                    Kind::Done => ui.label(icons::CHECK.to_string()),
                                    Kind::News | Kind::Progress => ui.label(icons::INFO.to_string()),
                                };
                                // A label in a horizontal row never wraps on its
                                // own; without this a long message ignores the
                                // max width and runs off the window's left edge.
                                ui.add(egui::Label::new(message).wrap());
                                if ui.small_button(icons::CLOSE.to_string()).clicked() {
                                    dismissed = Some(index);
                                }
                            });
                        });
                    }
                    if self.messages.len() > 1 && ui.small_button(t().common.dismiss_all).clicked() {
                        dismissed = Some(usize::MAX);
                    }
                });
            });

        match dismissed {
            Some(usize::MAX) => self.messages.clear(),
            Some(index) => {
                self.messages.remove(index);
            }
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "toasts_test.rs"]
mod toasts_test;
