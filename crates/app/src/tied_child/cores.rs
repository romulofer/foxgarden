//! Which processor cores a child that may not use all of them gets. Each such
//! child is given other ones than the last, as far as they go: two servers held to
//! two cores each would otherwise share the same two.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The cores for a child that may use `count`, none for one that may use all.
pub(super) fn for_child(count: u32) -> Vec<usize> {
    static GIVEN: AtomicUsize = AtomicUsize::new(0);
    if count == 0 {
        return Vec::new();
    }
    let count = count as usize;
    picked(&allowed(), count, GIVEN.fetch_add(count, Ordering::Relaxed))
}

/// `count` of `allowed` after the `given` ones before, from the last core down:
/// the first ones have the most to do for the system itself.
fn picked(allowed: &[usize], count: usize, given: usize) -> Vec<usize> {
    if count >= allowed.len() {
        return Vec::new();
    }
    allowed.iter().rev().cycle().skip(given % allowed.len()).take(count).copied().collect()
}

/// The cores FoxGarden itself may use.
#[cfg(target_os = "linux")]
fn allowed() -> Vec<usize> {
    // SAFETY: a set of bits, for which all zeros is a value, and a query that
    // writes no more than its size.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, size_of::<libc::cpu_set_t>(), &mut set) != 0 {
            return Vec::new();
        }
        (0..libc::CPU_SETSIZE as usize).filter(|core| libc::CPU_ISSET(*core, &set)).collect()
    }
}

#[cfg(target_os = "linux")]
pub(super) fn set_of(cores: &[usize]) -> libc::cpu_set_t {
    // SAFETY: as above; `cores` come from `allowed`, so each is in the set's range.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        cores.iter().for_each(|core| libc::CPU_SET(*core, &mut set));
        set
    }
}

#[cfg(windows)]
fn allowed() -> Vec<usize> {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};
    let (mut own, mut system) = (0, 0);
    // SAFETY: a plain query into two integers.
    let known = unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut own, &mut system) } != 0;
    (0..usize::BITS as usize).filter(|core| known && own & (1 << core) != 0).collect()
}

#[cfg(test)]
#[path = "cores_test.rs"]
mod cores_test;
