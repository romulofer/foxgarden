//! The text-editing engine: the highlighted/squiggled `TextEdit` wrapper
//! (`widget`), its pure edit-transform helpers (`auto_edit`), its overlay
//! rendering (`painting`), Ctrl+D multi-cursor support (`multi_cursor`),
//! Java getter/setter and constructor/toString/equals+hashCode generation
//! (`codegen`), live templates (`templates`), the completion popup
//! (`completion`), the hover-docs popup (`hover`), the peek-definition
//! popup (`peek`), the right-click context menu (`context_menu`), the
//! HTTP route map's whole-project scan (`route_scan`), the git diff
//! gutter (`diff_gutter`), the Ctrl+F find bar (`find`), and shared
//! byte↔char offset conversion (`text_offset`). `show` and the
//! handful of types the Tools menu needs to request generation/
//! case-conversion are the only things used outside this module.

mod auto_edit;
mod breakpoint_dialog;
mod breakpoint_gutter;
mod code_action;
mod codegen;
mod completion;
mod context_menu;
mod counterpart_gutter;
mod coverage_gutter;
mod diff_gutter;
mod find;
mod folding;
mod function_types;
mod hover;
pub mod minimap;
mod background_marks;
mod missing_imports;
mod static_uses;
mod wrong_imports;
mod multi_cursor;
mod name_completion;
mod painting;
mod parameter_info;
mod path_completion;
mod peek;
mod references;
mod rename;
mod route_scan;
mod run_gutter;
mod save_follow;
mod import_completion;
mod config_completion;
mod templates;
mod server_insertion;
mod text_area;
mod text_offset;
mod widget;

pub use context_menu::clipboard_text;
pub use auto_edit::CaseConversion;
pub use breakpoint_dialog::show as breakpoint_dialog;
pub(crate) use breakpoint_gutter::move_breakpoints;
pub use code_action::{CodeActionGutter, QuickFix};
pub use find::{selected_lines, show_bar as find_bar, single_line_selection, unescape_replacement, FindMode};
pub use codegen::{
    AccessorKind, GenerateAccessorsDialog, GenerateMethodDialog, GenerateMethodKind, OverrideMethodDialog,
};
pub use completion::CompletionState;
pub(crate) use completion::show_list as show_completion_list;
pub use hover::HoverState;
pub use missing_imports::MissingImports;
pub use parameter_info::ParameterInfoState;
pub use peek::PeekState;
pub use references::FindReferencesState;
pub use rename::{RenameBox, identifier_at};
pub use run_gutter::RunRequest;
pub use route_scan::{RouteCache, route_files, scan_project_routes_cached};
pub use templates::{
    Template, global_templates, UserTemplate, UserTemplates, parse_user_templates,
    serialize_user_templates,
};
/// Where the caret sits in a given editor widget — read by the status bar,
/// which reports a position the widget (not the document) owns.
pub use text_area::peek_caret;
pub use save_follow::follow_save;
pub(crate) use save_follow::{follow_move, follow_rewrite};
pub use widget::{EditorRequests, focus, focused_pane, jump_to, place_caret, record_undo_step, select_range, show};
