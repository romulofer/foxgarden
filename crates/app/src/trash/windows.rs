//! The Recycle Bin.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
};

pub(super) fn move_to_trash(path: &Path) -> io::Result<()> {
    // The list of files ends with an empty one.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: the structure is valid when zeroed.
    let mut operation: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    operation.wFunc = FO_DELETE;
    operation.pFrom = from.as_ptr();
    // It asks before it deletes for good what the bin does not take.
    operation.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
    // SAFETY: `from` lives until the call returns, and all else is empty.
    let result = unsafe { SHFileOperationW(&mut operation) };
    match result {
        0 if operation.fAnyOperationsAborted == 0 => Ok(()),
        0 => Err(io::Error::other("cancelled")),
        code => Err(io::Error::other(format!("the Recycle Bin did not take it (error {code:#x})"))),
    }
}
