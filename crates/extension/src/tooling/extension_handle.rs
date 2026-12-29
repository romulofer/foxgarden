//! An extension as the editor's other crates hold it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::build_tool_handle::BuildToolHandle;
use super::{ConfigProperty, Counterpart, FetchText, FileDiagnostic, HttpRoute, LibrarySearch, ProjectFix, ProjectRelease, RunTarget};
use crate::{
    Capability, CodeGeneration, Extension, FileComponents, LanguageId, MemberStep, MemberView, ReceiverType, TypeDeclaration, TypeFields,
    TypeMember,
};

/// One extension, reachable without naming a particular build tool — for the
/// project-wide questions (what release does this project target, which
/// configuration keys does it have) that are not a build tool's own.
///
/// Clonable and `Send` for the same reason [`BuildToolHandle`] is: these
/// answers come from scans that belong on a background thread, which cannot
/// borrow the registry.
#[derive(Clone)]
pub struct ExtensionHandle {
    pub id: Arc<str>,
    extension: Arc<dyn Extension>,
}

impl std::fmt::Debug for ExtensionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtensionHandle").field("id", &self.id).finish_non_exhaustive()
    }
}

impl ExtensionHandle {
    pub(crate) fn new(id: Arc<str>, extension: Arc<dyn Extension>) -> Self {
        Self { id, extension }
    }

    /// The release this project declares, or `None` when this extension
    /// recognizes nothing about the project.
    pub fn project_release(&self, project_root: &Path) -> Option<ProjectRelease> {
        self.extension.project_release(project_root)
    }

    /// The source set `file` belongs to, if this extension has one for it.
    pub fn source_set(&self, project_root: &Path, file: &Path) -> Option<String> {
        self.extension.source_set(project_root, file)
    }

    /// The problems this extension finds in `file`, whose text is `source`.
    pub fn file_diagnostics(&self, project_root: &Path, file: &Path, source: &str) -> Vec<FileDiagnostic> {
        self.extension.file_diagnostics(project_root, file, source)
    }

    /// The declarations that stand for the one at `byte` in `file`.
    pub fn counterparts(&self, project_root: &Path, file: &Path, source: &str, byte: usize) -> Vec<Counterpart> {
        self.extension.counterparts(project_root, file, source, byte)
    }

    /// Declarations the identifier at `byte` in `file` may refer to.
    pub fn definitions(&self, project_root: &Path, file: &Path, source: &str, byte: usize) -> Vec<Counterpart> {
        self.extension.definitions(project_root, file, source, byte)
    }

    /// Project files to change for the error at `byte` in `file` to go away.
    pub fn project_fixes(&self, language_id: &str, project_root: &Path, file: &Path, source: &str, byte: usize) -> Vec<ProjectFix> {
        self.extension.project_fixes(language_id, project_root, file, source, byte)
    }

    /// A search for the library of the name at `byte`, by an extension that may
    /// use the network.
    pub fn library_search(
        &self,
        language_id: &str,
        project_root: &Path,
        file: &Path,
        source: &str,
        byte: usize,
    ) -> Option<LibrarySearch> {
        let may = self.extension.capabilities().contains(&Capability::DownloadFile);
        may.then(|| self.extension.library_search(language_id, project_root, file, source, byte))?
    }

    /// What would add each library `search` finds.
    pub fn found_libraries(&self, search: &LibrarySearch, fetch: &FetchText) -> Result<Vec<ProjectFix>, String> {
        self.extension.found_libraries(search, fetch)
    }

    /// `text`, the current text of `fix.file`, with `fix` applied.
    pub fn apply_project_fix(&self, fix: &ProjectFix, text: &str) -> Option<String> {
        self.extension.apply_project_fix(fix, text)
    }

    /// Whether a language server's diagnostic is known to be wrong for `file`.
    pub fn is_spurious_server_diagnostic(&self, project_root: &Path, file: &Path, code: &str, message: &str) -> bool {
        self.extension.is_spurious_server_diagnostic(project_root, file, code, message)
    }

    /// The lines of `source` that declare something with counterparts.
    pub fn counterpart_lines(&self, source: &str) -> Vec<usize> {
        self.extension.counterpart_lines(source)
    }

    /// Every runnable entry point in an already-parsed file.
    pub fn run_targets(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        file: &Path,
    ) -> Vec<RunTarget> {
        self.extension.run_targets(language_id, tree, source, file)
    }

    /// The tasks a build's own file declares.
    pub fn task_targets(&self, file: &Path, source: &str) -> Vec<RunTarget> {
        self.extension.task_targets(file, source)
    }

    /// The filter that runs every test in `file`, whose markers are `targets`.
    pub fn file_test_filter(&self, file: &Path, targets: &[RunTarget]) -> Option<String> {
        self.extension.file_test_filter(file, targets)
    }

