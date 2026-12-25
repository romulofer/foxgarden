use super::*;
use std::path::PathBuf;

fn installed(server: &str, version: &str, binary: &str) -> Installed {
    Installed {
        server: server.to_string(),
        version: version.to_string(),
        binary: PathBuf::from(binary),
        is_found_by_name: false,
    }
}

#[test]
fn apply_installed_writes_only_the_matching_servers_fields() {
    let mut settings = LspSettings::default().with_binary("kotlin-language-server", "/existing/kotlin");
    settings.apply_installed(&installed("jdtls", "1.60.0", "/cache/jdtls-1.60.0/bin/jdtls"));
    assert_eq!(settings.binary_for("jdtls"), "/cache/jdtls-1.60.0/bin/jdtls");
    assert_eq!(settings.servers["jdtls"].installed_version, "1.60.0");
    assert_eq!(settings.binary_for("kotlin-language-server"), "/existing/kotlin");
    assert_eq!(settings.servers["kotlin-language-server"].installed_version, "");
}

/// Reinstalling replaces a hand-typed path — see `apply_installed`'s
/// own doc comment on why that's the intended behavior rather than a
/// clobbering bug.
#[test]
fn apply_installed_overwrites_an_existing_path() {
    let mut settings = LspSettings::default().with_binary("jdtls", "/usr/local/bin/jdtls");
    settings.servers.get_mut("jdtls").unwrap().installed_version = "1.59.0".to_string();
    settings.apply_installed(&installed("jdtls", "1.60.0", "/cache/jdtls-1.60.0/bin/jdtls"));
    assert_eq!(settings.binary_for("jdtls"), "/cache/jdtls-1.60.0/bin/jdtls");
    assert_eq!(settings.servers["jdtls"].installed_version, "1.60.0");
}

#[test]
fn fields_for_addresses_each_server_separately() {
    let mut settings = LspSettings::default();
    *settings.fields_for("kotlin-language-server").0 = "/kotlin".to_string();
    assert_eq!(settings.binary_for("kotlin-language-server"), "/kotlin");
    assert_eq!(settings.binary_for("jdtls"), "");
}

#[test]
fn runtime_home_is_per_server_and_survives_an_install() {
    let mut settings = LspSettings::default();
    *settings.runtime_home_mut("jdtls") = "/jvm/21".to_string();
    assert_eq!(settings.runtime_home_for("jdtls"), "/jvm/21");
    assert_eq!(settings.runtime_home_for("kotlin-language-server"), "");

    settings.apply_installed(&installed("jdtls", "1.60.0", "/cache/jdtls/bin/jdtls"));
    assert_eq!(settings.runtime_home_for("jdtls"), "/jvm/21");
}

/// A server that a project may have itself keeps its copy apart from the path
/// the user may type, which would go before the project's.
#[test]
fn the_copy_of_a_server_found_by_its_name_is_kept_apart_and_counts_while_it_is_there() {
    let dir = test_support::tempdir();
    let launcher = test_support::write_file(dir.path(), "cli.mjs", "");
    let mut settings = LspSettings::default().with_binary("jedi", "/old/jedi");
    settings.apply_installed(&Installed { is_found_by_name: true, ..installed("jedi", "0.47.0", launcher.to_str().unwrap()) });
    assert_eq!(settings.binary_for("jedi"), "", "the user asked for the copy");
    assert_eq!(settings.installed_launcher("jedi"), Some(launcher.clone()));
    assert_eq!(settings.servers["jedi"].installed_version, "0.47.0");

    std::fs::remove_file(launcher).unwrap();
    assert_eq!(settings.installed_launcher("jedi"), None);
    assert_eq!(settings.installed_launcher("jdtls"), None);
}

#[test]
fn an_uninstalled_server_is_forgotten_but_not_a_path_the_user_typed() {
    let folder = PathBuf::from("/cache/jdtls-1.60.0");
    let ids = ["jdtls".to_string()];
    let mut settings = LspSettings::default().with_binary("kotlin-language-server", "/existing/kotlin");
    settings.apply_installed(&installed("jdtls", "1.60.0", "/cache/jdtls-1.60.0/bin/jdtls"));
    *settings.runtime_home_mut("jdtls") = "/jvm/21".to_string();
    assert!(settings.starts_from(&folder));

    settings.forget_installed(&ids, std::slice::from_ref(&folder));
    assert!(!settings.starts_from(&folder));
    let expected = ServerSettings { runtime_home: "/jvm/21".to_string(), ..Default::default() };
    assert_eq!(settings.servers["jdtls"], expected);
    assert_eq!(settings.binary_for("kotlin-language-server"), "/existing/kotlin");

    settings.apply_installed(&installed("jdtls", "1.60.0", "/cache/jdtls-1.60.0/bin/jdtls"));
    *settings.fields_for("jdtls").0 = "/opt/jdtls/bin/jdtls".to_string();
    settings.forget_installed(&ids, &[folder]);
    assert_eq!(settings.binary_for("jdtls"), "/opt/jdtls/bin/jdtls");
    assert_eq!(settings.servers["jdtls"].installed_version, "");
}
