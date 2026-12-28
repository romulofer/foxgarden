//! `PLAN.md` Track 24 Phase 6: the type model behind dot-completion and code
//! generation, answered by whichever extension owns the language rather
//! than by a `match` here.
//!
//! What this replaces is four Java- and Kotlin-shaped modules in this crate
//! — fields, overridable methods, Kotlin members, and resolving a variable's
//! declared type — plus the Java accessor/`toString`/override templates the
//! app used to format itself. None of that is a general editor concern;
//! what is general is "list this type's members after a `.`" and "insert
//! generated members at the end of this type's body".
//!
//! Asks the extensions `providers` holds, handing over the tree the caller
//! already parsed. One language's type model belongs to one extension, so
//! every question takes the first extension that answers rather than
//! merging answers: two extensions listing the same type's members would
//! only list them twice.

use std::path::Path;

use fg_core::Language;
use fg_extension::{CodeGeneration, DebugVariablePath, FreeMember, ImportSite, MemberStep, MemberView, NameSite, ReceiverType, StaticUse, TakenLambda, TypeDeclaration, TypeFields, TypeInUse, TypeMember, WrittenImport};
use tree_sitter::Tree;

use crate::providers::providers;

/// The type whose body `byte` sits in, innermost first.
pub fn enclosing_type(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<TypeDeclaration> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.enclosing_type(language.id(), tree, source, byte))
}

/// The one type `type_name` extends or implements first.
pub fn supertype(tree: &Tree, source: &str, language: Language, type_name: &str) -> Option<String> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.supertype(language.id(), tree, source, type_name))
}

/// Every type `type_name` extends or implements (`Extension::supertypes`).
pub fn supertypes(tree: &Tree, source: &str, language: Language, type_name: &str) -> Vec<ReceiverType> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.supertypes(language.id(), tree, source, type_name))
        .find(|supertypes| !supertypes.is_empty())
        .unwrap_or_default()
}

/// The type `written` stands for in `source` (`Extension::written_type`).
pub fn written_type(tree: &Tree, source: &str, language: Language, written: &str, view: MemberView) -> Option<ReceiverType> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.written_type(language.id(), tree, source, written, view))
}

/// The type of the value at `range`, one a member is called with
/// (`Extension::argument_type`).
pub fn argument_type(tree: &Tree, source: &str, language: Language, range: std::ops::Range<usize>) -> Option<ReceiverType> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.argument_type(language.id(), tree, source, range.clone()))
}

/// The other languages whose types a file of `language` uses
/// (`Extension::languages_read_by`).
pub fn languages_read_by(language: Language) -> Vec<Language> {
    providers().languages_read.get(language.id()).cloned().unwrap_or_default()
}

/// `type_name`'s own members as `view` sees them, in source order, as a file of
/// the language `reader` writes them.
pub fn type_members(
    tree: &Tree,
    source: &str,
    language: Language,
    type_name: &str,
    view: MemberView,
    reader: Language,
) -> Vec<TypeMember> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.type_members(reader.id(), language.id(), tree, source, type_name, view))
        .find(|members| !members.is_empty())
        .unwrap_or_default()
}

/// What is written right before a `.` at `byte`, ending in the word
/// `receiver`, resolves to (`Extension::receiver_type`).
/// `None` for anything that cannot be resolved syntactically, and for every
/// language no extension models.
pub fn receiver_type(tree: &Tree, source: &str, language: Language, byte: usize, receiver: &str) -> Option<ReceiverType> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.receiver_type(language.id(), tree, source, byte, receiver))
}

/// What the word that starts at `byte`, written alone, may be a member of, the
/// nearest first (`Extension::implicit_receivers`).
pub fn implicit_receivers(tree: &Tree, source: &str, language: Language, byte: usize) -> Vec<ReceiverType> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.implicit_receivers(language.id(), tree, source, byte))
        .find(|receivers| !receivers.is_empty())
        .unwrap_or_default()
}

/// What `this` is at `byte` and around it (`Extension::receivers_around`).
pub fn receivers_around(tree: &Tree, source: &str, language: Language, byte: usize) -> Vec<ReceiverType> {
    let extensions = &providers().extensions;
    let mut receivers = extensions.iter().map(|extension| extension.receivers_around(language.id(), tree, source, byte));
    receivers.find(|receivers| !receivers.is_empty()).unwrap_or_default()
}

/// What `type_name` declares for the values of another type
/// (`Extension::member_extensions`).
pub fn member_extensions(tree: &Tree, source: &str, language: Language, type_name: &str) -> Vec<FreeMember> {
    let extensions = &providers().extensions;
    extensions.iter().flat_map(|extension| extension.member_extensions(language.id(), tree, source, type_name)).collect()
}

