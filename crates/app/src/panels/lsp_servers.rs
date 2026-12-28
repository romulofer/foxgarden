//! Settings > Language Servers… — the modal that owns everything about the
//! opt-in language servers: the master on/off switch, each server's
//! binary path, and installing/updating the servers themselves through
//! `crate::lsp_manager`.
//!
//! This used to be a nested submenu under Settings, which stopped fitting
//! the moment installs entered the picture: a menu closes the instant focus
//! leaves it, so it can't host a multi-minute build's progress, its own
//! error text, or an update-available row. A modal (the same
//! `widgets::modal::show_modal` skeleton Settings > External Tools… already
//! uses for exactly this shape of dialog) can.

use crate::lsp_manager::{LatestVersionResult, LspManagerState};
use crate::lsp_settings::LspSettings;
use crate::widgets::modal::show_modal;
use crate::widgets::settings_card::{self, Status};
use std::path::{Path, PathBuf};

use fg_extension::{HostRuntime, LanguageServerContribution, ServerInstallHandle, ServerStartContext};
use fg_i18n::{msg, t};

/// A server that is looked for by its name: the dialog says where it is found,
/// and takes a path for when it is not.
struct ProvidedServer {
    server: LanguageServerContribution,
    /// What it starts from when no path is configured, as the extension
    /// resolved it for the project open when the dialog opened: a path inside
    /// the project's environment, or the bare name to look up on `PATH`.
    default_binary: PathBuf,
    /// Whether that is one the project has itself, which goes before the copy
    /// FoxGarden installed.
    is_projects_own: bool,
}

/// Dialog-open flag plus the background install/update-check machinery it
/// drives. Lives on `FoxGardenApp` (not in `MenuBarState`) for the same
/// reason `StaticAnalysisState` does: it's the feature's own state, and the
/// menu only asks for it to be opened.
#[derive(Default)]
pub struct LspServersState {
    settings_open: bool,
    pub manager: LspManagerState,
    /// The last "Check for Updates" answer per server, for display only —
    /// session-only and never persisted, since Install always installs a
    /// specific chosen version rather than silently tracking whatever is
    /// newest (see `ServerInstall::version`).
    latest_versions: std::collections::HashMap<String, LatestVersionResult>,
    /// Every server with an installer, kept from `open_settings` so the
    /// dialog and the status bar can name them without the registry.
    installers: Vec<ServerInstallHandle>,
    /// Servers whose last finished runtime scan came up empty — shown beside
    /// the runtime home field, since that's the field it's about. A server
    /// is absent before any scan has finished, so nothing is claimed until
    /// one has.
    no_runtime_found: std::collections::HashSet<String>,
    /// The open project's own declared Java release, read when the dialog
    /// opens. Display only — `lsp_state` detects this itself for the session
    /// it configures; showing it here is what makes "why is this linted as
    /// Java 8?" answerable without guessing.
    project_release: Option<fg_core::ProjectRelease>,
    /// The registry's runtime inventories, kept from `open_settings` so the
    /// "Detect" button can scan on a background thread without the registry.
    runtimes: Vec<fg_extension::RuntimeHandle>,
    /// Every server that declares a program to look for, with an installer or not.
    provided: Vec<ProvidedServer>,
    /// The languages each server is for, by their names.
    languages_of: std::collections::HashMap<String, String>,
    /// The id of the server the uninstall confirmation asks about.
    confirm_uninstall: Option<String>,
}

