//! A path with its links followed, as other programs take it.

use std::path::{Path, PathBuf};

/// `path` absolute, without links. `std::fs::canonicalize` alone gives
/// `\\?\C:\work` on Windows, which `cmd`, Java, Node and language servers do
/// not take.
pub fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(path)?;
    match real.to_str().and_then(without_verbatim) {
        Some(plain) if cfg!(windows) => Ok(PathBuf::from(plain)),
        _ => Ok(real),
    }
}

/// `C:\work` of `\\?\C:\work`, `\\server\share` of `\\?\UNC\server\share`.
/// `None` for a path that has no other spelling.
fn without_verbatim(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    let mut characters = rest.chars();
    let has_drive = characters.next()?.is_ascii_alphabetic() && characters.next()? == ':';
    has_drive.then(|| rest.to_string())
}

#[cfg(test)]
#[path = "real_path_test.rs"]
mod real_path_test;