/// The type of the member `step`, written in a file of the language `reader`,
/// that `type_name` itself declares in `source` (`Extension::member_type`).
pub fn member_type(
    tree: &Tree,
    source: &str,
    language: Language,
    type_name: &str,
    step: &MemberStep,
    reader: Language,
) -> Option<ReceiverType> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.member_type(reader.id(), language.id(), tree, source, type_name, step))
}

/// Whether `member_type` tells more once the types of the values given to `step`
/// are known (`Extension::member_depends_on_arguments`).
pub fn member_depends_on_arguments(tree: &Tree, source: &str, language: Language, type_name: &str, step: &MemberStep) -> bool {
    providers()
        .extensions
        .iter()
        .any(|extension| extension.member_depends_on_arguments(language.id(), tree, source, type_name, step))
}

/// Whether files in `language` declare functions outside of any type
/// (`Contributions::free_member_languages`).
pub fn has_free_members(language: Language) -> bool {
    providers().with_free_members.contains(language.id())
}

/// The functions and properties the file at `path` declares outside of any type
/// (`Extension::free_members`).
pub fn free_members(path: &std::path::Path, tree: &Tree, source: &str, language: Language) -> Vec<FreeMember> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.free_members(language.id(), path, tree, source))
        .find(|members| !members.is_empty())
        .unwrap_or_default()
}

/// Whether `source` may have any `free_members`, told without a parse.
pub fn may_have_free_members(source: &str, language: Language) -> bool {
    has_free_members(language)
        && providers().extensions.iter().all(|extension| extension.may_have_free_members(language.id(), source))
}

/// Whether extensions have completions of their own in `language`
/// (`Contributions::completion_languages`).
pub fn has_completions(language: Language) -> bool {
    providers().with_completions.contains(language.id())
}

/// What the extensions offer where `question` asks, all of them together. Never on
/// the UI thread: an answer may come from another process.
pub fn completions(question: &fg_extension::CompletionQuestion) -> Vec<fg_extension::OfferedCompletion> {
    let extensions = providers().extensions.clone();
    extensions.iter().flat_map(|extension| extension.completions(question).unwrap_or_default()).collect()
}

/// Whether files in `language` are read for the types they declare
/// (`Contributions::declared_type_languages`).
pub fn has_declared_types(language: Language) -> bool {
    providers().with_declared_types.contains(language.id())
}

/// The types the file at `path` declares outside of any other
/// (`Extension::declared_types`).
pub fn declared_types(path: &std::path::Path, source: &str, language: Language) -> Vec<FreeMember> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.declared_types(language.id(), path, source))
        .find(|types| !types.is_empty())
        .unwrap_or_default()
}

/// Where the libraries of the project at `project_root` have their sources
/// (`Extension::library_folders`).
pub fn library_folders(language: Language, project_root: &std::path::Path) -> Vec<std::path::PathBuf> {
    providers().extensions.iter().flat_map(|extension| extension.library_folders(language.id(), project_root)).collect()
}

/// The function a server describes with a completion
/// (`Extension::described_function`).
pub fn described_function(language: Language, described: &str) -> Option<TypeMember> {
    providers().extensions.iter().find_map(|extension| extension.described_function(language.id(), described))
}

/// Whether another language's file has what a type of `language` inherits
/// without a value (`Extension::hands_down_statics`).
pub fn hands_down_statics(language: Language) -> bool {
    providers().extensions.iter().any(|extension| extension.hands_down_statics(language.id()))
}

/// What `source` imports under another name (`Extension::import_aliases`).
pub fn import_aliases(tree: &Tree, source: &str, language: Language) -> Vec<(String, String)> {
    providers().extensions.iter().flat_map(|extension| extension.import_aliases(language.id(), tree, source)).collect()
}

/// The function that `member` is given last, as the type that tells it is
/// declared in `source` (`Extension::declared_lambda`).
pub fn declared_lambda(tree: &Tree, source: &str, language: Language, member: &TypeMember) -> Option<TakenLambda> {
    providers().extensions.iter().find_map(|extension| extension.declared_lambda(language.id(), tree, source, member))
}

/// What the word that starts at `byte` may name of what other files declare
/// (`Extension::name_site`).
pub fn name_site(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<NameSite> {
    providers().extensions.iter().find_map(|extension| extension.name_site(language.id(), tree, source, byte))
}

/// The path of the `import` that `byte` is in, up to there
/// (`Extension::import_site`).
pub fn import_site(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<ImportSite> {
    providers().extensions.iter().find_map(|extension| extension.import_site(language.id(), tree, source, byte))
}

/// Where `source` names types that nothing in it declares
/// (`Extension::types_in_use`).
pub fn types_in_use(tree: &Tree, source: &str, language: Language) -> Vec<TypeInUse> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.types_in_use(language.id(), tree, source))
        .find(|used| !used.is_empty())
        .unwrap_or_default()
}

