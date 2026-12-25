use super::*;

fn install(sha256: &str) -> AnalyzerInstall {
    AnalyzerInstall {
        version: "1.0.0".to_string(),
        download_url: "https://example.invalid/tool.zip".to_string(),
        sha256: sha256.to_string(),
        packaging: AnalyzerPackaging::File {
            name: "tool.jar".to_string(),
        },
        default_config: None,
        latest_release: None,
    }
}

fn zip_with(entry: &str, contents: &[u8], executable: bool) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let mut options = zip::write::SimpleFileOptions::default();
        if executable {
            options = options.unix_permissions(0o755);
        }
        writer.start_file(entry, options).unwrap();
        std::io::Write::write_all(&mut writer, contents).unwrap();
        writer.finish().unwrap();
    }
    buf
}

#[test]
fn extract_zip_and_locate_launcher_finds_the_launcher_inside_the_versioned_directory() {
    // A minimal but real zip, built in-memory, shaped exactly like PMD's own
    // release archive: a versioned top-level directory holding `bin/pmd`.
    let dir = test_support::tempdir();
    let buf = zip_with("pmd-bin-7.26.0/bin/pmd", b"#!/bin/sh\necho fake pmd\n", true);

    let launcher =
        extract_zip_and_locate_launcher("PMD", "pmd", "bin/pmd", dir.path(), &buf).expect("locates the launcher");
    assert_eq!(launcher, ("pmd-bin-7.26.0".to_string(), PathBuf::from("bin/pmd")));
}

#[test]
fn the_launcher_path_is_whatever_the_extension_names() {
    // PMD's Windows archive ships `bin/pmd.bat` alongside `bin/pmd`; the
    // extension spells the one for its platform.
    let dir = test_support::tempdir();
    let buf = zip_with("pmd-bin-7.26.0/bin/pmd.bat", b"@echo off\r\n", false);

    let launcher =
        extract_zip_and_locate_launcher("PMD", "pmd", "bin/pmd.bat", dir.path(), &buf).expect("locates the launcher");
    assert_eq!(launcher, ("pmd-bin-7.26.0".to_string(), PathBuf::from("bin/pmd.bat")));
}

#[test]
fn extract_zip_and_locate_launcher_errors_when_no_matching_top_level_dir_exists() {
    let dir = test_support::tempdir();
    let buf = zip_with("unrelated/file.txt", b"", false);

    assert!(extract_zip_and_locate_launcher("PMD", "pmd", "bin/pmd", dir.path(), &buf).is_err());
}

#[test]
fn extract_zip_and_locate_launcher_errors_when_the_launcher_is_missing() {
    let dir = test_support::tempdir();
    let buf = zip_with("pmd-bin-7.26.0/lib/other.jar", b"", false);

    let error = extract_zip_and_locate_launcher("PMD", "pmd", "bin/pmd", dir.path(), &buf).unwrap_err();
    assert!(error.contains("doesn't exist"), "{error}");
}

#[test]
fn verify_download_accepts_bytes_matching_the_pinned_checksum() {
    assert_eq!(
        sha256_hex(b"hello"),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
    let pinned = install("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
    assert!(verify_download("Tool", &pinned, b"hello").is_ok());
}

#[test]
fn verify_download_rejects_bytes_that_do_not_match() {
    let pinned = install("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
    let error =
        verify_download("Tool", &pinned, b"not the real jar").expect_err("a substituted artifact must be refused");
    assert!(error.contains("checksum"), "{error}");
    assert!(error.contains("Tool"), "{error}");
}

#[test]
fn an_install_with_no_pinned_checksum_refuses_everything() {
    let error = verify_download("Tool", &install(""), b"anything")
        .expect_err("an empty pin has nothing to verify against");
    assert!(error.contains("checksum"), "{error}");
}

#[test]
fn tool_manager_state_starts_with_nothing_installing_or_checking() {
    let state = ToolManagerState::default();
    for id in ["checkstyle", "pmd", "spotbugs"] {
        assert!(!state.installing(id));
        assert!(!state.checking(id));
    }
}

fn pmd() -> AnalyzerPackaging {
    AnalyzerPackaging::Zip { dir_hint: "pmd".to_string(), launcher: "bin/pmd".to_string() }
}

/// What `dir` holds, by name.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn an_install_replaces_the_version_before_it_and_no_other_tool() {
    let dir = test_support::tempdir();
    for old in ["pmd-bin-7.9.0", "pmd-bin-7.26.0", "spotbugs-4.10.3"] {
        std::fs::create_dir_all(dir.path().join(old).join("bin")).unwrap();
        std::fs::write(dir.path().join(old).join("bin/stale"), "").unwrap();
    }
    std::fs::write(dir.path().join("checkstyle-10.26.1-all.jar"), "").unwrap();

    let binary = unpack(dir.path(), "pmd", "PMD", &pmd(), &zip_with("pmd-bin-7.26.0/bin/pmd", b"", true)).unwrap();
    assert_eq!(binary, dir.path().join("pmd-bin-7.26.0").join("bin").join("pmd"));
    assert_eq!(names(dir.path()), ["checkstyle-10.26.1-all.jar", "pmd-bin-7.26.0", "spotbugs-4.10.3"]);
    assert_eq!(names(&dir.path().join("pmd-bin-7.26.0/bin")), ["pmd"]);

    let jar = AnalyzerPackaging::File { name: "checkstyle-11.0.0-all.jar".to_string() };
    let binary = unpack(dir.path(), "checkstyle", "Checkstyle", &jar, b"jar").unwrap();
    assert_eq!(std::fs::read(binary).unwrap(), b"jar");
    assert_eq!(names(dir.path()), ["checkstyle-11.0.0-all.jar", "pmd-bin-7.26.0", "spotbugs-4.10.3"]);
}

#[test]
fn a_failed_install_leaves_the_copy_there_and_nothing_else() {
    let dir = test_support::tempdir();
    std::fs::create_dir(dir.path().join("pmd-bin-7.9.0")).unwrap();
    let archive = zip_with("pmd-bin-7.26.0/lib/other.jar", b"", false);
    assert!(unpack(dir.path(), "pmd", "PMD", &pmd(), &archive).is_err());
    assert_eq!(names(dir.path()), ["pmd-bin-7.9.0"]);
}

#[test]
fn a_test_has_no_installed_tools_unless_it_names_the_folder() {
    let mut pinned = install("");
    pinned.packaging = pmd();
    let dir = test_support::tempdir();
    std::fs::create_dir(dir.path().join("pmd-bin-7.26.0")).unwrap();
    let mut state = ToolManagerState::default();
    assert!(state.installed_copies(&pinned).is_empty());

    state.tools_dir = Some(dir.path().to_path_buf());
    assert_eq!(state.installed_copies(&pinned), [dir.path().join("pmd-bin-7.26.0")]);
    pinned.packaging = AnalyzerPackaging::Zip { dir_hint: String::new(), launcher: "bin/pmd".to_string() };
    assert!(state.installed_copies(&pinned).is_empty(), "an empty hint names no tool");
}
