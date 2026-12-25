//! Against a real lua-language-server.

use std::time::{Duration, Instant};

use fg_core::Document;

use super::sync_until_ready;
use crate::lsp_settings::LspSettings;
use crate::lsp_state::*;

/// In a LÖVE project the server knows LÖVE's API without a `.luarc.json`, as the
/// LÖVE extension tells it where that is. `#[ignore]`d: point
/// `FOXGARDEN_LUA_LANGUAGE_SERVER` at `lua-language-server` and run `cargo test
/// -p foxgarden --bin foxgarden -- --ignored lua_server`.
#[test]
#[ignore = "needs lua-language-server; set FOXGARDEN_LUA_LANGUAGE_SERVER and run with --ignored"]
fn lua_server_of_a_love_game_completes_loves_api() {
    let binary = std::env::var("FOXGARDEN_LUA_LANGUAGE_SERVER").expect("FOXGARDEN_LUA_LANGUAGE_SERVER names the server");
    let text = "function love.draw()\n    love.graphics.\nend\n";
    let dir = test_support::tempdir();
    let path = test_support::write_file(dir.path(), "main.lua", text);
    let mut doc = Document::open(path, test_support::languages()).expect("open the fixture");
    let settings = LspSettings { enabled: true, ..Default::default() }.with_binary("lua-language-server", &binary);
    let mut state = LspState::default();
    sync_until_ready(&mut state, "lua-language-server", &settings, dir.path(), &mut doc, test_support::languages());

    let anchor = text.find("graphics.").unwrap() + "graphics.".len();
    let deadline = Instant::now() + Duration::from_secs(60);
    // The library is read after the handshake, so the first answers may lack it.
    loop {
        let rx = state.request_completion(&mut doc, anchor, CompletionTrigger::Character(".")).expect("the server is ready");
        let answer = rx.recv_timeout(Duration::from_secs(30)).expect("answers").expect("replies").to_string();
        if answer.contains("newImage") {
            break;
        }
        assert!(Instant::now() < deadline, "no `newImage` in {answer}");
        std::thread::sleep(Duration::from_millis(300));
    }
}
