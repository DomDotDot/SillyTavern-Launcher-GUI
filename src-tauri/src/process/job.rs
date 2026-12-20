//! Windows Job Object wrapper ensuring child processes do not outlive the launcher.

#[derive(Debug)]
pub struct JobObject {
    #[cfg(windows)]
    handle: isize,
}

impl JobObject {
    /// Creates a Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            use std::mem::{size_of, zeroed};
            use std::ptr::null_mut;
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::JobObjects::{
                CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            };

            unsafe {
                let handle = CreateJobObjectW(null_mut(), null_mut());
                if handle.is_null() {
                    return Self { handle: 0 };
                }

                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

                let ok = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );

                if ok == 0 {
                    CloseHandle(handle);
                    return Self { handle: 0 };
                }

                Self {
                    handle: handle as isize,
                }
            }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    /// Assigns an existing process ID to this Job Object so it is terminated when the job closes.
    pub fn assign_pid(&self, pid: u32) -> bool {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
            use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
            };

            if self.handle == 0 {
                return false;
            }

            unsafe {
                let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if proc_handle.is_null() {
                    return false;
                }
                let ok = AssignProcessToJobObject(self.handle as HANDLE, proc_handle);
                CloseHandle(proc_handle);
                ok != 0
            }
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
            false
        }
    }
}

impl Default for JobObject {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
            if self.handle != 0 {
                unsafe {
                    CloseHandle(self.handle as HANDLE);
                }
                self.handle = 0;
            }
        }
    }
}