    /// Every HTTP route declared in an already-parsed file.
    pub fn components(&self, language_id: &str, path: &Path, tree: &tree_sitter::Tree, source: &str) -> FileComponents {
        self.extension.components(language_id, path, tree, source)
    }

    pub fn http_routes(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<HttpRoute> {
        self.extension.http_routes(language_id, tree, source)
    }

    /// The type whose body `byte` sits in.
    pub fn enclosing_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<TypeDeclaration> {
        self.extension.enclosing_type(language_id, tree, source, byte)
    }

    /// How a debugger paused at `paused_byte` gets to the variable `byte` is on.
    pub fn debug_variable_path(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
        paused_byte: usize,
    ) -> Option<crate::DebugVariablePath> {
        self.extension.debug_variable_path(language_id, tree, source, byte, paused_byte)
    }

    /// The type of `name` when that is how many elements a value of type `kind`
    /// has.
    pub fn debug_element_count(&self, language_id: &str, kind: &str, elements: usize, name: &str) -> Option<String> {
        self.extension.debug_element_count(language_id, kind, elements, name)
    }

    /// The paths under which a debug adapter that does not read `language_id`
    /// looks for the file at `path`, its own first.
    pub fn debug_source_names(&self, language_id: &str, path: &Path, source: &str) -> Vec<String> {
        self.extension.debug_source_names(language_id, path, source)
    }

    /// What such an adapter is given in place of the file at `path`.
    pub fn debug_stand_in(&self, language_id: &str, path: &Path, source: &str) -> Option<String> {
        self.extension.debug_stand_in(language_id, path, source)
    }

    /// The field that has the value of a variable of the type `kind`, where the
    /// compiler put it into an object of its own.
    pub fn debug_held_field(&self, language_id: &str, kind: &str) -> Option<crate::DebugHeldField> {
        self.extension.debug_held_field(language_id, kind)
    }

    /// What the debugger's variable `name` is shown as, empty for not at all.
    pub fn debug_variable_name(&self, language_id: &str, name: &str) -> Option<String> {
        self.extension.debug_variable_name(language_id, name)
    }

    /// The one type `type_name` extends or implements first.
    pub fn supertype(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, type_name: &str) -> Option<String> {
        self.extension.supertype(language_id, tree, source, type_name)
    }

    /// Every type `type_name` extends or implements.
    pub fn supertypes(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, type_name: &str) -> Vec<ReceiverType> {
        self.extension.supertypes(language_id, tree, source, type_name)
    }

    /// The type of the value at `range`, given to a call.
    pub fn argument_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        range: std::ops::Range<usize>,
    ) -> Option<ReceiverType> {
        self.extension.argument_type(language_id, tree, source, range)
    }

    /// What the word that starts at `byte`, written alone, may be a member of.
    pub fn implicit_receivers(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Vec<ReceiverType> {
        self.extension.implicit_receivers(language_id, tree, source, byte)
    }

    pub fn receivers_around(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Vec<ReceiverType> {
        self.extension.receivers_around(language_id, tree, source, byte)
    }

    pub fn member_extensions(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, type_name: &str) -> Vec<crate::FreeMember> {
        self.extension.member_extensions(language_id, tree, source, type_name)
    }

    /// What the call whose arguments start at `start` may be of.
    pub fn call_targets(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, start: usize) -> Vec<crate::CallTarget> {
        self.extension.call_targets(language_id, tree, source, start)
    }

    /// What the word or operator that starts at `byte` may name of what extends
    /// a type.
    pub fn extension_targets(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Vec<Vec<crate::CallTarget>> {
        self.extension.extension_targets(language_id, tree, source, byte)
    }

    /// [`Extension::argument_name`]
    pub fn argument_name<'a>(&self, language_id: &str, argument: &'a str) -> Option<&'a str> {
        self.extension.argument_name(language_id, argument)
    }

    /// [`Extension::is_misread`]
    pub fn is_misread(&self, language_id: &str, source: &str, error: std::ops::Range<usize>) -> bool {
        self.extension.is_misread(language_id, source, error)
    }

    /// [`Extension::is_made_by_the_build`]
    pub fn is_made_by_the_build(&self, language_id: &str, path: &Path, qualified_name: &str) -> bool {
        self.extension.is_made_by_the_build(language_id, path, qualified_name)
    }

    /// A parameter as `language_id` writes it.
    pub fn parameter_text(&self, language_id: &str, type_text: &str, name: &str) -> Option<String> {
        self.extension.parameter_text(language_id, type_text, name)
    }

    /// The type `written` stands for in `source`.
    pub fn written_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        written: &str,
        view: MemberView,
    ) -> Option<ReceiverType> {
        self.extension.written_type(language_id, tree, source, written, view)
    }

