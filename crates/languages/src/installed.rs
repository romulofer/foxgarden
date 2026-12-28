//! Extensions installed on disk (`PLAN.md` Track 24 Phase B, first slice):
//! the declarative tier.
//!
//! An installed extension is a directory holding an `extension.toml` and
//! whatever files it names (a grammar library, a highlight query). It
//! carries no code of its own, so loading it cannot run anything: what it
//! can contribute is exactly the data the manifest has a table for, and an
//! unknown table or key is refused rather than ignored, because a manifest
//! that asks for something this build cannot give would otherwise appear to
//! load and quietly do less than it says.
//!
//! A language server is declarable too: the manifest only names the program
//! and its arguments, the host starts it (when the user opts in), and the
//! extension runs no code of its own. Starting a program is why such a
//! manifest must declare `process_exec`; the registry refuses it otherwise.
//!
//! An analyzer needs the extension's own code to read the tool's report, so a
//! manifest that declares one also names a `[process]`: a program inside the
//! extension directory that the host starts once per question (see
//! [`crate::process`]). A build tool is declared the same way (an id, a name
//! and the marker files that say it builds a project) and the process answers
//! the commands to run for a build, a test run and a program launch. Reading
//! its output line by line (`parse_build_output_line`) is not the process's job:
//! a process per output line is the wrong price. A tool declares an
//! `output_pattern` instead, a regular expression with named groups the host
//! matches itself (linear time, no process, no I/O).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fg_extension::{FoundClasspath, 
    AnalyzerContribution, AnalyzerFinding, AnalyzerInput, AnalyzerRun, BuildProblem, BuildTask, BuildToolContribution, Capability, CommandSpec, CommentTokens, CompletionQuestion, OfferedCompletion, OfferedKind, ProblemSeverity,
    Contributions, Extension, ExtensionManifest, FileIcon, FilenamePattern, GrammarContribution, GrammarSource,
    InjectionContribution, LanguageContribution, LanguageServerContribution, NodeKinds, RunSpec, ScriptInterpreters, Snippet, TestCase, TestOutcome,
};
use serde::Deserialize;

use crate::process::{LONG, QUICK, PersistentProcess, ProcessCommand, inside};

/// The manifest file name inside an extension directory.
pub const MANIFEST_FILE: &str = "extension.toml";

