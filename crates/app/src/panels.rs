//! The surrounding UI chrome: the menu bar, the project side panel, the
//! status bar, and the tab bar (which also owns tab/parser lifecycle — see
//! `tabs::open_parser_for`).

pub mod bottom_dock;
pub mod build_panel;
pub mod command_palette;
pub mod counterparts;
pub mod debug_panel;
pub mod expression_field;
pub mod debug_toolbar;
pub mod exception_classes;
pub mod exception_filters;
pub mod extensions;
pub mod file_history;
pub mod git_diff;
pub mod git_stage;
pub mod go_to_file;
pub mod go_to_line;
pub mod http_routes;
pub mod keyboard_shortcuts;
pub mod lsp_servers;
pub mod menu_bar;
pub mod new_project;
pub mod problems;
pub mod profiler_panel;
pub mod quick_switcher;
pub mod project_settings;
pub mod run_configs;
pub mod search_panel;
pub mod runtimes;
pub mod side_panel;
pub mod component_map;
pub mod config_properties;
pub mod static_analysis;
pub mod status_bar;
pub mod tabs;
pub mod terminal_panel;
pub mod type_rename;
pub mod welcome;
