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

/// Set only when a test below re-runs this test binary as the parent to kill:
/// the file the child writes the id of its own child to.
#[cfg(target_os = "linux")]
const HELPER_ENV: &str = "FOXGARDEN_TIED_CHILD_HELPER";

/// The parent half of the test below: ties a shell that starts a `sleep`, prints
/// its pid, then waits to be killed. Does nothing when run any other way.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by a_tied_child_and_what_it_started_die_when_the_parent_is_killed"]
fn tied_child_helper_parent() {
    let Some(pid_file) = std::env::var_os(HELPER_ENV) else { return };
    // One that is over and off the list is no trouble to the others on it.
    assert!(spawn_tied(Command::new("true")).unwrap().wait().unwrap().success());
    let mut command = Command::new("sh");
    command.args(["-c", "sleep 60 & echo $! > \"$0\"; wait"]).arg(pid_file);
    let mut child = spawn_tied(command).unwrap();
    println!("TIED_CHILD_PID {}", child.id());
    std::thread::sleep(std::time::Duration::from_secs(60));
    // Reached only if nobody killed this helper.
    let _ = child.kill_tree();
    let _ = child.wait();
}

#[cfg(target_os = "linux")]
#[test]
fn a_tied_child_and_what_it_started_die_when_the_parent_is_killed() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let dir = test_support::tempdir();
    let pid_file = dir.path().join("grandchild.pid");
    let mut parent = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tied_child::tied_child_test::tied_child_helper_parent"])
        .args(["--ignored", "--nocapture", "--test-threads=1"])
        .env(HELPER_ENV, &pid_file)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = BufReader::new(parent.stdout.take().unwrap());
    let pid: u32 = stdout
        .lines()
        .map_while(Result::ok)
        .find_map(|line| line.split_once("TIED_CHILD_PID ").map(|(_, pid)| pid.trim().parse().unwrap()))
        .expect("the helper printed its child's pid");
    let grandchild = test_support::read_pid_file(&pid_file);
    for pid in [pid, grandchild] {
        assert!(test_support::process_is_alive(pid), "{pid} runs while its parent does");
    }

    // SIGKILL: no destructor of the parent runs.
    parent.kill().unwrap();
    parent.wait().unwrap();

    assert!(test_support::process_dies(pid), "the tied child {pid} outlived its killed parent");
    assert!(test_support::process_dies(grandchild), "the grandchild {grandchild} outlived the killed parent");
}

/// Its id may be another group's by then.
#[cfg(target_os = "linux")]
#[test]
fn a_child_that_is_over_is_taken_off_the_reapers_list() {
    let mut child = spawn_tied(Command::new("true")).unwrap();
    assert!(child.is_listed);
    child.wait().unwrap();
    assert!(!child.is_listed);

    let dir = test_support::tempdir();
    let pid_file = dir.path().join("grandchild.pid");
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!("sleep 60 > /dev/null 2>&1 & echo $! > '{}'", pid_file.display()));
    let mut child = spawn_tied(command).unwrap();
    test_support::read_pid_file(&pid_file);
    child.wait().unwrap();
    assert!(child.is_listed, "what it started still runs");
    child.kill_tree().unwrap();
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

/// `nproc` counts the cores it may use, and here it is what a tied shell started.
#[cfg(target_os = "linux")]
#[test]
fn a_child_and_what_it_starts_use_no_more_cores_than_they_may() {
    let counted = |cores: u32| -> usize {
        let mut command = Command::new("sh");
        command.args(["-c", "nproc; true"]).stdout(std::process::Stdio::piped());
        let child = &mut spawn_tied_on(command, cores).unwrap();
        let output = std::io::read_to_string(child.stdout.take().unwrap()).unwrap();
        child.wait().unwrap();
        output.trim().parse().unwrap()
    };
    let there_are = counted(0);
    assert_eq!(there_are, std::thread::available_parallelism().unwrap().get());
    assert_eq!(counted(1), 1);
    assert_eq!(counted(there_are as u32 + 1), there_are);
}

/// The job's own limit, and what its processes use.
#[cfg(windows)]
#[test]
fn a_job_tells_its_processes_and_keeps_them_on_their_cores() {
    let mut command = Command::new("cmd");
    command.args(["/C", "ping -n 30 127.0.0.1 > NUL"]);
    let mut child = spawn_tied_on(command, 1).unwrap();
    let id = child.id();
    assert!(processes_of(id).contains(&id), "{:?}", processes_of(id));
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(processes_of(id).len() > 1, "and the one it started: {:?}", processes_of(id));
    let used = crate::process_memory::of_groups(&[id, 1]);
    assert!(used[0].1 > 100_000 && used[1] == (1, 0), "{used:?}");
    let (mut cores, mut system) = (0usize, 0usize);
    // SAFETY: a query into two integers, of a process whose handle `child` holds.
    unsafe {
        use std::os::windows::io::AsRawHandle;
        windows_sys::Win32::System::Threading::GetProcessAffinityMask(child.as_raw_handle(), &mut cores, &mut system);
    }
    assert_eq!(cores.count_ones(), 1, "{cores:b} of {system:b}");
    child.kill_tree().unwrap();
    child.wait().unwrap();
    drop(child);
    assert!(processes_of(id).is_empty());
}
