//! Opening, saving, naming and deleting files.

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
    failed_to_reopen_tab(err: &str) {
        pt: "falha ao reabrir a aba: {err}",
        en: "failed to reopen tab: {err}",
    }
}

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
    /// The title of what asks before a type is renamed.
    rename_type_to(old: &str, new: &str) {
        pt: "Renomear {old} para {new}",
        en: "Rename {old} to {new}",
    }
}

msg! {
    /// A file, or the variables of a name, in the list of what is renamed.
    old_to_new(old: &str, new: &str) {
        pt: "{old} para {new}",
        en: "{old} to {new}",
    }
}

msg! {
    renamed_in_files(count: usize) {
        pt: "Arquivos que mudam: {count}",
        en: "Files that change: {count}",
    }
}

msg! {
    more_kept_names(count: usize) {
        pt: "e mais {count}",
        en: "and {count} more",
    }
}

msg! {
    type_renamed(old: &str, new: &str, count: usize) {
        pt: "{old} agora é {new}. Arquivos alterados: {count}",
        en: "{old} is now {new}. Files changed: {count}",
    }
}

msg! {
    type_exists(name: &str) {
        pt: "o pacote já tem um tipo chamado {name}",
        en: "the package already has a type called {name}",
    }
}

msg! {
    /// Another type of the new name is used where the renamed one would be.
    type_name_taken(name: &str, path: &str) {
        pt: "{path} já usa outro tipo chamado {name}",
        en: "{path} already uses another type called {name}",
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
        pt: "Mover o diretório {name} e tudo que há dentro dele para a lixeira?",
        en: "Move directory {name} and everything inside it to the trash?",
    }
}

msg! {
    confirm_delete_file(name: &str) {
        pt: "Mover {name} para a lixeira?",
        en: "Move {name} to the trash?",
    }
}

msg! {
    /// Deliberately not pluralised: this branch is only reached with two or
    /// more selected items, so "1 item" can never occur.
    confirm_delete_many(count: usize) {
        pt: "Mover {count} itens para a lixeira?",
        en: "Move {count} items to the trash?",
    }
}

msg! {
    failed_to_refresh_tree(err: &str) {
        pt: "falha ao atualizar a árvore do projeto: {err}",
        en: "failed to refresh project tree: {err}",
    }
}

msg! {
    unsaved_work_found(count: usize) {
        pt: "{count} arquivo(s) com alterações não salvas da sessão anterior. Restaurar?",
        en: "{count} file(s) had unsaved changes from the previous session. Restore them?",
    }
}

msg! {
    staged_changes(count: usize) {
        pt: "Alterações no stage ({count})",
        en: "Staged Changes ({count})",
    }
}

msg! {
    unstaged_changes(count: usize) {
        pt: "Alterações ({count})",
        en: "Changes ({count})",
    }
}

msg! {
    /// Asked once the trash did not take them; `failures` has a line for each.
    confirm_delete_for_good(failures: &str) {
        pt: "Isto não pôde ser movido para a lixeira:\n{failures}\n\nExcluir definitivamente? Isso não pode ser desfeito.",
        en: "This could not be moved to the trash:\n{failures}\n\nDelete it for good? This cannot be undone.",
    }
}

msg! {
    /// The New Folder row's prompt, naming the directory it is made in.
    new_folder_in(dir: &str) {
        pt: "Nova pasta em {dir}:",
        en: "New folder in {dir}:",
    }
}

msg! {
    failed_to_create_folder(err: &str) {
        pt: "Falha ao criar a pasta: {err}",
        en: "Failed to create the folder: {err}",
    }
}

msg! {
    failed_to_show_folder(err: &str) {
        pt: "Falha ao abrir o gerenciador de arquivos: {err}",
        en: "Failed to open the file manager: {err}",
    }
}
