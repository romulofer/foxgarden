use super::*;

#[test]
fn the_default_never_asks_to_quit() {
    assert!(!QuitSignal::default().requested());
}

// SIGUSR2 stands in for SIGTERM: the test process must keep its own
// termination signals, and nothing else in it uses SIGUSR2.
#[cfg(unix)]
#[test]
fn a_signal_asks_to_quit_and_wakes_the_ui() {
    use signal_hook::consts::SIGUSR2;
    use std::sync::mpsc;
    use std::time::Duration;

    let (woken_tx, woken_rx) = mpsc::channel();
    let signal = QuitSignal::listen(&[SIGUSR2], move || {
        let _ = woken_tx.send(());
    })
    .unwrap();
    assert!(!signal.requested());

    signal_hook::low_level::raise(SIGUSR2).unwrap();

    woken_rx.recv_timeout(Duration::from_secs(10)).expect("the UI was never woken");
    assert!(signal.requested());
}