/// The imports of `source` in their order (`Extension::written_imports`).
pub fn written_imports(tree: &Tree, source: &str, language: Language) -> Vec<WrittenImport> {
    let providers = providers();
    let mut answers = providers.extensions.iter().map(|extension| extension.written_imports(language.id(), tree, source));
    answers.find(|imports| !imports.is_empty()).unwrap_or_default()
}

/// The names in `source` that can be no member of a value of some type around
/// them (`Extension::uses_in_static_code`).
pub fn uses_in_static_code(tree: &Tree, source: &str, language: Language) -> Vec<StaticUse> {
    let providers = providers();
    let mut answers = providers.extensions.iter().map(|extension| extension.uses_in_static_code(language.id(), tree, source));
    answers.find(|uses| !uses.is_empty()).unwrap_or_default()
}

/// Whether the build of the file at `path` makes the type `qualified_name`
/// (`Extension::is_made_by_the_build`).
pub fn is_made_by_the_build(path: &std::path::Path, language: Language, qualified_name: &str) -> bool {
    providers().extensions.iter().any(|extension| extension.is_made_by_the_build(language.id(), path, qualified_name))
}

/// What `this` is in the function that starts at byte `at`
/// (`Extension::this_in_function`).
pub fn this_in_function(tree: &Tree, source: &str, language: Language, at: usize) -> Option<ReceiverType> {
    providers().extensions.iter().find_map(|extension| extension.this_in_function(language.id(), tree, source, at))
}

/// The names for what the word that starts at `byte` declares
/// (`Extension::declared_names`).
pub fn declared_names(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<Vec<String>> {
    providers().extensions.iter().find_map(|extension| extension.declared_names(language.id(), tree, source, byte))
}

/// How a new parameter of the type `type_name` may be written
/// (`Extension::parameter_of_type`).
pub fn parameter_of_type(language: Language, type_name: &str) -> Vec<String> {
    let providers = providers();
    let mut written = providers.extensions.iter().map(|extension| extension.parameter_of_type(language.id(), type_name));
    written.find(|written| !written.is_empty()).unwrap_or_default()
}

/// Which of `types`, a type and those it extends, `member` extends
/// (`Extension::extended_type`).
pub fn extended_type(
    language: Language,
    member: &FreeMember,
    types: &[String],
    up_from: &dyn Fn(&str) -> Vec<String>,
) -> Option<usize> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.extended_type(language.id(), member, types, up_from))
}

/// `member` as a list shows it for a value of `types`
/// (`Extension::extending_member`).
pub fn extending_member(language: Language, member: &FreeMember, types: &[String]) -> Option<TypeMember> {
    providers().extensions.iter().find_map(|extension| extension.extending_member(language.id(), member, types))
}

/// The type of `member`, one of the `free_members` of `source`, for `step`,
/// which is called on a value of `types` (`Extension::free_member_type`).
pub fn free_member_type(
    tree: &Tree,
    source: &str,
    language: Language,
    member: &FreeMember,
    step: &MemberStep,
    types: &[String],
) -> Option<ReceiverType> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.free_member_type(language.id(), tree, source, member, step, types))
}

/// Whether `free_member_type` tells more once the types of the values given to
/// `step` are known (`Extension::free_member_depends_on_arguments`).
pub fn free_member_depends_on_arguments(tree: &Tree, source: &str, language: Language, member: &FreeMember, step: &MemberStep) -> bool {
    providers()
        .extensions
        .iter()
        .any(|extension| extension.free_member_depends_on_arguments(language.id(), tree, source, member, step))
}

/// How a debugger paused at `paused_byte` gets to the variable `byte` is on
/// (`Extension::debug_variable_path`).
pub fn debug_variable_path(tree: &Tree, source: &str, language: Language, byte: usize, paused_byte: usize) -> Option<DebugVariablePath> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.debug_variable_path(language.id(), tree, source, byte, paused_byte))
}

/// The type of `name` when that is how many elements a paused program's value of
/// type `kind` has (`Extension::debug_element_count`).
pub fn debug_element_count(language: Language, kind: &str, elements: usize, name: &str) -> Option<String> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.debug_element_count(language.id(), kind, elements, name))
}

/// Whether any installed extension generates code for `language`.
pub fn generates_code(language: Language) -> bool {
    providers()
        .extensions
        .iter()
        .any(|extension| extension.generates_code(language.id()))
}

/// Every type in the file with fields code generation can use.
pub fn types_with_fields(tree: &Tree, source: &str, language: Language) -> Vec<TypeFields> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.types_with_fields(language.id(), tree, source))
        .find(|types| !types.is_empty())
        .unwrap_or_default()
}

