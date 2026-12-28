//! Building, running, testing, debugging and profiling.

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
    /// The run gutter's ▶ tooltip on a task that a build file declares.
    run_task(name: &str) {
        pt: "Executar a tarefa {name}",
        en: "Run task {name}",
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
    /// The debugger is a program of its own that the editor downloads.
    debugger_not_installed(name: &str) {
        pt: "O {name} não está instalado. Instale-o em Configurações > Ferramentas Externas…",
        en: "{name} is not installed. Install it in Settings > External Tools…",
    }
}

msg! {
    /// The debugger is being downloaded, asked for by Debug.
    debugger_installing(name: &str) {
        pt: "baixando o {name}… tente Depurar de novo quando terminar",
        en: "downloading {name}… try Debug again once it finishes",
    }
}

msg! {
    /// The debugger's own program did not start, or ended before anything was
    /// debugged. `error` is the last it said.
    debug_adapter_ended(error: &str) {
        pt: "O depurador não iniciou: {error}",
        en: "The debugger did not start: {error}",
    }
}

msg! {
    /// Beside the stack of the paused program that is shown: how many other
    /// programs of the same run wait too.
    debug_others_paused(count: usize) {
        pt: "(outros parados: {count})",
        en: "(others paused: {count})",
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
    tests_summary(total: usize, passed: usize, failed: usize, errored: usize, skipped: usize) {
        pt: "Testes: {total} no total, {passed} com sucesso, {failed} com falha, {errored} com erro, {skipped} ignorados",
        en: "Tests: {total} total, {passed} passed, {failed} failed, {errored} errored, {skipped} skipped",
    }
}

msg! {
    failed_test(name: &str) {
        pt: "FALHOU  {name}",
        en: "FAILED  {name}",
    }
}

msg! {
    coverage_summary(files: usize) {
        pt: "Cobertura: {files} arquivo(s) com dados",
        en: "Coverage: {files} source file(s) with data",
    }
}

msg! {
    coverage_not_read(err: &str) {
        pt: "O relatório de cobertura não pôde ser lido: {err}",
        en: "The coverage report could not be read: {err}",
    }
}

msg! {
    no_coverage_from(tool: &str) {
        pt: "{tool} não informa cobertura",
        en: "{tool} reports no coverage data",
    }
}

msg! {
    container_not_run(err: &str) {
        pt: "Falha ao executar o contêiner: {err}",
        en: "Failed to run the container: {err}",
    }
}

msg! {
    program_not_launched(err: &str) {
        pt: "Falha ao iniciar: {err}",
        en: "Failed to launch: {err}",
    }
}

msg! {
    classpath_not_resolved(err: &str) {
        pt: "Falha ao resolver o classpath: {err}",
        en: "Failed to resolve the run classpath: {err}",
    }
}