impl LspServersState {
    /// Opens the dialog, and — for each server whose runtime home isn't
    /// configured yet — starts the background scan that fills that field in,
    /// so it's already populated by the time the user reads down to it
    /// instead of sitting empty with the server's requirement stated above
    /// it.
    pub fn open_settings(
        &mut self,
        settings: &LspSettings,
        project_root: Option<&std::path::Path>,
        languages: &fg_extension::Registry,
    ) {
        self.settings_open = true;
        self.runtimes = languages.runtimes();
        self.installers = languages.server_installs();
        let context = ServerStartContext {
            project_root: project_root.map(Path::to_path_buf),
            ..ServerStartContext::default()
        };
        self.provided = languages
            .language_servers()
            .iter()
            .filter(|server| !server.binary_name.is_empty())
            .map(|server| {
                let started = |context: &ServerStartContext| languages.resolve_server_start(&server.id, context)?.ok();
                // Told an installed copy, an extension leaves it aside only for
                // the project's own.
                let installed = ServerStartContext {
                    installed_launcher: Some(PathBuf::from("installed-copy")),
                    ..context.clone()
                };
                let found = started(&context);
                let is_projects_own = match (&found, started(&installed)) {
                    (Some(found), Some(chosen)) => found.binary == chosen.binary && found.args == chosen.args,
                    _ => false,
                };
                ProvidedServer {
                    default_binary: found.map_or_else(|| PathBuf::from(&server.binary_name), |started| started.binary),
                    is_projects_own,
                    server: server.clone(),
                }
            })
            .collect();
        self.languages_of = languages
            .language_servers()
            .iter()
            .map(|server| {
                let names = server.language_ids.iter().filter_map(|id| languages.language(id));
                let names: Vec<&str> = names.map(|language| language.language.display_name.as_str()).collect();
                (server.id.clone(), names.join(", "))
            })
            .collect();
        for installer in &self.installers {
            if let Some(host) = &installer.server.host_runtime
                && settings.runtime_home_for(installer.id()).trim().is_empty()
            {
                self.manager.detect_runtime_home(installer.id(), host.clone(), self.runtimes.clone());
            }
        }
        self.project_release = project_root.and_then(|root| languages.project_release(root));
    }

    /// Records a finished update check — called from `FoxGardenApp::ui`'s
    /// own per-frame poll of `self.lsp_servers.manager`.
    pub fn record_latest_version(&mut self, server_id: String, result: LatestVersionResult) {
        self.latest_versions.insert(server_id, result);
    }

    /// The servers the dialog offers to install; empty until it has been
    /// opened once.
    pub fn installers(&self) -> &[ServerInstallHandle] {
        &self.installers
    }

    /// Records a finished runtime scan — `FoxGardenApp::ui` writes the found
    /// path into the server's `LspSettings` runtime home itself and passes
    /// on only whether there was one.
    pub fn record_runtime_detection(&mut self, server_id: String, found: bool) {
        if found {
            self.no_runtime_found.remove(&server_id);
        } else {
            self.no_runtime_found.insert(server_id);
        }
    }

    /// Starts the install of `server`, with those that come in the same packages.
    fn install(&mut self, server: &ServerInstallHandle) {
        let companions = self.companions(server);
        self.manager.install(server.clone(), companions, server.install.version.clone());
    }

    /// The servers installed in the same packages as `server`.
    fn companions(&self, server: &ServerInstallHandle) -> Vec<ServerInstallHandle> {
        self.installers
            .iter()
            .filter(|other| other.folder_name() == server.folder_name() && other.id() != server.id())
            .cloned()
            .collect()
    }

    /// Has the installed copy of `server`, every version of it, deleted once it no
    /// longer runs, and returns the ids of those that go with it, its own among them.
    fn uninstall(&mut self, server: &ServerInstallHandle, settings: &mut LspSettings) -> Vec<String> {
        let folders = self.manager.installed_folders(server);
        let ids: Vec<String> =
            std::iter::once(server).chain(&self.companions(server)).map(|server| server.id().to_string()).collect();
        settings.forget_installed(&ids, &folders);
        self.manager.remove(server, folders);
        ids
    }

    /// Has the versions of a server that was just installed anew deleted, other
    /// than those a server is still set to start from.
    pub fn remove_old_versions(&mut self, server_id: &str, settings: &LspSettings) {
        let Some(server) = self.installers.iter().find(|server| server.id() == server_id).cloned() else {
            return;
        };
        let mut folders = self.manager.old_folders(&server);
        folders.retain(|folder| !settings.starts_from(folder));
        self.manager.remove(&server, folders);
    }

    fn latest_version(&self, server_id: &str) -> Option<&LatestVersionResult> {
        self.latest_versions.get(server_id)
    }
}

/// Settings > Language Servers… — the master switch, then one section per
/// server: install/update controls, live install progress, and the binary
/// path the running server is launched from. Returns the ids of the servers
/// that were uninstalled in it.
pub fn show_settings(ui: &mut egui::Ui, state: &mut LspServersState, settings: &mut LspSettings) -> Vec<String> {
    let outcome = show_modal(ui, "lsp_servers_dialog", t().lsp.heading, state.settings_open.then_some(()), |ui, ()| {
        ui.set_min_width(560.0);
        ui.checkbox(&mut settings.enabled, egui::RichText::new(t().lsp.use_servers).strong());
        ui.weak(t().lsp.intro);
        settings_card::fields(ui, "lsp_limits", |ui| {
            show_memory_limit(ui, &mut settings.memory_limit_mb);
            if crate::tied_child::LIMITS_CORES {
                show_cores(ui, &mut settings.cores);
            }
        });
        ui.add_space(8.0);

        for server in state.installers.clone() {
            show_server_section(ui, state, settings, &server);
        }
        for provided in state.provided.iter().filter(|provided| provided.server.install.is_none()) {
            show_provided_section(ui, state, settings, provided);
        }

        ui.button(t().common.close).clicked()
    });
    if let Some((close_clicked, dismissed)) = outcome
        && (close_clicked || dismissed)
        && state.confirm_uninstall.is_none()
    {
        state.settings_open = false;
    }
    show_uninstall_confirm(ui, state, settings)
}

