//! What an extension has to declare before it may start or download
//! anything.

use std::path::{Path, PathBuf};

use super::analyzers_test::linter;
use super::elvish;
use super::servers_test::elvish_servers;
use crate::registry::*;
use crate::{
    AnalyzerInput, CURRENT_SCHEMA_VERSION, Capability, CommandSpec, Contributions, Extension, ExtensionManifest,
    ProfileEvent, ProfileRequest, ProfilerContribution,
};

/// An extension that declares exactly `declared`, whatever it contributes.
struct Declaring {
    declared: Vec<Capability>,
    contributions: fn() -> Contributions,
}

impl Extension for Declaring {
    fn capabilities(&self) -> Vec<Capability> {
        self.declared.clone()
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "declaring".to_string(),
            name: "declaring".to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }
    fn contributions(&self) -> Contributions {
        (self.contributions)()
    }
}

fn downloaded_linter() -> Contributions {
    let mut analyzer = linter("lint", AnalyzerInput::Sources);
    analyzer.install = Some(crate::AnalyzerInstall {
        version: "1".to_string(),
        download_url: "https://example.invalid/lint.jar".to_string(),
        sha256: "00".repeat(32),
        packaging: crate::AnalyzerPackaging::File { name: "lint.jar".to_string() },
        default_config: None,
        latest_release: None,
    });
    Contributions {
        analyzers: vec![analyzer],
        ..Default::default()
    }
}

#[test]
fn a_data_only_extension_needs_no_capability() {
    let mut registry = Registry::new();
    let bare = Declaring {
        declared: Vec::new(),
        contributions: elvish,
    };
    assert_eq!(registry.register(Box::new(bare)), Ok(()));
}

#[test]
fn a_server_without_process_exec_is_refused_naming_the_capability() {
    let mut registry = Registry::new();
    let ext = Declaring {
        declared: vec![Capability::DownloadFile],
        contributions: elvish_servers,
    };
    assert_eq!(
        registry.register(Box::new(ext)),
        Err(RegisterError::UndeclaredCapability {
            extension_id: "declaring".to_string(),
            capability: Capability::ProcessExec,
            needed_by: "a language server",
        })
    );
    assert!(registry.language("elvish").is_none(), "a refused extension leaves nothing behind");
}

#[test]
fn an_analyzer_install_needs_download_file_on_top_of_process_exec() {
    let mut registry = Registry::new();
    let ext = Declaring {
        declared: vec![Capability::ProcessExec],
        contributions: downloaded_linter,
    };
    assert!(matches!(
        registry.register(Box::new(ext)),
        Err(RegisterError::UndeclaredCapability {
            capability: Capability::DownloadFile,
            ..
        })
    ));
    let both = Declaring {
        declared: vec![Capability::ProcessExec, Capability::DownloadFile],
        contributions: downloaded_linter,
    };
    assert_eq!(registry.register(Box::new(both)), Ok(()));
}

#[test]
fn a_server_install_needs_download_file_on_top_of_process_exec() {
    let mut registry = Registry::new();
    let ext = Declaring {
        declared: vec![Capability::ProcessExec],
        contributions: elvish_servers,
    };
    assert_eq!(
        registry.register(Box::new(ext)),
        Err(RegisterError::UndeclaredCapability {
            extension_id: "declaring".to_string(),
            capability: Capability::DownloadFile,
            needed_by: "a language server install",
        })
    );
}

#[test]
fn capability_names_round_trip() {
    for capability in [Capability::ProcessExec, Capability::DownloadFile] {
        assert_eq!(Capability::from_id(capability.id()), Some(capability));
    }
    assert_eq!(Capability::from_id("root"), None);
}

struct FakeProfiler {
    extension_id: &'static str,
    capabilities: Vec<Capability>,
}

fn sampler(id: &str) -> ProfilerContribution {
    ProfilerContribution {
        id: id.to_string(),
        display_name: id.to_uppercase(),
        install: None,
    }
}

impl Extension for FakeProfiler {
    fn capabilities(&self) -> Vec<Capability> {
        self.capabilities.clone()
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
            profilers: vec![sampler("sampler")],
            ..Default::default()
        }
    }
    fn profiler_command(&self, profiler_id: &str, launcher: &Path, request: &ProfileRequest) -> Option<CommandSpec> {
        (profiler_id == "sampler").then(|| {
            CommandSpec::new(launcher, "/tmp")
                .arg(request.pid.to_string())
                .arg(request.output_path.display().to_string())
        })
    }
}

#[test]
fn a_profiler_is_asked_through_the_extension_that_contributes_it() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeProfiler { extension_id: "prof", capabilities: vec![Capability::ProcessExec] }))
        .unwrap();
    let profilers = registry.profilers();
    assert_eq!(profilers.len(), 1);
    assert_eq!(profilers[0].display_name(), "SAMPLER");
    let request = ProfileRequest { pid: 7, event: ProfileEvent::Cpu, duration_secs: 5, output_path: PathBuf::from("/out") };
    let command = profilers[0].command(Path::new("/bin/prof"), &request).unwrap();
    assert_eq!((command.program, command.args), (PathBuf::from("/bin/prof"), vec!["7".to_string(), "/out".to_string()]));
}

#[test]
fn a_profiler_needs_process_exec_and_a_duplicate_id_is_refused() {
    let mut registry = Registry::new();
    let refused = registry.register(Box::new(FakeProfiler { extension_id: "prof", capabilities: vec![] }));
    assert!(matches!(refused, Err(RegisterError::UndeclaredCapability { .. })), "{refused:?}");

    registry
        .register(Box::new(FakeProfiler { extension_id: "first", capabilities: vec![Capability::ProcessExec] }))
        .unwrap();
    assert_eq!(
        registry.register(Box::new(FakeProfiler { extension_id: "second", capabilities: vec![Capability::ProcessExec] })),
        Err(RegisterError::DuplicateProfiler { profiler_id: "sampler".to_string(), extension_id: "second".to_string() })
    );
    assert_eq!(registry.profilers().len(), 1);
}
