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
fn an_index_comes_over_https_or_from_this_computer() {
    for url in ["https://example.org/index.json", "http://localhost:8000/index.json", "http://127.0.0.1/i"] {
        assert_eq!(is_private(url), Ok(()), "{url}");
    }
    for url in [
        "http://example.org/index.json",
        "http://localhost.example.org/",
        "http://localhost:1@example.org/",
        "http://localhost@example.org/",
        "file:///etc/passwd",
        "",
    ] {
        assert!(is_private(url).is_err(), "{url}");
    }
}

#[test]
fn an_archive_is_told_by_how_it_begins() {
    let dir = tempfile::tempdir().unwrap();
    assert!(extract_any(b"<html>", dir.path()).unwrap_err().contains("zip"));
    assert!(extract_any(b"PK nothing more", dir.path()).unwrap_err().contains("not a valid zip"));
}

#[test]
fn a_download_that_is_a_program_is_written_for_the_user_to_run() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("server/marksman");
    write_program(b"#!/bin/sh\necho hi\n", &path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"#!/bin/sh\necho hi\n");
    #[cfg(unix)]
    {
        // Busy while a process that another test starts at this moment still
        // holds what this one had open.
        let run = || std::process::Command::new(&path).output();
        let output = std::iter::repeat_with(run)
            .inspect(|_| std::thread::sleep(std::time::Duration::from_millis(5)))
            .find(|run| !run.as_ref().is_err_and(|error| error.kind() == std::io::ErrorKind::ExecutableFileBusy));
        assert_eq!(output.unwrap().unwrap().stdout, b"hi\n");
    }
}
