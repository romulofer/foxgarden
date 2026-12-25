//! The most memory a server may use, which the user sets: a server that goes
//! over it is stopped, as nothing else keeps one on a large project from taking
//! the machine's. What they use is read on a thread of its own every few
//! seconds, only while there is a limit and a server runs, and it wakes the
//! editor only for one that is over.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{LspState, Slot};
use crate::lsp_client::Waker;
use crate::process_memory;

const CHECK_EVERY: Duration = Duration::from_secs(5);

/// A server found over the limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OverLimit {
    /// Its process, and the id of the group of those it started.
    pub(super) process: u32,
    pub(super) used_mb: u64,
}

#[derive(Default)]
pub(super) struct MemoryWatch {
    /// `None` while nothing is watched; dropping it ends the thread.
    watching: Option<(Arc<Mutex<Watched>>, Receiver<OverLimit>)>,
}

#[derive(Default, PartialEq, Eq)]
struct Watched {
    limit_mb: u32,
    processes: Vec<u32>,
}

impl MemoryWatch {
    /// Watches `processes` from now on, and returns those that were found over
    /// the limit since the last call.
    pub(super) fn watch(&mut self, limit_mb: u32, processes: Vec<u32>, check_every: Duration, wake: &Waker) -> Vec<OverLimit> {
        if limit_mb == 0 || processes.is_empty() || !process_memory::IS_KNOWN {
            self.watching = None;
            return Vec::new();
        }
        let now = Watched { limit_mb, processes };
        let Some((watched, over)) = &self.watching else {
            self.watching = Some(start(now, check_every, Arc::clone(wake)));
            return Vec::new();
        };
        let mut watched = watched.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *watched != now {
            *watched = now;
        }
        over.try_iter().collect()
    }
}

fn start(watched: Watched, check_every: Duration, wake: Waker) -> (Arc<Mutex<Watched>>, Receiver<OverLimit>) {
    let watched = Arc::new(Mutex::new(watched));
    let (tx, rx) = channel();
    let still_watched = Arc::downgrade(&watched);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(check_every);
            let Some(watched) = still_watched.upgrade() else { return };
            let (limit_mb, processes) = {
                let watched = watched.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                (watched.limit_mb, watched.processes.clone())
            };
            // Not held while it reads, or the thread would outlive the watch.
            drop(watched);
            for (process, used) in process_memory::of_groups(&processes) {
                let used_mb = used / (1024 * 1024);
                if used_mb > u64::from(limit_mb) {
                    if tx.send(OverLimit { process, used_mb }).is_err() {
                        return;
                    }
                    wake();
                }
            }
        }
    });
    (watched, rx)
}

impl LspState {
    /// Stops the servers found over `limit_mb`, and says so in `errors`. They
    /// stay stopped until the limit, or something else of them, is changed.
    pub(super) fn stop_over_limit(&mut self, limit_mb: u32, errors: &mut Vec<String>, wake: &Waker) {
        let process_of = |slot: &Slot| match slot {
            Slot::Starting(running) => Some(running.session.process_id()),
            Slot::Ready { session, .. } => Some(session.process_id()),
            Slot::Empty | Slot::Failed { .. } => None,
        };
        let processes = if limit_mb == 0 { Vec::new() } else { self.servers.values().filter_map(process_of).collect() };
        for over in self.memory.watch(limit_mb, processes, CHECK_EVERY, wake) {
            let Some(slot) = self.servers.values_mut().find(|slot| process_of(slot) == Some(over.process)) else { continue };
            let (Slot::Starting(super::RunningSession { config, .. }) | Slot::Ready { config, .. }) = &*slot else { continue };
            let config = config.clone();
            errors.push(fg_i18n::msg::language_server_over_memory(&config.display_name, &over.used_mb.to_string(), &limit_mb.to_string()));
            // Dropping the session kills it, and what it started.
            *slot = Slot::Failed { config };
        }
    }
}

#[cfg(test)]
#[path = "memory_limit_test.rs"]
mod memory_limit_test;
