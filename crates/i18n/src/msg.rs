//! Messages that interpolate a runtime value — a path, a file name, an
//! underlying error.
//!
//! These can't be `&'static str`, so they're functions returning `String`
//! rather than fields on [`crate::Strings`]. Everything fixed lives in the
//! catalogue; the split is exactly "does this have a hole in it".
//!
//! Each message is declared with the [`msg!`] macro, which keeps the two
//! languages' wordings on adjacent lines — the only reliable way to notice
//! that one of them has drifted:
//!
//! ```
//! # use fg_i18n::{Lang, set_lang, msg};
//! set_lang(Lang::PtBr);
//! assert_eq!(msg::failed_to_save("disco cheio"), "falha ao salvar: disco cheio");
//! ```

/// Declares one interpolating message, in both languages.
///
/// The format strings use inline captures (`{err}`), so they name the
/// function's own parameters directly and a typo in either language is a
/// compile error rather than a mangled string at runtime.
macro_rules! msg {
    (
        $(#[$meta:meta])*
        $name:ident($($arg:ident: $ty:ty),* $(,)?) {
            pt: $pt:literal,
            en: $en:literal $(,)?
        }
    ) => {
        $(#[$meta])*
        pub fn $name($($arg: $ty),*) -> String {
            match $crate::lang() {
                $crate::Lang::PtBr => format!($pt),
                $crate::Lang::EnUs => format!($en),
            }
        }
    };
}

// --- Help > About -------------------------------------------------------

msg! {
    /// The app version line in the About dialog.
    version(version: &str) {
        pt: "Versão {version}",
        en: "Version {version}",
    }
}

// --- Settings > runtimes ------------------------------------------------

msg! {
    /// The button that registers one more install of a runtime kind
    /// (`item` is the extension's name for it, e.g. "JDK").
    add_runtime(item: &str) {
        pt: "Adicionar {item}…",
        en: "Add {item}…",
    }
}

// --- Opening, saving, and closing files ---------------------------------

msg! {
    /// The unsaved-changes prompt raised when a dirty tab is closed.
    save_changes_before_closing(name: &str) {
        pt: "Salvar as alterações em {name} antes de fechar?",
        en: "Save changes to {name} before closing?",
    }
}

msg! {
    failed_to_save(err: &str) {
        pt: "falha ao salvar: {err}",
        en: "failed to save: {err}",
    }
}

msg! {
    /// Refused because the file isn't UTF-8 text — a `.class`, a `.jar`, an
    /// image. Distinct from [`couldnt_open`], which is a real I/O failure.
    couldnt_open_not_text(path: &str) {
        pt: "Não foi possível abrir {path}: não é um arquivo de texto.",
        en: "Couldn't open {path}: not a text file.",
    }
}

msg! {
    couldnt_open(path: &str, err: &str) {
        pt: "Não foi possível abrir {path}:\n{err}",
        en: "Couldn't open {path}:\n{err}",
    }
}

msg! {
    failed_to_open_project(err: &str) {
        pt: "falha ao abrir o projeto: {err}",
        en: "failed to open project: {err}",
    }
}

msg! {
    failed_to_reopen_last_project(err: &str) {
        pt: "falha ao reabrir o último projeto: {err}",
        en: "failed to reopen last project: {err}",
    }
}

msg! {
    failed_to_reopen_tab(err: &str) {
        pt: "falha ao reabrir a aba: {err}",
        en: "failed to reopen tab: {err}",
    }
}

// --- The file watcher's "changed underneath you" banner -----------------

msg! {
    file_deleted_on_disk(name: &str) {
        pt: "⚠ {name} foi excluído no disco.",
        en: "⚠ {name} was deleted on disk.",
    }
}

msg! {
    file_changed_on_disk(name: &str) {
        pt: "⚠ {name} mudou no disco desde que você o abriu.",
        en: "⚠ {name} changed on disk since you opened it.",
    }
}

// --- The project tree ---------------------------------------------------

msg! {
    /// The New File row's prompt, naming the directory the file lands in.
    new_file_in(dir: &str) {
        pt: "Novo arquivo em {dir}:",
        en: "New file in {dir}:",
    }
}

msg! {
    file_already_exists(path: &str) {
        pt: "o arquivo já existe: {path}",
        en: "file already exists: {path}",
    }
}

msg! {
    /// New File/rename box rejected `..`, an absolute path, or (Windows) a
    /// drive prefix — anything that would land the result outside the
    /// target directory.
    invalid_path_name(name: &str) {
        pt: "nome inválido: {name}",
        en: "invalid name: {name}",
    }
}

msg! {
    failed_to_create_file(err: &str) {
        pt: "falha ao criar o arquivo: {err}",
        en: "failed to create file: {err}",
    }
}

msg! {
    rename_target_exists(path: &str) {
        pt: "falha ao renomear: {path} já existe",
        en: "rename failed: {path} already exists",
    }
}

msg! {
    failed_to_rename(err: &str) {
        pt: "falha ao renomear: {err}",
        en: "failed to rename: {err}",
    }
}

msg! {
    failed_to_format(file: &str, err: &str) {
        pt: "falha ao formatar {file}: {err}",
        en: "failed to format {file}: {err}",
    }
}

msg! {
    /// Neither the project nor a language server formats the file.
    no_formatter(file: &str) {
        pt: "nada formata {file}: o projeto não tem um formatador para ele, e nenhum language server em execução o formata",
        en: "nothing formats {file}: the project has no formatter for it, and no running language server does it",
    }
}

msg! {
    formatter_not_ready(file: &str) {
        pt: "o language server de {file} ainda está iniciando; tente formatar de novo em instantes",
        en: "the language server of {file} is still starting; try formatting again in a moment",
    }
}

msg! {
    program_timed_out(program: &str) {
        pt: "{program} não respondeu a tempo",
        en: "{program} did not answer in time",
    }
}

msg! {
    /// The project's linter could not check a file.
    linter_failed(name: &str, err: &str) {
        pt: "{name} não verificou o arquivo: {err}",
        en: "{name} did not check the file: {err}",
    }
}

msg! {
    /// A linter's fix it has no words for, by the rule that is broken.
    fix_lint_problem(rule: &str) {
        pt: "Corrigir: {rule}",
        en: "Fix: {rule}",
    }
}

msg! {
    failed_to_apply_code_action(err: &str) {
        pt: "falha ao aplicar correção: {err}",
        en: "failed to apply quick fix: {err}",
    }
}

msg! {
    /// A quick fix: import `name`, given in full.
    import_name(name: &str) {
        pt: "Importar {name}",
        en: "Import {name}",
    }
}

msg! {
    /// On a type the file uses without having it.
    name_without_import(name: &str) {
        pt: "{name} não está importado. Alt+Enter mostra de onde importar.",
        en: "{name} is not imported. Alt+Enter shows where it can be imported from.",
    }
}

msg! {
    /// A quick fix changed `file`, one of the project's own.
    file_updated(file: &str) {
        pt: "{file} atualizado",
        en: "{file} updated",
    }
}

msg! {
    /// A button after a build that failed: `fix` is what it changes first.
    fix_and_rebuild(fix: &str) {
        pt: "{fix} e recompilar",
        en: "{fix} and rebuild",
    }
}

msg! {
    /// The same for a tab that already held unsaved edits.
    file_updated_unsaved(file: &str) {
        pt: "{file} atualizado: salve-o para aplicar a mudança",
        en: "{file} updated: save it for the change to take effect",
    }
}

msg! {
    /// `failures` is an already-joined, newline-separated list.
    failed_to_paste(failures: &str) {
        pt: "falha ao colar:\n{failures}",
        en: "failed to paste:\n{failures}",
    }
}

msg! {
    /// `failures` is an already-joined, newline-separated list.
    failed_to_delete(failures: &str) {
        pt: "falha ao excluir:\n{failures}",
        en: "failed to delete:\n{failures}",
    }
}

msg! {
    confirm_delete_directory(name: &str) {
        pt: "Excluir o diretório {name} e tudo que há dentro dele? Isso não pode ser desfeito.",
        en: "Delete directory {name} and everything inside it? This cannot be undone.",
    }
}

msg! {
    confirm_delete_file(name: &str) {
        pt: "Excluir {name}? Isso não pode ser desfeito.",
        en: "Delete {name}? This cannot be undone.",
    }
}

msg! {
    /// Deliberately not pluralised: this branch is only reached with two or
    /// more selected items, so "1 item" can never occur.
    confirm_delete_many(count: usize) {
        pt: "Excluir {count} itens? Isso não pode ser desfeito.",
        en: "Delete {count} items? This cannot be undone.",
    }
}

msg! {
    failed_to_refresh_tree(err: &str) {
        pt: "falha ao atualizar a árvore do projeto: {err}",
        en: "failed to refresh project tree: {err}",
    }
}

// --- Terminal -----------------------------------------------------------

msg! {
    failed_to_open_terminal(err: &str) {
        pt: "falha ao abrir o terminal: {err}",
        en: "failed to open terminal: {err}",
    }
}

msg! {
    failed_to_start_terminal(err: &str) {
        pt: "falha ao iniciar o terminal: {err}",
        en: "failed to start terminal: {err}",
    }
}

// --- git ----------------------------------------------------------------

msg! {
    git_status_failed(err: &str) {
        pt: "git status falhou: {err}",
        en: "git status failed: {err}",
    }
}

msg! {
    git_diff_failed(err: &str) {
        pt: "git diff falhou: {err}",
        en: "git diff failed: {err}",
    }
}

msg! {
    git_operation_failed(err: &str) {
        pt: "a operação do git falhou: {err}",
        en: "Git operation failed: {err}",
    }
}

// --- External tools and language servers --------------------------------

msg! {
    /// An analyzer's Tools menu entry and command-palette name.
    run_analyzer(name: &str) {
        pt: "Executar {name}",
        en: "Run {name}",
    }
}

msg! {
    /// The Tools menu shows this in place of `run_analyzer` while a scan is
    /// in flight, and the status bar reports the same scan with the same
    /// words — one string, so the two can't drift apart.
    running_analyzer(name: &str) {
        pt: "Executando {name}…",
        en: "Running {name}…",
    }
}

msg! {
    analyzer_not_configured(name: &str) {
        pt: "Defina o binário e a configuração do {name} em Configurações > Ferramentas Externas primeiro.",
        en: "Set the {name} binary and configuration in Settings > External Tools first.",
    }
}

msg! {
    /// For an analyzer that takes no configuration of its own.
    analyzer_binary_not_configured(name: &str) {
        pt: "Defina o binário do {name} em Configurações > Ferramentas Externas primeiro.",
        en: "Set the {name} binary in Settings > External Tools first.",
    }
}

msg! {
    analyzer_failed(name: &str, err: &str) {
        pt: "o {name} falhou: {err}",
        en: "{name} failed: {err}",
    }
}

msg! {
    /// A build's own `Command::spawn` failing (`mvn`/`gradle` missing from
    /// `PATH`, e.g.) — not the build itself failing, which instead shows up
    /// as ordinary compiler-error rows in the build output panel.
    failed_to_start_build(err: &str) {
        pt: "falha ao iniciar a compilação: {err}",
        en: "failed to start build: {err}",
    }
}

msg! {
    /// The run gutter's ▶ tooltip on a test class: runs every test in it.
    run_test_class(class: &str) {
        pt: "Executar os testes de {class}",
        en: "Run tests in {class}",
    }
}

msg! {
    /// The run gutter's ▶ tooltip on one test method.
    run_test(name: &str) {
        pt: "Executar o teste {name}",
        en: "Run test {name}",
    }
}

msg! {
    /// The run gutter's ▶ tooltip (`widgets::editor::run_gutter`) —
    /// `class` is the entry point's own simple class name, not its
    /// package-qualified one, which is too long to read in a tooltip.
    run_main_class(class: &str) {
        pt: "Executar {class}",
        en: "Run {class}",
    }
}

msg! {
    /// The run gutter's right-click menu, on a test class.
    debug_test_class(class: &str) {
        pt: "Depurar os testes de {class}",
        en: "Debug tests in {class}",
    }
}

msg! {
    /// The run gutter's right-click menu, on one test method.
    debug_test(name: &str) {
        pt: "Depurar o teste {name}",
        en: "Debug test {name}",
    }
}

msg! {
    /// The run gutter's right-click menu, on an entry point.
    debug_main_class(class: &str) {
        pt: "Depurar {class}",
        en: "Debug {class}",
    }
}

msg! {
    /// The user told a paused program to go on, but the debugger is still busy
    /// with an expression of theirs.
    debug_still_evaluating(expression: &str) {
        pt: "O programa só continua quando \"{expression}\" terminar de ser avaliada. Se isso nunca acontecer, pare a depuração.",
        en: "The program goes on only once \"{expression}\" has been evaluated. If that never ends, stop debugging.",
    }
}

msg! {
    /// The language server runs without the plugin that debugs.
    debug_adapter_missing(error: &str) {
        pt: "O servidor de linguagem está sem o depurador. Reinstale-o em Configurações > Servidores de Linguagem… ({error})",
        en: "The language server lacks its debugger. Reinstall it in Settings > Language Servers… ({error})",
    }
}

msg! {
    /// The debugger is a program of its own, and does not run. `install` is the
    /// command that installs it.
    debug_adapter_not_started(install: &str, error: &str) {
        pt: "O depurador não iniciou. Se não estiver instalado, instale-o no ambiente do projeto: {install} ({error})",
        en: "The debugger did not start. If it is not installed, install it in the project's environment: {install} ({error})",
    }
}

msg! {
    /// The debugger could not be told of the files it does not read itself.
    debug_stand_ins_failed(error: &str) {
        pt: "Os pontos de parada em Kotlin não valem nesta sessão: {error}",
        en: "Breakpoints in Kotlin do nothing in this session: {error}",
    }
}

msg! {
    /// Names a line's place in the breakpoint gutter, and heads the dialog
    /// that edits it.
    breakpoint_on_line(line: usize) {
        pt: "Breakpoint na linha {line}",
        en: "Breakpoint on line {line}",
    }
}

msg! {
    /// Tooltip of a breakpoint that has a condition.
    pauses_when(condition: &str) {
        pt: "Pausa quando: {condition}",
        en: "Pauses when: {condition}",
    }
}

msg! {
    /// Tooltip of a breakpoint that has a hit count.
    pauses_on_hit(count: u32) {
        pt: "Pausa na vez de número {count}",
        en: "Pauses on hit number {count}",
    }
}

msg! {
    /// Tooltip of a log point.
    logs_message(message: &str) {
        pt: "Imprime: {message}",
        en: "Logs: {message}",
    }
}

msg! {
    /// A Docker action's own `Command::spawn` failing (`docker` missing
    /// from `PATH`, e.g.) — not the build/run itself failing, which
    /// instead shows up as ordinary lines in the build output panel
    /// (`PLAN.md` Track 14 Phase 1).
    failed_to_start_docker(err: &str) {
        pt: "falha ao iniciar o Docker: {err}",
        en: "failed to start Docker: {err}",
    }
}

msg! {
    /// No registered build tool recognizes the project root. `markers` is the
    /// files the registered tools look for, so the message says what would help.
    no_build_tool_detected(markers: &str) {
        pt: "Nenhum arquivo de build ({markers}) encontrado na raiz do projeto.",
        en: "No build file ({markers}) found at the project root.",
    }
}

msg! {
    /// The build tool the project uses has no coverage run.
    coverage_unsupported(tool: &str) {
        pt: "Cobertura de código não é suportada por {tool} no momento.",
        en: "Code coverage is not supported for {tool} right now.",
    }
}

// --- Profiler (PLAN.md Track 26) -----------------------------------------

msg! {
    /// Shown when Profile is triggered but the profiler isn't cached yet: its
    /// download was kicked off, and the user should retry once it lands.
    /// (`name` is the extension's name for it.)
    profiler_installing(name: &str) {
        pt: "baixando o {name}… tente Analisar de novo quando terminar",
        en: "downloading {name}… try Profile again once it finishes",
    }
}

msg! {
    /// The profiler's background install finished.
    profiler_installed(name: &str, version: &str) {
        pt: "{name} {version} instalado",
        en: "{name} {version} installed",
    }
}

msg! {
    /// Profile was asked for, but the profiler has no build for this platform.
    profiler_unavailable(name: &str) {
        pt: "{name} não tem versão para esta plataforma",
        en: "{name} has no build for this platform",
    }
}

msg! {
    /// A capture has begun against the launched run's process.
    profiling_pid(pid: u32, secs: u32) {
        pt: "analisando o processo {pid} por {secs}s…",
        en: "profiling process {pid} for {secs}s…",
    }
}

msg! {
    /// A capture finished — `samples` is the profile's total sample count.
    profile_captured(samples: u64) {
        pt: "perfil capturado: {samples} amostras",
        en: "profile captured: {samples} samples",
    }
}

msg! {
    /// The `jacoco.xml` report couldn't be read/parsed after a "Run with
    /// Coverage" run finished successfully (`PLAN.md` Track 13 Phase 1) —
    /// a genuinely unexpected shape, not the ordinary "some tests failed"
    /// case, which `build_panel::finish_coverage` already handles inline
    /// via its own log row.
    coverage_report_failed(err: &str) {
        pt: "não foi possível ler o relatório de cobertura: {err}",
        en: "coverage report couldn't be read: {err}",
    }
}

msg! {
    unsaved_work_found(count: usize) {
        pt: "{count} arquivo(s) com alterações não salvas da sessão anterior. Restaurar?",
        en: "{count} file(s) had unsaved changes from the previous session. Restore them?",
    }
}

msg! {
    status_line_column(line: usize, column: usize) {
        pt: "Ln {line}, Col {column}",
        en: "Ln {line}, Col {column}",
    }
}

msg! {
    status_indent_spaces(width: usize) {
        pt: "Espaços: {width}",
        en: "Spaces: {width}",
    }
}

msg! {
    status_indent_tabs(width: usize) {
        pt: "Tabulações: {width}",
        en: "Tabs: {width}",
    }
}

msg! {
    install_failed(tool: &str, err: &str) {
        pt: "a instalação de {tool} falhou: {err}",
        en: "Installing {tool} failed: {err}",
    }
}

msg! {
    language_server_install_failed(server: &str, err: &str) {
        pt: "a instalação de {server} falhou: {err}",
        en: "Installing {server} failed: {err}",
    }
}

msg! {
    /// Settings > Language Servers…, a server the user installs themselves: where it was found.
    server_found_at(path: &str) {
        pt: "Encontrado: {path}",
        en: "Found: {path}",
    }
}

msg! {
    /// The same, when it was not found: `binary` is the program looked for.
    server_not_found(binary: &str) {
        pt: "Não encontrado: instale `{binary}` (no PATH ou no ambiente do projeto) ou informe o caminho abaixo.",
        en: "Not found: install `{binary}` (on PATH or in the project's environment), or set its path below.",
    }
}

msg! {
    /// A server that could not start because its program does not exist:
    /// `server` is its display name, `binary` the program looked for.
    language_server_not_found(server: &str, binary: &str) {
        pt: "{server} não encontrado: instale `{binary}` (no PATH ou no ambiente do projeto) ou informe o caminho em Configurações > Servidores de Linguagem…",
        en: "{server} not found: install `{binary}` (on PATH or in the project's environment), or set its path in Settings > Language Servers…",
    }
}

msg! {
    installed_version(version: &str) {
        pt: "Instalado: {version}",
        en: "Installed: {version}",
    }
}

msg! {
    up_to_date_at(version: &str) {
        pt: "Atualizado ({version})",
        en: "Up to date ({version})",
    }
}

msg! {
    githubs_latest(version: &str) {
        pt: "Mais recente no GitHub: {version}",
        en: "GitHub's latest: {version}",
    }
}

msg! {
    update_check_failed(err: &str) {
        pt: "a verificação de atualizações falhou: {err}",
        en: "Update check failed: {err}",
    }
}

msg! {
    /// Hover text on Install/Reinstall, explaining why the pinned version
    /// is what gets installed even when GitHub has something newer.
    install_pin_explanation(pinned: &str) {
        pt: "Instalar sempre usa a versão {pinned}, que este app verificou que roda corretamente — \
             não necessariamente a mais nova no GitHub. Um lançamento mais recente ali é esperado, \
             não um problema; Reinstalar ainda vai instalar {pinned}, a menos que uma atualização \
             futura do FoxGarden mude esse pin.",
        en: "Install always uses {pinned}, the version this app has verified actually runs \
             correctly — not necessarily whatever's newest on GitHub. A newer release here is \
             expected, not a problem; Reinstall will still install {pinned} unless a future \
             FoxGarden update changes that pin.",
    }
}

msg! {
    installs_from(name: &str, version: &str, repo: &str) {
        pt: "Instala {name} {version}, a partir de {repo}",
        en: "Installs {name} {version}, from {repo}",
    }
}

msg! {
    available_upstream(version: &str) {
        pt: "{version} disponível no upstream (ainda não fixada)",
        en: "{version} available upstream (not yet pinned)",
    }
}

// --- The status bar -----------------------------------------------------

msg! {
    /// A language server whose `initialize` handshake is still in flight —
    /// `name` is the server's own product name (`JDTLS`), never translated.
    starting_language_server(name: &str) {
        pt: "Iniciando {name}…",
        en: "Starting {name}…",
    }
}

msg! {
    /// A `Ready` language server still importing the project in the
    /// background (`LspState::indexing_servers`) — `name` is the server's
    /// own product name, same as `starting_language_server`. Paired with
    /// that job's own latest `language/status` message as the bar's
    /// `Activity::detail`, exactly like `installing_named` pairs with an
    /// install's own progress line.
    indexing_language_server(name: &str) {
        pt: "Indexando {name}…",
        en: "Indexing {name}…",
    }
}

msg! {
    /// A background install of a language server or an external tool.
    /// [`crate::Strings::install`]'s own `installing` is the dialog's
    /// button-adjacent "Installing…" with nothing to name; this one names
    /// what's being installed, since the status bar has no surrounding
    /// dialog to say which.
    installing_named(name: &str) {
        pt: "Instalando {name}…",
        en: "Installing {name}…",
    }
}

msg! {
    checking_for_updates_to(name: &str) {
        pt: "Verificando atualizações de {name}…",
        en: "Checking {name} for updates…",
    }
}

// --- Generate / Override Method -----------------------------------------

msg! {
    /// Alt+Enter on a name that nothing can be imported for.
    no_import_found(name: &str) {
        pt: "Nada a importar para {name}.",
        en: "Nothing to import for {name}.",
    }
}

msg! {
    no_superclass(class_name: &str) {
        pt: "{class_name} não tem superclasse nem interface de onde sobrescrever métodos.",
        en: "{class_name} has no superclass or interface to override methods from.",
    }
}

msg! {
    // Reachable since languages became extension-contributed (`PLAN.md`
    // Track 24 Phase 2): a language can be registered without this build
    // having a grammar for it, and anything that reads code structure
    // needs one. Names the language so the message says which support is
    // missing rather than just that something failed.
    no_grammar_for_language(language: &str) {
        pt: "Sem gramática instalada para {language}; este recurso precisa dela.",
        en: "No grammar installed for {language}; this feature needs one.",
    }
}

// --- File > New Project… -------------------------------------------------

msg! {
    /// The wizard's own preview line, shown once Location/Artifact ID are
    /// both filled in — states exactly where Create will scaffold to,
    /// before the user commits to it.
    will_create_project(path: &str) {
        pt: "Será criado em: {path}",
        en: "Will create: {path}",
    }
}

msg! {
    /// `.foxgarden/run_configs.json` exists but could not be read or parsed
    /// — reported instead of treating it as "no configs", which would let
    /// the next save overwrite it.
    run_configs_unreadable(err: &str) {
        pt: "não foi possível ler as configurações de execução: {err}",
        en: "couldn't read the run configurations: {err}",
    }
}

msg! {
    /// The Run menu's list of run configurations, by the one a plain Run takes.
    configuration(name: &str) {
        pt: "Configuração: {name}",
        en: "Configuration: {name}",
    }
}

msg! {
    /// Run > Pause on Exceptions: opens the dialog that chooses the classes to
    /// pause on, where there are `count` already.
    exception_classes(count: usize) {
        pt: "Só Algumas Classes… ({count})",
        en: "Only Some Classes… ({count})",
    }
}

msg! {
    /// Command palette: runs the run configuration `name`.
    run_configuration(name: &str) {
        pt: "Executar Configuração: {name}",
        en: "Run Configuration: {name}",
    }
}

msg! {
    /// Command palette: debugs the run configuration `name`.
    debug_configuration(name: &str) {
        pt: "Depurar Configuração: {name}",
        en: "Debug Configuration: {name}",
    }
}

msg! {
    /// The Build tab's button after a test run in which `count` failed.
    run_failed_tests(count: usize) {
        pt: "Executar Testes que Falharam ({count})",
        en: "Rerun Failed Tests ({count})",
    }
}

msg! {
    /// Saving Settings > Project Settings to `.foxgarden/project.json`.
    project_settings_unsaved(err: &str) {
        pt: "não foi possível salvar as configurações do projeto: {err}",
        en: "couldn't save the project settings: {err}",
    }
}

msg! {
    /// Under a runtime field when none is registered to pick from; `kind` is
    /// the Settings entry that lists them ("JDKs").
    no_runtimes_to_pick(kind: &str) {
        pt: "Registre um em Configurações > {kind}… para escolhê-lo aqui.",
        en: "Register one in Settings > {kind}… to pick it here.",
    }
}

msg! {
    /// Saving the language-server root to `.foxgarden/project.json`.
    server_root_unsaved(err: &str) {
        pt: "não foi possível salvar a raiz dos servidores de linguagem: {err}",
        en: "couldn't save the language server root: {err}",
    }
}

msg! {
    /// Hovering a project-tree folder some language servers are rooted at;
    /// `names` lists them.
    server_root_of(names: &str) {
        pt: "Raiz de: {names}",
        en: "Language server root of: {names}",
    }
}

msg! {
    scaffold_failed(err: &str) {
        pt: "falha ao gerar o projeto: {err}",
        en: "failed to scaffold the project: {err}",
    }
}

msg! {
    scaffolded_but_config_save_failed(root: &str, err: &str) {
        pt: "{root} foi gerado, mas não foi possível salvar sua configuração de projeto: {err}",
        en: "scaffolded {root} but couldn't save its project config: {err}",
    }
}

msg! {
    scaffolded_but_open_failed(root: &str, err: &str) {
        pt: "{root} foi gerado, mas não foi possível abri-lo: {err}",
        en: "scaffolded {root} but couldn't open it: {err}",
    }
}

msg! {
    superclass_not_in_project(super_name: &str) {
        pt: "{super_name} não foi encontrado neste projeto nem nas bibliotecas lidas até agora.",
        en: "{super_name} was not found in this project or in the libraries read so far.",
    }
}

msg! {
    failed_to_read(path: &str, err: &str) {
        pt: "falha ao ler {path}: {err}",
        en: "failed to read {path}: {err}",
    }
}

msg! {
    no_overridable_methods(super_name: &str) {
        pt: "Nenhum método sobrescrevível encontrado em {super_name} \
             (ou todos já foram sobrescritos).",
        en: "No overridable methods found on {super_name} (or they're all already overridden).",
    }
}

msg! {
    /// The find bar's count while the selection is on a match.
    find_position(current: usize, total: usize) {
        pt: "{current} de {total}",
        en: "{current} of {total}",
    }
}

msg! {
    /// The find bar's count while the selection is on none of two or more
    /// matches.
    find_count(total: usize) {
        pt: "{total} resultados",
        en: "{total} matches",
    }
}

msg! {
    /// Find in files: how many matches, in how many files.
    search_summary(matches: usize, files: usize) {
        pt: "{matches} resultados em {files} arquivos",
        en: "{matches} matches in {files} files",
    }
}

msg! {
    /// Find in files: several matches, all in one file.
    search_summary_one_file(matches: usize) {
        pt: "{matches} resultados em 1 arquivo",
        en: "{matches} matches in 1 file",
    }
}

msg! {
    /// Find in files stopped at its cap; the query should be narrowed.
    search_capped(matches: usize, files: usize) {
        pt: "Os primeiros {matches} resultados, em {files} arquivos: refine a pesquisa",
        en: "First {matches} matches, in {files} files: narrow the search",
    }
}

msg! {
    /// Find in files: a glob in the include or exclude field does not compile.
    search_invalid_glob(glob: &str) {
        pt: "Padrão inválido: {glob}",
        en: "Invalid pattern: {glob}",
    }
}

msg! {
    /// Replace in files' confirmation; `what` is the search's summary
    /// ("3 matches in 2 files").
    replace_in_files_confirm(what: &str) {
        pt: "Substituir {what}?",
        en: "Replace {what}?",
    }
}

msg! {
    /// After a replace in files; `what` as in `replace_in_files_confirm`.
    replaced_in_files(what: &str) {
        pt: "Substituição feita: {what}",
        en: "Replaced {what}",
    }
}

msg! {
    /// Replace in files could not rewrite some files, one per line.
    replace_in_files_failed(details: &str) {
        pt: "não foi possível substituir em:\n{details}",
        en: "could not replace in:\n{details}",
    }
}

#[cfg(test)]
#[path = "msg_test.rs"]
mod msg_test;

// --- Extensions > Manage Extensions… -------------------------------------

msg! {
    /// The uninstall confirmation's heading.
    uninstall_extension(name: &str) {
        pt: "Desinstalar {name}?",
        en: "Uninstall {name}?",
    }
}

msg! {
    /// The picked folder holds no loadable `extension.toml`.
    extension_not_loadable(why: &str) {
        pt: "A pasta não é uma extensão válida: {why}",
        en: "The folder is not a valid extension: {why}",
    }
}

msg! {
    extension_invalid_id(id: &str) {
        pt: "O id \"{id}\" não pode nomear uma pasta de extensão.",
        en: "The id \"{id}\" cannot name an extension folder.",
    }
}

msg! {
    extension_already_installed(id: &str) {
        pt: "\"{id}\" já está instalada. Desinstale-a primeiro.",
        en: "\"{id}\" is already installed. Uninstall it first.",
    }
}

msg! {
    extension_already_in_folder() {
        pt: "Essa pasta já está na pasta de extensões.",
        en: "That folder is already in the extensions folder.",
    }
}

msg! {
    extension_symbolic_link(path: &str) {
        pt: "A extensão contém um link simbólico, que não é copiado: {path}",
        en: "The extension holds a symbolic link, which is not copied: {path}",
    }
}

msg! {
    extension_not_installed(path: &str) {
        pt: "{path} não é uma extensão instalada.",
        en: "{path} is not an installed extension.",
    }
}

msg! {
    /// Copying, removing or opening the extensions folder failed.
    extension_folder_failed(why: &str) {
        pt: "Falha na pasta de extensões: {why}",
        en: "The extensions folder failed: {why}",
    }
}

msg! {
    /// Under the ways to call a function that the parameter popup has room for.
    more_signatures(count: usize) {
        pt: "+{count} outras",
        en: "+{count} more",
    }
}
