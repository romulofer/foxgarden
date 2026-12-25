use super::*;
use crate::lsp_state::lsp_state_test::{fake_server_sending, noop_waker, test_config};
use crate::lsp_state::{RunningSession, SessionConfig};

const SOON: Duration = Duration::from_millis(20);

fn waited(mut found: impl FnMut() -> bool) -> bool {
    (0..250).any(|_| {
        std::thread::sleep(SOON);
        found()
    })
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_over_the_limit_is_told_of_and_one_below_it_is_not() {
    // This test's own process: well over a megabyte, far below a terabyte.
    // SAFETY: a plain query.
    let group = unsafe { libc::getpgrp() } as u32;
    let mut watch = MemoryWatch::default();
    assert!(watch.watch(1024 * 1024, vec![group], SOON, &noop_waker()).is_empty());
    std::thread::sleep(SOON * 10);
    assert!(watch.watch(1024 * 1024, vec![group], SOON, &noop_waker()).is_empty());

    let mut over = Vec::new();
    assert!(waited(|| {
        over = watch.watch(1, vec![group], SOON, &noop_waker());
        !over.is_empty()
    }));
    assert!(over[0].process == group && over[0].used_mb > 1, "{over:?}");
}

#[test]
fn nothing_is_watched_without_a_limit_or_a_server() {
    let mut watch = MemoryWatch::default();
    watch.watch(0, vec![1], SOON, &noop_waker());
    assert!(watch.watching.is_none());
    watch.watch(100, Vec::new(), SOON, &noop_waker());
    assert!(watch.watching.is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn a_server_over_the_limit_is_stopped_and_stays_so() {
    let mut session = fake_server_sending("{}");
    let initialize_rx = session.initialize(Default::default()).unwrap();
    let process = session.process_id();
    let config = SessionConfig { display_name: "Test".to_string(), ..test_config(std::path::Path::new("/")) };
    let mut state = LspState::default();
    state.servers.insert("test".to_string(), Slot::Starting(RunningSession { config, session, initialize_rx }));
    // As if the watch had found it so; the limit itself is never reached.
    let (tx, rx) = channel();
    tx.send(OverLimit { process, used_mb: 3000 }).unwrap();
    tx.send(OverLimit { process: process + 1, used_mb: 3000 }).unwrap();
    state.memory.watching = Some((Arc::default(), rx));

    let mut errors = Vec::new();
    state.stop_over_limit(2000, &mut errors, &noop_waker());

    assert!(errors.len() == 1 && errors[0].contains("Test") && errors[0].contains("3000") && errors[0].contains("2000"), "{errors:?}");
    assert!(matches!(state.servers["test"], Slot::Failed { .. }));
    assert!(test_support::process_dies(process));
}
