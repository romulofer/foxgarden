//! What renaming a type changes, for the user to agree with: the files, and the
//! variables named after it, each kind of which may keep its name.

use std::collections::BTreeSet;
use std::path::Path;

use fg_i18n::{msg, t};

use crate::type_rename::Planned;
use crate::widgets::modal::show_modal;

const WIDTH: f32 = 440.0;
/// How many of the variables that keep their name are listed.
const MOST_KEPT: usize = 8;

#[derive(Default)]
pub struct TypeRenameDialog {
    open: Option<Open>,
}

struct Open {
    planned: Planned,
    /// The old names of the variables that follow.
    renamed: BTreeSet<String>,
}

/// How the dialog was left.
pub enum Left {
    Agreed(Planned, BTreeSet<String>),
    Closed,
}

impl TypeRenameDialog {
    pub fn open(&mut self, planned: Planned) {
        let renamed = planned.rename.variables.iter().map(|variables| variables.old_name.clone()).collect();
        self.open = Some(Open { planned, renamed });
    }

    /// Tells how it was left, in the frame it was.
    pub fn show(&mut self, ui: &egui::Ui) -> Option<Left> {
        let open = self.open.as_mut();
        let title = open.as_ref().map(|open| msg::rename_type_to(&open.planned.rename.old_name, &open.planned.new_name)).unwrap_or_default();
        let is_open = open.is_some().then_some(());
        let (is_agreed, dismissed) = show_modal(ui, "type_rename", &title, is_open, |ui, ()| {
            ui.set_width(WIDTH.min(ui.available_width()));
            contents(ui, open.expect("the dialog is open"))
        })?;
        match is_agreed {
            Some(true) => self.open.take().map(|open| Left::Agreed(open.planned, open.renamed)),
            Some(false) => self.close(),
            None if dismissed => self.close(),
            None => None,
        }
    }

    fn close(&mut self) -> Option<Left> {
        self.open = None;
        Some(Left::Closed)
    }
}

/// Whether the user agreed, once they answered.
fn contents(ui: &mut egui::Ui, open: &mut Open) -> Option<bool> {
    let rename = &open.planned.rename;
    ui.label(msg::renamed_in_files(rename.edits.len()));
    for (from, to) in &rename.moved {
        ui.weak(msg::old_to_new(&name_of(from), &name_of(to)));
    }
    if !rename.variables.is_empty() {
        ui.separator();
        ui.strong(t().renaming.variables);
        for variables in &rename.variables {
            let mut is_renamed = open.renamed.contains(&variables.old_name);
            let label = format!("{} ({})", msg::old_to_new(&variables.old_name, &variables.new_name), variables.count);
            if ui.checkbox(&mut is_renamed, label).changed() {
                if is_renamed { open.renamed.insert(variables.old_name.clone()) } else { open.renamed.remove(&variables.old_name) };
            }
        }
    }
    if !rename.kept.is_empty() {
        ui.separator();
        ui.strong(t().renaming.kept);
        ui.label(t().renaming.kept_because);
        for kept in rename.kept.iter().take(MOST_KEPT) {
            ui.weak(format!("{} · {}", kept.name, name_of(&kept.path)));
        }
        if rename.kept.len() > MOST_KEPT {
            ui.weak(msg::more_kept_names(rename.kept.len() - MOST_KEPT));
        }
    }
    ui.separator();
    let clicked = ui.horizontal(|ui| {
        let agree = ui.button(t().common.rename).clicked();
        let cancel = ui.button(t().common.cancel).clicked();
        agree.then_some(true).or(cancel.then_some(false))
    });
    // Not the one still held from giving the name.
    let is_enter = |event: &egui::Event| matches!(event, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. });
    let is_entered = ui.memory(|memory| memory.focused().is_none()) && ui.input(|input| input.events.iter().any(is_enter));
    clicked.inner.or(is_entered.then_some(true))
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
