//! Keeps background work out of the way of other programs.

/// Lowers the priority of the calling thread. Failure is harmless.
pub fn lower_current_thread() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    // SAFETY: plain system call. On Linux, 0 means the calling thread.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 5);
    }
    #[cfg(target_vendor = "apple")]
    // SAFETY: only changes the scheduling class of the calling thread.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
    #[cfg(windows)]
    // SAFETY: the pseudo handle of the current thread is always valid.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