/// Why one installed extension was not loaded. Carries the directory so the
/// message can say whose manifest is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError {
    pub dir: PathBuf,
    pub message: String,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.dir.display(), self.message)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    name: String,
    version: String,
    schema_version: u32,
    /// What the extension asks to be allowed to do (`process_exec`,
    /// `download_file`). Nothing a declarative extension can contribute needs
    /// one yet; they are read now so a manifest written for the executable
    /// tier says so from its first version.
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    languages: Vec<LanguageTable>,
    #[serde(default)]
    grammars: Vec<GrammarTable>,
    #[serde(default)]
    language_servers: Vec<LanguageServerTable>,
    process: Option<ProcessTable>,
    #[serde(default)]
    analyzers: Vec<AnalyzerTable>,
    #[serde(default)]
    file_icons: Vec<FileIconTable>,
    #[serde(default)]
    snippets: Vec<SnippetTable>,
    #[serde(default)]
    keywords: Vec<KeywordTable>,
    #[serde(default)]
    injections: Vec<InjectionTable>,
    #[serde(default)]
    build_tools: Vec<BuildToolTable>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildToolTable {
    id: String,
    display_name: String,
    /// Any one of these at the project root means the tool builds the project.
    marker_files: Vec<String>,
    /// A regular expression matched against each line of the tool's output to
    /// find a problem. Named groups: `file`, `line` and `message` are required;
    /// `column` and `severity` (`error`, `warning`; a word starting with `warn` is
    /// a warning, anything else an error) are optional. A relative `file` is taken
    /// from the project root.
    output_pattern: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InjectionTable {
    /// The host language: the one whose grammar the query is written against.
    language_id: String,
    /// The injection query, relative to the extension directory.
    query: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageTable {
    id: String,
    display_name: String,
    #[serde(default)]
    file_extensions: Vec<String>,
    #[serde(default)]
    filename_patterns: Vec<FilenamePatternTable>,
    /// `line_comment = "#"`, for Ctrl+/.
    line_comment: Option<String>,
    /// `block_comment = ["<!--", "-->"]`, used by Ctrl+/ when there is no
    /// `line_comment`.
    block_comment: Option<(String, String)>,
    /// `interpreters = ["fish"]`: a file without an extension whose `#!` line
    /// names one of them is in this language.
    #[serde(default)]
    interpreters: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FilenamePatternTable {
    stem: String,
    /// `"exact"`, or `"with_affix"` for `stem`, `stem.x` and `x.stem`.
    #[serde(rename = "match")]
    kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GrammarTable {
    language_id: String,
    /// The compiled grammar, relative to the extension directory.
    library: PathBuf,
    /// The exported entry symbol, `tree_sitter_<name>`.
    symbol: String,
    /// The highlight query, relative to the extension directory.
    highlights: Option<PathBuf>,
    #[serde(default)]
    node_kinds: NodeKindsTable,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeKindsTable {
    #[serde(default)]
    scopes: Vec<String>,
    #[serde(default)]
    foldable: Vec<String>,
    import: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageServerTable {
    id: String,
    display_name: String,
    language_ids: Vec<String>,
    /// The program to start, looked up on `PATH` unless the user points the
    /// server at another binary in Settings.
    binary_name: String,
    #[serde(default)]
    args: Vec<String>,
    /// LSP `initializationOptions` as JSON text.
    initialization_options: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessTable {
    /// The program, relative to the extension directory.
    command: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    /// The program reads one request after the other until its input ends, and
    /// writes a line for each. What is asked as the user types goes to one that
    /// stays; everything else is still asked of one of its own.
    #[serde(default)]
    persistent: bool,
    /// The languages it answers `completions` in, its own or others'. Takes a
    /// `persistent` one.
    #[serde(default)]
    completions: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnalyzerTable {
    id: String,
    display_name: String,
    /// `"sources"`, or `"build_output"` for a tool that reads compiled output.
    input: String,
    config_label: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileIconTable {
    language_id: String,
    glyph: char,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SnippetTable {
    language_id: String,
    trigger: String,
    body: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeywordTable {
    language_id: String,
    words: Vec<String>,
}

/// An extension read from a directory. Everything is resolved at load time
/// (queries read, paths made absolute), so answering a question later does no
/// I/O.
pub struct InstalledExtension {
    manifest: ExtensionManifest,
    languages: Vec<LanguageContribution>,
    script_interpreters: Vec<ScriptInterpreters>,
    grammars: Vec<GrammarContribution>,
    language_servers: Vec<LanguageServerContribution>,
    analyzers: Vec<AnalyzerContribution>,
    process: Option<ProcessCommand>,
    /// The one that stays, and the languages it completes in.
    completer: Option<(PersistentProcess, Vec<String>)>,
    file_icons: Vec<FileIcon>,
    capabilities: Vec<Capability>,
    snippets: Vec<(String, Snippet)>,
    keywords: Vec<(String, Vec<String>)>,
    injections: Vec<InjectionContribution>,
    build_tools: Vec<BuildToolContribution>,
    /// The compiled `output_pattern` of each build tool that declared one.
    output_patterns: Vec<(String, regex::Regex)>,
}

impl InstalledExtension {
    /// Reads `dir/extension.toml` and the files it names.
    pub fn load(dir: &Path) -> Result<Self, LoadError> {
        let fail = |message: String| LoadError {
            dir: dir.to_path_buf(),
            message,
        };
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).map_err(|e| fail(format!("{MANIFEST_FILE}: {e}")))?;
        let manifest: Manifest = toml::from_str(&text).map_err(|e| fail(format!("{MANIFEST_FILE}: {e}")))?;

        let capabilities = manifest
            .capabilities
            .iter()
            .map(|id| {
                Capability::from_id(id).ok_or_else(|| fail(format!("unknown capability \"{id}\"")))
            })
            .collect::<Result<Vec<_>, _>>()?;

        let with_interpreters = manifest.languages.iter().filter(|l| !l.interpreters.is_empty());
        let script_interpreters =
            with_interpreters.map(|l| ScriptInterpreters { language_id: l.id.clone(), names: l.interpreters.clone() }).collect();
        let languages = manifest
            .languages
            .into_iter()
            .map(|l| {
                let filename_patterns = l
                    .filename_patterns
                    .into_iter()
                    .map(|p| match p.kind.as_str() {
                        "exact" => Ok(FilenamePattern::Exact { stem: p.stem }),
                        "with_affix" => Ok(FilenamePattern::StemWithAffix { stem: p.stem }),
                        other => Err(fail(format!(
                            "language {}: filename pattern match must be \"exact\" or \"with_affix\", not \"{other}\"",
                            l.id
                        ))),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(LanguageContribution {
                    id: l.id,
                    display_name: l.display_name,
                    file_extensions: l.file_extensions.into_iter().map(|e| e.to_lowercase()).collect(),
                    filename_patterns,
                    comments: CommentTokens { line: l.line_comment, block: l.block_comment },
                })
            })
            .collect::<Result<Vec<_>, LoadError>>()?;

        let grammars = manifest
            .grammars
            .into_iter()
            .map(|g| {
                let library = inside(dir, &g.library).map_err(|e| fail(format!("grammar {}: {e}", g.language_id)))?;
                let highlight_query = g
                    .highlights
                    .map(|path| {
                        let path = inside(dir, &path).map_err(|e| fail(format!("grammar {}: {e}", g.language_id)))?;
                        std::fs::read_to_string(&path)
                            .map_err(|e| fail(format!("grammar {}: {}: {e}", g.language_id, path.display())))
                    })
                    .transpose()?;
                Ok(GrammarContribution {
                    language_id: g.language_id,
                    source: GrammarSource::SharedLibrary {
                        path: library,
                        symbol: g.symbol,
                    },
                    highlight_query,
                    node_kinds: NodeKinds {
                        scopes: g.node_kinds.scopes,
                        foldable: g.node_kinds.foldable,
                        import: g.node_kinds.import,
                    },
                })
            })
            .collect::<Result<Vec<_>, LoadError>>()?;

        let language_servers = manifest
            .language_servers
            .into_iter()
            .map(|server| LanguageServerContribution {
                id: server.id,
                display_name: server.display_name,
                language_ids: server.language_ids,
                binary_name: server.binary_name,
                args: server.args,
                initialization_options: server.initialization_options,
                install: None,
                virtual_documents: None,
                host_runtime: None,
            })
            .collect();
        let mut completion_languages = Vec::new();
        let process = manifest
            .process
            .map(|p| {
                if !p.completions.is_empty() && !p.persistent {
                    return Err(fail("process: completions are asked for as one types, which needs persistent = true".to_string()));
                }
                completion_languages = p.completions;
                let program = inside(dir, &p.command).map_err(|e| fail(format!("process: {e}")))?;
                if !program.is_file() {
                    return Err(fail(format!("process: {} is not a file", program.display())));
                }
                Ok(ProcessCommand {
                    program,
                    args: p.args,
                    dir: dir.to_path_buf(),
                })
            })
            .transpose()?;
        let analyzers = manifest
            .analyzers
            .into_iter()
            .map(|a| {
                let input = match a.input.as_str() {
                    "sources" => AnalyzerInput::Sources,
                    "build_output" => AnalyzerInput::BuildOutput,
                    other => {
                        return Err(fail(format!(
                            "analyzer {}: input must be \"sources\" or \"build_output\", not \"{other}\"",
                            a.id
                        )));
                    }
                };
                Ok(AnalyzerContribution {
                    id: a.id,
                    display_name: a.display_name,
                    input,
                    config_label: a.config_label,
                    install: None,
                })
            })
            .collect::<Result<Vec<_>, LoadError>>()?;
        if !analyzers.is_empty() && process.is_none() {
            return Err(fail("analyzers need a [process] to run them".to_string()));
        }
        let mut output_patterns = Vec::new();
        let mut build_tools = Vec::new();
        for t in manifest.build_tools {
            if let Some(pattern) = &t.output_pattern {
                let regex = regex::Regex::new(pattern)
                    .map_err(|e| fail(format!("build tool {}: output_pattern: {e}", t.id)))?;
                let names: Vec<&str> = regex.capture_names().flatten().collect();
                if let Some(missing) = ["file", "line", "message"].iter().find(|n| !names.contains(n)) {
                    return Err(fail(format!("build tool {}: output_pattern has no (?<{missing}>...) group", t.id)));
                }
                output_patterns.push((t.id.clone(), regex));
            }
            build_tools.push(BuildToolContribution {
                id: t.id,
                display_name: t.display_name,
                marker_files: t.marker_files,
            });
        }
        if !build_tools.is_empty() && process.is_none() {
            return Err(fail("build tools need a [process] to answer their commands".to_string()));
        }
        let file_icons = manifest
            .file_icons
            .into_iter()
            .map(|i| FileIcon {
                language_id: i.language_id,
                glyph: i.glyph,
            })
            .collect();
        let injections = manifest
            .injections
            .into_iter()
            .map(|i| {
                let path = inside(dir, &i.query).map_err(|e| fail(format!("injection {}: {e}", i.language_id)))?;
                let query = std::fs::read_to_string(&path)
                    .map_err(|e| fail(format!("injection {}: {}: {e}", i.language_id, path.display())))?;
                Ok(InjectionContribution { language_id: i.language_id, query })
            })
            .collect::<Result<Vec<_>, LoadError>>()?;
        Ok(Self {
            manifest: ExtensionManifest {
                id: manifest.id,
                name: manifest.name,
                version: manifest.version,
                schema_version: manifest.schema_version,
            },
            languages,
            script_interpreters,
            grammars,
            language_servers,
            analyzers,
            completer: process.clone().filter(|_| !completion_languages.is_empty()).map(|process| (PersistentProcess::new(process), completion_languages)),
            process,
            file_icons,
            capabilities,
            snippets: manifest
                .snippets
                .into_iter()
                .map(|s| (s.language_id, Snippet::new(&s.trigger, &s.body)))
                .collect(),
            keywords: manifest.keywords.into_iter().map(|k| (k.language_id, k.words)).collect(),
            injections,
            build_tools,
            output_patterns,
        })
    }

    /// The extension's process, when `tool_id` is a build tool this extension
    /// declares and it may start programs. The registry asks every extension about
    /// every tool, so an extension must not start a program for a tool that is not
    /// its own.
    fn process_for_tool(&self, tool_id: &str) -> Option<&ProcessCommand> {
        if !self.capabilities.contains(&Capability::ProcessExec) || !self.build_tools.iter().any(|t| t.id == tool_id) {
            return None;
        }
        self.process.as_ref()
    }
}

/// A command as an extension's process spells it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandReply {
    program: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    /// Defaults to the project root.
    cwd: Option<PathBuf>,
    #[serde(default)]
    env: Vec<(String, String)>,
}

impl CommandReply {
    fn into_spec(self, project_root: &Path) -> CommandSpec {
        CommandSpec {
            program: self.program,
            args: self.args,
            cwd: self.cwd.unwrap_or_else(|| project_root.to_path_buf()),
            env: self.env,
            fine_exit_codes: Vec::new(),
        }
    }
}

/// One test case as an extension's process spells it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestCaseReply {
    classname: String,
    name: String,
    /// `"passed"`, `"failed"`, `"errored"` or `"skipped"`.
    outcome: String,
    /// Failure message and trace; read only for a failed or errored case.
    detail: Option<String>,
}

impl TestCaseReply {
    /// `None` for an outcome this version does not know, so one odd case is
    /// dropped rather than reported as a pass or a failure it was not.
    fn into_case(self) -> Option<TestCase> {
        let outcome = match self.outcome.as_str() {
            "passed" => TestOutcome::Passed,
            "failed" => TestOutcome::Failed,
            "errored" => TestOutcome::Errored,
            "skipped" => TestOutcome::Skipped,
            _ => return None,
        };
        let detail = matches!(outcome, TestOutcome::Failed | TestOutcome::Errored).then(|| self.detail.unwrap_or_default());
        Some(TestCase { classname: self.classname, name: self.name, outcome, detail })
    }
}

/// One completion as an extension's process spells it.
#[derive(Deserialize)]
struct CompletionReply {
    label: String,
    detail: Option<String>,
    /// What goes in instead of the label.
    insert: Option<String>,
    /// `function`, `field` or `keyword`; anything else is a word.
    #[serde(default)]
    kind: String,
}

impl From<CompletionReply> for OfferedCompletion {
    fn from(reply: CompletionReply) -> Self {
        let kind = match reply.kind.as_str() {
            "function" => OfferedKind::Function,
            "field" => OfferedKind::Field,
            "keyword" => OfferedKind::Keyword,
            _ => OfferedKind::Word,
        };
        Self { label: reply.label, detail: reply.detail, written: reply.insert, kind }
    }
}

/// One finding as an extension's process spells it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FindingReply {
    file: PathBuf,
    /// 1-based.
    line: usize,
    /// 1-based; absent for a whole-line finding.
    column: Option<usize>,
    /// Inclusive 1-based `[line, column]`; absent for a point.
    end: Option<(usize, usize)>,
    /// `"error"` or `"warning"`.
    severity: String,
    message: String,
}

impl FindingReply {
    fn into_finding(self) -> AnalyzerFinding {
        AnalyzerFinding {
            file: self.file,
            line: self.line,
            column: self.column,
            end: self.end,
            // Anything but "error" is shown as a warning: a finding worth
            // reporting is not worth losing over an unfamiliar severity.
            severity: if self.severity == "error" {
                ProblemSeverity::Error
            } else {
                ProblemSeverity::Warning
            },
            message: self.message,
        }
    }
}

impl Extension for InstalledExtension {
    fn manifest(&self) -> ExtensionManifest {
        self.manifest.clone()
    }

    fn capabilities(&self) -> Vec<Capability> {
        self.capabilities.clone()
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            languages: self.languages.clone(),
            script_interpreters: self.script_interpreters.clone(),
            grammars: self.grammars.clone(),
            language_servers: self.language_servers.clone(),
            analyzers: self.analyzers.clone(),
            file_icons: self.file_icons.clone(),
            injections: self.injections.clone(),
            build_tools: self.build_tools.clone(),
            completion_languages: self.completer.as_ref().map(|(_, languages)| languages.clone()).unwrap_or_default(),
            ..Default::default()
        }
    }

    fn run_analyzer(&self, analyzer_id: &str, run: &AnalyzerRun) -> Result<Vec<AnalyzerFinding>, String> {
        let process = self
            .process
            .as_ref()
            .ok_or_else(|| format!("{analyzer_id}: this extension has no process"))?;
        let params = serde_json::json!({
            "analyzer": analyzer_id,
            "binary": run.binary,
            "config": run.config,
            "project_root": run.project_root,
            "classes_dir": run.classes_dir,
        });
        let findings: Vec<FindingReply> = process.call("run_analyzer", &params, LONG)?;
        Ok(findings.into_iter().map(FindingReply::into_finding).collect())
    }

    /// Matched by the host against the tool's own `output_pattern`, so no process
    /// is started per line. A line that does not match, or whose line number or
    /// message is empty, names no problem.
    fn parse_build_output_line(&self, tool_id: &str, line: &str) -> Option<BuildProblem> {
        let (_, regex) = self.output_patterns.iter().find(|(id, _)| id == tool_id)?;
        let found = regex.captures(line)?;
        let message = found.name("message")?.as_str().trim();
        let file = found.name("file")?.as_str();
        if message.is_empty() || file.is_empty() {
            return None;
        }
        Some(BuildProblem {
            path: PathBuf::from(file),
            line: found.name("line")?.as_str().parse().ok()?,
            column: found.name("column").and_then(|c| c.as_str().parse().ok()).unwrap_or(1),
            severity: match found.name("severity") {
                Some(word) if word.as_str().to_ascii_lowercase().starts_with("warn") => ProblemSeverity::Warning,
                _ => ProblemSeverity::Error,
            },
            message: message.to_string(),
        })
    }

    /// A build tool's commands are asked only for its own tools. A command is a
    /// question off the keystroke path (the user pressed Build, Test or Run), so a
    /// process per question is fine. An extension that fails or answers nothing
    /// offers no command, which the UI reports as the tool not supporting the task.
    fn build_command(&self, tool_id: &str, project_root: &Path, task: BuildTask) -> Option<CommandSpec> {
        let process = self.process_for_tool(tool_id)?;
        let task = match task {
            BuildTask::Compile => "compile",
            BuildTask::Rebuild => "rebuild",
            BuildTask::Test => "test",
            BuildTask::Coverage => "coverage",
        };
        let params = serde_json::json!({ "tool": tool_id, "project_root": project_root, "task": task });
        let reply: Option<CommandReply> = process.call("build_command", &params, QUICK).ok().flatten();
        reply.map(|command| command.into_spec(project_root))
    }

    fn test_command(&self, tool_id: &str, project_root: &Path, filter: &str) -> Option<CommandSpec> {
        let process = self.process_for_tool(tool_id)?;
        let params = serde_json::json!({ "tool": tool_id, "project_root": project_root, "filter": filter });
        let reply: Option<CommandReply> = process.call("test_command", &params, QUICK).ok().flatten();
        reply.map(|command| command.into_spec(project_root))
    }

    fn task_command(&self, tool_id: &str, project_root: &Path, arguments: &[String]) -> Option<CommandSpec> {
        let process = self.process_for_tool(tool_id)?;
        let params = serde_json::json!({ "tool": tool_id, "project_root": project_root, "arguments": arguments });
        let reply: Option<CommandReply> = process.call("task_command", &params, QUICK).ok().flatten();
        reply.map(|command| command.into_spec(project_root))
    }

    /// Asked once per test run, after it ends, never per output line. A process
    /// that fails or answers nothing reports no cases.
    fn test_results(&self, tool_id: &str, project_root: &Path) -> Vec<TestCase> {
        let Some(process) = self.process_for_tool(tool_id) else {
            return Vec::new();
        };
        let params = serde_json::json!({ "tool": tool_id, "project_root": project_root });
        let reply: Vec<TestCaseReply> = process.call("test_results", &params, QUICK).ok().flatten().unwrap_or_default();
        reply.into_iter().filter_map(TestCaseReply::into_case).collect()
    }

    fn task_tests(&self, tool_id: &str, dir: &Path, since: SystemTime) -> Vec<TestCase> {
        let Some(process) = self.process_for_tool(tool_id) else {
            return Vec::new();
        };
        let since_ms = since.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let params = serde_json::json!({ "tool": tool_id, "dir": dir, "since_ms": since_ms });
        let reply: Vec<TestCaseReply> = process.call("task_tests", &params, QUICK).ok().flatten().unwrap_or_default();
        reply.into_iter().filter_map(TestCaseReply::into_case).collect()
    }

    /// Strict, like Run: a failure is the user's answer, so it says why.
    fn runtime_classpath(&self, tool_id: &str, project_root: &Path) -> Option<Result<Vec<PathBuf>, String>> {
        let process = self.process_for_tool(tool_id)?;
        let params = serde_json::json!({ "tool": tool_id, "project_root": project_root });
        match process.call::<_, Option<Vec<PathBuf>>>("runtime_classpath", &params, LONG) {
            Ok(Some(paths)) => Some(Ok(paths)),
            Ok(None) => None,
            Err(message) => Some(Err(message)),
        }
    }

    fn analysis_classpath(&self, tool_id: &str, project_root: &Path) -> FoundClasspath {
        let Some(process) = self.process_for_tool(tool_id) else {
            return FoundClasspath::default();
        };
        let params = serde_json::json!({ "tool": tool_id, "project_root": project_root });
        match process.call::<_, Option<Vec<PathBuf>>>("analysis_classpath", &params, LONG) {
            Ok(entries) => FoundClasspath { entries: entries.unwrap_or_default(), problem: None },
            Err(problem) => FoundClasspath { entries: Vec::new(), problem: Some(problem) },
        }
    }

    /// Relative paths are taken from the project root; one that leaves it is
    /// refused, since the app reads compiled output from this directory.
    fn classes_dir(&self, tool_id: &str, project_root: &Path) -> Option<PathBuf> {
        let process = self.process_for_tool(tool_id)?;
        let params = serde_json::json!({ "tool": tool_id, "project_root": project_root });
        let dir: PathBuf = process.call::<_, Option<PathBuf>>("classes_dir", &params, QUICK).ok().flatten()?;
        let dir = if dir.is_absolute() { dir } else { project_root.join(dir) };
        dir.starts_with(project_root).then_some(dir).filter(|d| !d.components().any(|c| c == std::path::Component::ParentDir))
    }

    /// Unlike the two above, a failure here is the user's answer: a run that
    /// could not be assembled says why instead of vanishing.
    fn run_command(&self, tool_id: &str, project_root: &Path, run: &RunSpec) -> Option<Result<CommandSpec, String>> {
        let process = self.process_for_tool(tool_id)?;
        let params = serde_json::json!({
            "tool": tool_id,
            "project_root": project_root,
            "run": {
                "entry_point": run.entry_point,
                "vm_args": run.vm_args,
                "program_args": run.program_args,
                "env": run.env,
                "working_dir": run.working_dir,
            },
        });
        match process.call::<_, Option<CommandReply>>("run_command", &params, QUICK) {
            Ok(Some(command)) => Some(Ok(command.into_spec(project_root))),
            Ok(None) => None,
            Err(message) => Some(Err(message)),
        }
    }

    /// Asked of the extension's process only for a language it declares, and only
    /// with `process_exec`: the registry asks every extension in turn, and none
    /// should start a program for a language that is not its own.
    fn new_file_template(&self, language_id: &str, project_root: &Path, file_path: &Path) -> Option<String> {
        let process = self.process.as_ref()?;
        if !self.capabilities.contains(&Capability::ProcessExec) || !self.languages.iter().any(|l| l.id.as_str() == language_id) {
            return None;
        }
        let params = serde_json::json!({
            "language": language_id,
            "project_root": project_root,
            "file": file_path,
        });
        // A template is a convenience: an extension that fails or answers
        // nothing leaves the file empty, as no extension at all would.
        process.call::<_, Option<String>>("new_file_template", &params, QUICK).ok().flatten()
    }

    fn snippets(&self, language_id: &str) -> Vec<Snippet> {
        self.snippets
            .iter()
            .filter(|(id, _)| id == language_id)
            .map(|(_, snippet)| snippet.clone())
            .collect()
    }

    fn completions(&self, question: &CompletionQuestion) -> Result<Vec<OfferedCompletion>, String> {
        let Some((process, _)) = self
            .completer
            .as_ref()
            .filter(|(_, languages)| languages.iter().any(|id| id == question.language_id) && self.capabilities.contains(&Capability::ProcessExec))
        else {
            return Ok(Vec::new());
        };
        let params = serde_json::json!({
            "language": question.language_id,
            "file": question.file,
            "source": question.source,
            "byte": question.byte,
        });
        let offered: Vec<CompletionReply> = process.call("completions", &params)?;
        Ok(offered.into_iter().map(OfferedCompletion::from).collect())
    }

    fn keywords(&self, language_id: &str) -> Vec<String> {
        self.keywords
            .iter()
            .filter(|(id, _)| id == language_id)
            .flat_map(|(_, words)| words.clone())
            .collect()
    }
}

/// Loads every extension directory directly under `root`, in name order so
/// registration (and so which of two clashing extensions wins) does not
/// depend on the filesystem. A missing `root` is no extensions, not an error.
/// A bad one is reported and skipped; it never stops the others. The editor
/// itself goes through [`load_each`]; this split is what the tests assert on.
#[cfg(test)]
pub fn load_all(root: &Path) -> (Vec<InstalledExtension>, Vec<LoadError>) {
    let mut loaded = Vec::new();
    let mut errors = Vec::new();
    for (_, outcome) in load_each(root) {
        match outcome {
            Ok(extension) => loaded.push(extension),
            Err(error) => errors.push(error),
        }
    }
    (loaded, errors)
}

/// [`load_all`], keeping each outcome next to the directory it came from: the
/// extension manager lists a folder whose manifest is broken, and a
/// registration refusal has to name the folder too.
pub fn load_each(root: &Path) -> Vec<(PathBuf, Result<InstalledExtension, LoadError>)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        // One with a leading dot is an install that was cut short.
        .filter(|p| !p.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')))
        .filter(|p| p.join(MANIFEST_FILE).is_file())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|dir| {
            let outcome = InstalledExtension::load(&dir);
            (dir, outcome)
        })
        .collect()
}

#[cfg(test)]
#[path = "installed_test.rs"]
mod installed_test;
