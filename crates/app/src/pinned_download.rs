//! Fetching a file an extension pinned by URL and SHA-256: the one download
//! path the language server, analyzer and profiler installers share.
//!
//! Pinning the version alone isn't integrity: a release asset can be
//! deleted and re-uploaded under the same tag, and the download is a plain
//! HTTPS GET whose only guarantee is "someone with a valid certificate for
//! this host served me some bytes". What is downloaded becomes code the
//! editor runs, so a download that does not hash to the pin is refused.

use std::path::Path;
use std::time::Duration;

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;

    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The whole body `url` serves.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let request = ureq::get(url)
        .config()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_global(Some(DOWNLOAD_TIME))
        .build();
    let mut response = request.call().map_err(|e| format!("download failed: {e}"))?;
    let body = response.body_mut().with_config().limit(MAX_DOWNLOAD);
    body.read_to_vec().map_err(|e| format!("download failed: {e}"))
}

/// Enough for the largest of them over a slow line.
const DOWNLOAD_TIME: Duration = Duration::from_secs(30 * 60);

/// More than any of them has, and still not all of the memory.
const MAX_DOWNLOAD: u64 = 1024 * 1024 * 1024;

/// The most a page read by [`fetch_text`] may hold.
const MAX_TEXT: u64 = 16 * 1024 * 1024;

/// The text at `url`, for an extension's search ([`syntax::found_libraries`]).
pub fn fetch_text(url: &str) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err(format!("not an https address: {url}"));
    }
    text_at(url)
}

/// The text at `url`, where a program's newest version is told. GitHub answers
/// only who gives a name.
pub fn fetch_version_page(url: &str) -> Result<String, String> {
    read_text(ureq::get(url).header("User-Agent", "foxgarden")).map_err(|err| format!("update check failed: {err}"))
}

fn text_at(url: &str) -> Result<String, String> {
    read_text(ureq::get(url))
}

fn read_text(request: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<String, String> {
    let timeout = Some(Duration::from_secs(45));
    let mut response = request.config().timeout_global(timeout).build().call().map_err(|err| err.to_string())?;
    response.body_mut().with_config().limit(MAX_TEXT).read_to_string().map_err(|err| err.to_string())
}

/// The index of extensions at `url`: over https, or from this very computer,
/// where whoever writes an index tries it.
pub fn fetch_index(url: &str) -> Result<String, String> {
    is_private(url)?;
    text_at(url)
}

/// The archive of an extension that an index names, verified.
pub fn fetch_extension(name: &str, url: &str, sha256: &str) -> Result<Vec<u8>, String> {
    is_private(url)?;
    fetch_verified(name, url, sha256)
}

/// An error where what `url` serves could be read or changed on its way.
fn is_private(url: &str) -> Result<(), String> {
    let authority = url.strip_prefix("http://").map(|rest| rest.split(['/', '?', '#', '\\']).next().unwrap_or_default());
    let host = authority.map(|authority| authority.split_once(':').map_or(authority, |(host, _)| host));
    let is_here = matches!(host, Some("localhost" | "127.0.0.1")) && !url.contains('@');
    if is_here || url.starts_with("https://") { Ok(()) } else { Err(format!("not an https address: {url}")) }
}

/// Refuses `downloaded` unless it hashes to `sha256` (lowercase hex; an
/// uppercase pin is accepted too). `name` says what was downloaded, for the
/// message.
pub fn verify(name: &str, sha256: &str, downloaded: &[u8]) -> Result<(), String> {
    let actual = sha256_hex(downloaded);
    if actual != sha256.to_ascii_lowercase() {
        return Err(format!(
            "{name}'s download doesn't match its expected checksum (expected {sha256}, got {actual}) — refusing to install it"
        ));
    }
    Ok(())
}

/// Downloads `url` and verifies it against `sha256`.
pub fn fetch_verified(name: &str, url: &str, sha256: &str) -> Result<Vec<u8>, String> {
    let bytes = download(url)?;
    verify(name, sha256, &bytes)?;
    Ok(bytes)
}

/// Extracts a `.zip` archive's bytes into `dir`.
pub fn extract_zip(bytes: &[u8], dir: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a valid zip: {e}"))?;
    archive.extract(dir).map_err(|e| format!("failed to extract archive: {e}"))
}

/// Extracts a gzipped tarball's bytes into `dir`.
pub fn extract_tar_gz(bytes: &[u8], dir: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    archive.unpack(dir).map_err(|e| format!("failed to extract archive: {e}"))
}

/// Extracts either of them, told by how it begins.
pub fn extract_any(bytes: &[u8], dir: &Path) -> Result<(), String> {
    match bytes {
        [b'P', b'K', ..] => extract_zip(bytes, dir),
        [0x1f, 0x8b, ..] => extract_tar_gz(bytes, dir),
        _ => Err("neither a .zip nor a .tar.gz".to_string()),
    }
}

/// Writes a download that is a program, not an archive, to `path`, for the user
/// to run.
pub fn write_program(downloaded: &[u8], path: &Path) -> Result<(), String> {
    let write = || {
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::write(path, downloaded)?;
        #[cfg(unix)]
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        Ok(())
    };
    write().map_err(|error: std::io::Error| format!("couldn't write {}: {error}", path.display()))
}

#[cfg(test)]
#[path = "pinned_download_test.rs"]
mod pinned_download_test;
