//! What an index offers, at an address that the user gives: the extensions
//! that are not installed yet and the later versions of those that are. There
//! is no address to begin with, and nothing is asked for before a click.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use fg_i18n::{msg, t};
use fg_languages::{IndexedExtension, InstalledEntry, ManageError};

use super::{ExtensionsState, Origin, describe};
use crate::pinned_download::{extract_any, fetch_extension, fetch_index};

/// Storage key of the address.
const ADDRESS_KEY: &str = "extension_index";

#[derive(Default)]
pub(super) struct Offered {
    address: String,
    extensions: Vec<IndexedExtension>,
    /// What is wrong with the index, a line for each entry left out.
    problems: Vec<String>,
    /// The id of the one whose details are shown.
    pub selected: Option<String>,
    loading: Option<Receiver<Result<String, String>>>,
    installing: Option<(String, Receiver<Result<InstalledEntry, String>>)>,
}

/// Runs `work` on a thread; `ctx` shows a frame once it is done.
fn on_a_thread<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (sender, receiver) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = sender.send(work());
        ctx.request_repaint();
    });
    receiver
}

/// What came of `work`, once it is over; `None` until then.
fn outcome<T>(work: &Receiver<Result<T, String>>) -> Option<Result<T, String>> {
    match work.try_recv() {
        Ok(outcome) => Some(outcome),
        Err(TryRecvError::Empty) => None,
        // It panicked, which says why on its own.
        Err(TryRecvError::Disconnected) => Some(Err(String::new())),
    }
}

impl ExtensionsState {
    pub fn restore_index_address(&mut self, storage: Option<&dyn eframe::Storage>) {
        self.offered.address = storage.and_then(|storage| storage.get_string(ADDRESS_KEY)).unwrap_or_default();
    }

    pub fn persist_index_address(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string(ADDRESS_KEY, self.offered.address.trim().to_string());
    }

    /// Fetches the index at the address.
    fn load_index(&mut self, ctx: &egui::Context) {
        let address = self.offered.address.trim().to_string();
        self.offered = Offered { address: address.clone(), installing: self.offered.installing.take(), ..Offered::default() };
        self.offered.loading = Some(on_a_thread(ctx, move || fetch_index(&address)));
        self.notice = None;
    }

    /// Takes in what the threads are done with.
    pub(super) fn poll_offered(&mut self) {
        if let Some(loaded) = self.offered.loading.as_ref().and_then(outcome) {
            self.offered.loading = None;
            match loaded.and_then(|text| fg_languages::read_index(&text)) {
                Ok((extensions, problems)) => (self.offered.extensions, self.offered.problems) = (extensions, problems),
                Err(why) => self.notice = Some(msg::extension_index_failed(&why)),
            }
        }
        if let Some(installed) = self.offered.installing.as_ref().and_then(|(_, work)| outcome(work)) {
            self.offered.installing = None;
            match installed {
                Ok(installed) => self.add_installed(installed),
                Err(why) => self.notice = Some(why),
            }
        }
    }

    /// The extension `id` of the index, if it is one to install, with the folder
    /// of the version it replaces.
    pub(super) fn installable(&self, id: &str) -> Option<(&IndexedExtension, Option<PathBuf>)> {
        let offered = self.offered.extensions.iter().find(|offered| offered.id == id)?;
        let Some(entry) = self.entries.iter().find(|entry| entry.id() == id) else {
            return Some((offered, None));
        };
        let Origin::Installed(dir) = &entry.origin else { return None };
        let is_later = entry.info.as_ref().is_none_or(|info| offered.is_newer_than(&info.manifest.version));
        is_later.then(|| (offered, Some(dir.clone())))
    }

    /// Those of the index that are not installed in any version, by name.
    fn not_installed(&self) -> Vec<&IndexedExtension> {
        let ids = self.offered.extensions.iter().map(|offered| offered.id.as_str());
        let mut found: Vec<&IndexedExtension> =
            ids.filter_map(|id| self.installable(id)).filter(|(_, replaced)| replaced.is_none()).map(|(one, _)| one).collect();
        found.sort_by_key(|offered| offered.name.to_lowercase());
        found
    }

    /// Downloads, checks and installs the extension `id` of the index.
    pub(super) fn install_offered(&mut self, ctx: &egui::Context, id: &str) {
        let (Some(root), Some((offered, replaced))) = (self.installed_dir.clone(), self.installable(id)) else {
            return;
        };
        let offered = offered.clone();
        let work = on_a_thread(ctx, move || {
            let archive = fetch_extension(&offered.name, &offered.url, &offered.sha256)
                .map_err(|why| msg::extension_download_failed(&offered.name, &why))?;
            let unpack = |dir: &std::path::Path| extract_any(&archive, dir);
            fg_languages::install_indexed(&offered, &root, replaced.as_deref(), unpack).map_err(|error| match error {
                ManageError::NotAnExtension(why) => msg::extension_download_failed(&offered.name, &why),
                error => describe(&error),
            })
        });
        self.offered.installing = Some((id.to_string(), work));
        self.notice = None;
    }

