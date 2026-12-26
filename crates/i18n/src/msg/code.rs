//! Formatting, linting, quick fixes and generated code.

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
    /// In the quick fixes, in place of a search that found nothing.
    no_library_found(name: &str) {
        pt: "Nenhuma biblioteca encontrada para {name}",
        en: "No library found for {name}",
    }
}

msg! {
    /// In the quick fixes, in place of a search that did not work.
    library_search_failed(error: &str) {
        pt: "A busca falhou: {error}",
        en: "The search failed: {error}",
    }
}

msg! {
    /// On a type the file uses without having it.
    name_without_import(name: &str) {
        pt: "{name} não está importado. As correções rápidas mostram de onde importar.",
        en: "{name} is not imported. The quick fixes show where it can be imported from.",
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
    /// Under the ways to call a function that the parameter popup has room for.
    more_signatures(count: usize) {
        pt: "+{count} outras",
        en: "+{count} more",
    }
}
