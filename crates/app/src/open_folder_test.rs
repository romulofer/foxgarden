use super::*;

#[test]
fn the_folder_is_handed_to_the_platform_opener() {
    let command = command(Path::new("/data/foxgarden/extensions"));
    let expected = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    assert_eq!(command.get_program(), expected);
    assert_eq!(command.get_args().collect::<Vec<_>>(), ["/data/foxgarden/extensions"]);
}
