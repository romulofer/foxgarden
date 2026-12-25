//! What an extension declares of a debug adapter, and how one is attached.

use std::path::PathBuf;

use super::LanguageId;
use crate::tooling::{LocalizedText, RunSpec};

/// A debugger for one language. It debugs what the build tools of the extension
/// that contributes it run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugAdapterContribution {
    pub language_id: LanguageId,
    /// The `adapterID` sent in the DAP `initialize` request.
    pub adapter_id: String,
    pub start: DebugAdapterStart,
    /// Other languages whose code runs in the same programs, for an adapter
    /// that runs in a language server. The adapter does
    /// not read their files: it is given [`Extension::debug_stand_in`] for one
    /// with breakpoints, and evaluates no expression of theirs, so they have no
    /// conditions and no log points.
    pub also_debugs: Vec<LanguageId>,
    /// The exceptions it can pause on, for the user to choose from.
    pub exception_filters: Vec<ExceptionFilter>,
    /// Whether it can pause on the exceptions of chosen classes alone
    /// ([`ExceptionChoice::classes`]). They are types of `language_id`.
    pub pauses_by_class: bool,
    /// The classes of exceptions to offer by name besides the project's
    /// ([`Extension::declared_types`]) and those of its libraries
    /// ([`Extension::type_library`]).
    pub known_exceptions: Vec<String>,
}

/// The exceptions the user has a debug adapter pause on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExceptionChoice {
    /// The kinds ([`ExceptionFilter::id`]).
    pub filters: Vec<String>,
    /// Of those only these classes and the ones that extend them, each by its
    /// name in full as the source writes it (`shop.Orders.Missing`). Empty for
    /// all of them.
    pub classes: Vec<String>,
}

/// A kind of exception a debug adapter can pause on where it is thrown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionFilter {
    /// What the DAP request `setExceptionBreakpoints` calls it.
    pub id: String,
    /// What it is called in the menu, by language.
    pub labels: Vec<LocalizedText>,
    /// Whether it is chosen until the user says otherwise.
    pub is_default: bool,
}

/// A command for a language server (`workspace/executeCommand`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub command: String,
    /// Its arguments, as unparsed JSON.
    pub arguments: Vec<String>,
}

/// How a debug adapter is started, and which of the two, it or the program to
/// debug, waits for the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugAdapterStart {
    /// The language server of [`DebugAdapterContribution::language_id`] runs it:
    /// this `workspace/executeCommand` is answered with where the adapter
    /// listens ([`Extension::debug_adapter_address`]). The adapter connects to
    /// the program.
    LanguageServer {
        command: String,
        /// Unparsed JSON, one for each argument.
        arguments: Vec<String>,
    },
    /// A process of its own ([`Extension::debug_adapter_command`]) that speaks
    /// DAP on its standard input and output, one for each session.
    Process {
        /// The event whose body's `port` is where the adapter waits for the
        /// program to connect.
        waiting_event: String,
        /// How the user installs it (`pip install debugpy`), told when it does
        /// not start.
        install: String,
    },
}

/// Where an adapter that a language server runs listens, on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugAdapterAddress {
    pub port: u16,
    /// Sent as it is on each new connection, before any message: what proves to
    /// the adapter who is calling. Empty for one that asks for nothing.
    pub greeting: String,
}

/// What a debug session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugTarget<'a> {
    /// The project's own program, as [`Extension::run_command`] launches it.
    Program(&'a RunSpec),
    /// The tests a filter names, as [`Extension::test_command`] runs them.
    Tests(&'a str),
    /// All of the project's tests, as [`BuildTask::Test`] runs them.
    AllTests,
}

/// Where a debug adapter reaches a program that is waiting for it. One that
/// waits for the program itself ([`DebugAdapterStart::Process`]) is to listen
/// there, on a port of its choice (`0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugAttach {
    pub host: String,
    pub port: u16,
    /// Folders where the adapter finds the names of
    /// [`Extension::debug_source_names`], for the files it does not read.
    pub source_roots: Vec<PathBuf>,
}
