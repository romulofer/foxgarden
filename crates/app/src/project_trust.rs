//! Which projects may run code of their own by themselves. A build script, a
//! wrapper (`gradlew`) and a tool out of `node_modules` are programs that came
//! with the project: looking at someone's code must not start them. So the
//! build tool is not asked for the libraries, no language server starts (they
//! import the build), and no linter or formatter runs on save, until the user
//! says that the project is trusted. What the user starts (a build, a run) runs
//! at once, and says so too.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use fg_i18n::t;

const TRUSTED_PROJECTS_KEY: &str = "trusted_projects";

pub struct ProjectTrust {
    trusted: BTreeSet<PathBuf>,
    /// Every project is, in the tests that are about something else.
    trusts_all: bool,
    /// The open project.
    root: Option<PathBuf>,
    /// Whether something of it waits for the answer.
    is_wanted: bool,
    /// Whether the question was put off until it is opened again.
    is_put_off: bool,
}

#[allow(clippy::derivable_impls, reason = "it is not derivable in tests")]
impl Default for ProjectTrust {
    fn default() -> Self {
        Self { trusted: BTreeSet::new(), trusts_all: cfg!(test), root: None, is_wanted: false, is_put_off: false }
    }
}

impl ProjectTrust {
    /// What was stored. Where nothing was yet, the projects `known` from before
    /// there was such a question are trusted: they ran already.
    pub fn restore(storage: &dyn eframe::Storage, known: &[PathBuf]) -> Self {
        let trusted = match storage.get_string(TRUSTED_PROJECTS_KEY) {
            Some(stored) => stored.lines().map(PathBuf::from).collect(),
            None => known.iter().cloned().collect(),
        };
        Self { trusted, ..Self::default() }
    }

    pub fn persist(&self, storage: &mut dyn eframe::Storage) {
        let roots: Vec<_> = self.trusted.iter().map(|root| root.to_string_lossy()).collect();
        storage.set_string(TRUSTED_PROJECTS_KEY, roots.join("\n"));
    }

    /// Whether what `root` brings along may run; also where no project is open.
    pub fn is_trusted(&self, root: Option<&Path>) -> bool {
        self.trusts_all || root.is_none_or(|root| self.trusted.contains(root))
    }

    pub fn trust(&mut self, root: &Path) {
        self.trusted.insert(root.to_path_buf());
    }

    /// Follows which project is open.
    pub fn observe(&mut self, root: Option<&Path>) {
        if self.root.as_deref() != root {
            (self.root, self.is_wanted, self.is_put_off) = (root.map(Path::to_path_buf), false, false);
        }
    }

    /// Something was held back: the question is worth asking.
    pub fn want(&mut self) {
        self.is_wanted = true;
    }

    /// Asks above the editor, once something waits for the answer.
    pub fn show_question(&mut self, ui: &mut egui::Ui) {
        if !self.is_wanted || self.is_put_off || self.is_trusted(self.root.as_deref()) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(t().dialogs.trust_question);
            if ui.button(t().dialogs.trust_project).clicked() {
                self.trusted.extend(self.root.clone());
            }
            if ui.button(t().dialogs.not_now).clicked() {
                self.is_put_off = true;
            }
        });
        ui.separator();
    }

    #[cfg(test)]
    pub fn ask_for_all(&mut self) {
        self.trusts_all = false;
    }
}

#[cfg(test)]
#[path = "project_trust_test.rs"]
mod project_trust_test;