/// Asks whether to uninstall the server its button was clicked on, and does so.
/// Returns the ids of those that went.
fn show_uninstall_confirm(ui: &mut egui::Ui, state: &mut LspServersState, settings: &mut LspSettings) -> Vec<String> {
    let server = state
        .confirm_uninstall
        .as_ref()
        .and_then(|id| state.installers.iter().find(|server| server.id() == id))
        .cloned();
    let title = server.as_ref().map(|server| msg::uninstall_extension(server.display_name())).unwrap_or_default();
    let outcome = show_modal(ui, "lsp_server_uninstall_confirm", &title, server.as_ref(), |ui, server| {
        ui.label(t().lsp.uninstall_body);
        let others: Vec<String> = state.companions(server).iter().map(|other| other.display_name().to_string()).collect();
        if !others.is_empty() {
            ui.label(msg::also_uninstalls(&others.join(", ")));
        }
        ui.horizontal(|ui| {
            let confirmed = ui.button(t().extensions.uninstall.trim_end_matches('…')).clicked();
            let cancelled = ui.button(t().common.cancel).clicked();
            (confirmed, cancelled)
        })
        .inner
    });
    let (Some(server), Some(((confirmed, cancelled), dismissed))) = (server, outcome) else {
        return Vec::new();
    };
    if confirmed || cancelled || dismissed {
        state.confirm_uninstall = None;
    }
    if confirmed { state.uninstall(&server, settings) } else { Vec::new() }
}

/// The most memory one server may use, in steps of a quarter of a gigabyte.
fn show_memory_limit(ui: &mut egui::Ui, limit_mb: &mut u32) {
    let label = ui.label(t().lsp.memory_limit).on_hover_text(t().lsp.memory_limit_hint);
    let value = egui::DragValue::new(limit_mb)
        .range(0..=1024 * 1024)
        .speed(64.0)
        // While it is being typed too, it would stop a server at `2` of `2048`.
        .update_while_editing(false)
        .custom_formatter(|value, _| if value == 0.0 { t().lsp.no_memory_limit.to_string() } else { format!("{value:.0} MB") })
        .custom_parser(|text| match text.trim() {
            text if text == t().lsp.no_memory_limit => Some(0.0),
            text => text.trim_end_matches(|c: char| !c.is_ascii_digit()).trim().parse().ok(),
        });
    ui.add(value).labelled_by(label.id).on_hover_text(t().lsp.memory_limit_hint);
    ui.end_row();
}

/// How many processor cores one server may use. A list rather than a field to drag
/// in: each other number restarts the servers.
fn show_cores(ui: &mut egui::Ui, cores: &mut u32) {
    let there_are = std::thread::available_parallelism().map_or(1, |there_are| there_are.get() as u32);
    let text = |cores: u32| if cores == 0 { t().lsp.all_cores.to_string() } else { cores.to_string() };
    let label = ui.label(t().lsp.cores).on_hover_text(t().lsp.cores_hint);
    let shown = egui::ComboBox::from_id_salt("lsp_cores").selected_text(text(*cores)).show_ui(ui, |ui| {
        for choice in [0, 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64].into_iter().filter(|choice| *choice < there_are) {
            ui.selectable_value(cores, choice, text(choice));
        }
    });
    shown.response.labelled_by(label.id).on_hover_text(t().lsp.cores_hint);
    ui.end_row();
}

