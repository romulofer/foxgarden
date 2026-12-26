#[cfg(target_os = "linux")]
use super::*;

#[cfg(target_os = "linux")]
#[test]
fn a_programs_name_does_not_move_the_fields() {
    let rest = "S 1 77 77 0 -1 4194560 1 2 3 4 5 6 7 8 20 0 9 0 1234 99999 321 18446744073709551615";
    assert_eq!(group_and_pages(&format!("42 (java) {rest}")), Some((77, 321)));
    assert_eq!(group_and_pages(&format!("42 (a) b (c) {rest}")), Some((77, 321)));
    assert_eq!(group_and_pages("42 (java) S 1"), None);
}

#[cfg(target_os = "linux")]
#[test]
fn what_a_child_started_counts_as_its_own() {
    let dir = test_support::tempdir();
    let pid_file = dir.path().join("grandchild.pid");
    let started = |script: String| {
        let mut command = std::process::Command::new("sh");
        command.arg("-c").arg(script);
        crate::tied_child::spawn_tied(command).unwrap()
    };
    let mut alone = started("exec sleep 60".to_string());
    let mut with_another = started(format!("sleep 60 & echo $! > '{}'; exec sleep 60", pid_file.display()));
    test_support::read_pid_file(&pid_file);
    // Until both are the `sleep` they are to be.
    std::thread::sleep(std::time::Duration::from_millis(300));

    let used = of_groups(&[alone.id(), with_another.id(), 0x7fff_fff0]);
    let [(_, one), (_, two), (_, none)] = used[..] else { panic!("{used:?}") };
    assert!(one > 100_000 && two > one * 3 / 2, "{used:?}");
    assert_eq!(none, 0);
    let _ = (alone.kill_tree(), with_another.kill_tree());
}
