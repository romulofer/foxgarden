//! How an installed extension runs code (`PLAN.md` Track 24 Phase B,
//! executable tier): one short-lived process per question.
//!
//! The extension names a program in its manifest. To ask it something the
//! host starts it, writes one JSON request line to its stdin, closes stdin,
//! and reads one JSON reply from its stdout:
//!
//! ```text
//! -> {"protocol":1,"method":"run_analyzer","params":{...}}
//! <- {"result": ...}            or            {"error": "message"}
//! ```
//!
//! Nothing stays running between questions, so an installed extension costs
//! no idle CPU or memory, and a crashed or hung one cannot leave the editor
//! holding a half-dead connection. The price is a process start per call,
//! which is fine for the questions asked off the keystroke path (running an
//! analyzer, reading a tool's output). What is asked as the user types goes to a
//! process that stays for a while (`persistent`), for an extension that has one.
//!
//! The program runs with the extension directory as its working directory
//! and only with the `process_exec` capability, which the registry checks
//! for every contribution that reaches this module.

mod persistent;

pub use persistent::PersistentProcess;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The version of the request envelope above. A reply the host cannot read
/// is an error, never a guess.
pub const PROTOCOL_VERSION: u32 = 1;

/// How long a program may take to answer what the interface waits for: past
/// that it hangs, and would freeze the editor.
pub const QUICK: Duration = Duration::from_secs(5);

/// The same for what is asked on a thread, such as an analyzer's run.
pub const LONG: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessCommand {
    /// Resolved to inside `dir` at load time.
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The extension directory, used as the working directory.
    pub dir: PathBuf,
}

#[derive(Serialize)]
struct Request<'a, P: Serialize> {
    protocol: u32,
    method: &'a str,
    params: &'a P,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply<R> {
    result: Option<R>,
    error: Option<String>,
}

impl ProcessCommand {
    fn spawn(&self, stderr: fn() -> Stdio) -> Result<std::process::Child, String> {
        let mut attempts_left = 5;
        loop {
            let started = Command::new(&self.program)
                .args(&self.args)
                .current_dir(&self.dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(stderr())
                .spawn();
            match started {
                Ok(child) => return Ok(child),
                // "Text file busy": the program was written a moment ago and
                // another thread's `fork` still holds the write handle open
                // (an extension that was just installed). It clears in
                // milliseconds, so retry instead of reporting a failure the
                // user could only answer by trying again.
                Err(e) if e.raw_os_error() == Some(26) && attempts_left > 0 => {
                    attempts_left -= 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(e) => return Err(format!("could not start {}: {e}", self.program.display())),
            }
        }
    }

    /// Asks `method`. Blocks until the program exits, or is ended for not having
    /// done so within `limit` ([`QUICK`], [`LONG`]).
    pub fn call<P: Serialize, R: DeserializeOwned>(&self, method: &str, params: &P, limit: Duration) -> Result<R, String> {
        let deadline = Instant::now() + limit;
        let request = request_line(method, params)?;
        let mut child = self.spawn(Stdio::piped)?;

        let mut stdin = child.stdin.take().expect("stdin was piped");
        // Each from a thread: a program that fills its stdout pipe before
        // reading all of a large request would otherwise deadlock with us. None
        // is waited for past the deadline: what the program started may hold
        // its pipes open after it.
        std::thread::spawn(move || {
            let _ = stdin.write_all(request.as_bytes());
        });
        let stderr = read_all(child.stderr.take().expect("stderr was piped"));
        let stdout = read_all(child.stdout.take().expect("stdout was piped"));
        let left = || deadline.saturating_duration_since(Instant::now());
        let output = stdout.recv_timeout(left());
        let status = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break status,
                None if left().is_zero() => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{} did not answer {method} in time", self.program.display()));
                }
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        };
        let stderr = stderr.recv_timeout(left().min(Duration::from_secs(1))).unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr);

        if !status.success() {
            let detail = stderr.trim();
            return Err(if detail.is_empty() {
                format!("{} exited with {status}", self.program.display())
            } else {
                format!("{} exited with {status}: {detail}", self.program.display())
            });
        }
        let output = output.map_err(|_| format!("{} did not answer {method} in time", self.program.display()))?;
        read_reply(method, &String::from_utf8_lossy(&output))
    }
}

/// All that `pipe` gives, read on a thread.
fn read_all(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    rx
}

fn request_line<P: Serialize>(method: &str, params: &P) -> Result<String, String> {
    let request = serde_json::to_string(&Request { protocol: PROTOCOL_VERSION, method, params });
    request.map(|line| line + "\n").map_err(|e| format!("could not encode the {method} request: {e}"))
}

fn read_reply<R: DeserializeOwned>(method: &str, reply: &str) -> Result<R, String> {
    let reply: Reply<R> =
        serde_json::from_str(reply.trim()).map_err(|e| format!("unreadable reply to {method}: {e}"))?;
    match (reply.result, reply.error) {
        (_, Some(error)) => Err(error),
        (Some(result), None) => Ok(result),
        (None, None) => Err(format!("the reply to {method} had neither a result nor an error")),
    }
}

/// `relative` resolved against `dir`, refusing anything that leaves it: a
/// manifest is someone else's text, and `../../etc/passwd` or an absolute
/// path is not a file the extension has any business naming.
pub fn inside(dir: &Path, relative: &Path) -> Result<PathBuf, String> {
    use std::path::Component;
    // Not `is_absolute`: on Windows `/usr/lib` is not, for want of a drive, yet
    // joining it leaves `dir`.
    let escapes = relative.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir));
    if escapes {
        return Err(format!("{} must be a path inside the extension directory", relative.display()));
    }
    Ok(dir.join(relative))
}

#[cfg(test)]
#[path = "process_test.rs"]
mod process_test;
