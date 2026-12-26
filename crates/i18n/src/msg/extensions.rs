//! Extensions > Manage Extensions….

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
    extension_index_failed(why: &str) {
        pt: "O índice não pôde ser lido: {why}",
        en: "The index could not be read: {why}",
    }
}

msg! {
    /// Beside the index's address; the hover says what is wrong with each.
    extension_index_left_out(count: usize) {
        pt: "{count} com erro",
        en: "{count} with errors",
    }
}

msg! {
    extension_download_failed(name: &str, why: &str) {
        pt: "{name} não foi instalada: {why}",
        en: "{name} was not installed: {why}",
    }
}

msg! {
    update_extension(version: &str) {
        pt: "Atualizar para {version}",
        en: "Update to {version}",
    }
}