/// One server's whole card. Kept as a single function rather than split
/// per-row because the pieces are genuinely coupled: which install button
/// to show depends on the installed version, which update button to show
/// depends on the last check's result, and both are disabled by the same
/// in-flight job.
fn show_server_section(ui: &mut egui::Ui, state: &mut LspServersState, settings: &mut LspSettings, server: &ServerInstallHandle) {
    // Copied out before the rows below borrow `settings` mutably for the
    // path field — the buttons only need to *read* these.
    let installed_version = settings.fields_for(server.id()).1.clone();
    let installing = state.manager.installing(server.id());
    let removing = state.manager.removing(server);
    let place = place_of(state, settings, server.id());
    let status = match &place {
        _ if installing => Status::Busy(t().install.installing.to_string()),
        _ if removing => Status::Busy(t().lsp.removing.to_string()),
        Place::Found(_) if installed_version.is_empty() => Status::Ready(t().lsp.on_this_computer.to_string()),
        Place::Found(_) => Status::Ready(msg::installed_version(&installed_version)),
        Place::Missing | Place::Nowhere(_) => Status::Missing(t().common.not_installed.to_string()),
    };
    let languages = state.languages_of.get(server.id()).cloned().unwrap_or_default();
    settings_card::show(ui, server.display_name(), &languages, Some(status), |ui| {
        ui.weak(&server.install.note);
        show_place(ui, &place);

        ui.horizontal_wrapped(|ui| {
            let install_label = if installed_version.is_empty() {
                t().install.install
            } else {
                t().install.reinstall
            };
            if ui
                .add_enabled(!installing && !removing, egui::Button::new(install_label))
                .on_hover_text(msg::installs_from(
                    server.display_name(),
                    &server.install.version,
                    &server.install.github_repo,
                ))
                .clicked()
            {
                state.install(server);
            }
            if !installed_version.is_empty()
                && ui
                    .add_enabled(!installing && !removing, egui::Button::new(t().extensions.uninstall))
                    .clicked()
            {
                state.confirm_uninstall = Some(server.id().to_string());
            }

            let checking = state.manager.checking(server.id());
            if ui
                .add_enabled(
                    !checking,
                    egui::Button::new(if checking {
                        t().install.checking
                    } else {
                        t().install.check_for_updates
                    }),
                )
                .clicked()
            {
                state.manager.check_latest(server.clone());
            }

            // `install` can only ever install the version this FoxGarden build
            // pins (`ServerInstall::version`'s own doc comment) — so a newer upstream version is reported for
            // awareness only, never as a clickable update that would just fail.
            match state.latest_version(server.id()) {
                Some(Ok(latest)) if *latest == server.install.version => {
                    ui.weak(t().lsp.up_to_date);
                }
                Some(Ok(latest)) => {
                    ui.weak(msg::available_upstream(latest));
                }
                Some(Err(error)) => {
                    ui.weak(msg::update_check_failed(&error.to_string()));
                }
                None => {}
            }
        });

        // A jdt.ls build runs for minutes; a bare "Installing…" would look
        // indistinguishable from a hang, so whatever step it's on gets its own
        // line, with the spinner of the card as the "still moving" signal.
        if let Some(status) = state.manager.status(server.id()) {
            ui.label(status);
        }

        let no_runtime = server.server.host_runtime.as_ref().filter(|_| {
            state.no_runtime_found.contains(server.id()) && settings.runtime_home_for(server.id()).trim().is_empty()
        });
        let is_wrong = matches!(place, Place::Nowhere(_)) || no_runtime.is_some();
        show_advanced(ui, server.id(), is_wrong, |ui| {
            let provided = state.provided.iter().find(|provided| provided.server.id == server.id());
            let hint = provided.map_or(t().lsp.binary_hint, |provided| provided.server.binary_name.as_str());
            show_binary_field(ui, settings, server.id(), hint);
            if let Some(host) = &server.server.host_runtime {
                show_runtime_fields(ui, state, settings, server.id(), host);
            }
        });
        if let Some(host) = no_runtime {
            ui.weak(&host.none_found);
        }
    });
}

