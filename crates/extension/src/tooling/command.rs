//! A program to start, and what is told of one that ran.

use std::path::PathBuf;

/// A process to run, described rather than spawned.
///
/// Deliberately not a `std::process::Command`: an extension loaded from
/// outside this binary (Phase B) cannot hand over a live `Command`, so the
/// seam has to be plain data from the start. [`CommandSpec::to_command`] is
/// the one place that conversion happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Working directory. Required rather than optional — every build
    /// invocation this replaces already set one, and inheriting the editor's
    /// own cwd is never the right answer for a build.
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// With which it ends besides 0 where it did what it was asked to: a
    /// formatter that also tells what it cannot put right.
    pub fine_exit_codes: Vec<i32>,
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.into(),
            env: Vec::new(),
            fine_exit_codes: Vec::new(),
        }
    }

    pub fn fine_exit_code(mut self, code: i32) -> Self {
        self.fine_exit_codes.push(code);
        self
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// The real, spawnable process. The core calls this; an extension never
    /// has to.
    pub fn to_command(&self) -> std::process::Command {
        let mut command = std::process::Command::new(&self.program);
        command.args(&self.args).current_dir(&self.cwd);
        for (key, value) in &self.env {
            command.env(key, value);
        }
        command
    }
}

/// What the core knows about launching a project's own program, with no
/// opinion about which runtime launches it.
///
/// This is `fg_core::RunConfig` with the editor-side bookkeeping (its name,
/// its on-disk form) left behind — the subset an extension needs to turn a
/// saved run configuration into a real process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunSpec {
    /// What to run, in whatever notation the toolchain uses — a fully
    /// qualified main class on the JVM, a binary name elsewhere.
    pub entry_point: String,
    /// Arguments for the *runtime*, not the program (JVM `-X…` flags and
    /// the like), as the user typed them; split with `vm_arguments`.
    pub vm_args: String,
    /// Arguments for the program itself; split with `program_arguments`.
    pub program_args: String,
    pub env: Vec<(String, String)>,
    /// `None` means the project root.
    pub working_dir: Option<PathBuf>,
    /// The source file the entry point is in, where that is known: a project's
    /// modules may each have one of that name.
    pub file: Option<PathBuf>,
}

impl RunSpec {
    /// `vm_args` split as a shell would (`crate::split_arguments`), so a
    /// quoted `-Dkey="a b"` stays one argument.
    pub fn vm_arguments(&self) -> Vec<String> {
        crate::split_arguments(&self.vm_args)
    }

    /// `program_args` split as a shell would (`crate::split_arguments`).
    pub fn program_arguments(&self) -> Vec<String> {
        crate::split_arguments(&self.program_args)
    }
}

/// How bad one build-output diagnostic is. A deliberately smaller vocabulary
/// than `fg_core::Severity` (which also carries LSP's information/hint
/// levels): a compiler either refused to compile something or warned about
/// it, and inventing a mapping for levels no build tool emits would be
/// guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemSeverity {
    Error,
    Warning,
}

/// One compiler diagnostic an extension recognized in a line of its tool's
/// own build output — enough to paint a clickable row and jump to it.
///
/// Only line/column, never a byte offset: the core converts once the target
/// file's buffer is actually open, the same deferred conversion it already
/// does for every other "jump there" producer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildProblem {
    pub path: PathBuf,
    /// 1-based.
    pub line: usize,
    /// 1-based; `1` when the tool's output names no real column.
    pub column: usize,
    pub severity: ProblemSeverity,
    pub message: String,
}
