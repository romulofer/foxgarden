use super::*;

#[cfg(unix)]
#[test]
fn a_tied_child_runs_and_exits_like_a_plain_one() {
    let mut command = Command::new("sh");
    command.args(["-c", "exit 3"]);
    let status = spawn_tied(command).unwrap().wait().unwrap();
    assert_eq!(status.code(), Some(3));
}

#[test]
fn a_missing_program_is_an_ordinary_spawn_error() {
    let error = spawn_tied(Command::new("foxgarden-no-such-program")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

/// Set only when `a_tied_child_dies_when_its_parent_is_killed` re-runs this
/// test binary as the parent to kill.
#[cfg(target_os = "linux")]
const HELPER_ENV: &str = "FOXGARDEN_TIED_CHILD_HELPER";

/// The parent half of the test below: ties a long `sleep`, prints its pid,
/// then waits to be killed. Does nothing when run any other way.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by a_tied_child_dies_when_its_parent_is_killed"]
fn tied_child_helper_parent() {
    if std::env::var_os(HELPER_ENV).is_none() {
        return;
    }
    let mut command = Command::new("sleep");
    command.arg("60");
    let mut child = spawn_tied(command).unwrap();
    println!("TIED_CHILD_PID {}", child.id());
    std::thread::sleep(std::time::Duration::from_secs(60));
    // Reached only if nobody killed this helper.
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(target_os = "linux")]
#[test]
fn a_tied_child_dies_when_its_parent_is_killed() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let mut parent = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tied_child::tied_child_test::tied_child_helper_parent"])
        .args(["--ignored", "--nocapture", "--test-threads=1"])
        .env(HELPER_ENV, "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = BufReader::new(parent.stdout.take().unwrap());
    let pid: u32 = stdout
        .lines()
        .map_while(Result::ok)
        .find_map(|line| line.split_once("TIED_CHILD_PID ").map(|(_, pid)| pid.trim().parse().unwrap()))
        .expect("the helper printed its child's pid");
    assert!(test_support::process_is_alive(pid), "the tied child runs while its parent does");

    // SIGKILL: no destructor of the parent runs.
    parent.kill().unwrap();
    parent.wait().unwrap();

    assert!(test_support::process_dies(pid), "the tied child {pid} outlived its killed parent");
}

/// `mvn spring-boot:run` forks the application's `java`; killing only `mvn`
/// left the application running, holding its port.
#[cfg(target_os = "linux")]
#[test]
fn kill_tree_ends_what_the_child_started() {
    let dir = test_support::tempdir();
    let pid_file = dir.path().join("grandchild.pid");
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!("sleep 60 & echo $! > '{}'; wait", pid_file.display()));
    let mut child = spawn_tied(command).unwrap();
    let grandchild = test_support::read_pid_file(&pid_file);
    assert!(test_support::process_is_alive(grandchild));

    child.kill_tree().unwrap();
    child.wait().unwrap();

    assert!(test_support::process_dies(grandchild), "the grandchild {grandchild} outlived kill_tree");
}

/// A child that exited still has its tree ended: what it started in the
/// background is still in its group.
#[cfg(target_os = "linux")]
#[test]
fn kill_tree_ends_the_tree_of_a_child_that_already_exited() {
    let dir = test_support::tempdir();
    let pid_file = dir.path().join("grandchild.pid");
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!("sleep 60 > /dev/null 2>&1 & echo $! > '{}'", pid_file.display()));
    let mut child = spawn_tied(command).unwrap();
    let grandchild = test_support::read_pid_file(&pid_file);
    assert!(child.wait().unwrap().success());

    child.kill_tree().unwrap();

    assert!(test_support::process_dies(grandchild), "the grandchild {grandchild} outlived kill_tree");
}
