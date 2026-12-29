mod app;
mod archived_tools;
mod auto_save;
mod completion_resolve;
mod dap_client;
mod debug_relay;
mod debug_stand_ins;
mod debug_state;
mod draft_writer;
mod errors;
mod file_scan;
mod file_watch;
mod folder_picker;
mod formatting;
mod free_members;
mod glob;
mod goto_definition;
mod linting;
mod lsp_client;
mod lsp_manager;
mod lsp_settings;
mod lsp_state;
mod open_folder;
mod panels;
mod pinned_download;
mod piped_program;
mod installed_copies;
mod keymap;
mod process_memory;
mod profiler_state;
mod project_search;
mod project_trust;
mod pty_session;
mod quit_signal;
mod rename;
mod restart;
mod runtime_inventory;
mod shortcut;
mod style;
mod terminal;
mod tied_child;
mod toasts;
mod trash;
mod tool_manager;
mod type_library;
mod type_rename;
mod widgets;
mod workspace_edit;

use app::FoxGardenApp;

// A downscaled copy of assets/icon/icon.png: winit's X11 backend silently
// drops oversized `_NET_WM_ICON` property writes (see AGENTS.md), so the
// window icon needs a small bundled copy rather than the pristine
// 1024x1024 source.
const ICON_PNG: &[u8] = include_bytes!("../assets/icon/icon_128.png");

/// The icon every window of the app has.
fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(ICON_PNG).expect("bundled icon.png must decode")
}

fn main() -> eframe::Result {

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(window_icon()),
        ..Default::default()
    };

    let result = eframe::run_native(
        "FoxGarden",
        native_options,
        Box::new(|cc| {
            style::fonts::install(&cc.egui_ctx);
            let mut app = FoxGardenApp::new(cc);
            app.quit_signal = quit_signal::QuitSignal::install(cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
    );
    restart::relaunch_if_requested();
    result
}
