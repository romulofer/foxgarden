//! Joins a program being debugged to the debug adapter that drives it.
//!
//! The program connects to FoxGarden (`Extension::debug_command`), while an
//! adapter such as java-debug can only connect to a program that listens. The
//! relay listens for both and passes the bytes between them, whatever protocol
//! they speak. That the program arrived is also what says it is ready: no free
//! port is guessed and handed to a program that binds it later, and nothing is
//! read from the build's output, which Maven holds back.
//!
//! An adapter such as debugpy's waits for the program itself, at a port it
//! tells only once it runs: the relay then connects to it for the program.
//!
//! Where both the adapter and the program listen, nothing is passed on: the
//! program only says here where that is (`next_message`).

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// How long an arrived program waits for the adapter before being let go.
const ADAPTER_TIMEOUT: Duration = Duration::from_secs(30);
const ADAPTER_POLL: Duration = Duration::from_millis(20);
/// How long a program may take to say where it listens, and in how many bytes.
const MESSAGE_TIMEOUT: Duration = Duration::from_secs(5);
const MOST_OF_A_MESSAGE: u64 = 64 * 1024;

pub struct DebugRelay {
    programs: TcpListener,
    port: u16,
}

impl DebugRelay {
    pub fn listen() -> std::io::Result<Self> {
        let (programs, port) = loopback_listener()?;
        Ok(Self { programs, port })
    }

    /// Where the program must connect.
    pub fn port(&self) -> u16 {
        self.port
    }

    fn next_program(&self) -> std::io::Result<Option<TcpStream>> {
        match self.programs.accept() {
            Ok((program, _)) => Ok(Some(program)),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Joins the next waiting program, if there is one, to the adapter that
    /// listens on `adapter_port`. Whether there was one. Never blocks.
    pub fn hand_program_to(&self, adapter_port: u16) -> std::io::Result<bool> {
        let Some(program) = self.next_program()? else { return Ok(false) };
        std::thread::spawn(move || {
            // Without an adapter the program's connection ends, and so does it.
            if let Ok(adapter) = TcpStream::connect((Ipv4Addr::LOCALHOST, adapter_port)) {
                let _ = join(program, adapter);
            }
        });
        Ok(true)
    }

    /// What the next program that connects has to say, one JSON object, if there is
    /// one: it comes, or never does, on the receiver. `told` is called then. Never
    /// blocks.
    pub fn next_message(&self, told: impl Fn() + Send + 'static) -> std::io::Result<Option<Receiver<serde_json::Value>>> {
        let Some(program) = self.next_program()? else { return Ok(None) };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // An accepted socket inherits the listener's mode on some systems.
            let _ = program.set_nonblocking(false);
            let _ = program.set_read_timeout(Some(MESSAGE_TIMEOUT));
            let message = serde_json::Deserializer::from_reader(program.take(MOST_OF_A_MESSAGE)).into_iter().next();
            if let Some(Ok(message)) = message {
                let _ = tx.send(message);
            }
            drop(tx);
            told();
        });
        Ok(Some(rx))
    }

    /// The port the adapter reaches the next waiting program on, once one has
    /// connected. Never blocks.
    pub fn accept_program(&self) -> std::io::Result<Option<u16>> {
        let Some(program) = self.next_program()? else { return Ok(None) };
        let (adapters, port) = loopback_listener()?;
        std::thread::spawn(move || {
            if let Some(adapter) = accept_within(&adapters, ADAPTER_TIMEOUT) {
                drop(adapters);
                let _ = join(program, adapter);
            }
        });
        Ok(Some(port))
    }
}

fn loopback_listener() -> std::io::Result<(TcpListener, u16)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

fn accept_within(listener: &TcpListener, timeout: Duration) -> Option<TcpStream> {
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((stream, _)) => return Some(stream),
            Err(error) if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(ADAPTER_POLL);
            }
            Err(_) => return None,
        }
    }
}

/// Passes bytes both ways until either side closes.
fn join(program: TcpStream, adapter: TcpStream) -> std::io::Result<()> {
    for stream in [&program, &adapter] {
        // An accepted socket inherits the listener's mode on some systems.
        stream.set_nonblocking(false)?;
        // A step is a volley of tiny packets, each waiting for its answer.
        stream.set_nodelay(true)?;
    }
    let (program_reader, adapter_writer) = (program.try_clone()?, adapter.try_clone()?);
    std::thread::spawn(move || pass(program_reader, adapter_writer));
    pass(adapter, program);
    Ok(())
}

fn pass(mut from: TcpStream, mut to: TcpStream) {
    let mut buffer = [0; 16 * 1024];
    while let Ok(count @ 1..) = from.read(&mut buffer) {
        if to.write_all(&buffer[..count]).is_err() {
            break;
        }
    }
    // Both, in both directions: one side gone means the session is over, and
    // the thread reading the other must not wait for a byte that never comes.
    let _ = to.shutdown(Shutdown::Both);
    let _ = from.shutdown(Shutdown::Both);
}

#[cfg(test)]
#[path = "debug_relay_test.rs"]
mod debug_relay_test;
