//! Minimal isolated Win32 Job Object wrapper (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)
//! guaranteeing that any spawned `pob2-worker.exe` terminates automatically if the
//! companion process crashes, exits, or calls `kill_now()`.

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    type Handle = *mut c_void;
    type Bool = i32;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> Handle;
        fn SetInformationJobObject(
            h_job: Handle,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> Bool;
        fn AssignProcessToJobObject(h_job: Handle, h_process: Handle) -> Bool;
        fn TerminateJobObject(h_job: Handle, u_exit_code: u32) -> Bool;
        fn CloseHandle(h_object: Handle) -> Bool;
    }

    /// Owns an anonymous Windows Job Object configured with
    /// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub struct WindowsJobObject {
        handle: Handle,
    }

    // SAFETY: Win32 kernel Job Object handles are process-wide and safe to move or
    // synchronize across threads; ownership is exclusive inside `WindowsJobObject`.
    unsafe impl Send for WindowsJobObject {}
    // SAFETY: All mutating operations take `&mut self` or consume `self`.
    unsafe impl Sync for WindowsJobObject {}

    impl WindowsJobObject {
        pub fn create_and_assign(child: &Child) -> Result<Self, String> {
            // SAFETY: Passing null attributes and null name creates an anonymous Job Object.
            let handle = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
            if handle.is_null() {
                return Err("CreateJobObjectW returned null".to_string());
            }

            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let info_size = std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32;

            // SAFETY: `handle` is a valid Job Object and `info` matches `JobObjectExtendedLimitInformation`.
            let set_ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                    std::ptr::addr_of!(info).cast::<c_void>(),
                    info_size,
                )
            };
            if set_ok == 0 {
                // SAFETY: `handle` is valid and unshared on error path.
                unsafe {
                    CloseHandle(handle);
                }
                return Err("SetInformationJobObject(KILL_ON_JOB_CLOSE) failed".to_string());
            }

            let proc_handle = child.as_raw_handle();
            // SAFETY: `handle` is a valid Job Object and `proc_handle` is a live process handle owned by `child`.
            let assign_ok = unsafe { AssignProcessToJobObject(handle, proc_handle) };
            if assign_ok == 0 {
                // SAFETY: `handle` is valid and unshared on error path.
                unsafe {
                    CloseHandle(handle);
                }
                return Err("AssignProcessToJobObject failed".to_string());
            }

            Ok(Self { handle })
        }

        pub fn terminate_and_close(mut self) {
            if !self.handle.is_null() {
                // SAFETY: `self.handle` is a valid Job Object owned exclusively by `self`.
                unsafe {
                    TerminateJobObject(self.handle, 0);
                    CloseHandle(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }

    impl Drop for WindowsJobObject {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: `self.handle` is a valid Job Object owned exclusively by `self`.
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::process::Child;

    pub struct WindowsJobObject;

    impl WindowsJobObject {
        pub fn create_and_assign(_child: &Child) -> Result<Self, String> {
            Ok(Self)
        }

        pub fn terminate_and_close(self) {}
    }
}

pub use imp::WindowsJobObject;
