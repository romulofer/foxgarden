//! How much memory the children of the editor use, each with all it started
//! (`tied_child` gives each a process group of its own, on Windows a job).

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

/// The working sets of the processes of each job, which is known by the child it
/// was made for as a group is.
#[cfg(windows)]
pub fn of_groups(groups: &[u32]) -> Vec<(u32, u64)> {
    let used = |group: &u32| crate::tied_child::processes_of(*group).into_iter().filter_map(working_set).sum();
    groups.iter().map(|group| (*group, used(group))).collect()
}

/// `None` for a process that has ended.
#[cfg(windows)]
fn working_set(process: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: plain Win32 calls on a handle that is closed once, and a query that
    // writes no more than the size it is given.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return None;
        }
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let known = K32GetProcessMemoryInfo(handle, &mut counters, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) != 0;
        CloseHandle(handle);
        known.then_some(counters.WorkingSetSize as u64)
    }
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
