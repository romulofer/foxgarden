//! Each server's slot: whether it can start, starting it, and stopping it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use fg_extension::{Registry, ServerStartContext};

use super::document_sync::{SaveNotice, advertised_sync_kind};
use super::initialize::initialize_params;
use super::requests::{offers, resolves_completions};
use super::{Missing, RetiringSession, RunningSession, SessionConfig, Slot};
use crate::lsp_client::{LspSession, Waker};
use crate::lsp_settings::LspSettings;
use crate::lsp_state::file_watchers::FileWatchers;
use crate::lsp_state::pull_diagnostics::PullDiagnostics;

/// The project's declared runtime release, remembered between frames.
/// `LspState::sync` runs every frame and a config is rebuilt each time, but
/// the answer only changes when a build file does — so it's re-read on a
/// new project root and otherwise at most once every `RECHECK_AFTER`,
/// which picks up an edited `pom.xml` without stat-ing four paths per frame.
#[derive(Default)]
pub(super) struct RuntimeReleaseCache {
    root: Option<PathBuf>,
    release: Option<u32>,
    checked: Option<Instant>,
}

impl RuntimeReleaseCache {
    const RECHECK_AFTER: Duration = Duration::from_secs(2);

    pub(super) fn release_for(&mut self, root: &Path, registry: &Registry) -> Option<u32> {
        let stale =
            self.root.as_deref() != Some(root) || self.checked.is_none_or(|at| at.elapsed() >= Self::RECHECK_AFTER);
        if stale {
            self.root = Some(root.to_path_buf());
            self.release = registry.project_release(root).map(|found| found.major);
            self.checked = Some(Instant::now());
        }
        self.release
    }
}

/// What the extensions tell each server of its project
/// (`Registry::server_settings`), remembered between frames for the reason
/// [`RuntimeReleaseCache`] is: it takes reading the project's files.
#[derive(Default)]
pub(super) struct ServerSettingsCache {
    /// By `ServedRoot::key`.
    by_session: HashMap<String, (PathBuf, Instant, serde_json::Value)>,
}

impl ServerSettingsCache {
    const RECHECK_AFTER: Duration = Duration::from_secs(2);

    pub(super) fn settings_for(&mut self, key: &str, server_id: &str, root: &Path, registry: &Registry) -> serde_json::Value {
        if let Some((known_root, checked, settings)) = self.by_session.get(key)
            && known_root == root
            && checked.elapsed() < Self::RECHECK_AFTER
        {
            return settings.clone();
        }
        let told = registry.server_settings(server_id, root);
        let settings = told
            .iter()
            .filter_map(|text| match serde_json::from_str(text) {
                Ok(settings) => Some(settings),
                Err(error) => {
                    eprintln!("settings for {server_id}: {error}");
                    None
                }
            })
            .reduce(joined)
            .unwrap_or_default();
        self.by_session.insert(key.to_string(), (root.to_path_buf(), Instant::now(), settings.clone()));
        settings
    }
}

/// `first` with what `second` says besides: objects are joined name by name and
/// lists one after the other; of two values for one name the first stays.
pub(super) fn joined(first: serde_json::Value, second: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match (first, second) {
        (Value::Object(mut first), Value::Object(second)) => {
            for (name, value) in second {
                let value = match first.remove(&name) {
                    Some(known) => joined(known, value),
                    None => value,
                };
                first.insert(name, value);
            }
            Value::Object(first)
        }
        (Value::Array(mut first), Value::Array(second)) => {
            first.extend(second);
            Value::Array(first)
        }
        (first, _) => first,
    }
}

/// Whether `server` is turned on and has a program to run, or which of the two is
/// missing. One with no configured
/// path starts from the `binary_name` it declares, looked up on `PATH`; one that
/// declares none (the JVM ones, which are installed) waits for a path.
pub(super) fn startable(
    server: &fg_extension::LanguageServerContribution,
    settings: &LspSettings,
    ctx: &ServerStartContext,
) -> Result<(), Missing> {
    if ctx.configured_binary.trim().is_empty() && server.binary_name.is_empty() {
        Err(Missing::NotInstalled)
    } else if !settings.enabled {
        Err(Missing::TurnedOff)
    } else {
        Ok(())
    }
}

pub(super) fn desired_config(
    server: &fg_extension::LanguageServerContribution,
    settings: &LspSettings,
    root: Option<&Path>,
    needed: bool,
    registry: &Registry,
    ctx: ServerStartContext,
) -> Option<SessionConfig> {
    if !needed || startable(server, settings, &ctx).is_err() {
        return None;
    }
    let root = root?;
    let is_installable = server.install.is_some() && ctx.installed_launcher.is_none();
    let resolved = match registry.resolve_server_start(&server.id, &ctx)? {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {e}", server.display_name);
            return None;
        }
    };
    Some(SessionConfig {
        root: root.to_path_buf(),
        canonical_root: root.to_path_buf(),
        binary: resolved.binary,
        args: resolved.args,
        env: resolved.env,
        initialization_options: resolved.initialization_options,
        settings: serde_json::Value::Null,
        restart_key: resolved.restart_key,
        display_name: server.display_name.clone(),
        language_ids: server.language_ids.clone(),
        is_installable,
        was_uninstalled: false,
        is_optional: false,
        memory_limit_mb: settings.memory_limit_mb,
        cores: settings.cores,
    })
}

