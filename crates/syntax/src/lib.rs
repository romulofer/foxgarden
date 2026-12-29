mod brackets;
mod calls;
mod code_model;
mod counterparts;
mod server_diagnostics;
mod diagnostics;
mod document_parser;
mod folding;
mod grammars;
mod highlight;
mod components;
mod http_routes;
mod imports;
mod markup;
mod run_targets;
mod node_kinds;
mod project_fixes;
mod providers;
mod punctuation;
mod save_actions;
mod selection;
mod sticky;
mod type_rename;

pub use brackets::bracket_match;
pub use type_rename::rename_type;
pub use calls::{argument_name, CallArguments, call_arguments, call_targets, extension_targets, parameter_texts};
pub use code_model::{
    is_made_by_the_build,
    argument_type, blocks_are_indented, debug_element_count, debug_held_field, debug_source_names, debug_stand_in, debug_variable_name, debug_variable_path, enclosing_type, file_icon, generate_code, generates_code, implicit_receivers, is_debuggable, is_read_by_debugger, is_source_root_dir, is_workspace_edit_command, comment_tokens, language_keywords, language_snippets, member_depends_on_arguments, member_type, receiver_type,
    declared_lambda, declared_names, declared_types, completions, has_completions, library_folders, extended_type, extending_member, free_member_depends_on_arguments, free_member_type, free_members, has_declared_types, has_free_members, described_function, hands_down_statics, import_aliases, member_extensions, receivers_around, import_site, name_site, parameter_of_type, languages_read_by, may_have_free_members, source_file_extensions, supertype, supertypes, this_in_function, type_members, types_in_use, types_with_fields, uses_in_static_code, written_imports, written_type,
};
pub use counterparts::{counterpart_lines, counterparts, definitions, file_diagnostics};
pub use server_diagnostics::is_spurious_server_diagnostic;
pub use diagnostics::{errors_to_mark, syntax_errors};
pub use document_parser::{IncrementalParser, byte_to_point, diff_edit};
pub use folding::{FoldRange, foldable_ranges, foldable_ranges_in};
pub use fg_extension::{
    CallTarget, CodeGeneration, CompletionQuestion, Counterpart, DocStub, FileDiagnostic, FreeMember, GivenValue, LambdaParameter, ProblemSeverity, HttpRoute, ImportCandidate, ImportEdit, ImportKind, ImportSite, Importable, ImportableKind, LibrarySearch, MemberKind, MemberStep, MemberView, NameSite, OfferedCompletion, OfferedKind, ProjectFix, ReceiverType, RunKind, RunTarget, StaticUse, StepKind, Snippet, TakenLambda, TypeDeclaration, TypeFields, TypeInUse, TypeMember, Visibility, WrittenImport,
    split_name,
};
pub use grammars::{GrammarError, install as install_grammars};
mod injection;
pub use highlight::{Scope, highlight_spans, highlight_spans_in, painted_spans};
pub use components::components;
pub use http_routes::http_routes;
pub use imports::{annotation_candidates, annotation_meant, doc_stub, import_edit, module_path_site, module_path_targets};
pub use markup::{abbreviation, attribute_quotes, closing_tag, completion_site, completion_tail, markup_names};
pub use project_fixes::{apply_project_fix, found_libraries, library_search, project_fixes};
pub use providers::install as install_extension_providers;
pub use save_actions::apply_save_actions;
pub use run_targets::{RunMarker, file_test_marker, main_entries, task_markers};
pub use selection::expand_selection;
pub use sticky::{enclosing_scope_starts, enclosing_scope_starts_in};
pub use tree_sitter::{InputEdit, Point, Tree};
