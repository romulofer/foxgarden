//! Fetching a file an extension pinned by URL and SHA-256: the one download
//! path the language server, analyzer and profiler installers share.
//!
//! Pinning the version alone isn't integrity: a release asset can be
//! deleted and re-uploaded under the same tag, and the download is a plain
//! HTTPS GET whose only guarantee is "someone with a valid certificate for
//! this host served me some bytes". What is downloaded becomes code the
//! editor runs, so a download that does not hash to the pin is refused.

use std::io::Read;

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;

    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The whole body `url` serves.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut response = ureq::get(url).call().map_err(|e| format!("download failed: {e}"))?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("download failed: {e}"))?;
    Ok(bytes)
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

#[cfg(test)]
#[path = "pinned_download_test.rs"]
mod pinned_download_test;
