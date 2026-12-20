use std::collections::BTreeMap;

use super::save_settings;

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(id, value)| (id.to_string(), value.to_string())).collect()
}

#[test]
fn saving_keeps_the_rest_of_the_project_file_and_drops_blank_values() {
    let dir = test_support::tempdir();
    let config = fg_core::ProjectConfig {
        language_server_root: Some("api".to_owned()),
        ..Default::default()
    };
    fg_core::save_project_config(dir.path(), &config).unwrap();

    save_settings(dir.path(), values(&[("java.language_level", " 21 "), ("java.jdk", "  ")])).unwrap();

    let saved = fg_core::load_project_config(dir.path());
    assert_eq!(saved.settings, values(&[("java.language_level", "21")]));
    assert_eq!(saved.language_server_root.as_deref(), Some("api"));
}

#[test]
fn saving_nothing_changed_creates_no_file() {
    let dir = test_support::tempdir();
    save_settings(dir.path(), values(&[("java.jdk", "")])).unwrap();
    assert!(!dir.path().join(fg_extension::PROJECT_CONFIG_FILE).exists());
}

/// The app writes the file through `fg_core` and an extension reads it through
/// the names `fg_extension` declares: the two must agree.
#[test]
fn settings_are_stored_where_extensions_look_for_them() {
    let dir = test_support::tempdir();
    save_settings(dir.path(), values(&[("java.language_level", "21")])).unwrap();

    let text = std::fs::read_to_string(dir.path().join(fg_extension::PROJECT_CONFIG_FILE)).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json[fg_extension::PROJECT_SETTINGS_KEY]["java.language_level"], "21");
}