    fn is_installing(&self, id: &str) -> bool {
        self.offered.installing.as_ref().is_some_and(|(installing, _)| installing == id)
    }
}

/// The address, and the button that asks it, in a row about `width` wide: the
/// dialog would grow with a field that takes what there is.
pub(super) fn address_row(ui: &mut egui::Ui, state: &mut ExtensionsState, width: f32) {
    ui.horizontal(|ui| {
        let label = ui.label(t().extensions.index);
        let field = egui::TextEdit::singleline(&mut state.offered.address).hint_text("https://…/index.json");
        let field = ui.add(field.desired_width((width - 200.0).max(80.0)));
        let field = field.labelled_by(label.id).on_hover_text(t().extensions.index_hint);
        if field.changed() {
            // What is listed came from another address.
            state.offered.extensions.clear();
            state.offered.problems.clear();
            state.offered.selected = None;
            state.offered.loading = None;
        }
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let can_load = state.offered.loading.is_none() && !state.offered.address.trim().is_empty();
        let clicked = ui.add_enabled(can_load, egui::Button::new(t().extensions.load_index)).clicked();
        if can_load && (clicked || entered) {
            state.load_index(ui.ctx());
        }
        if state.offered.loading.is_some() {
            ui.spinner();
        } else if !state.offered.problems.is_empty() {
            let left_out = msg::extension_index_left_out(state.offered.problems.len());
            ui.colored_label(ui.visuals().warn_fg_color, left_out).on_hover_text(state.offered.problems.join("\n"));
        }
    });
}

/// The rows of those that can be installed. Returns whether there are any.
pub(super) fn rows(ui: &mut egui::Ui, state: &mut ExtensionsState, query: &str) -> bool {
    let found = |text: &str| text.to_lowercase().contains(query);
    let mut listed = state.not_installed();
    listed.retain(|offered| found(&offered.name) || found(&offered.id) || found(&offered.description));
    let mut clicked = None;
    for offered in &listed {
        ui.horizontal(|ui| {
            let is_selected = state.offered.selected.as_ref() == Some(&offered.id);
            if ui.selectable_label(is_selected, &offered.name).clicked() {
                clicked = Some(offered.id.clone());
            }
            ui.label(egui::RichText::new(t().extensions.available).small().weak());
        });
    }
    let any = !listed.is_empty();
    if clicked.is_some() {
        state.offered.selected = clicked;
    }
    any
}

/// The details of the one selected here. Returns whether there is one.
pub(super) fn details(ui: &mut egui::Ui, state: &mut ExtensionsState) -> bool {
    let selected = state.offered.selected.clone();
    let Some((offered, _)) = selected.and_then(|id| state.installable(&id)) else { return false };
    let offered = offered.clone();
    egui::ScrollArea::vertical().id_salt("offered_details").auto_shrink(false).max_height(ui.available_height()).show(ui, |ui| {
        ui.heading(&offered.name);
        ui.weak(format!("{} · {}", offered.id, offered.version));
        ui.weak(&offered.url);
        ui.add_space(6.0);
        if !offered.description.is_empty() {
            ui.label(&offered.description);
            ui.add_space(6.0);
        }
        install_button(ui, state, &offered.id, t().extensions.install);
    });
    true
}

/// For an installed extension the index has a later version of.
pub(super) fn update_button(ui: &mut egui::Ui, state: &mut ExtensionsState, id: &str) {
    if let Some((offered, Some(_))) = state.installable(id) {
        let label = msg::update_extension(&offered.version);
        ui.add_space(6.0);
        install_button(ui, state, id, &label);
    }
}

fn install_button(ui: &mut egui::Ui, state: &mut ExtensionsState, id: &str, label: &str) {
    ui.label(t().extensions.trust_index);
    ui.horizontal(|ui| {
        let can_install = state.offered.installing.is_none() && state.installed_dir.is_some();
        if ui.add_enabled(can_install, egui::Button::new(label)).clicked() {
            state.install_offered(ui.ctx(), id);
        }
        if state.is_installing(id) {
            ui.spinner();
        }
    });
}

#[cfg(test)]
#[path = "offered_test.rs"]
mod offered_test;
