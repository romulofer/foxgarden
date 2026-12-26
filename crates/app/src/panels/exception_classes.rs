//! The dialog that names the only classes of exceptions the debugger pauses on
//! in this project. Names are completed from the project's types, those of its
//! libraries, which are read while it is open, and those the debugger's extension
//! knows.

use std::path::Path;
use std::sync::Arc;

use eframe::egui;
use fg_core::{EditorState, Language};
use fg_extension::{DebugAdapterContribution, MemberKind, TypeLibrary, match_name};
use fg_i18n::t;

use super::config_properties::ConfigPropertiesState;
use super::exception_filters;
use crate::free_members::FreeMembers;
use crate::widgets::modal::show_modal;

/// How many names are offered for what is typed.
const OFFERED: usize = 50;

#[derive(Default)]
pub struct ExceptionClassesDialog {
    /// The debugger it chooses for, while it is open.
    adapter: Option<DebugAdapterContribution>,
    typed: String,
    selected: usize,
    /// Whether the field is to take the focus.
    focuses: bool,
    offered: Option<Offered>,
}

/// The names that fit what is typed, and what they were found from: looked up
/// again only when that changes.
struct Offered {
    typed: String,
    of_project: Arc<FreeMembers>,
    library: Option<Arc<dyn TypeLibrary>>,
    names: Vec<String>,
}

impl ExceptionClassesDialog {
    pub fn open(&mut self, adapter: DebugAdapterContribution) {
        *self = Self { adapter: Some(adapter), focuses: true, ..Self::default() };
    }

    /// Looks up what fits what is typed, unless that is known.
    fn look_up(&mut self, language: Language, root: &Path, known: &ConfigPropertiesState) {
        let of_language = self.adapter.as_ref().map_or(&[][..], |adapter| &adapter.known_exceptions);
        let of_project = known.free_members.found();
        let library = known.type_library.library();
        let is_same = |offered: &Offered| {
            let same_library = match (&offered.library, &library) {
                (Some(one), Some(other)) => Arc::ptr_eq(one, other),
                (one, other) => one.is_none() && other.is_none(),
            };
            offered.typed == self.typed.trim() && same_library && Arc::ptr_eq(&offered.of_project, &of_project)
        };
        if self.offered.as_ref().is_some_and(is_same) {
            return;
        }
        let typed = self.typed.trim().to_string();
        let names = names_for(&typed, language, root, &of_project, of_language, library.as_deref());
        self.offered = Some(Offered { typed, of_project, library, names });
        self.selected = 0;
    }
}

/// The types whose names fit `typed`, in full: one of just that name, then those
/// of the project at `root`, those `of_language` and the library's. `typed` may have the package before the name.
fn names_for(typed: &str, language: Language, root: &Path, of_project: &FreeMembers, of_language: &[String], library: Option<&dyn TypeLibrary>) -> Vec<String> {
    let (package, name) = typed.split_at(typed.rfind('.').map_or(0, |dot| dot + 1));
    // A type's name starts with a capital, and a library is only asked for names
    // that start as typed.
    let mut letters = name.chars();
    let Some(first) = letters.next() else { return Vec::new() };
    let name: String = first.to_uppercase().chain(letters).collect();

    // Those of libraries are among them where these are sources.
    let from = |path: &Path| if path.starts_with(root) { 0 } else { 2 };
    let of_project = of_project.types_seen_from(language).map(|(path, _, free)| (from(path), free.member.name.as_str(), &free.qualified_name));
    let of_language = of_language.iter().map(|full| (1, full.rsplit('.').next().unwrap_or(full), full));
    let fitting = of_project.chain(of_language).filter_map(|(from, simple, full)| {
        let fit = match_name(simple, &name)?;
        Some((simple != name, from, fit, simple.len(), full))
    });
    let mut fitting: Vec<_> = fitting.collect();
    fitting.sort();
    let mut names: Vec<String> = fitting.into_iter().map(|(.., full)| full.clone()).collect();
    let of_library = library.map(|library| library.names(language.id(), &name, OFFERED)).unwrap_or_default();
    names.extend(of_library.into_iter().filter(|free| free.member.kind == MemberKind::Type).map(|free| free.qualified_name));

    let mut seen = std::collections::HashSet::new();
    let is_in_package = |full: &str| {
        let before = &full[..full.rfind('.').map_or(0, |dot| dot + 1)];
        before.strip_suffix(package).is_some_and(|rest| package.is_empty() || rest.is_empty() || rest.ends_with('.'))
    };
    names.retain(|full| is_in_package(full) && seen.insert(full.clone()));
    names.truncate(OFFERED);
    names
}

