//! Runs a program of the project's that is given a text on its standard input
//! and answers on its standard output: a formatter, a linter.

use std::borrow::Cow;
use std::io::{Read, Write};
use std::process::{ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use fg_extension::CommandSpec;
use fg_i18n::msg;

use crate::tied_child::spawn_tied;

pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    pub fn stdout_text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.stdout)
    }

    pub fn stderr_text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.stderr)
    }
}

/// What `command` writes when it is given `text`. `Err` when it cannot be
/// started, or is not done within `time_limit`, which ends it.
pub fn run(command: &CommandSpec, text: String, time_limit: Duration) -> Result<Output, String> {
    let program = command.program.file_name().unwrap_or(command.program.as_os_str()).to_string_lossy();
    let mut process = command.to_command();
    process.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn_tied(process).map_err(|err| format!("{program}: {err}"))?;

    // Each pipe on a thread of its own: one that is full while nobody reads it
    // would hold the program up.
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || stdin.write_all(text.as_bytes()));
    }
    let output = child.stdout.take().map(read_in_background);
    let errors = child.stderr.take().map(read_in_background);
    let Some(stdout) = output.and_then(|rx| rx.recv_timeout(time_limit).ok()) else {
        let _ = child.kill_tree();
        let _ = child.wait();
        return Err(msg::program_timed_out(&program));
    };
    let status = child.wait().map_err(|err| format!("{program}: {err}"))?;
    let stderr = errors.and_then(|rx| rx.recv_timeout(Duration::from_secs(1)).ok()).unwrap_or_default();
    Ok(Output { status, stdout, stderr })
}

fn read_in_background(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    rx
}
