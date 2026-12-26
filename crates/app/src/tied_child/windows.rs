//! The Job Object that holds a child and all it starts.

use std::os::windows::io::AsRawHandle;
use std::process::Child;
use std::sync::{Mutex, MutexGuard};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Threading::SetProcessAffinityMask;

/// An unnamed Job Object that kills its processes when its last handle
/// closes: when this is dropped, or when FoxGarden exits.
#[derive(Debug)]
pub struct Job(HANDLE);

// SAFETY: a job handle is a kernel object handle, usable from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

/// The child each open job was made for, and the job's handle. One is taken off
/// before its handle is closed, so those listed may be used while this is locked.
static JOBS: Mutex<Vec<(u32, usize)>> = Mutex::new(Vec::new());

fn jobs() -> MutexGuard<'static, Vec<(u32, usize)>> {
    JOBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Job {
    /// A job holding `child`, whose own children then join it as they
    /// start. A child that starts one before this assigns it leaves that
    /// one out; FoxGarden's children do not start any that early. `None`
    /// when the system refuses the job (the child then runs untied).
    pub fn holding(child: &Child) -> Option<Self> {
        // SAFETY: plain Win32 calls on a handle owned by `job` and the
        // child's process handle, which `child` keeps open.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let job = Job(handle);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set == 0 || AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) == 0 {
                return None;
            }
            jobs().push((child.id(), job.0 as usize));
            Some(job)
        }
    }

    pub fn terminate(&self) {
        // SAFETY: `self.0` is a live job handle.
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        jobs().retain(|(_, handle)| *handle != self.0 as usize);
        // SAFETY: `self.0` is a live job handle, closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Holds `child`, and what it starts from now on, to `cores`.
pub fn keep_on(child: &Child, cores: &[usize]) {
    let mask = cores.iter().fold(0, |mask, core| mask | 1 << core);
    // SAFETY: a plain Win32 call on a handle that `child` keeps open.
    unsafe {
        SetProcessAffinityMask(child.as_raw_handle() as HANDLE, mask);
    }
}

/// The most processes of one job that are told.
const MOST_PROCESSES: usize = 1024;

/// `JOBOBJECT_BASIC_PROCESS_ID_LIST`, with room for more than the one it declares.
#[repr(C)]
struct ProcessIds {
    assigned: u32,
    listed: u32,
    ids: [usize; MOST_PROCESSES],
}

/// The ids of the processes that run in the job of the tied child `child`.
pub fn processes_of(child: u32) -> Vec<u32> {
    let jobs = jobs();
    let Some((_, job)) = jobs.iter().find(|(held, _)| *held == child) else { return Vec::new() };
    let mut found = ProcessIds { assigned: 0, listed: 0, ids: [0; MOST_PROCESSES] };
    // SAFETY: the handle is open while `jobs` is locked, and the system writes no
    // more than the size it is given.
    unsafe {
        let size = size_of::<ProcessIds>() as u32;
        QueryInformationJobObject(*job as HANDLE, JobObjectBasicProcessIdList, (&raw mut found).cast(), size, std::ptr::null_mut());
    }
    let listed = (found.listed as usize).min(MOST_PROCESSES);
    found.ids[..listed].iter().map(|id| *id as u32).collect()
}
