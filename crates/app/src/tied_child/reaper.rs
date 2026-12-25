//! Kills the process groups of the tied children once FoxGarden is gone, however
//! it went. Nothing in a killed process can do that, so a small shell does: it
//! reads the groups from a pipe that only FoxGarden holds the other end of, and
//! that end closes when FoxGarden ends. Until then it sleeps in `read`.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Mutex, OnceLock};

/// Keeps the list told line by line (`+ 123`, `- 123`), and kills what is on it
/// at the end. The signals that end FoxGarden are not for it.
const SCRIPT: &str = r#"
trap '' HUP INT TERM
groups=' '
while read -r change group; do
    case $change in
        +) groups="$groups$group " ;;
        -) case $groups in *" $group "*) groups="${groups%% $group *} ${groups#* $group }" ;; esac ;;
    esac
done
for group in $groups; do
    kill -s KILL -- "-$group" 2>/dev/null
done
"#;

/// The shell's input; `None` where it could not be started. Started with the
/// first tied child, and never closed: that is what tells it of the end.
static LIST: OnceLock<Option<Mutex<ChildStdin>>> = OnceLock::new();

pub(super) fn list(group: u32) {
    tell('+', group);
}

pub(super) fn forget(group: u32) {
    tell('-', group);
}

fn tell(change: char, group: u32) {
    if let Some(list) = LIST.get_or_init(start) {
        let mut list = list.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // One write, for the shell to see whole lines only.
        let _ = list.write_all(format!("{change} {group}\n").as_bytes());
    }
}

fn start() -> Option<Mutex<ChildStdin>> {
    let shell = Command::new("sh")
        .args(["-c", SCRIPT, "foxgarden-reaper"])
        .current_dir("/")
        // A group of its own, or what ends FoxGarden's would end it as well.
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    shell.stdin.map(Mutex::new)
}
