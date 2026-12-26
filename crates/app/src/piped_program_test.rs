use super::*;

#[test]
#[cfg(unix)]
fn a_program_nobody_waits_for_ends() {
    let command = CommandSpec::new("sleep", "/").arg("30");
    let started = Instant::now();
    let result = run(&command, String::new(), Duration::from_secs(20), &AtomicBool::new(true));
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}
