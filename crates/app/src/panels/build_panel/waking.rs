//! The events of a run, each of which asks for a frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SendError, SyncSender, sync_channel};

use super::BuildEvent;

/// Events that wait to be taken in. A program that prints beyond that waits.
const CAPACITY: usize = 10_000;

/// Asks for a frame, once until the events were taken in: a line of output each
/// would have it asked for thousands of times.
#[derive(Default)]
pub(super) struct Wake {
    ask: Option<Box<dyn Fn() + Send + Sync>>,
    is_asked: AtomicBool,
}

impl Wake {
    pub(super) fn new(ask: impl Fn() + Send + Sync + 'static) -> Self {
        Self { ask: Some(Box::new(ask)), is_asked: AtomicBool::new(false) }
    }

    pub(super) fn ask(&self) {
        if let Some(ask) = &self.ask
            && !self.is_asked.swap(true, Ordering::AcqRel)
        {
            ask();
        }
    }

    /// To be called before the events are taken in, so one that comes meanwhile
    /// asks anew.
    pub(super) fn rest(&self) {
        self.is_asked.store(false, Ordering::Release);
    }
}

#[derive(Clone)]
pub(super) struct EventSender {
    tx: SyncSender<BuildEvent>,
    wake: Arc<Wake>,
}

impl EventSender {
    pub(super) fn send(&self, event: BuildEvent) -> Result<(), SendError<BuildEvent>> {
        self.tx.send(event)?;
        self.wake.ask();
        Ok(())
    }
}

pub(super) fn events(wake: &Arc<Wake>) -> (EventSender, Receiver<BuildEvent>) {
    let (tx, rx) = sync_channel(CAPACITY);
    (EventSender { tx, wake: wake.clone() }, rx)
}
