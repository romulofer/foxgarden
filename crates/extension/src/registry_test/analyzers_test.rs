//! Analyzers, linters and formatters.

use std::path::{Path, PathBuf};

use super::{FakeExtension, elvish};
use crate::registry::*;
use crate::{
    AnalyzerContribution, AnalyzerFinding, AnalyzerInput, AnalyzerRun, CURRENT_SCHEMA_VERSION, Capability,
    Contributions, Extension, ExtensionManifest, ProblemSeverity,
};

pub(super) fn linter(id: &str, uses: AnalyzerInput) -> AnalyzerContribution {
    AnalyzerContribution {
        id: id.to_string(),
        display_name: id.to_uppercase(),
        input: uses,
        config_label: None,
        install: None,
    }
}

struct FakeLinter {
    extension_id: &'static str,
    analyzers: Vec<AnalyzerContribution>,
}

impl Extension for FakeLinter {
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec, Capability::DownloadFile]
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: self.extension_id.to_string(),
            name: self.extension_id.to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            analyzers: self.analyzers.clone(),
            ..Default::default()
        }
    }

    fn run_analyzer(&self, analyzer_id: &str, run: &AnalyzerRun) -> Result<Vec<AnalyzerFinding>, String> {
        Ok(vec![AnalyzerFinding {
            file: run.project_root.join(analyzer_id),
            line: 1,
            column: None,
            end: None,
            severity: ProblemSeverity::Warning,
            message: run.config.clone(),
        }])
    }
}

#[test]
fn analyzers_are_listed_in_registration_order_and_run_through_their_extension() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeLinter {
            extension_id: "first",
            analyzers: vec![linter("zeta", AnalyzerInput::Sources), linter("alpha", AnalyzerInput::BuildOutput)],
        }))
        .unwrap();
    registry
        .register(Box::new(FakeLinter {
            extension_id: "second",
            analyzers: vec![linter("mid", AnalyzerInput::Sources)],
        }))
        .unwrap();

    let analyzers = registry.analyzers();
    assert_eq!(analyzers.iter().map(|a| a.id()).collect::<Vec<_>>(), ["zeta", "alpha", "mid"]);

    let findings = analyzers[2]
        .run(&AnalyzerRun {
            binary: PathBuf::from("tool"),
            config: "strict".to_string(),
            project_root: PathBuf::from("/p"),
            classes_dir: None,
        })
        .unwrap();
    assert_eq!(findings[0].file, PathBuf::from("/p/mid"));
    assert_eq!(findings[0].message, "strict");
}

#[test]
fn two_extensions_claiming_one_analyzer_id_are_refused_whole() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeLinter {
            extension_id: "first",
            analyzers: vec![linter("lint", AnalyzerInput::Sources)],
        }))
        .unwrap();
    assert_eq!(
        registry.register(Box::new(FakeLinter {
            extension_id: "second",
            analyzers: vec![linter("lint", AnalyzerInput::Sources)],
        })),
        Err(RegisterError::DuplicateAnalyzer {
            analyzer_id: "lint".to_string(),
            extension_id: "second".to_string(),
        })
    );
    assert_eq!(registry.analyzers().len(), 1);
}

#[test]
fn an_extension_repeating_its_own_analyzer_id_is_refused() {
    let mut registry = Registry::new();
    assert!(matches!(
        registry.register(Box::new(FakeLinter {
            extension_id: "first",
            analyzers: vec![linter("lint", AnalyzerInput::Sources), linter("lint", AnalyzerInput::Sources)],
        })),
        Err(RegisterError::DuplicateAnalyzer { .. })
    ));
}

/// Formats Elvish with `quill`, if it may start programs.
struct Formatter(Vec<crate::Capability>);

impl Extension for Formatter {
    fn manifest(&self) -> ExtensionManifest {
        FakeExtension::new("formatter", Contributions::default).manifest()
    }

    fn capabilities(&self) -> Vec<crate::Capability> {
        self.0.clone()
    }

    fn contributions(&self) -> Contributions {
        Contributions::default()
    }

    fn formatter(&self, language_id: &str, project_root: &Path, _file: &Path) -> Option<Result<crate::CommandSpec, String>> {
        (language_id == "elvish").then(|| Ok(crate::CommandSpec::new("quill", project_root)))
    }

    fn linters(&self, language_id: &str, project_root: &Path, _file: &Path) -> Vec<crate::Linter> {
        let command = crate::CommandSpec::new("quill", project_root).arg("--check");
        let linter = crate::Linter { name: "Quill".to_string(), command, reads_saved_file: false, fix_all: None };
        if language_id == "elvish" { vec![linter] } else { Vec::new() }
    }

    fn lint_findings(&self, linter: &crate::Linter, source: &str, stdout: &str, stderr: &str) -> Result<Vec<crate::LintFinding>, String> {
        Err([linter.name.as_str(), source, stdout, stderr].join(" "))
    }
}

#[test]
fn a_formatter_comes_from_an_extension_that_may_start_programs() {
    let formatter = |capabilities: Vec<crate::Capability>, language: &str| {
        let mut registry = Registry::new();
        registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
        registry.register(Box::new(Formatter(capabilities))).unwrap();
        registry.formatter(language, Path::new("/p"), Path::new("/p/a.elv")).map(|command| command.unwrap().program)
    };
    let may = vec![crate::Capability::ProcessExec];
    assert_eq!(formatter(may.clone(), "elvish"), Some("quill".into()));
    assert_eq!(formatter(may, "dwarvish"), None);
    assert_eq!(formatter(Vec::new(), "elvish"), None);
}

#[test]
fn a_linter_is_read_by_the_extension_that_named_it() {
    let linter = |capabilities: Vec<crate::Capability>, language: &str| {
        let mut registry = Registry::new();
        registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
        registry.register(Box::new(Formatter(capabilities))).unwrap();
        registry.linters(language, Path::new("/p"), Path::new("/p/a.elv"))
    };
    let may = vec![crate::Capability::ProcessExec];
    let found = linter(may.clone(), "elvish");
    assert_eq!(found[0].findings("text", "out", "err"), Err("Quill text out err".to_string()));
    assert!(linter(may, "dwarvish").is_empty());
    assert!(linter(Vec::new(), "elvish").is_empty());
}
