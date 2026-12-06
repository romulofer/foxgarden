use super::*;

#[test]
fn the_relaunch_runs_the_same_executable_with_the_same_arguments() {
    let command = command(PathBuf::from("/opt/foxgarden/foxgarden"), vec!["--flag".into()]);
    assert_eq!(command.get_program(), "/opt/foxgarden/foxgarden");
    assert_eq!(command.get_args().collect::<Vec<_>>(), ["--flag"]);
}

#[test]
fn a_binary_replaced_while_running_is_relaunched_from_its_path() {
    let command = command(PathBuf::from("/home/me/Desktop/FoxGarden/foxgarden (deleted)"), Vec::new());
    assert_eq!(command.get_program(), "/home/me/Desktop/FoxGarden/foxgarden");
}
