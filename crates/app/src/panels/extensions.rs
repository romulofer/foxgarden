//! Extensions > Manage Extensions… — lists the extensions this build ships
//! with and the ones installed into the data folder, shows what the selected
//! one contributes, and lets the user switch extensions off, install one from
//! a folder or from an index (`offered.rs`) and uninstall one.
//!
//! The registry is built once at startup and grammars are installed into a
//! process-global store, so every change applies on the next launch. The
//! dialog says so, and offers the restart, rather than pretending to
//! hot-reload.

mod offered;

use std::path::{Path, PathBuf};

use fg_extension::ExtensionInfo;
use fg_i18n::{msg, t};
use fg_languages::{InstalledEntry, LoadError, ManageError};

use crate::folder_picker::FolderPicker;
use crate::widgets::modal::{show_modal, show_wide_modal};

/// Storage key for the newline-joined ids of disabled extensions.
const DISABLED_KEY: &str = "disabled_extensions";

/// The list and details panes' largest size. Fixed, so the dialog does not
/// jump as the selection or the search changes what is shown.
const LIST_SIZE: egui::Vec2 = egui::vec2(240.0, 340.0);
const DETAILS_SIZE: egui::Vec2 = egui::vec2(420.0, 340.0);
/// Room the heading, intro and button rows take around the panes. A small
/// window shortens the panes rather than pushing the buttons out of view
/// (the modal caps itself to 85% of the window and scrolls the rest).
const CHROME_HEIGHT: f32 = 230.0;