    /// The types of the project's libraries.
    pub fn type_library(&self, project_root: &Path, classpath: &[PathBuf]) -> Option<Arc<dyn crate::TypeLibrary>> {
        self.extension.type_library(project_root, classpath)
    }

    /// The other languages whose types a `language_id` file uses.
    pub fn languages_read_by(&self, language_id: &str) -> Vec<LanguageId> {
        self.extension.languages_read_by(language_id)
    }

    /// `type_name`'s own members as `view` sees them, as `reader` writes them.
    pub fn free_members(
        &self,
        language_id: &str,
        path: &Path,
        tree: &tree_sitter::Tree,
        source: &str,
    ) -> Vec<crate::FreeMember> {
        self.extension.free_members(language_id, path, tree, source)
    }

    pub fn may_have_free_members(&self, language_id: &str, source: &str) -> bool {
        self.extension.may_have_free_members(language_id, source)
    }

    pub fn declared_types(&self, language_id: &str, path: &Path, source: &str) -> Vec<crate::FreeMember> {
        self.extension.declared_types(language_id, path, source)
    }

    /// See [`Extension::library_folders`].
    pub fn library_folders(&self, language_id: &str, project_root: &Path) -> Vec<PathBuf> {
        self.extension.library_folders(language_id, project_root)
    }

