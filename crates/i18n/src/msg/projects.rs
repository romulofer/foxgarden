//! Opening, creating and configuring projects.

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
    /// The wizard's own preview line, shown once Location/Artifact ID are
    /// both filled in — states exactly where Create will scaffold to,
    /// before the user commits to it.
    will_create_project(path: &str) {
        pt: "Será criado em: {path}",
        en: "Will create: {path}",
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
    libraries_not_read(err: &str) {
        pt: "As bibliotecas do projeto não puderam ser lidas: {err}",
        en: "The project's libraries could not be read: {err}",
    }
}