pub(super) fn reconcile_slot(
    slot: &mut Slot,
    desired: Option<SessionConfig>,
    server_id: &str,
    display_name: &str,
    retiring: &mut Vec<RetiringSession>,
    errors: &mut Vec<String>,
    wake: &Waker,
) {
    if !slot_matches(slot, desired.as_ref()) {
        retire_slot(std::mem::take(slot), retiring);
    }
    if !matches!(slot, Slot::Empty) {
        poll_slot(slot, errors);
        return;
    }
    let Some(config) = desired else { return };
    match start_session(server_id, display_name, config.clone(), wake) {
        Ok(starting) => *slot = Slot::Starting(starting),
        Err(message) => {
            errors.extend(message);
            *slot = Slot::Failed { config };
        }
    }
}

fn slot_matches(slot: &Slot, desired: Option<&SessionConfig>) -> bool {
    match (slot, desired) {
        (Slot::Empty, None) => true,
        (Slot::Starting(running), Some(config)) => configs_equivalent(&running.config, config),
        (Slot::Ready { config: existing, .. }, Some(config)) => configs_equivalent(existing, config),
        // Another limit is reason enough to try again: it may have been that.
        (Slot::Failed { config: existing, .. }, Some(config)) => {
            configs_equivalent(existing, config) && existing.memory_limit_mb == config.memory_limit_mb
        }
        _ => false,
    }
}

fn configs_equivalent(a: &SessionConfig, b: &SessionConfig) -> bool {
    a.root == b.root
        && a.binary == b.binary
        && a.args == b.args
        && a.env == b.env
        && a.restart_key == b.restart_key
        && a.initialization_options == b.initialization_options
        && a.settings == b.settings
        && a.cores == b.cores
}

pub(super) fn poll_slot(slot: &mut Slot, errors: &mut Vec<String>) {
    match slot {
        Slot::Starting(running) => match running.initialize_rx.try_recv() {
            Ok(Ok(result)) => {
                let sync_kind = advertised_sync_kind(&result);
                let save = SaveNotice::wanted_by(&result);
                let resolves_completions = resolves_completions(&result);
                let offers_signature_help = offers(&result, "signatureHelpProvider");
                let offers_formatting = offers(&result, "documentFormattingProvider");
                let pull_diagnostics = PullDiagnostics::offered_by(&result).map(Box::new);
                if let Err(error) = running.session.initialized(&running.config.settings) {
                    let config = running.config.clone();
                    let message = format!("failed to finish {} initialization: {error}", config.display_name);
                    errors.push(message.clone());
                    *slot = Slot::Failed { config };
                } else {
                    let running = std::mem::replace(slot, Slot::Empty);
                    let Slot::Starting(running) = running else {
                        unreachable!()
                    };
                    *slot = Slot::Ready {
                        config: running.config,
                        session: running.session,
                        open_documents: HashMap::new(),
                        sync_kind,
                        save,
                        resolves_completions,
                        offers_signature_help,
                        offers_formatting,
                        pull_diagnostics,
                        file_watchers: FileWatchers::default(),
                        status_message: None,
                        service_ready: false,
                    };
                }
            }
            Ok(Err(error)) => {
                let config = running.config.clone();
                let message = format!("{} initialization failed: {}", config.display_name, error.message);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
            Err(TryRecvError::Disconnected) => {
                let config = running.config.clone();
                let message = format!("{} exited before initialization completed", config.display_name);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
            Err(TryRecvError::Empty) => {}
        },
        Slot::Ready { config, session, .. } => match session.try_wait() {
            Ok(Some(status)) => {
                let config = config.clone();
                let message = format!("{} exited unexpectedly ({status})", config.display_name);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
            Ok(None) => {}
            Err(error) => {
                let config = config.clone();
                let message = format!("failed to poll {}: {error}", config.display_name);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
        },
        Slot::Empty | Slot::Failed { .. } => {}
    }
}

pub(super) fn retire_slot(slot: Slot, retiring: &mut Vec<RetiringSession>) {
    match slot {
        Slot::Ready { config, mut session, .. } => {
            if let Ok(shutdown_rx) = session.shutdown() {
                retiring.push(RetiringSession {
                    config,
                    session,
                    shutdown_rx,
                    started: Instant::now(),
                });
            }
        }
        Slot::Starting(_) | Slot::Failed { .. } | Slot::Empty => {}
    }
}

/// Starts a server's process and its handshake. An error of `None` is one the
/// user is not told of: the program of a server they uninstalled, or of an
/// optional one, is missing.
pub(super) fn start_session(
    server_id: &str,
    display_name: &str,
    config: SessionConfig,
    wake: &Waker,
) -> Result<RunningSession, Option<String>> {
    let _ = server_id;
    let mut session = LspSession::spawn(&config.binary, &config.args, &config.env, Some(&config.root), config.settings.clone(), config.cores, Arc::clone(wake))
        .map_err(|error| {
            let is_no_news = config.was_uninstalled || config.is_optional;
            let is_told = !(is_no_news && error.kind() == std::io::ErrorKind::NotFound);
            is_told.then(|| spawn_error_message(display_name, &config, &error))
        })?;
    let params = initialize_params(display_name, &config)?;
    let initialize_rx = session
        .initialize(params)
        .map_err(|error| Some(format!("failed to initialize {display_name}: {error}")))?;
    Ok(RunningSession {
        config,
        session,
        initialize_rx,
    })
}

/// What the user is told when a server's process could not be spawned. A
/// missing program is the expected case for a server that is looked for by
/// its name, so it says what to do instead of showing the OS error.
pub(super) fn spawn_error_message(display_name: &str, config: &SessionConfig, error: &std::io::Error) -> String {
    let binary = config.binary.display().to_string();
    if error.kind() != std::io::ErrorKind::NotFound {
        format!("failed to start {display_name} at {binary}: {error}")
    } else if config.is_installable {
        fg_i18n::msg::language_server_not_installed(display_name, &binary)
    } else {
        fg_i18n::msg::language_server_not_found(display_name, &binary)
    }
}
