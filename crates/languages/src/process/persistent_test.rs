#![cfg(unix)]

use super::super::process_test::script;
use super::*;

/// Answers each request with its process and how many it has had.
const COUNTING: &str = r#"n=0
while read -r line; do
  n=$((n+1))
  case "$line" in *'"method":"die"'*) exit 1 ;; *'"method":"sleep"'*) exec sleep 30 ;; esac
  echo "{\"result\":[$$,$n]}"
done"#;

fn persistent(body: &str) -> (tempfile::TempDir, PersistentProcess) {
    let (dir, command) = script(body);
    (dir, PersistentProcess::new(command))
}

fn asked(process: &PersistentProcess, method: &str) -> Result<(u32, u32), String> {
    process.call(method, &serde_json::json!({ "text": "a\nb" }))
}

#[test]
fn one_process_answers_every_question() {
    let (_dir, process) = persistent(COUNTING);
    let (first, count) = asked(&process, "ping").unwrap();
    assert_eq!(count, 1);
    assert_eq!(asked(&process, "ping"), Ok((first, 2)));
    assert_eq!(asked(&process, "ping"), Ok((first, 3)));
}

#[test]
fn one_that_ended_is_started_again_and_one_that_ends_at_the_question_is_not() {
    let (_dir, process) = persistent(COUNTING);
    let (first, _) = asked(&process, "ping").unwrap();
    // It dies of this one, and so does the one started in its place.
    assert!(asked(&process, "die").unwrap_err().contains("without an answer to die"));
    let (second, count) = asked(&process, "ping").unwrap();
    assert!(second != first && count == 1, "{first} {second} {count}");
}

#[test]
fn an_answer_is_not_waited_for_longer_than_it_is_worth() {
    let (_dir, mut process) = persistent(COUNTING);
    process.reply_time = Duration::from_millis(300);
    let start = Instant::now();
    assert!(asked(&process, "sleep").unwrap_err().contains("in time"));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(asked(&process, "ping").unwrap().1, 1, "the late answer is not taken for the next one's");
}

#[test]
fn it_ends_once_idle_and_with_its_extension() {
    let (_dir, mut process) = persistent(COUNTING);
    process.idle_time = Duration::from_millis(200);
    let (first, _) = asked(&process, "ping").unwrap();
    let is_gone = |process: u32| {
        (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !std::process::Command::new("kill").args(["-0", &process.to_string()]).stderr(Stdio::null()).status().unwrap().success()
        })
    };
    assert!(is_gone(first));
    assert!(lock(&process.running).is_none());
    process.idle_time = IDLE_TIME;
    let (second, count) = asked(&process, "ping").unwrap();
    assert_eq!(count, 1);
    drop(process);
    assert!(is_gone(second));
}

#[test]
fn a_reply_that_is_no_answer_is_an_error_and_a_program_that_cannot_start_too() {
    let (_dir, process) = persistent("while read -r line; do echo nonsense; done");
    assert!(asked(&process, "ping").unwrap_err().contains("unreadable reply"));
    let command = ProcessCommand { program: "/nonexistent/ext".into(), args: Vec::new(), dir: "/".into() };
    assert!(asked(&PersistentProcess::new(command), "ping").unwrap_err().contains("could not start"));
}