/// Read before the registry is built, so it takes the raw storage.
pub fn stored_disabled(storage: Option<&dyn eframe::Storage>) -> Vec<String> {
    storage
        .and_then(|storage| storage.get_string(DISABLED_KEY))
        .map(|stored| stored.lines().filter(|id| !id.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn persist_disabled(storage: &mut dyn eframe::Storage, disabled: &[String]) {
    storage.set_string(DISABLED_KEY, disabled.join("\n"));
}

/// Where an extension in the list comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    BuiltIn,
    /// Its folder under the installed-extensions directory.
    Installed(PathBuf),
}

/// One row of the list.
#[derive(Debug, Clone)]
pub struct ExtensionEntry {
    pub origin: Origin,
    /// `None` when the folder's manifest could not be read.
    pub info: Option<ExtensionInfo>,
    /// Why the extension is not running: its manifest did not load, or the
    /// registry refused it.
    pub problem: Option<String>,
    /// Installed since this launch: on disk, not running yet.
    pub pending_install: bool,
}

impl ExtensionEntry {
    fn built_in(info: ExtensionInfo) -> Self {
        Self { origin: Origin::BuiltIn, info: Some(info), problem: None, pending_install: false }
    }

    fn installed(entry: InstalledEntry) -> Self {
        let (info, problem) = match entry.info {
            Ok(info) => (Some(info), None),
            Err(problem) => (None, Some(problem)),
        };
        Self { origin: Origin::Installed(entry.dir), info, problem, pending_install: false }
    }

    /// The manifest's id, or the folder's name for a manifest that did not load.
    pub fn id(&self) -> String {
        match (&self.info, &self.origin) {
            (Some(info), _) => info.manifest.id.clone(),
            (None, Origin::Installed(dir)) => folder_name(dir),
            (None, Origin::BuiltIn) => String::new(),
        }
    }

    pub fn name(&self) -> String {
        match &self.info {
            Some(info) => info.manifest.name.clone(),
            None => self.id(),
        }
    }

    /// Whether the search `query` (already lowercased) finds this extension:
    /// by name, id, or any language, server, tool or analyzer it brings.
    fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let found = |text: &str| text.to_lowercase().contains(query);
        found(&self.name())
            || found(&self.id())
            || self.info.as_ref().is_some_and(|info| {
                [&info.languages, &info.language_servers, &info.build_tools, &info.analyzers]
                    .into_iter()
                    .flatten()
                    .any(|name| found(name))
            })
    }
}

fn folder_name(dir: &Path) -> String {
    dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

pub struct ExtensionsState {
    open: bool,
    entries: Vec<ExtensionEntry>,
    /// Where installed extensions live; `None` when the platform has no data
    /// folder, which leaves install and the folder button off.
    installed_dir: Option<PathBuf>,
    /// What the running registry was built without.
    started_disabled: Vec<String>,
    /// What the dialog currently has switched off.
    disabled: Vec<String>,
    /// An extension was installed or uninstalled since this launch.
    disk_changed: bool,
    selected: Option<usize>,
    query: String,
    picker: FolderPicker,
    /// The entry the uninstall confirmation asks about.
    confirm_uninstall: Option<usize>,
    /// The last install, uninstall or folder failure, until the next attempt.
    notice: Option<String>,
    /// What an index offers.
    offered: offered::Offered,
}

impl ExtensionsState {
    /// `problems` are the installed extensions `register_installed` skipped;
    /// each lands on the entry of the folder it names.
    pub fn new(
        built_in: Vec<ExtensionInfo>,
        installed: Vec<InstalledEntry>,
        problems: &[LoadError],
        disabled: Vec<String>,
        installed_dir: Option<PathBuf>,
    ) -> Self {
        let mut entries: Vec<ExtensionEntry> = built_in.into_iter().map(ExtensionEntry::built_in).collect();
        for entry in installed {
            let mut entry = ExtensionEntry::installed(entry);
            if let Origin::Installed(dir) = &entry.origin
                && let Some(problem) = problems.iter().find(|problem| &problem.dir == dir)
            {
                entry.problem = Some(problem.message.clone());
            }
            entries.push(entry);
        }
        Self {
            open: false,
            selected: (!entries.is_empty()).then_some(0),
            entries,
            installed_dir,
            started_disabled: disabled.clone(),
            disabled,
            disk_changed: false,
            query: String::new(),
            picker: FolderPicker::default(),
            confirm_uninstall: None,
            notice: None,
            offered: offered::Offered::default(),
        }
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn disabled(&self) -> &[String] {
        &self.disabled
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        !self.disabled.iter().any(|d| d == id)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        self.disabled.retain(|d| d != id);
        if !enabled {
            self.disabled.push(id.to_string());
        }
    }

    pub fn restart_required(&self) -> bool {
        let sorted = |ids: &[String]| {
            let mut ids = ids.to_vec();
            ids.sort();
            ids
        };
        self.disk_changed || sorted(&self.disabled) != sorted(&self.started_disabled)
    }

    /// Copies the extension in `source` into the installed-extensions folder
    /// and selects it. A failure is kept as the dialog's notice.
    pub fn install(&mut self, source: &Path) {
        let Some(root) = self.installed_dir.clone() else {
            return;
        };
        match fg_languages::install_from(source, &root) {
            Ok(installed) => self.add_installed(installed),
            Err(error) => self.notice = Some(describe(&error)),
        }
    }

    /// Lists and selects what was just installed, in place of the version
    /// before it.
    fn add_installed(&mut self, installed: InstalledEntry) {
        let mut entry = ExtensionEntry::installed(installed);
        entry.pending_install = true;
        let id = entry.id();
        let index = self.entries.iter().position(|entry| entry.id() == id).unwrap_or(self.entries.len());
        self.entries.splice(index..(index + 1).min(self.entries.len()), [entry]);
        self.selected = Some(index);
        self.offered.selected = None;
        self.query.clear();
        self.disk_changed = true;
        self.notice = None;
    }

    /// Deletes the folder of the installed extension at `index`.
    pub fn uninstall(&mut self, index: usize) {
        let (Some(root), Some(entry)) = (self.installed_dir.clone(), self.entries.get(index)) else {
            return;
        };
        let Origin::Installed(dir) = &entry.origin else {
            return;
        };
        match fg_languages::uninstall(dir, &root) {
            Ok(()) => {
                let removed = self.entries.remove(index);
                // A switched-off extension that is gone needs no entry in the list.
                self.disabled.retain(|id| *id != removed.id());
                self.selected = self.selected.filter(|_| !self.entries.is_empty()).map(|s| s.min(self.entries.len() - 1));
                self.disk_changed = true;
                self.notice = None;
            }
            Err(error) => self.notice = Some(describe(&error)),
        }
    }
}

/// An install or uninstall failure in the interface's language.
fn describe(error: &ManageError) -> String {
    match error {
        ManageError::NotAnExtension(why) => msg::extension_not_loadable(why),
        ManageError::InvalidId(id) => msg::extension_invalid_id(id),
        ManageError::AlreadyInstalled(id) => msg::extension_already_installed(id),
        ManageError::InsideExtensionsDir => msg::extension_already_in_folder(),
        ManageError::SymbolicLink(path) => msg::extension_symbolic_link(&path.display().to_string()),
        ManageError::NotInstalled(path) => msg::extension_not_installed(&path.display().to_string()),
        ManageError::Io(why) => msg::extension_folder_failed(why),
    }
}

pub fn show(ui: &mut egui::Ui, state: &mut ExtensionsState) {
    if let Some(source) = state.picker.poll() {
        state.install(&source);
    }
    state.poll_offered();
    if state.picker.is_open() {
        // The answer arrives on another thread; look for it without waiting for input.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
    let outcome = show_wide_modal(ui, "extensions_dialog", t().extensions.heading, state.open.then_some(()), |ui, ()| {
        ui.label(t().extensions.intro);
        ui.separator();
        let screen = ui.ctx().content_rect();
        let height = (screen.height() * 0.85 - CHROME_HEIGHT).clamp(120.0, LIST_SIZE.y);
        let details_width = (screen.width() * 0.9 - LIST_SIZE.x - 40.0).clamp(200.0, DETAILS_SIZE.x);
        ui.horizontal_top(|ui| {
            pane(ui, egui::vec2(LIST_SIZE.x, height), |ui| list(ui, state));
            // Sized: a bare separator in a row grows to the height on offer,
            // and inside the modal's scroll area that is unbounded.
            ui.add_sized([8.0, height], egui::Separator::default().vertical());
            pane(ui, egui::vec2(details_width, height), |ui| details(ui, state));
        });
        ui.separator();
        offered::address_row(ui, state, LIST_SIZE.x + details_width);
        if let Some(notice) = &state.notice {
            ui.colored_label(ui.visuals().error_fg_color, notice);
        }
        if state.restart_required() {
            ui.horizontal(|ui| {
                ui.label(t().extensions.restart_required);
                if ui.button(t().extensions.restart_now).clicked() {
                    crate::restart::request(ui.ctx());
                }
            });
        }
        ui.horizontal(|ui| {
            let has_folder = state.installed_dir.is_some();
            let install = egui::Button::new(t().extensions.install_from_folder);
            if ui.add_enabled(has_folder && !state.picker.is_open(), install).clicked() {
                state.picker.open(None);
            }
            if ui.add_enabled(has_folder, egui::Button::new(t().extensions.open_folder)).clicked()
                && let Some(dir) = &state.installed_dir
            {
                let opened = std::fs::create_dir_all(dir).and_then(|()| crate::open_folder::open(dir));
                state.notice = opened.err().map(|error| msg::extension_folder_failed(&error.to_string()));
            }
            ui.separator();
            ui.button(t().common.close).clicked()
        })
        .inner
    });
    if let Some((close_clicked, dismissed)) = outcome
        && (close_clicked || dismissed)
        && state.confirm_uninstall.is_none()
    {
        state.open = false;
    }
    show_uninstall_confirm(ui, state);
}

/// A fixed-size column that scrolls its own content.
fn pane(ui: &mut egui::Ui, size: egui::Vec2, body: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
        // Both bounds: inside the modal's own scroll area the available
        // height is unbounded, and a pane's scroll area would take all of it.
        ui.set_min_size(size);
        ui.set_max_size(size);
        body(ui);
    });
}

fn list(ui: &mut egui::Ui, state: &mut ExtensionsState) {
    ui.add(egui::TextEdit::singleline(&mut state.query).hint_text(t().extensions.search_hint).desired_width(f32::INFINITY));
    ui.add_space(4.0);
    let query = state.query.trim().to_lowercase();
    egui::ScrollArea::vertical()
        .id_salt("extensions_list")
        .auto_shrink([false, false])
        .max_height(ui.available_height())
        .show(ui, |ui| {
        let mut any = false;
        let mut clicked = None;
        for (index, entry) in state.entries.iter().enumerate() {
            if !entry.matches(&query) {
                continue;
            }
            any = true;
            ui.horizontal(|ui| {
                let is_selected = state.selected == Some(index) && state.offered.selected.is_none();
                if ui.selectable_label(is_selected, entry.name()).clicked() {
                    clicked = Some(index);
                }
                badges(ui, entry, state.is_enabled(&entry.id()));
                if state.installable(&entry.id()).is_some() {
                    ui.label(egui::RichText::new(t().extensions.update).small().color(ui.visuals().warn_fg_color));
                }
            });
        }
        if clicked.is_some() {
            state.selected = clicked;
            state.offered.selected = None;
        }
        any |= offered::rows(ui, state, &query);
        if !any {
            ui.weak(t().extensions.no_matches);
        }
    });
}

/// The small marks beside a name: where it comes from, and whether it is off
/// or failed.
fn badges(ui: &mut egui::Ui, entry: &ExtensionEntry, enabled: bool) {
    let origin = match entry.origin {
        Origin::BuiltIn => t().extensions.built_in,
        Origin::Installed(_) => t().extensions.installed,
    };
    ui.label(egui::RichText::new(origin).small().weak());
    if entry.problem.is_some() {
        ui.label(egui::RichText::new(t().extensions.failed).small().color(ui.visuals().error_fg_color));
    } else if !enabled {
        ui.label(egui::RichText::new(t().extensions.off).small().weak());
    }
}

fn details(ui: &mut egui::Ui, state: &mut ExtensionsState) {
    if offered::details(ui, state) {
        return;
    }
    let Some(index) = state.selected.filter(|&index| index < state.entries.len()) else {
        ui.weak(t().extensions.no_selection);
        return;
    };
    let entry = state.entries[index].clone();
    egui::ScrollArea::vertical()
        .id_salt("extensions_details")
        .auto_shrink([false, false])
        .max_height(ui.available_height())
        .show(ui, |ui| {
        ui.heading(entry.name());
        match &entry.info {
            Some(info) => ui.weak(format!("{} · {}", info.manifest.id, info.manifest.version)),
            None => ui.weak(entry.id()),
        };
        match &entry.origin {
            Origin::BuiltIn => ui.weak(t().extensions.built_in_source),
            Origin::Installed(dir) => ui.weak(format!("{}: {}", t().extensions.folder, dir.display())),
        };
        if let Some(problem) = &entry.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        if entry.pending_install {
            ui.label(t().extensions.pending_install);
        }
        ui.add_space(6.0);
        if let Some(info) = &entry.info {
            let mut enabled = state.is_enabled(&info.manifest.id);
            if ui.checkbox(&mut enabled, t().extensions.enabled).changed() {
                state.set_enabled(&info.manifest.id, enabled);
            }
            ui.add_space(6.0);
            for (heading, names) in [
                (t().extensions.languages, &info.languages),
                (t().extensions.language_servers, &info.language_servers),
                (t().extensions.build_tools, &info.build_tools),
                (t().extensions.analyzers, &info.analyzers),
            ] {
                if !names.is_empty() {
                    ui.label(format!("{heading}: {}", names.join(", ")));
                }
            }
            if !info.capabilities.is_empty() {
                let names: Vec<&str> = info.capabilities.iter().map(|c| c.id()).collect();
                ui.label(format!("{}: {}", t().extensions.permissions, names.join(", ")));
            }
        }
        if matches!(entry.origin, Origin::Installed(_)) {
            offered::update_button(ui, state, &entry.id());
            ui.add_space(6.0);
            if ui.button(t().extensions.uninstall).clicked() {
                state.confirm_uninstall = Some(index);
            }
        }
    });
}

fn show_uninstall_confirm(ui: &mut egui::Ui, state: &mut ExtensionsState) {
    let name = state.confirm_uninstall.and_then(|index| state.entries.get(index)).map(ExtensionEntry::name);
    let title = name.as_ref().map(|name| msg::uninstall_extension(name)).unwrap_or_default();
    let outcome = show_modal(ui, "extension_uninstall_confirm", &title, name, |ui, _| {
        ui.label(t().extensions.uninstall_body);
        ui.horizontal(|ui| {
            let confirmed = ui.button(t().extensions.uninstall.trim_end_matches('…')).clicked();
            let cancelled = ui.button(t().common.cancel).clicked();
            (confirmed, cancelled)
        })
        .inner
    });
    let Some(((confirmed, cancelled), dismissed)) = outcome else {
        return;
    };
    if confirmed && let Some(index) = state.confirm_uninstall {
        state.uninstall(index);
    }
    if confirmed || cancelled || dismissed {
        state.confirm_uninstall = None;
    }
}

#[cfg(test)]
#[path = "extensions_test.rs"]
mod extensions_test;
