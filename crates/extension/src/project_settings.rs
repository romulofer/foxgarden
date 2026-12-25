//! Settings of one project rather than of the machine: which JDK builds it,
//! say. An extension declares them, the editor shows them in one dialog and
//! stores the answers in the project's own folder, and the extension reads
//! them back wherever it starts a process for that project.
//!
//! Stored as the object [`PROJECT_SETTINGS_KEY`] of [`PROJECT_CONFIG_FILE`],
//! each setting a string under its id. A setting left at its default is not
//! written, so an absent file, key or id all mean "default". The file travels
//! with the project, so a value may be wrong for this machine (a path that is
//! not there) and whoever reads it must cope.

use crate::{BuildToolId, LocalizedText};

/// The file holding a project's settings, relative to the project root.
pub const PROJECT_CONFIG_FILE: &str = ".foxgarden/project.json";

/// The key of [`PROJECT_CONFIG_FILE`] the settings are under.
pub const PROJECT_SETTINGS_KEY: &str = "settings";

/// One setting an extension offers for a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSettingContribution {
    /// Stable id, also the stored key. Unique across extensions.
    pub id: String,
    /// The build tools the setting means something for; it is offered only in
    /// projects built with one of them.
    pub build_tool_ids: Vec<BuildToolId>,
    /// What the dialog calls it, in as many languages as the extension
    /// translated it into.
    pub label: Vec<LocalizedText>,
    /// A sentence shown under the field. Empty for none.
    pub hint: Vec<LocalizedText>,
    pub kind: ProjectSettingKind,
}

impl ProjectSettingContribution {
    /// The label in `language_tag` (`"pt-BR"`), else the first one, else the
    /// id: an untranslated label beats an unnamed field.
    pub fn label(&self, language_tag: &str) -> &str {
        LocalizedText::pick(&self.label, language_tag).unwrap_or(&self.id)
    }

    /// The hint in `language_tag`, chosen like [`Self::label`].
    pub fn hint(&self, language_tag: &str) -> Option<&str> {
        LocalizedText::pick(&self.hint, language_tag)
    }
}

/// How a setting is edited, and so what its stored string holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectSettingKind {
    /// The home folder of one of the runtimes registered for the kind
    /// `runtime_id` ([`crate::RuntimeContribution::id`]).
    Runtime { runtime_id: String },
    /// The value of one of `options`.
    Choice { options: Vec<ProjectSettingOption> },
    /// A file or folder, absolute or relative to the project root: typed, or
    /// one of those the extension finds for the project
    /// ([`crate::Extension::project_setting_options`]).
    Path,
    /// Free text.
    Text,
}

/// One answer to a [`ProjectSettingKind::Choice`] or a [`ProjectSettingKind::Path`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSettingOption {
    pub value: String,
    /// Empty when the value reads well by itself (`"21"`).
    pub label: Vec<LocalizedText>,
}

impl ProjectSettingOption {
    /// The label in `language_tag`, else the first one, else the value.
    pub fn label(&self, language_tag: &str) -> &str {
        LocalizedText::pick(&self.label, language_tag).unwrap_or(&self.value)
    }
}
