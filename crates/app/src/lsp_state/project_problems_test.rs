use super::*;

fn problem(line: u32, message: &str) -> FileProblem {
    FileProblem {
        line,
        column: 0,
        severity: Severity::Error,
        message: message.to_string(),
    }
}

fn listed(problems: &ProjectProblems) -> Vec<(String, Vec<String>)> {
    problems
        .files()
        .map(|(path, problems)| (path.display().to_string(), problems.map(|p| p.message.clone()).collect()))
        .collect()
}

#[test]
fn a_files_problems_are_replaced_per_server_and_listed_in_order() {
    let mut problems = ProjectProblems::default();
    problems.set("a", "/p/B.java".into(), vec![problem(7, "late"), problem(2, "early")]);
    problems.set("a", "/p/A.java".into(), vec![problem(0, "first file")]);
    problems.set("b", "/p/B.java".into(), vec![problem(1, "other server")]);
    let expected = |b: &[&str]| {
        vec![
            ("/p/A.java".to_string(), vec!["first file".to_string()]),
            ("/p/B.java".to_string(), b.iter().map(|m| m.to_string()).collect()),
        ]
    };
    assert_eq!(listed(&problems), expected(&["early", "late", "other server"]));

    problems.set("a", "/p/B.java".into(), Vec::new());
    assert_eq!(listed(&problems), expected(&["other server"]));
}

#[test]
fn only_a_real_change_moves_the_revision() {
    let mut problems = ProjectProblems::default();
    problems.set("a", "/p/A.java".into(), Vec::new());
    problems.forget_server("a");
    assert_eq!(problems.revision(), 0, "nothing was known, nothing is");
    problems.set("a", "/p/A.java".into(), vec![problem(0, "x")]);
    let revision = problems.revision();
    problems.set("a", "/p/A.java".into(), vec![problem(0, "x")]);
    assert_eq!(problems.revision(), revision);
    problems.set("a", "/p/A.java".into(), Vec::new());
    assert_ne!(problems.revision(), revision);
    assert!(listed(&problems).is_empty());
}

#[test]
fn a_servers_end_and_a_deleted_folder_take_their_problems_with_them() {
    let mut problems = ProjectProblems::default();
    for (server, path) in [("a", "/p/src/A.java"), ("b", "/p/src/A.java"), ("a", "/p/srcs/B.java")] {
        problems.set(server, path.into(), vec![problem(0, server)]);
    }
    problems.forget_path("a", Path::new("/p/src"));
    assert_eq!(
        listed(&problems),
        [("/p/src/A.java".to_string(), vec!["b".to_string()]), ("/p/srcs/B.java".to_string(), vec!["a".to_string()])]
    );
    problems.forget_server("a");
    assert_eq!(listed(&problems), [("/p/src/A.java".to_string(), vec!["b".to_string()])]);
}
