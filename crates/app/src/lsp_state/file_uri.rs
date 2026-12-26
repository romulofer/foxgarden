//! Between file paths and `file:` URIs.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use fg_extension::real_path;
use lsp_types::Uri;

/// Memo table for `file_uri` — every successful `path -> Uri` resolution,
/// so the `canonicalize` syscall inside it is paid once per file instead of
/// once per call. It's called in a linear scan over every open document on
/// *every* `publishDiagnostics` a server sends (jdt.ls sends them in bursts
/// while indexing), which turned a background server's chatter into
/// hundreds of stat calls per frame.
///
/// Only successes are cached: a failure means the path didn't resolve
/// *yet* (a file being written out from under an open tab), and must be
/// retried rather than remembered. Capped, and cleared wholesale when full,
/// since the working set is "files open in this session" — a bounded
/// number in practice, and a rebuild costs one syscall per file.
static FILE_URI_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Uri>>> =
    std::sync::OnceLock::new();

/// How many resolved URIs `FILE_URI_CACHE` keeps before it's cleared.
const FILE_URI_CACHE_CAP: usize = 1024;

pub(super) fn file_uri(path: &Path) -> Result<Uri, String> {
    let cache = FILE_URI_CACHE.get_or_init(Default::default);
    if let Ok(cached) = cache.lock()
        && let Some(uri) = cached.get(path)
    {
        return Ok(uri.clone());
    }
    let uri = resolve_file_uri(path)?;
    if let Ok(mut cached) = cache.lock() {
        if cached.len() >= FILE_URI_CACHE_CAP {
            cached.clear();
        }
        cached.insert(path.to_path_buf(), uri.clone());
    }
    Ok(uri)
}

/// The URI of a file that may be gone by now: its folder is resolved as
/// `file_uri` would, its own name is taken as it is. Not memoized, so a large
/// checkout does not push the open documents out of `FILE_URI_CACHE`.
pub(super) fn changed_file_uri(path: &Path) -> Option<Uri> {
    let folder = real_path(path.parent()?).ok()?;
    encode_file_uri(&folder.join(path.file_name()?)).ok()
}

fn resolve_file_uri(path: &Path) -> Result<Uri, String> {
    let path = real_path(path)
        .map_err(|error| format!("cannot resolve LSP project root {}: {error}", path.display()))?;
    encode_file_uri(&path)
}

pub(super) fn encode_file_uri(path: &Path) -> Result<Uri, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("LSP project root is not UTF-8: {}", path.display()))?;
    let normalized = if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_string()
    };
    let encoded: String = normalized
        .bytes()
        .flat_map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' | b':' => vec![byte as char],
            other => format!("%{other:02X}").chars().collect(),
        })
        .collect();
    let uri = if cfg!(windows) {
        format!("file:///{encoded}")
    } else {
        format!("file://{encoded}")
    };
    Uri::from_str(&uri).map_err(|error| format!("invalid LSP file URI: {error}"))
}

/// `file_uri`'s own reverse direction — decodes a `file`-scheme URI (as a
/// real server's `textDocument/definition` reply carries) back to a
/// filesystem `PathBuf`. `None` for anything not `file`-scheme: a server's
/// own virtual document (`VirtualDocuments`, a decompiled class say) is
/// `goto_definition`'s job to resolve via `request_virtual_document`
/// instead, never a real path here.
pub(crate) fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    let text = uri.as_str();
    let rest = text.strip_prefix("file://")?;
    let path = percent_decode(rest);
    Some(PathBuf::from(if cfg!(windows) { windows_path(&path) } else { path }))
}

/// `C:\work` of `/c:/work`: servers write the drive in either case.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_path(path: &str) -> String {
    let mut path = path.strip_prefix('/').unwrap_or(path).replace('/', "\\");
    if path.as_bytes().get(1) == Some(&b':') {
        path[..1].make_ascii_uppercase();
    }
    path
}

/// Whether both name one file, however each is spelled: a server may leave
/// `(` as it is or write a drive as `c%3A`.
pub(super) fn is_same_file(a: &Uri, b: &Uri) -> bool {
    a == b || uri_to_path(a).is_some_and(|path| Some(path) == uri_to_path(b))
}

/// `file_uri`'s own percent-*encode* step, reversed. Malformed `%XX`
/// escapes (a stray `%` not followed by two hex digits) pass through
/// verbatim rather than erroring — real servers only ever emit escapes
/// `file_uri` itself could have produced, so this only needs to undo those,
/// not validate arbitrary input.
pub(super) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 3 <= bytes.len()
            && let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "file_uri_test.rs"]
mod file_uri_test;
