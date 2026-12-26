//! A debug adapter that is a process of its own and takes a session for each
//! program (`DebugAdapterStart::Server`): starting it, where it listens, and the
//! programs that have said where they do.

use std::io::BufRead;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use fg_extension::Registry;
use serde_json::Value;

use super::{DebugAdapterAddress, DebugState, Run, attach_arguments};
use crate::debug_state::programs::Child;
use crate::lsp_client::Waker;
use crate::tied_child::{TiedChild, spawn_tied};

pub(super) struct AdapterServer {
    child: TiedChild,
    /// What it prints, until it has said where it listens.
    lines: Receiver<String>,
    last_line: String,
    pub(super) address: Option<DebugAdapterAddress>,
    /// The programs that have connected, until each has said where it listens.
    arriving: Vec<Receiver<Value>>,
}

impl AdapterServer {
    pub(super) fn start(mut command: Command, wake: Waker) -> std::io::Result<Self> {
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = spawn_tied(command)?;
        let (tx, lines) = channel();
        let streams: [Option<Box<dyn std::io::Read + Send>>; 2] =
            [child.stdout.take().map(|stream| Box::new(stream) as _), child.stderr.take().map(|stream| Box::new(stream) as _)];
        for stream in streams.into_iter().flatten() {
            let (tx, wake) = (tx.clone(), wake.clone());
            // Read to the end, or the adapter would wait once the pipe is full.
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(stream).lines().map_while(Result::ok) {
                    if tx.send(line).is_ok() {
                        wake();
                    }
                }
            });
        }
        Ok(Self { child, lines, last_line: String::new(), address: None, arriving: Vec::new() })
    }

    /// Reads where it listens, once it says so. An error when it ended before.
    fn look_for_address(&mut self, registry: &Registry, adapter_id: &str) -> Result<(), String> {
        while self.address.is_none() {
            match self.lines.try_recv() {
                Ok(line) => {
                    self.address = registry.debug_adapter_address(adapter_id, &line);
                    if !line.trim().is_empty() {
                        self.last_line = line;
                    }
                }
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err(std::mem::take(&mut self.last_line)),
            }
        }
        Ok(())
    }

    /// The programs that have said by now where they listen.
    fn arrived(&mut self) -> Vec<Value> {
        let mut arrived = Vec::new();
        self.arriving.retain(|program| match program.try_recv() {
            Ok(told) => {
                arrived.push(told);
                false
            }
            Err(error) => error == TryRecvError::Empty,
        });
        arrived
    }
}

impl Drop for AdapterServer {
    fn drop(&mut self) {
        let _ = self.child.kill_tree();
        let _ = self.child.wait();
    }
}

impl DebugState {
    /// Opens a session for each program that has said where it listens, with an
    /// adapter that is such a server.
    pub(super) fn attach_to_arrived(&mut self, registry: &Registry) {
        let Some(Run { relay, adapter, server: Some(server), wake, .. }) = &mut self.run else { return };
        if let Err(error) = server.look_for_address(registry, &adapter.adapter_id) {
            return self.fail_run(fg_i18n::msg::debug_adapter_ended(&error));
        }
        loop {
            match relay.next_message({
                let wake = wake.clone();
                move || wake()
            }) {
                Ok(Some(program)) => server.arriving.push(program),
                Ok(None) => break,
                Err(error) => return self.fail_run(format!("lost the program to debug: {error}")),
            }
        }
        if server.address.is_none() {
            return;
        }
        let adapter = adapter.clone();
        for told in server.arrived() {
            let port = told.get("port").and_then(Value::as_u64).and_then(|port| u16::try_from(port).ok());
            let Some(port) = port else { continue };
            let attach = fg_extension::DebugAttach { host: "127.0.0.1".to_string(), port, source_roots: Vec::new(), project: None };
            match attach_arguments(registry, &adapter, &attach) {
                Ok(arguments) => {
                    let name = told.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                    self.open_session(Child { name, only_leads_on: true }, arguments);
                }
                Err(error) => return self.fail_run(error),
            }
        }
    }
}