/// The source text `request` asks for, from the extension that generates
/// code for `language`. `None` when none does.
pub fn generate_code(language: Language, request: CodeGeneration<'_>, indent_unit: &str) -> Option<String> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.generate_code(language.id(), request, indent_unit))
}

/// The file extensions `language`'s source files carry, no leading dot —
/// where to look for the file a type of that language is declared in.
pub fn source_file_extensions(language: Language) -> Vec<String> {
    providers()
        .file_extensions
        .get(language.id())
        .cloned()
        .unwrap_or_default()
}

/// The live templates installed extensions offer in `language` files.
pub fn language_snippets(language: Language) -> Vec<fg_extension::Snippet> {
    providers().snippets.get(language.id()).cloned().unwrap_or_default()
}

/// Whether an extension can debug `language` — whether its files get a
/// breakpoint gutter.
pub fn is_debuggable(language: Language) -> bool {
    providers().debuggable.contains(language.id())
}

/// Whether a debugger evaluates expressions in `language`, which a breakpoint's
/// condition and a log point need.
pub fn is_read_by_debugger(language: Language) -> bool {
    providers().read_by_debugger.contains(language.id())
}

/// The paths under which a debugger that does not read `language` looks for the
/// file at `path` in the source folders, its own first.
pub fn debug_source_names(path: &Path, source: &str, language: Language) -> Vec<String> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.debug_source_names(language.id(), path, source))
        .find(|names| !names.is_empty())
        .unwrap_or_default()
}

/// What such a debugger is given in place of the file at `path`
/// (`Extension::debug_stand_in`).
pub fn debug_stand_in(path: &Path, source: &str, language: Language) -> Option<String> {
    providers().extensions.iter().find_map(|extension| extension.debug_stand_in(language.id(), path, source))
}

/// What the debugger's variable `name`, in code in `language`, is shown as;
/// `None` when it is not to be shown.
pub fn debug_variable_name(name: String, language: Language) -> Option<String> {
    let shown = providers().extensions.iter().find_map(|extension| extension.debug_variable_name(language.id(), &name));
    Some(shown.unwrap_or(name)).filter(|name| !name.is_empty())
}

/// The field that has the value of a variable of the type `kind`, where the
/// compiler of `language` put it into an object of its own.
pub fn debug_held_field(kind: &str, language: Language) -> Option<fg_extension::DebugHeldField> {
    providers().extensions.iter().find_map(|extension| extension.debug_held_field(language.id(), kind))
}

/// Whether an extension treats directories named `name` as source roots.
pub fn is_source_root_dir(name: &str) -> bool {
    providers().source_root_dir_names.iter().any(|root| root == name)
}

/// Whether `command` is a server command whose first argument is a
/// `WorkspaceEdit` for the client to apply.
pub fn is_workspace_edit_command(command: &str) -> bool {
    providers().workspace_edit_commands.iter().any(|known| known == command)
}

/// The icon glyph an extension gave the language of `path`: the extension
/// match first, then the bare-file-name patterns, the order
/// `Registry::language_for_path` uses. The languages of names that go before
/// their extension there (`tsconfig.json`) have that extension's icon.
pub fn file_icon(path: &std::path::Path) -> Option<char> {
    let providers = providers();
    let by_extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .and_then(|ext| {
            // Drawn for every visible tree row every frame: only allocate
            // for the rare upper-case extension.
            if ext.bytes().any(|b| b.is_ascii_uppercase()) {
                providers.icons_by_extension.get(&ext.to_lowercase()).copied()
            } else {
                providers.icons_by_extension.get(ext).copied()
            }
        });
    by_extension.or_else(|| {
        let name = path.file_name()?.to_str()?;
        providers
            .icons_by_filename
            .iter()
            .find(|(pattern, _)| pattern.matches(name))
            .map(|(_, glyph)| *glyph)
    })
}

/// How `language` comments out a line (Ctrl+/). Empty for a language with
/// no comments, or one no extension registered.
pub fn comment_tokens(language: Language) -> fg_extension::CommentTokens {
    providers().comments.get(language.id()).cloned().unwrap_or_default()
}

/// Whether indentation alone tells the blocks of `language`
/// (`Extension::blocks_are_indented`).
pub fn blocks_are_indented(language: Language) -> bool {
    providers().extensions.iter().any(|extension| extension.blocks_are_indented(language.id()))
}

/// The words installed extensions reserve in `language`, for completion.
pub fn language_keywords(language: Language) -> Vec<String> {
    providers().keywords.get(language.id()).cloned().unwrap_or_default()
}

#[cfg(test)]
#[path = "code_model_test.rs"]
mod code_model_test;
