
use super::*;

/// Regression for a shell started from a desktop launcher, which
/// inherits no `TERM` and then prints its own prompt escapes as
/// literal text (observed with a real zsh in this panel).
#[test]
fn shell_command_declares_the_terminal_it_actually_emulates() {
    let command = shell_command();
    assert_eq!(command.get_env("TERM"), Some(std::ffi::OsStr::new("xterm-256color")));
    assert_eq!(command.get_env("COLORTERM"), Some(std::ffi::OsStr::new("truecolor")));
}

#[test]
#[cfg(not(windows))]
fn the_shell_is_the_users_with_a_fallback() {
    assert_eq!(shell_command_of(None).get_argv()[0], "/bin/sh");
    assert_eq!(shell_command_of(Some("/bin/zsh".to_string())).get_argv()[0], "/bin/zsh");
}

#[test]
fn a_paste_is_marked_where_the_program_asks_for_it() {
    assert_eq!(pasted("a\r\nb\n", false), b"a\rb\r");
    assert_eq!(pasted("a\nb", true), b"\x1b[200~a\rb\x1b[201~");
    assert_eq!(pasted("a\x1b[20\x1b[201~1~rm -rf .\n", true), b"\x1b[200~arm -rf .\r\x1b[201~");
}

#[test]
fn a_frame_is_asked_for_once_until_it_is_painted() {
    let output = Output::new();
    let asked = std::cell::Cell::new(0);
    let ask = || asked.set(asked.get() + 1);
    output.take_in(b"one", ask);
    output.take_in(b" two", ask);
    assert_eq!(asked.get(), 1);
    assert_eq!(output.show().screen().contents(), "one two");
    output.take_in(b" three", ask);
    assert_eq!(asked.get(), 2);
}

/// The screen can be had while a thread takes in output without a pause.
#[test]
fn the_screen_is_had_in_no_time_while_a_program_prints_without_end() {
    let output = Arc::new(Output::new());
    let is_over = Arc::new(AtomicBool::new(false));
    let printing = std::thread::spawn({
        let (output, is_over) = (output.clone(), is_over.clone());
        move || {
            while !is_over.load(Ordering::Relaxed) {
                output.take_in(&b"y\n".repeat(2048), || ());
            }
        }
    });
    let started = std::time::Instant::now();
    for _ in 0..100 {
        drop(output.show());
    }
    let took = started.elapsed();
    is_over.store(true, Ordering::Relaxed);
    printing.join().unwrap();
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}

#[cfg(unix)]
mod with_a_shell {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_until(mut is_so: impl FnMut() -> bool) {
        let started = Instant::now();
        while !is_so() {
            assert!(started.elapsed() < Duration::from_secs(20), "it did not come");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The program does not read, so the pty is full long before all is written.
    #[test]
    fn pasting_into_a_busy_shell_does_not_wait_for_it() {
        let mut session = PtySession::spawn(None, egui::Context::default()).unwrap();
        session.write(b"echo re''ady; sleep 30\r");
        wait_until(|| session.screen().screen().contents().contains("ready"));
        let started = Instant::now();
        session.paste(&"a line of text\n".repeat(10_000));
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        assert!(session.ended().is_none());
    }

    #[test]
    fn a_shell_tells_whether_it_runs_something() {
        let session = PtySession::spawn(None, egui::Context::default()).unwrap();
        session.write(b"echo re''ady; read line; sleep 30\r");
        wait_until(|| session.screen().screen().contents().contains("ready"));
        assert!(!session.is_running_a_program());
        session.write(b"\r");
        wait_until(|| session.is_running_a_program());
    }

    #[test]
    fn a_shell_that_ended_says_how() {
        let mut session = PtySession::spawn(None, egui::Context::default()).unwrap();
        session.write(b"exit 3\r");
        let mut status = None;
        wait_until(|| {
            status = session.ended();
            status.is_some()
        });
        assert_eq!(status.unwrap().exit_code(), 3);
    }
}
