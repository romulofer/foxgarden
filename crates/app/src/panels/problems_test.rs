use super::*;

fn diagnostic(at: usize, severity: Severity, message: &str) -> Diagnostic {
    Diagnostic {
        range: at..at + 1,
        severity,
        message: message.to_string(),
        server: None,
    }
}

fn problem(line: u32, severity: Severity, message: &str) -> FileProblem {
    FileProblem {
        line,
        column: 0,
        severity,
        message: message.to_string(),
    }
}

/// `File.java (errors/warnings)` for a file, the message for a problem.
fn listed(panel: &ProblemsPanelState, open: &[Document], problems: &ProjectProblems) -> Vec<String> {
    let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
    rows(panel, open, problems)
        .0
        .iter()
        .map(|row| match row {
            Row::File(path, counts) => format!("{} ({}/{})", name(path), counts.errors, counts.warnings),
            Row::Open(_, diagnostic) => diagnostic.message.clone(),
            Row::Closed(_, problem) => problem.message.clone(),
        })
        .collect()
}

/// An open `Open.java`, and what servers said about it and three other files.
fn fixture() -> (tempfile::TempDir, Document, ProjectProblems) {
    let (dir, mut doc) = test_support::temp_document("Open.java", "class Open {}\nclass Two {}\n");
    doc.diagnostics.push(diagnostic(14, Severity::Error, "syntax"));
    doc.lsp_diagnostics.push(diagnostic(0, Severity::Warning, "server"));
    let mut problems = ProjectProblems::default();
    let mut set = |name: &str, found| problems.set("jdtls", dir.path().join(name), found);
    set("Open.java", vec![problem(0, Severity::Error, "stale")]);
    set("A.java", vec![problem(0, Severity::Warning, "unused")]);
    set("B.java", vec![problem(3, Severity::Warning, "raw"), problem(1, Severity::Error, "missing")]);
    (dir, doc, problems)
}

#[test]
fn files_with_errors_come_first_and_an_open_file_speaks_for_itself() {
    let (_dir, doc, problems) = fixture();
    let open = [doc];
    let panel = ProblemsPanelState::default();
    assert_eq!(
        listed(&panel, &open, &problems),
        ["Open.java (1/1)", "server", "syntax", "B.java (1/1)", "missing", "raw", "A.java (0/1)", "unused"]
    );
    assert_eq!(rows(&panel, &open, &problems).1, Counts { errors: 2, warnings: 3 });
}

#[test]
fn a_severity_switched_off_takes_its_problems_and_the_files_with_no_other() {
    let (_dir, doc, problems) = fixture();
    let open = [doc];
    let errors_only = ProblemsPanelState {
        errors: true,
        warnings: false,
    };
    assert_eq!(listed(&errors_only, &open, &problems), ["Open.java (1/1)", "syntax", "B.java (1/1)", "missing"]);
    let neither = ProblemsPanelState {
        errors: false,
        warnings: false,
    };
    assert!(listed(&neither, &open, &problems).is_empty());
    assert_eq!(rows(&neither, &open, &problems).1, Counts { errors: 2, warnings: 3 }, "still counted");
}

#[test]
fn a_closed_files_position_counts_utf16_units_and_survives_a_shorter_file() {
    let (_dir, doc) = test_support::temp_document("A.java", "first\n/* 😀é */ int x;\n");
    let at = |line, column| ProblemPosition::Utf16 { line, column }.byte_in(&doc);
    // `/* ` is 3 units, the emoji 2, `é` 1, ` */ ` 4.
    assert_eq!(at(1, 10), doc.buffer.to_string().find("int").unwrap());
    assert_eq!(at(40, 0), doc.buffer.len_bytes());
}
