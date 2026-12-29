//! Unit tests for [`super`](status_bar.rs): the mapping from "what's
//! running" to "what the bar says", exercised against hand-built
//! [`BackgroundWork`] snapshots.
//!
//! Nothing here spawns a real language server, installer, or `git` — that's
//! the whole point of `BackgroundWork` being a plain struct: every branch
//! the bar can take is reachable without one. That the snapshot itself
//! matches reality is `BackgroundWork::gather`'s job, and it's a straight
//! read of accessors each owning subsystem already tests.
//!
//! Expected text is asserted in pt-BR, the primary language and the one
//! every test build stays on (`FoxGardenApp::new`) — for the same reason
//! `e2e::menus` gives: the active language is process-global, so a test
//! that switched it would switch it under every other test running in
//! parallel. That each string exists in both languages is a compile error
//! if it doesn't (`fg_i18n::catalog`), and that switching works at all is
//! covered in `fg_i18n`'s own test binary.

use super::*;

fn texts(work: &BackgroundWork) -> Vec<String> {
    activities(work).iter().map(Activity::text).collect()
}

#[test]
fn an_idle_app_has_no_activities_at_all() {
    assert_eq!(activities(&BackgroundWork::default()), vec![]);
}

#[test]
fn a_starting_language_server_is_named() {
    let work = BackgroundWork {
        starting_servers: vec!["JDTLS".to_string()],
        ..BackgroundWork::default()
    };
    assert_eq!(texts(&work), vec!["Iniciando JDTLS…"]);
}

/// The status bar's own answer to jdt.ls's real-world gap between
/// `initialize` answering (fast, `starting_servers`'s own window) and a real
/// project's import actually finishing (24s measured on a ~40-module Maven
/// reactor) — `indexing_servers` is what says something's still happening
/// during that second, longer stretch, carrying jdt.ls's own progress text
/// exactly like an install's own progress line does below.
#[test]
fn an_indexing_server_shows_its_latest_status_message() {
    let work = BackgroundWork {
        indexing_servers: vec![("JDTLS".to_string(), "Importing project com.example.app".to_string())],
        ..BackgroundWork::default()
    };
    assert_eq!(
        texts(&work),
        vec!["Indexando JDTLS… Importing project com.example.app"]
    );
}

/// An install's own progress line is the reason installs report more than
/// a bare name: jdt.ls is built from source and takes minutes, so an
/// unchanging "Instalando JDTLS…" would look indistinguishable from a hung
/// job for the whole of it.
#[test]
fn an_installs_progress_line_is_appended_to_its_label() {
    let work = BackgroundWork {
        installing: vec![("JDTLS".to_string(), Some("Building…".to_string()))],
        ..BackgroundWork::default()
    };
    assert_eq!(texts(&work), vec!["Instalando JDTLS… Building…"]);
}

#[test]
fn an_install_with_no_progress_line_is_just_its_label() {
    let work = BackgroundWork {
        installing: vec![("PMD".to_string(), None)],
        ..BackgroundWork::default()
    };
    assert_eq!(texts(&work), vec!["Instalando PMD…"]);
}

#[test]
fn every_flag_produces_its_own_line() {
    let work = BackgroundWork {
        running_analyzers: vec!["Checkstyle".to_string(), "PMD".to_string()],
        scanning_classpath: true,
        running_git: true,
        detecting_runtime: true,
        checking_versions: vec!["Checkstyle".to_string()],
        ..BackgroundWork::default()
    };
    assert_eq!(
        texts(&work),
        vec![
            "Executando Checkstyle…",
            "Executando PMD…",
            "Lendo o classpath do projeto…",
            "Consultando o git…",
            "Verificando atualizações de Checkstyle…",
            "Procurando um runtime…",
        ]
    );
}

/// The bar names exactly one job, so the order decides *which* — a server
/// the editor's completions and diagnostics are waiting on outranks a
/// version check that changes nothing anyone is waiting for.
#[test]
fn a_starting_server_outranks_every_other_running_job() {
    let work = BackgroundWork {
        starting_servers: vec!["Kotlin Language Server".to_string()],
        checking_versions: vec!["PMD".to_string()],
        detecting_runtime: true,
        running_git: true,
        ..BackgroundWork::default()
    };
    assert_eq!(activities(&work)[0].text(), "Iniciando Kotlin Language Server…");
}

/// One string, read by both the Tools menu's own running-scan label and
/// the bar — the reason it lives in `msg::running_analyzer` rather than
/// being spelled out twice.
#[test]
fn an_analyzer_line_is_worded_exactly_as_the_tools_menu_words_it() {
    let work = BackgroundWork {
        running_analyzers: vec!["Checkstyle".to_string()],
        ..BackgroundWork::default()
    };
    assert_eq!(texts(&work), vec![fg_i18n::msg::running_analyzer("Checkstyle")]);
}

/// Both servers can be coming up at once (a project with Java *and* Kotlin
/// files open), and both must be reported — the bar names the first and
/// counts the rest, but it can only do that if `activities` produced them
/// all.
#[test]
fn two_servers_starting_at_once_are_both_reported() {
    let work = BackgroundWork {
        starting_servers: vec!["JDTLS".to_string(), "Kotlin Language Server".to_string()],
        ..BackgroundWork::default()
    };
    assert_eq!(
        texts(&work),
        vec!["Iniciando JDTLS…", "Iniciando Kotlin Language Server…"]
    );
}

/// With a file open the document facts fill the bar from the right; the
/// activity text on the left must still be laid out inside the bar rather
/// than past its right edge, where it was clipped away.
#[test]
fn activity_text_stays_inside_the_bar_while_a_file_is_open() {
    use egui_kittest::kittest::Queryable as _;
    let document = DocumentStatus {
        line: 1,
        column: 1,
        language_name: Some("Java".to_string()),
        source_set: None,
        indent: IndentSettings::default(),
        errors: 0,
        warnings: 0,
    };
    let width = 800.0;
    let harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(width, 40.0))
        .build_ui(|ui| {
            show(ui, &[], false, Some(&document), false);
        });

    let ready = harness.get_by_label(t().status_bar.ready).rect();
    assert!(ready.max.x <= width, "\"ready\" laid out at {ready:?}, past the bar's right edge");
    let position = harness.get_by_label(&msg::status_line_column(1, 1)).rect();
    assert!(ready.max.x <= position.min.x, "the activity text overlaps the document status");
}

#[test]
fn a_program_that_runs_is_named_last_and_turns_no_spinner() {
    let work = BackgroundWork {
        running_task: Some(t().common.running_build),
        running_program: true,
        running_git: true,
        ..BackgroundWork::default()
    };
    assert_eq!(texts(&work), [t().common.running_build, t().status_bar.running_git, t().common.running_run]);
    let lasting: Vec<bool> = activities(&work).iter().map(|activity| activity.is_lasting).collect();
    assert_eq!(lasting, [false, false, true]);
}
