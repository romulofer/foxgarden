//! Analyzers, language servers and runtimes: finding, installing, updating.

msg! {
    /// The button that registers one more install of a runtime kind
    /// (`item` is the extension's name for it, e.g. "JDK").
    add_runtime(item: &str) {
        pt: "Adicionar {item}…",
        en: "Add {item}…",
    }
}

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
    language_server_removal_failed(server: &str, err: &str) {
        pt: "não foi possível apagar a cópia instalada de {server}: {err}",
        en: "The installed copy of {server} could not be deleted: {err}",
    }
}

msg! {
    /// The confirmation to uninstall a language server: `others` are those
    /// installed in the same packages.
    also_uninstalls(others: &str) {
        pt: "Vem nos mesmos pacotes e também sai: {others}.",
        en: "In the same packages, and goes too: {others}.",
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
    /// A server that was stopped for the memory it used, in megabytes.
    language_server_over_memory(server: &str, used: &str, limit: &str) {
        pt: "{server} foi parado: usava {used} MB de memória, e o limite é {limit} MB. Aumente-o em Configurações > Servidores de Linguagem…, ou use só uma pasta do projeto como raiz do servidor (menu da pasta na árvore).",
        en: "{server} was stopped: it used {used} MB of memory, and the limit is {limit} MB. Raise it in Settings > Language Servers…, or have the server see one folder of the project only (the folder's menu in the tree).",
    }
}

msg! {
    /// The same for a server that FoxGarden can install.
    language_server_not_installed(server: &str, binary: &str) {
        pt: "{server} não encontrado: instale-o em Configurações > Servidores de Linguagem…, ou instale `{binary}` no ambiente do projeto ou no PATH.",
        en: "{server} not found: install it in Settings > Language Servers…, or install `{binary}` in the project's environment or on PATH.",
    }
}

msg! {
    /// Settings > Language Servers…, a server that can be installed there and was not found: `binary` is
    /// the program looked for.
    server_not_found_nor_installed(binary: &str) {
        pt: "`{binary}` não encontrado no ambiente do projeto nem no PATH: clique em Instalar ou informe o caminho abaixo.",
        en: "`{binary}` was not found in the project's environment or on PATH: click Install, or set its path below.",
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
    /// In Settings > Keyboard Shortcuts…: `others` are the commands with the
    /// same keys.
    shortcut_conflict(keys: &str, others: &str) {
        pt: "{keys} também é de: {others}",
        en: "{keys} is also used by: {others}",
    }
}

msg! {
    /// In the component map: which of `names` goes to `label` cannot be told.
    several_components_fit(label: &str, type_name: &str, names: &str) {
        pt: "{label} ({type_name}): vários servem: {names}",
        en: "{label} ({type_name}): several fit: {names}",
    }
}

msg! {
    /// In the component map, for those a column leaves out.
    more_components(count: usize) {
        pt: "mais {count}",
        en: "{count} more",
    }
}

msg! {
    /// In a terminal's tab, once its shell is gone.
    shell_ended(code: u32) {
        pt: "O shell terminou (código {code}). Feche esta aba ou abra outra.",
        en: "The shell has ended (exit code {code}). Close this tab or open another.",
    }
}

msg! {
    /// Which release a project's build file asks for, and where it says so.
    release_declared(release: &str, file: &str, setting: &str) {
        pt: "{release}, de {file} ({setting})",
        en: "{release}, from {file} ({setting})",
    }
}

msg! {
    installing_checks(name: &str) {
        pt: "Verificando os pré-requisitos de {name}…",
        en: "Checking what {name} needs…",
    }
}

msg! {
    downloading(what: &str) {
        pt: "Baixando {what}…",
        en: "Downloading {what}…",
    }
}

msg! {
    extracting(what: &str) {
        pt: "Extraindo {what}…",
        en: "Extracting {what}…",
    }
}

msg! {
    starting_install(name: &str) {
        pt: "Iniciando a instalação de {name}…",
        en: "Starting to install {name}…",
    }
}