    pub fn types_in_use(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<crate::TypeInUse> {
        self.extension.types_in_use(language_id, tree, source)
    }

    pub fn written_imports(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<crate::WrittenImport> {
        self.extension.written_imports(language_id, tree, source)
    }

    pub fn rename_type(&self, request: crate::TypeRenameRequest) -> Option<Result<crate::TypeRename, crate::TypeRenameError>> {
        self.extension.rename_type(request)
    }

    pub fn uses_in_static_code(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<crate::StaticUse> {
        self.extension.uses_in_static_code(language_id, tree, source)
    }

    pub fn name_site(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::NameSite> {
        self.extension.name_site(language_id, tree, source, byte)
    }

    pub fn import_site(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Option<crate::ImportSite> {
        self.extension.import_site(language_id, tree, source, byte)
    }

    pub fn described_function(&self, language_id: &str, described: &str) -> Option<TypeMember> {
        self.extension.described_function(language_id, described)
    }

    pub fn blocks_are_indented(&self, language_id: &str) -> bool {
        self.extension.blocks_are_indented(language_id)
    }

    pub fn hands_down_statics(&self, language_id: &str) -> bool {
        self.extension.hands_down_statics(language_id)
    }

    pub fn import_aliases(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<(String, String)> {
        self.extension.import_aliases(language_id, tree, source)
    }

    pub fn declared_lambda(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        member: &crate::TypeMember,
    ) -> Option<crate::TakenLambda> {
        self.extension.declared_lambda(language_id, tree, source, member)
    }

    pub fn this_in_function(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, at: usize) -> Option<ReceiverType> {
        self.extension.this_in_function(language_id, tree, source, at)
    }

    pub fn declared_names(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<Vec<String>> {
        self.extension.declared_names(language_id, tree, source, byte)
    }

    pub fn parameter_of_type(&self, language_id: &str, type_name: &str) -> Vec<String> {
        self.extension.parameter_of_type(language_id, type_name)
    }

    pub fn extended_type(
        &self,
        language_id: &str,
        member: &crate::FreeMember,
        types: &[String],
        up_from: &dyn Fn(&str) -> Vec<String>,
    ) -> Option<usize> {
        self.extension.extended_type(language_id, member, types, up_from)
    }

    pub fn extending_member(&self, language_id: &str, member: &crate::FreeMember, types: &[String]) -> Option<TypeMember> {
        self.extension.extending_member(language_id, member, types)
    }

    pub fn free_member_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        member: &crate::FreeMember,
        step: &MemberStep,
        types: &[String],
    ) -> Option<crate::ReceiverType> {
        self.extension.free_member_type(language_id, tree, source, member, step, types)
    }

    pub fn free_member_depends_on_arguments(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        member: &crate::FreeMember,
        step: &MemberStep,
    ) -> bool {
        self.extension.free_member_depends_on_arguments(language_id, tree, source, member, step)
    }

    pub fn type_members(
        &self,
        reader: &str,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        type_name: &str,
        view: MemberView,
    ) -> Vec<TypeMember> {
        self.extension.type_members(reader, language_id, tree, source, type_name, view)
    }

    /// What is written before a `.` resolves to.
    pub fn receiver_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
        receiver: &str,
    ) -> Option<ReceiverType> {
        self.extension.receiver_type(language_id, tree, source, byte, receiver)
    }

    /// The type of the member `step`, as `reader` writes it, that `type_name`
    /// declares in `source`.
    pub fn member_type(
        &self,
        reader: &str,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        type_name: &str,
        step: &MemberStep,
    ) -> Option<ReceiverType> {
        self.extension.member_type(reader, language_id, tree, source, type_name, step)
    }

    /// Whether `member_type` tells more once the types of the values given to
    /// `step` are known.
    pub fn member_depends_on_arguments(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        type_name: &str,
        step: &MemberStep,
    ) -> bool {
        self.extension.member_depends_on_arguments(language_id, tree, source, type_name, step)
    }

    /// Whether this extension generates code for `language_id`.
    pub fn generates_code(&self, language_id: &str) -> bool {
        self.extension.generates_code(language_id)
    }

    /// Every type with fields code generation can use.
    pub fn types_with_fields(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<TypeFields> {
        self.extension.types_with_fields(language_id, tree, source)
    }

    /// The source text `request` asks for.
    pub fn generate_code(&self, language_id: &str, request: CodeGeneration<'_>, indent_unit: &str) -> Option<String> {
        self.extension.generate_code(language_id, request, indent_unit)
    }

    /// The annotations offered after an `@` in a `language_id` file.
    pub fn annotation_candidates(&self, language_id: &str) -> Vec<crate::ImportCandidate> {
        self.extension.annotation_candidates(language_id)
    }

    /// Which of several candidates of one name the annotation whose `@` is at
    /// `at` is.
    pub fn annotation_meant(&self, language_id: &str, source: &str, at: usize) -> Option<crate::ImportCandidate> {
        self.extension.annotation_meant(language_id, source, at)
    }

    /// The edit that makes `qualified_name` resolve in `source`.
    pub fn import_edit(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        qualified_name: &str,
    ) -> Option<crate::ImportEdit> {
        self.extension.import_edit(language_id, tree, source, qualified_name)
    }

    /// The edits save action `action_id` makes before a `language_id` file is
    /// written.
    pub fn save_action_edits(
        &self,
        action_id: &str,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
    ) -> Vec<crate::SaveEdit> {
        self.extension.save_action_edits(action_id, language_id, tree, source)
    }

    /// The live templates offered in `language_id` files.
    pub fn snippets(&self, language_id: &str) -> Vec<crate::Snippet> {
        self.extension.snippets(language_id)
    }

    /// The words reserved in `language_id`.
    pub fn keywords(&self, language_id: &str) -> Vec<String> {
        self.extension.keywords(language_id)
    }

    /// A documentation-comment skeleton for the declaration at `byte`.
    pub fn doc_stub(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::DocStub> {
        self.extension.doc_stub(language_id, tree, source, byte)
    }

    /// The file-naming path string the caret at `byte` is inside.
    pub fn module_path_site(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::ModulePathSite> {
        self.extension.module_path_site(language_id, tree, source, byte)
    }

    /// What a module path that is not relative to `file` may go on with.
    pub fn module_path_targets(&self, language_id: &str, file: &Path, typed: &str) -> crate::ModulePathTargets {
        self.extension.module_path_targets(language_id, file, typed)
    }

    pub fn completions(&self, question: &crate::CompletionQuestion) -> Result<Vec<crate::OfferedCompletion>, String> {
        self.extension.completions(question)
    }

    /// How completion works at `byte`, where the plain word rule does not fit.
    pub fn completion_site(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::CompletionSite> {
        self.extension.completion_site(language_id, tree, source, byte)
    }

    pub fn markup_names(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Option<crate::MarkupNames> {
        self.extension.markup_names(language_id, tree, source, byte)
    }

    pub fn abbreviation(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Option<crate::emmet::Abbreviation> {
        self.extension.abbreviation(language_id, tree, source, byte)
    }

    /// [`Extension::completion_tail`]
    pub fn completion_tail(&self, language_id: &str, source: &str, byte: usize) -> Option<&'static str> {
        self.extension.completion_tail(language_id, source, byte)
    }

    pub fn attribute_quotes(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Option<crate::AttributeQuotes> {
        self.extension.attribute_quotes(language_id, tree, source, byte)
    }

    /// What closes the tag the caret at `byte` just left open.
    pub fn closing_tag(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::TagClose> {
        self.extension.closing_tag(language_id, tree, source, byte)
    }

    /// Every configuration key this extension can offer for `project_root`.
    /// Resolving these can be slow (it may resolve a classpath), so callers
    /// run it off the UI thread.
    pub fn config_properties(&self, project_root: &Path, build_tool: &BuildToolHandle) -> Vec<ConfigProperty> {
        self.extension.config_properties(project_root, build_tool)
    }
}
