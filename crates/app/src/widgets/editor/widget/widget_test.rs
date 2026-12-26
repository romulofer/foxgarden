//! Unit tests for [`super`](../widget.rs), split by which of `widget.rs`'s
//! own interception blocks / sibling module each group exercises — this
//! module used to be one large flat file; see git history if the previous
//! shape is ever needed for reference. `common` holds every fixture/event-
//! builder helper shared across more than one of the topic modules below;
//! everything else follows this crate's usual "same module, separate file"
//! convention (`AGENTS.md`'s testing-conventions section), just one level
//! deeper than a single `<module>/tests.rs` normally goes.

mod common_test;

mod annotation_completion_test;
mod auto_edit_test;
mod click_test;
mod codegen_test;
mod completion_test;
mod context_menu_test;
mod extension_completion_test;
mod focus_test;
mod frame_cost_test;
mod line_comment_test;
mod lombok_import_test;
mod long_file_completion_test;
mod markup_test;
mod multi_cursor_test;
mod painting_test;
mod parameter_info_test;
mod read_only_test;
mod selection_test;
mod server_start_completion_test;
mod templates_test;
mod undo_test;
