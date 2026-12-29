//! Renaming what is named at the caret: a type of the project by the extension
//! that knows it, anything else by the language server.

use std::path::{Path, PathBuf};

use fg_core::EditorState;
use fg_i18n::msg;
use syntax::IncrementalParser;

use super::FoxGardenApp;
use super::files::handle_rename;
use crate::panels::tabs;
use crate::panels::type_rename::Left;
use crate::type_rename::{Answer, Asked, Planned};
use crate::workspace_edit::{self, Change};

impl FoxGardenApp {
    /// Asks for the name at `char_offset` of the tab in use to become `new_name`.
    pub(super) fn request_rename(&mut self, ctx: &egui::Context, char_offset: usize, new_name: String) {
        let Some(doc) = self.state.active_tab.and_then(|active| self.state.open_tabs.get(active)) else { return };
        let old_name = crate::widgets::editor::identifier_at(&doc.buffer, char_offset);
        let asked = Asked { path: doc.path.clone(), char_offset, new_name };
        self.type_rename.request(ctx, &self.state, asked, &old_name);
    }

    pub(super) fn poll_renames(&mut self, ctx: &egui::Context) {
        match self.type_rename.poll() {
            Some(Answer::Planned(planned)) => self.type_rename_dialog.open(*planned),
            Some(Answer::Failed(err)) => crate::errors::report(&mut self.last_error, msg::failed_to_rename(&err)),
            Some(Answer::NoType(asked)) => {
                if let Some(index) = self.state.find_tab(&asked.path) {
                    self.rename.request(&mut self.state, index, asked.char_offset, &asked.new_name, &mut self.lsp);
                }
            }
            None => {}
        }
        if let Some(Err(err)) = self.rename.poll(ctx, &mut self.state, &mut self.parsers) {
            crate::errors::report(&mut self.last_error, msg::failed_to_rename(&err));
        }
    }

    pub(super) fn answer_type_rename(&mut self, ctx: &egui::Context, left: Left) {
        if let Left::Agreed(planned, renamed) = left {
            let changed = planned.changes(&renamed).and_then(|changes| self.apply_type_rename(ctx, &planned, changes));
            match changed {
                Ok(count) => self.toasts.push_done(msg::type_renamed(&planned.rename.old_name, &planned.new_name, count)),
                Err(err) => crate::errors::report(&mut self.last_error, msg::failed_to_rename(&err)),
            }
            self.tree_refresh_due = Some(ctx.input(|input| input.time));
        }
        self.pending_focus = self.state.active_tab.map(|active| self.state.open_tabs[active].path.clone());
        ctx.request_repaint();
    }

    /// Moves the files and writes `changes` to them, or leaves all as it was. The
    /// tabs without other edits are saved, or the project would not compile.
    fn apply_type_rename(&mut self, ctx: &egui::Context, planned: &Planned, mut changes: Vec<Change>) -> Result<usize, String> {
        workspace_edit::check_unchanged(&changes, &self.state)?;
        let moved = &planned.rename.moved;
        move_files(ctx, moved, &mut self.state, &mut self.parsers)?;
        for change in &mut changes {
            if let Some((_, to)) = moved.iter().find(|(from, _)| *from == change.path) {
                change.path = to.clone();
            }
        }
        let is_clean = |change: &&Change| self.state.find_tab(&change.path).is_some_and(|tab| !self.state.open_tabs[tab].is_dirty());
        let clean: Vec<PathBuf> = changes.iter().filter(is_clean).map(|change| change.path.clone()).collect();
        if let Err(err) = workspace_edit::write_all(ctx, &changes, &mut self.state, &mut self.parsers) {
            let back: Vec<_> = moved.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
            return Err(move_files(ctx, &back, &mut self.state, &mut self.parsers).err().map_or(err.clone(), |also| format!("{err}\n{also}")));
        }
        for path in clean {
            if let Some(tab) = self.state.find_tab(&path) {
                tabs::save_document(ctx, &mut self.state.open_tabs[tab], &mut self.parsers[tab], &mut self.last_error, &self.save_options);
            }
        }
        Ok(changes.len())
    }
}

/// Gives each file its new path, on disk and in its tab, or none of them.
fn move_files(ctx: &egui::Context, moved: &[(PathBuf, PathBuf)], state: &mut EditorState, parsers: &mut [Option<IncrementalParser>]) -> Result<(), String> {
    if let Some((_, taken)) = moved.iter().find(|(from, to)| is_other_file(from, to)) {
        return Err(msg::file_already_exists(&taken.display().to_string()));
    }
    for (done, (from, to)) in moved.iter().enumerate() {
        if let Err(err) = std::fs::rename(from, to) {
            for (from, to) in &moved[..done] {
                let _ = std::fs::rename(to, from);
            }
            return Err(format!("{}: {err}", from.display()));
        }
    }
    for (from, to) in moved {
        handle_rename(state, parsers, from, to);
        crate::widgets::editor::follow_move(ctx, from, to);
    }
    Ok(())
}

/// Whether there is a file at `to` already. One that differs only in its case may
/// be `from` itself.
fn is_other_file(from: &Path, to: &Path) -> bool {
    to.exists() && fg_extension::real_path(from).ok() != fg_extension::real_path(to).ok()
}