/// Whether `typed` can be a class's name in full, so that one that is not known
/// may be named too.
fn is_full_name(typed: &str) -> bool {
    typed.contains('.')
        && typed.split('.').all(|part| {
            part.starts_with(|c: char| c.is_alphabetic() || c == '_') && part.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        })
}

/// Draws the dialog if it is open. `known` is what the project and its libraries
/// declare, asked for here as no file may have been edited yet.
pub fn show(ui: &egui::Ui, state: &mut EditorState, dialog: &mut ExceptionClassesDialog, known: &mut ConfigPropertiesState) {
    let Some(adapter) = dialog.adapter.clone() else { return };
    let language = state.languages.language(&adapter.language_id).map(|language| Language::new(language.static_id));
    let (Some(project), Some(language)) = (&state.project, language) else {
        dialog.adapter = None;
        return;
    };
    let root = project.root.clone();
    known.free_members.refresh_types(language, project);
    known.type_library.ensure_opened(language, true);
    let is_reading = known.free_members.reading() || known.type_library.loading();
    if is_reading {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    let shown = show_modal(ui, "exception_classes", Some(()), |ui, ()| {
        ui.set_width(520.0);
        ui.strong(t().menu.pause_on_exceptions);
        exception_filters::show_filters(ui, state, &adapter);
        ui.separator();
        ui.label(t().debug.exception_classes_help);

        let classes = state.exception_classes.entry(adapter.adapter_id.clone()).or_default().entry(root.clone()).or_default();
        let mut removed = None;
        for (index, class) in classes.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("×").on_hover_text(t().common.delete).clicked() {
                    removed = Some(index);
                }
                ui.monospace(class);
            });
        }
        if let Some(index) = removed {
            classes.remove(index);
        }

        if let Some(class) = show_field(ui, dialog, language, &root, known, is_reading) {
            if !classes.contains(&class) {
                classes.push(class);
            }
            dialog.typed.clear();
            dialog.focuses = true;
        }
        ui.separator();
        ui.button(t().common.close).clicked()
    });
    if shown.is_some_and(|(closes, escaped)| closes || escaped) {
        *dialog = ExceptionClassesDialog::default();
    }
}

/// The field and the names offered under it. The class chosen, by Enter or a
/// click.
fn show_field(
    ui: &mut egui::Ui,
    dialog: &mut ExceptionClassesDialog,
    language: Language,
    root: &Path,
    known: &ConfigPropertiesState,
    is_reading: bool,
) -> Option<String> {
    let field = egui::TextEdit::singleline(&mut dialog.typed).hint_text(t().debug.exception_class_hint).desired_width(f32::INFINITY);
    let field = ui.add(field);
    if std::mem::take(&mut dialog.focuses) {
        field.request_focus();
    }
    dialog.look_up(language, root, known);
    let names = dialog.offered.as_ref().map_or(&[][..], |offered| &offered.names);
    let typed = dialog.typed.trim();
    if typed.is_empty() {
        return None;
    }
    let pressed = |key| ui.input(|input| input.key_pressed(key));
    let mut moved = false;
    if field.has_focus() && pressed(egui::Key::ArrowDown) {
        dialog.selected = (dialog.selected + 1).min(names.len().saturating_sub(1));
        moved = true;
    }
    if field.has_focus() && pressed(egui::Key::ArrowUp) {
        dialog.selected = dialog.selected.saturating_sub(1);
        moved = true;
    }
    let entered = field.lost_focus() && pressed(egui::Key::Enter);
    if entered {
        dialog.focuses = true;
    }

    if names.is_empty() {
        ui.weak(if is_reading { t().debug.loading } else { t().debug.unknown_exception_class });
        return (entered && is_full_name(typed)).then(|| typed.to_string());
    }
    let mut chosen = entered.then(|| names[dialog.selected].clone());
    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
        for (index, name) in names.iter().enumerate() {
            let row = ui.selectable_label(index == dialog.selected, name);
            if moved && index == dialog.selected {
                row.scroll_to_me(None);
            }
            if row.clicked() {
                chosen = Some(name.clone());
            }
        }
    });
    chosen
}

#[cfg(test)]
#[path = "exception_classes_test.rs"]
mod exception_classes_test;
