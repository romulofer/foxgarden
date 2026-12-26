use super::*;

#[test]
fn sha256_hex_matches_a_known_vector() {
    assert_eq!(
        sha256_hex(b"hello"),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
}

#[test]
fn verify_accepts_the_pinned_bytes_in_either_case() {
    let pin = sha256_hex(b"hello");
    assert!(verify("Tool", &pin, b"hello").is_ok());
    assert!(verify("Tool", &pin.to_ascii_uppercase(), b"hello").is_ok());
}

#[test]
fn verify_refuses_bytes_that_do_not_match() {
    let error = verify("Tool", &sha256_hex(b"hello"), b"substituted").expect_err("must be refused");
    assert!(error.contains("Tool"), "{error}");
    assert!(error.contains("refusing"), "{error}");
}

#[test]
fn a_text_is_only_fetched_over_https() {
    assert!(fetch_text("http://localhost:1/").unwrap_err().contains("https"));
}

#[test]
fn a_download_that_is_a_program_is_written_for_the_user_to_run() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("server/marksman");
    write_program(b"#!/bin/sh\necho hi\n", &path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"#!/bin/sh\necho hi\n");
    #[cfg(unix)]
    assert_eq!(std::process::Command::new(&path).output().unwrap().stdout, b"hi\n");
}
