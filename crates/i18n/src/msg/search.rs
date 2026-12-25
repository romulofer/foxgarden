//! Find, in a file and in the project's files.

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
