//! How much memory the children of the editor use, each with all it started
//! (`tied_child` gives each a process group of its own).

/// Whether `of_groups` can tell on this system. It could on Windows, from the
/// Job Object that holds a child, but does not yet.
pub const IS_KNOWN: bool = cfg!(unix);

/// The resident memory, in bytes, of the processes of each group in `groups`.
#[cfg(target_os = "linux")]
pub fn of_groups(groups: &[u32]) -> Vec<(u32, u64)> {
    // SAFETY: a plain query of a constant of the system.
    let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|entry| {
        entry.file_name().to_str()?.parse::<u32>().ok()?;
        let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
        let (group, pages) = group_and_pages(&stat)?;
        Some((group, pages * page))
    });
    summed(groups, processes)
}

/// The same from `ps`, where there is no `/proc`.
#[cfg(all(unix, not(target_os = "linux")))]
pub fn of_groups(groups: &[u32]) -> Vec<(u32, u64)> {
    let output = std::process::Command::new("ps").args(["-axo", "pgid=,rss="]).output();
    let text = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    let processes = text.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let (group, kilobytes): (u32, u64) = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
        Some((group, kilobytes * 1024))
    });
    summed(groups, processes)
}

#[cfg(not(unix))]
pub fn of_groups(_groups: &[u32]) -> Vec<(u32, u64)> {
    Vec::new()
}

#[cfg(unix)]
fn summed(groups: &[u32], processes: impl Iterator<Item = (u32, u64)>) -> Vec<(u32, u64)> {
    let mut sums: Vec<(u32, u64)> = groups.iter().map(|group| (*group, 0)).collect();
    for (group, bytes) in processes {
        if let Some((_, sum)) = sums.iter_mut().find(|(known, _)| *known == group) {
            *sum += bytes;
        }
    }
    sums
}

/// The process group and the resident pages of a `/proc/<id>/stat` line. The
/// second field, the program's name in parentheses, may hold anything.
#[cfg(target_os = "linux")]
fn group_and_pages(stat: &str) -> Option<(u32, u64)> {
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    // The fields that follow it are counted from the third: 5 and 24.
    let group = fields.nth(2)?.parse().ok()?;
    let pages = fields.nth(18)?.parse().ok()?;
    Some((group, pages))
}

#[cfg(test)]
#[path = "process_memory_test.rs"]
mod process_memory_test;
