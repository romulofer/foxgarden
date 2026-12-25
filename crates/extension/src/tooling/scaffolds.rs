//! New projects.

use super::BuildToolId;

/// One kind of project an extension can scaffold: a build tool and a
/// language, together, because a scaffold is written for the pair (a Maven
/// Kotlin project and a Gradle Kotlin one share neither their build file nor
/// their plugin configuration), and optionally a template, for a pair that
/// can start more than one way (a Gradle Kotlin project, or a multiplatform
/// one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldContribution {
    pub build_tool_id: BuildToolId,
    pub language_id: crate::LanguageId,
    /// Which of the pair's starting points this is. Empty for the pair's
    /// ordinary project, the one the wizard offers first.
    pub template_id: String,
    /// What the wizard calls the template. Empty for the ordinary one, which
    /// the wizard names itself.
    pub template_name: String,
    /// Whether the project has a namespace ([`ScaffoldSpec::namespace`]) for the
    /// wizard to ask for.
    pub has_namespace: bool,
    /// Runtime versions a wizard offers for this target, in the order they
    /// should be listed. Empty means the target has no version to pick.
    pub runtime_versions: Vec<u32>,
    /// A note the wizard shows while this target is selected ("no wrapper is
    /// generated"), in as many languages as the extension translated it into.
    /// Empty for no note.
    pub notes: Vec<LocalizedText>,
    /// What the wizard calls the runtime-version picker ("Java release"). Empty
    /// means the host's generic label.
    pub runtime_label: Vec<LocalizedText>,
}

impl ScaffoldContribution {
    /// The note in `language_tag` (`"pt-BR"`), or the first one when the
    /// extension has none in that language: an untranslated note beats none.
    pub fn note(&self, language_tag: &str) -> Option<&str> {
        LocalizedText::pick(&self.notes, language_tag)
    }

    /// The runtime-version picker's label in `language_tag`, chosen like
    /// [`Self::note`].
    pub fn runtime_label(&self, language_tag: &str) -> Option<&str> {
        LocalizedText::pick(&self.runtime_label, language_tag)
    }
}

/// Text an extension supplies for the interface, in one language. The host has
/// no way to translate an extension's words, so the extension brings its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedText {
    /// The language's tag, as `fg_i18n::Lang::tag` spells it: `"pt-BR"`, `"en-US"`.
    pub language_tag: String,
    pub text: String,
}

impl LocalizedText {
    /// The text in `language_tag`, else the first one, else none.
    pub fn pick<'a>(texts: &'a [LocalizedText], language_tag: &str) -> Option<&'a str> {
        texts
            .iter()
            .find(|t| t.language_tag == language_tag)
            .or_else(|| texts.first())
            .map(|t| t.text.as_str())
    }

    pub fn new(language_tag: &str, text: &str) -> Self {
        Self { language_tag: language_tag.to_string(), text: text.to_string() }
    }
}

/// What a new project is being asked for. Deliberately not Maven's
/// vocabulary: `namespace`/`name` are what every toolchain has some form of
/// (a group id and an artifact id on the JVM), and the extension maps them
/// onto its own build file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScaffoldSpec {
    pub build_tool_id: BuildToolId,
    pub language_id: crate::LanguageId,
    /// The [`ScaffoldContribution::template_id`] asked for; empty for the
    /// pair's ordinary project.
    pub template_id: String,
    /// Reverse-DNS-ish grouping — `com.example`. May be empty.
    pub namespace: String,
    pub name: String,
    /// The runtime release the project should target, when its target
    /// offers a choice.
    pub runtime_version: Option<u32>,
}