/// The runtime a server runs on, and the release the project targets. The server
/// may need pointing at one that isn't the machine's default — an sdkman/asdf-
/// managed install that isn't the active one. Empty auto-detects, same as
/// leaving it unset.
fn show_runtime_fields(ui: &mut egui::Ui, state: &mut LspServersState, settings: &mut LspSettings, server_id: &str, host: &HostRuntime) {
    let label = ui.label(&host.home_label).on_hover_text(&host.note);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let detecting = state.manager.detecting_runtime_home(server_id);
        if ui
            .add_enabled(!detecting, egui::Button::new(t().lsp.detect))
            .on_hover_text(t().lsp.detect_hint)
            .clicked()
        {
            state.manager.detect_runtime_home(server_id, host.clone(), state.runtimes.clone());
        }
        if detecting {
            ui.spinner();
        }
        ui.add(
            egui::TextEdit::singleline(settings.runtime_home_mut(server_id))
                .id_salt(("lsp_runtime_home", server_id))
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id);
    });
    ui.end_row();
    // What the project itself targets, which is a different question
    // from which runtime the server runs on: the server may need 21
    // while the code targets 8. `lsp_state` hands the server every
    // installed runtime and marks this one its default, so diagnostics
    // match the project's own compiler rather than the server's runtime.
    ui.label(t().lsp.project_release).on_hover_text(t().lsp.project_release_hover);
    match &state.project_release {
        Some(release) => ui.label(msg::release_declared(&release.major.to_string(), &release.file, &release.setting)),
        None => ui.weak(t().lsp.project_release_undeclared),
    };
    ui.end_row();
}

/// A server found rather than installed: its name, where it was found (or that
/// it was not), and the path field that overrides the search.
fn show_provided_section(ui: &mut egui::Ui, state: &LspServersState, settings: &mut LspSettings, provided: &ProvidedServer) {
    let server = &provided.server;
    let place = place_of(state, settings, &server.id);
    let status = match &place {
        Place::Found(_) => Status::Ready(t().lsp.on_this_computer.to_string()),
        Place::Missing | Place::Nowhere(_) => Status::Missing(t().common.not_installed.to_string()),
    };
    let languages = state.languages_of.get(&server.id).map_or("", String::as_str);
    settings_card::show(ui, &server.display_name, languages, Some(status), |ui| {
        show_place(ui, &place);
        if matches!(place, Place::Missing) {
            ui.weak(msg::server_not_found(&server.binary_name));
        }
        show_advanced(ui, &server.id, matches!(place, Place::Nowhere(_)), |ui| {
            show_binary_field(ui, settings, &server.id, &server.binary_name);
        });
    });
}

/// What few need, folded away; open where something in it `is_wrong`.
fn show_advanced(ui: &mut egui::Ui, server_id: &str, is_wrong: bool, rows: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(t().lsp.advanced)
        .id_salt(("lsp_advanced", server_id))
        .open(is_wrong.then_some(true))
        .show_unindented(ui, |ui| settings_card::fields(ui, ("lsp_fields", server_id), rows));
}

fn show_binary_field(ui: &mut egui::Ui, settings: &mut LspSettings, server_id: &str, hint: &str) {
    settings_card::path_field(ui, ("lsp_binary_path", server_id), t().lsp.binary, hint, settings.fields_for(server_id).0);
}

/// Where the program of a server is.
enum Place {
    Found(PathBuf),
    /// The path in the settings leads to no file.
    Nowhere(String),
    Missing,
}

fn place_of(state: &LspServersState, settings: &LspSettings, server_id: &str) -> Place {
    let configured = settings.binary_for(server_id).trim();
    if !configured.is_empty() {
        return find_program(Path::new(configured)).map_or_else(|| Place::Nowhere(configured.to_string()), Place::Found);
    }
    let Some(provided) = state.provided.iter().find(|provided| provided.server.id == server_id) else {
        return Place::Missing;
    };
    let installed = settings.installed_launcher(server_id).filter(|_| !provided.is_projects_own);
    find_program(&installed.unwrap_or_else(|| provided.default_binary.clone())).map_or(Place::Missing, Place::Found)
}

fn show_place(ui: &mut egui::Ui, place: &Place) {
    match place {
        Place::Found(program) => {
            ui.add(egui::Label::new(egui::RichText::new(msg::server_found_at(&program.display().to_string())).weak()).truncate());
        }
        Place::Nowhere(path) => {
            ui.colored_label(ui.visuals().error_fg_color, msg::no_program_at(path));
        }
        Place::Missing => {}
    }
}

/// The file `program` names: itself when it is a path to one, else the first
/// match on `PATH` (with the executable suffixes Windows adds).
fn find_program(program: &Path) -> Option<PathBuf> {
    find_program_in(program, std::env::var_os("PATH").as_deref())
}

fn find_program_in(program: &Path, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if program.components().count() > 1 || program.is_absolute() {
        return program.is_file().then(|| program.to_path_buf());
    }
    let suffixes: &[&str] = if cfg!(windows) { &["", ".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(path_var?)
        .flat_map(|dir| suffixes.iter().map(move |suffix| dir.join(format!("{}{suffix}", program.display()))))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
#[path = "lsp_servers_test.rs"]
mod lsp_servers_test;
