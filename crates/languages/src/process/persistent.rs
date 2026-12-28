//! An extension's process that stays between questions, for those asked as the user
//! types, where starting one each time would take longer than the answer.
//!
//! It is the same program with the same lines: it reads requests until its input
//! ends, and writes one line for each, in order. It is started by the first
//! question, ended once it was asked nothing for a while, and started anew by the
//! next. One that ended or does not answer is no worse than an answer missing.
//! Its input ends with the editor, however that goes, so it ends too.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{ProcessCommand, read_reply, request_line};

/// How long a process stays that is asked nothing.
const IDLE_TIME: Duration = Duration::from_secs(60);

/// How long an answer is waited for. A popup that fills later is of no use, and
/// the questions behind it wait too.
const REPLY_TIME: Duration = Duration::from_secs(5);

pub struct PersistentProcess {
    command: ProcessCommand,
    running: Arc<Mutex<Option<Running>>>,
    idle_time: Duration,
    reply_time: Duration,
}

struct Running {
    child: Child,
    requests: Sender<String>,
    replies: Receiver<String>,
    last_asked: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

enum NoReply {
    /// It ended, before the question or because of it.
    Gone,
    Late,
}

impl PersistentProcess {
    pub fn new(command: ProcessCommand) -> Self {
        Self { command, running: Arc::default(), idle_time: IDLE_TIME, reply_time: REPLY_TIME }
    }

    /// Asks `method`, starting the process if it does not run. Blocks until it
    /// answers, so never on the UI thread.
    pub fn call<P: Serialize, R: DeserializeOwned>(&self, method: &str, params: &P) -> Result<R, String> {
        let request = request_line(method, params)?;
        let mut slot = lock(&self.running);
        loop {
            let is_new = slot.is_none();
            let running = match &mut *slot {
                Some(running) => running,
                None => slot.insert(self.start()?),
            };
            let program = self.command.program.display();
            match running.ask(request.clone(), self.reply_time) {
                Ok(reply) => return read_reply(method, &reply),
                Err(NoReply::Late) => {
                    *slot = None;
                    return Err(format!("{program} did not answer {method} in time"));
                }
                Err(NoReply::Gone) => {
                    *slot = None;
                    if is_new {
                        return Err(format!("{program} ended without an answer to {method}"));
                    }
                    // It had ended since it was last asked: another is started.
                }
            }
        }
    }

    fn start(&self) -> Result<Running, String> {
        // What it says of itself goes where a language server's does.
        let mut child = self.command.spawn(Stdio::inherit)?;
        let mut stdin = child.stdin.take().expect("stdin was piped");
        let stdout = child.stdout.take().expect("stdout was piped");
        let (requests, to_write) = channel::<String>();
        // Threads of their own, or a program that writes before it has read all of a
        // long request, or never reads one, would hold up the question for good.
        std::thread::spawn(move || {
            for request in to_write {
                if stdin.write_all(request.as_bytes()).and_then(|()| stdin.flush()).is_err() {
                    return;
                }
            }
        });
        let (tx, replies) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                if tx.send(String::from_utf8_lossy(&line).into_owned()).is_err() {
                    return;
                }
                line.clear();
            }
        });
        let process = child.id();
        let (idle_time, running) = (self.idle_time, Arc::downgrade(&self.running));
        std::thread::spawn(move || end_once_idle(process, idle_time, &running));
        Ok(Running { child, requests, replies, last_asked: Instant::now() })
    }
}

impl Running {
    fn ask(&mut self, request: String, reply_time: Duration) -> Result<String, NoReply> {
        // One line for each request: any other is no answer to this one.
        while self.replies.try_recv().is_ok() {}
        self.requests.send(request).map_err(|_| NoReply::Gone)?;
        let reply = self.replies.recv_timeout(reply_time).map_err(|error| match error {
            RecvTimeoutError::Timeout => NoReply::Late,
            RecvTimeoutError::Disconnected => NoReply::Gone,
        })?;
        self.last_asked = Instant::now();
        Ok(reply)
    }
}

fn lock(running: &Mutex<Option<Running>>) -> MutexGuard<'_, Option<Running>> {
    running.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Ends `process` once it was asked nothing for `idle_time`; returns when it is no
/// longer the one that runs.
fn end_once_idle(process: u32, idle_time: Duration, running: &Weak<Mutex<Option<Running>>>) {
    let mut left = idle_time;
    loop {
        std::thread::sleep(left);
        let Some(running) = running.upgrade() else { return };
        let mut slot = lock(&running);
        let Some(current) = slot.as_ref().filter(|current| current.child.id() == process) else { return };
        left = idle_time.saturating_sub(current.last_asked.elapsed());
        if left.is_zero() {
            *slot = None;
            return;
        }
    }
}

#[cfg(test)]
#[path = "persistent_test.rs"]
mod persistent_test;
