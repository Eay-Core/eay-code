//! Ends everything that runs in a terminal together with it, also when eay-code is killed.
//! Closing the pseudo terminal ends them too, but an idle shell was once seen to stay behind.

use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

/// Windows ends the processes in the job when the last handle to it closes. This is the only one.
pub struct Job(#[allow(dead_code)] OwnedHandle);

impl Job {
    /// `process` must be the handle of a process that nobody closes during the call.
    pub fn with(process: HANDLE) -> io::Result<Self> {
        let check = |ok: i32| {
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        };
        // SAFETY: both pointers may be null. The new handle belongs to nobody else.
        let job = unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(job)
        };
        // SAFETY: the struct holds only numbers, for which zero means "no limit".
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` is the struct that this class asks for, with its own size.
        check(unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        })?;
        // SAFETY: `job` is open, and the caller keeps `process` open.
        check(unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) })?;
        Ok(Self(job))
    }
}
