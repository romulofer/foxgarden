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

// After the macro, which they use.
mod code;
mod extensions;
mod files;
mod projects;
mod running;
mod search;
mod tools;

pub use code::*;
pub use extensions::*;
pub use files::*;
pub use projects::*;
pub use running::*;
pub use search::*;
pub use tools::*;

// --- Help > About -------------------------------------------------------

msg! {
    /// The app version line in the About dialog.
    version(version: &str) {
        pt: "Versão {version}",
        en: "Version {version}",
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

#[cfg(test)]
#[path = "msg_test.rs"]
mod msg_test;
