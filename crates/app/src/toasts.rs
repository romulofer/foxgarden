//! Non-blocking failure notices, stacked in the bottom-right corner.
//!
//! Every failure used to be a modal: a language server that died while the
//! user was mid-word, a background install that couldn't reach GitHub, a
//! `git` refresh that failed — each one stole focus and had to be
//! dismissed before typing could continue. None of those are decisions;
//! they're news. A modal is for a question ("this file changed on disk —
//! reload or keep yours?"), and that's what the remaining modals are for.
//!
//! A failure stays until it's read (no auto-dismiss on a fixed timer would be
//! long enough for a message the user glanced away from) and can be dismissed
//! individually. What went well, and mere news, go by themselves. They stack
//! oldest-first; where there are too many, the newest are shown: the user just
//! did something, and that is what came of it.
//!
//! What is under way is told here too (`push_progress`), without the error icon,
//! and only until the next word on it.

use fg_i18n::t;

use crate::style::icons;

/// How many toasts are shown at once. Past a handful the stack covers the
/// editor, which is worse than not showing the overflow: the count of
/// what's hidden is shown instead.
const MAX_VISIBLE: usize = 4;

/// How long what is no failure stays, in seconds.
const READING_TIME: f64 = 8.0;

/// What a toast tells: by it goes the icon, and how long it stays.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Failure,
    Done,
    /// Neither: how things stand.
    News,
    /// Something under way, until the next `push_progress` or `end_progress`.
    Progress,
}

struct Toast {
    kind: Kind,
    message: String,
    /// The time of the frame it was first in sight.
    shown_at: Option<f64>,
}

#[derive(Default)]
pub struct Toasts {
    messages: Vec<Toast>,
}

impl Toasts {
    /// Adds `message`, unless the same text is already showing — a failure
    /// re-reported every frame (a server that stays down) should read as
    /// one problem, not hundreds.
    pub fn push(&mut self, message: String) {
        self.add(Kind::Failure, message);
    }

    fn add(&mut self, kind: Kind, message: String) {
        if !self.messages.iter().any(|toast| toast.message == message) {
            self.messages.push(Toast { kind, message, shown_at: None });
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
        self.messages.retain(|toast| toast.kind != Kind::Progress);
    }

    /// Those that need no answer go once there was time to read them, unless the
    /// pointer is on them.
    fn take_away_read(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let stack = ctx.memory(|memory| memory.area_rect(egui::Id::new("toasts")));
        let is_read_now = ctx.pointer_latest_pos().is_some_and(|pointer| stack.is_some_and(|stack| stack.contains(pointer)));
        let mut next: Option<f64> = None;
        self.messages.retain_mut(|toast| {
            let (Kind::Done | Kind::News, Some(shown_at)) = (toast.kind, toast.shown_at) else { return true };
            if is_read_now {
                toast.shown_at = Some(now);
                return true;
            }
            let left = READING_TIME - (now - shown_at);
            next = (left > 0.0).then(|| next.map_or(left, |next| next.min(left))).or(next);
            left > 0.0
        });
        if let Some(left) = next {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }

    /// Draws the stack over the bottom-right of `ui`'s own area. Called
    /// once per frame, after the panels, so toasts sit above everything.
    pub fn show(&mut self, ui: &egui::Ui) {
        self.take_away_read(ui.ctx());
        if self.messages.is_empty() {
            return;
        }
        let mut dismissed = None;
        let hidden = self.messages.len().saturating_sub(MAX_VISIBLE);

        let now = ui.input(|i| i.time);
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -32.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                ui.vertical(|ui| {
                    if hidden > 0 {
                        ui.weak(format!("+{hidden}"));
                    }
                    for (index, toast) in self.messages.iter_mut().enumerate().skip(hidden) {
                        toast.shown_at.get_or_insert(now);
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.horizontal(|ui| {
                                match toast.kind {
                                    Kind::Failure => ui.colored_label(ui.visuals().error_fg_color, icons::ERROR.to_string()),
                                    Kind::Done => ui.label(icons::CHECK.to_string()),
                                    Kind::News | Kind::Progress => ui.label(icons::INFO.to_string()),
                                };
                                // A label in a horizontal row never wraps on its
                                // own; without this a long message ignores the
                                // max width and runs off the window's left edge.
                                ui.add(egui::Label::new(&toast.message).wrap());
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
