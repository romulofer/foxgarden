//! What each frame takes in of work done elsewhere: on other threads, by
//! language servers, on the disk.

use std::path::PathBuf;

use fg_i18n::msg;

use super::FoxGardenApp;
use crate::app::drafts::DRAFT_INTERVAL_SECONDS;
use crate::app::files::{TREE_REFRESH_DEBOUNCE_SECONDS, sync_watched_dirs};
use crate::panels::bottom_dock::BottomTab;
use crate::panels::{exception_filters, static_analysis, tabs};

impl FoxGardenApp {
    /// Takes in what became of the project since the last frame: another one
    /// opened, files changed on the disk, what its language servers say.
    pub(super) fn follow_project(&mut self, ui: &mut egui::Ui, now: f64, diff_root: &Option<PathBuf>) {
        // Whatever the last session left unsaved in this project: read once,
        // on the frame it's opened (including the restored session's own
        // project at startup), rather than polled. Keyed on its own field,
        // not on `recent_projects`: a restored session's project is already
        // first in that list, so keying on it never read drafts at startup —
        // exactly the crash-recovery case drafts exist for. And read before
        // `write_drafts` below, whose first run would otherwise discard the
        // drafts of every restored (still clean) tab before anyone saw them.
        if let Some(root) = &diff_root
            && self.last_seen_project.as_ref() != Some(root)
        {
            self.last_seen_project = Some(root.clone());
            // One discarded a moment ago may still be there.
            self.drafts.finish();
            self.pending_drafts = fg_core::pending_drafts(root);
            tabs::close_tabs_of_other_projects(&mut self.state, &mut self.parsers, &mut self.pending_close);
        }
        if now - self.drafts_written_at >= DRAFT_INTERVAL_SECONDS {
            self.drafts_written_at = now;
            self.write_drafts();
        }
        // Recorded here rather than at each `open_project` call site (the
        // side panel's own button, the menu, the welcome screen, a restored
        // session): whatever route was taken, this frame sees the result.
        if let Some(root) = &diff_root
            && self.recent_projects.first() != Some(root)
        {
            crate::panels::welcome::remember_project(&mut self.recent_projects, root);
        }

        sync_watched_dirs(&mut self.file_watcher, &mut self.watched_dirs, &self.state);
        let file_events = self.disk_changes.observe(&self.file_event_rx, &self.state);
        let ctx = ui.ctx().clone();
        self.disk_changes.follow(
            &mut self.state,
            &mut self.parsers,
            &mut self.external_conflicts,
            &mut self.externally_deleted,
            &mut self.diff,
            diff_root.as_deref(),
            move || ctx.request_repaint(),
        );
        self.lsp.files_changed_on_disk(&file_events.changed);
        self.config_properties.free_members.files_changed(file_events.changed.keys());
        self.config_properties.type_library.files_changed(file_events.changed.keys());
        self.linting.files_changed(&self.state.languages, file_events.changed.keys());
        // Rebuilding the tree is a full directory walk, and a single
        // external action (a `git checkout`, an unzip) arrives as a burst
        // of individual create/delete events — so the rebuild is deferred
        // until the burst goes quiet rather than run once per event.
        if file_events.tree_changed {
            self.tree_refresh_due = Some(now + TREE_REFRESH_DEBOUNCE_SECONDS);
        }
        if let Some(due) = self.tree_refresh_due
            && now >= due
            && self.tree_refresh_rx.is_none()
            && let Some(root) = self.state.project.as_ref().map(|project| project.root.clone())
        {
            self.tree_refresh_due = None;
            // Walked on a background thread: on a real multi-module project
            // this reads thousands of directory entries, and doing that on
            // the UI thread turns "a file appeared on disk" into a visible
            // stutter.
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(fg_core::Project::open(root));
                ctx.request_repaint();
            });
            self.tree_refresh_rx = Some(rx);
        }
        if let Some(rx) = &self.tree_refresh_rx {
            match rx.try_recv() {
                Ok(Ok(project)) => {
                    self.state.refresh_project_tree(project);
                    self.config_properties.free_members.tree_changed();
                    self.tree_refresh_rx = None;
                }
                Ok(Err(err)) => {
                    crate::errors::report(&mut self.last_error, msg::failed_to_refresh_tree(&err.to_string()));
                    self.tree_refresh_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.tree_refresh_rx = None,
            }
        }
        if self.tree_refresh_due.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(TREE_REFRESH_DEBOUNCE_SECONDS));
        }

        // The process owner only polls channels/child state here; it never
        // waits. This keeps an unavailable or slow external language server
        // completely off the editor's keystroke-to-pixels path.
        //
        // The waker below is handed to every session spawned here, so its
        // reader thread wakes the UI the moment a reply or an unprompted
        // `publishDiagnostics` lands — the alternative is polling a
        // live-but-idle server forever on a timer, which is what
        // `LspState::wants_repaint` used to do.
        let wake = self.lsp_wake.get_or_insert_with(|| {
            let ctx = ui.ctx().clone();
            std::sync::Arc::new(move || ctx.request_repaint())
        });
        let root = self.state.project.as_ref().map(|project| project.root.as_path());
        self.trust.observe(root);
        let is_held_back = !self.trust.is_trusted(root);
        self.lsp.is_held_back = is_held_back;
        if self.config_properties.hold_back(is_held_back) || self.lsp.was_held_back {
            self.trust.want();
        }
        let lsp_errors = self.lsp.sync(
            &self.lsp_settings,
            self.state.project.as_ref().map(|project| project.root.as_path()),
            &mut self.state.open_tabs,
            &self.state.languages,
            wake,
        );
        // One-shot: a lifecycle error not reported now is never seen. Through
        // `errors::report`, so it joins whatever is already showing instead
        // of being dropped, and every server that failed this frame is named.
        for error in lsp_errors {
            crate::errors::report(&mut self.last_error, error);
        }
        // A handshake response or an unprompted `publishDiagnostics` can
        // land on the background reader thread at any time, not just in
        // reply to a keystroke — without this, a session sitting between
        // user input events would have its own replies sit unread in the
        // channel until some unrelated repaint happened to come along.
        if self.lsp.wants_repaint()
            || self.hover.wants_repaint()
            || self.parameter_info.wants_repaint()
            || self.goto_definition.wants_repaint()
            || self.peek.wants_repaint()
            || self.find_references.wants_repaint()
            || self.rename.wants_repaint()
            || self.formatting.wants_repaint()
            || self.code_action_gutter.wants_repaint()
            // The language server's answer and the program's arrival have no
            // waker (the debug adapter's messages do).
            || self.debug_state.is_running()
        {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    /// Takes in an installed profiler and a finished recording.
    pub(super) fn poll_profiler(&mut self) {
        // The profiler's background install finishing (Track 26 Phase 1).
        if let Some(result) = self.archived_tools.poll_install() {
            self.toasts.end_progress();
            match result {
                Ok(installed) => self.toasts.push_done(msg::profiler_installed(&installed.name, &installed.version)),
                Err(err) => crate::errors::report(&mut self.last_error, err),
            }
        }

        // A capture finishing. The panel that opens says how much it holds; the
        // parsed tree is retained in `profiler_state.last_profile`.
        if let Some(result) = self.profiler_state.poll_capture() {
            self.toasts.end_progress();
            match result {
                Ok(_) => {
                    // A fresh capture replaces the tree the old zoom pointed
                    // into, so drop any stale focus and dock the panel open.
                    self.flame_graph.reset();
                    self.bottom_dock.open_tab(BottomTab::Profiler);
                }
                Err(err) => crate::errors::report(&mut self.last_error, err),
            }
        }
    }

    /// Whether something is installed, deleted, looked up or recorded on a thread
    /// that wakes nobody: no input will bring a frame, so one is asked for.
    fn has_background_tools(&self) -> bool {
        self.lsp_servers.manager.busy()
            || self.archived_tools.installing()
            || self.archived_tools.removing()
            || self.profiler_state.is_capturing()
            || self.static_analysis.tool_manager.busy()
    }

    /// Takes in what was done off the UI thread since the last frame.
    pub(super) fn poll_background_work(&mut self, ui: &mut egui::Ui, diff_root: &Option<PathBuf>) {
        for (analyzer_id, result) in self.static_analysis.poll() {
            match result {
                Ok(scan) => {
                    static_analysis::apply_results(&mut self.state, &analyzer_id, &scan.diagnostics);
                    self.lsp.set_analyzer_problems(&analyzer_id, scan.project_root, scan.problems);
                }
                Err(err) => {
                    let name = self.analyzer_name(&analyzer_id);
                    crate::errors::report(&mut self.last_error, msg::analyzer_failed(&name, &err));
                }
            }
        }
        self.config_properties
            .observe(&self.state.languages, self.state.project.as_ref().map(|p| p.root.as_path()));
        self.config_properties.free_members.observe_tabs(&self.state.open_tabs, self.state.active_tab);
        self.config_properties.poll();
        if let Some(problem) = self.config_properties.type_library.take_problem() {
            self.toasts.push(msg::libraries_not_read(&problem));
        }
        self.build_state.poll();
        self.debug_state.reach_server(&mut self.lsp);
        if let Some(adapter) = self.debug_state.adapter() {
            let chosen = exception_filters::chosen(&self.state, adapter);
            self.debug_state.pause_on(&mut self.lsp, &self.state.languages, chosen);
            self.debug_state.list_statics(&mut self.lsp, &self.state.languages);
        }
        self.debug_state.poll(&self.state.languages, self.state.breakpoints());
        if !self.build_state.is_debug_running() {
            self.debug_state.finish();
        }
        self.debug_state.sync_breakpoints(&self.state.languages, self.state.breakpoints());
        self.debug_state.load(self.hover.take_wanted());
        if let Some(project) = &self.state.project {
            self.debug_state.sync_watches(self.state.watches.get(&project.root).map_or(&[], Vec::as_slice));
        }
        for line in self.debug_state.take_output() {
            self.build_state.push_line(line);
        }
        for notice in self.debug_state.take_notices() {
            self.toasts.push(notice);
        }
        if let Some(err) = self.debug_state.take_failure() {
            // Its program would otherwise wait forever for a debugger.
            self.stop_debugging();
            crate::errors::report(&mut self.last_error, err);
        }
        let was_working = self.has_background_tools();
        for (analyzer_id, result) in self.static_analysis.tool_manager.poll_installs() {
            match result {
                Ok(installed) => self.external_tool_paths.apply_installed(&installed),
                Err(err) => {
                    let name = self.analyzer_name(&analyzer_id);
                    crate::errors::report(&mut self.last_error, msg::install_failed(&name, &err));
                }
            }
        }
        for (analyzer_id, result) in self.static_analysis.tool_manager.poll_removals() {
            if let Err(err) = result {
                let name = self.analyzer_name(&analyzer_id);
                crate::errors::report(&mut self.last_error, msg::language_server_removal_failed(&name, &err));
            }
        }
        if let Some((name, err)) = self.archived_tools.poll_removal() {
            crate::errors::report(&mut self.last_error, msg::language_server_removal_failed(&name, &err));
        }
        for (analyzer_id, result) in self.static_analysis.tool_manager.poll_checks() {
            self.static_analysis.record_latest_version(analyzer_id, result);
        }
        // A language-server install runs for minutes (jdt.ls is built from
        // source — see `lsp_manager`'s own header), reporting progress from
        // a background thread with no input event to ride in on, so its
        // dialog needs repaints requested for it the same way `lsp_state`'s
        // own background replies do.
        for (server_id, result) in self.lsp_servers.manager.poll_installs() {
            match result {
                Ok(installed) => {
                    installed.iter().for_each(|installed| self.lsp_settings.apply_installed(installed));
                    self.lsp_servers.remove_old_versions(&server_id, &self.lsp_settings);
                }
                Err(err) => {
                    let name = self
                        .lsp_servers
                        .installers()
                        .iter()
                        .find(|server| server.id() == server_id)
                        .map_or(server_id.as_str(), |server| server.display_name());
                    crate::errors::report(
                        &mut self.last_error,
                        msg::language_server_install_failed(name, &err.to_string()),
                    );
                }
            }
        }
        for (name, err) in self.lsp_servers.manager.poll_removals(|folder| self.lsp.runs_from(folder)) {
            crate::errors::report(&mut self.last_error, msg::language_server_removal_failed(&name, &err));
        }
        for (server, result) in self.lsp_servers.manager.poll_checks() {
            self.lsp_servers.record_latest_version(server, result);
        }
        // A finished runtime scan always wins over what's in the field: it
        // only ever runs because the field was empty when the dialog opened,
        // or because Detect was clicked — which is a direct request to
        // replace whatever is there. A machine with no qualifying install
        // leaves it empty, so the server falls back to its own lookup.
        for (server_id, found) in self.lsp_servers.manager.poll_runtime_detections() {
            if let Some(home) = &found {
                *self.lsp_settings.runtime_home_mut(&server_id) = home.display().to_string();
            }
            // A machine with no qualifying install is reported inside the
            // dialog next to the field itself, not as an app-wide error: the
            // scan runs unprompted whenever the dialog opens empty, and a
            // modal error over the dialog the user just opened would be noise.
            self.lsp_servers.record_runtime_detection(server_id, found.is_some());
        }
        // The one that ended in this frame is still painted as running.
        if was_working || self.has_background_tools() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.diff.poll(&mut self.state);

        self.git_stage.poll_status();
        if let Some(result) = self.git_stage.poll_op() {
            match result {
                // A stage/unstage/commit/push/hunk-(un)stage only ever
                // changes what `git status` would report, never `diff_
                // hunks`/`blame` directly, so a fresh `git_stage.refresh`
                // (not `self.diff.run`) is the only follow-up needed here —
                // plus `refresh_expanded` for whichever row (if any) is
                // currently showing its own hunk breakdown, since a hunk
                // stage/unstage changes exactly that view's own data and
                // shifts every later hunk's index.
                Ok(()) => {
                    if let Some(root) = diff_root.clone() {
                        self.git_stage.refresh(root.clone());
                        self.git_stage.refresh_expanded(root);
                    }
                }
                Err(err) => crate::errors::report(&mut self.last_error, msg::git_operation_failed(&err.to_string())),
            }
        }
        if let Some(result) = self.git_stage.poll_expanded()
            && let Err(err) = result
        {
            crate::errors::report(&mut self.last_error, msg::git_diff_failed(&err.to_string()));
        }
        if let Some(result) = self.git_stage.poll_full_diff()
            && let Err(err) = result
        {
            crate::errors::report(&mut self.last_error, msg::git_diff_failed(&err.to_string()));
        }
    }
}
