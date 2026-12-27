//! Requests to end, for example from `kill` or a shell. mou has to clean up before it goes.

/// Calls `f` on a thread of its own when the process is asked to end. Must be called before any other
/// thread starts, because threads inherit which signals are blocked.
pub fn on_terminate(f: impl Fn() + Send + 'static) {
    // SAFETY: a zeroed set is valid storage, and all pointers are valid during the calls.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&raw mut set);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&raw mut set, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &raw const set, std::ptr::null_mut());
        set
    };
    let _ = std::thread::Builder::new().name("mou.signals".into()).spawn(move || {
        loop {
            let mut signal = 0;
            // SAFETY: both pointers are valid.
            if unsafe { libc::sigwait(&raw const set, &raw mut signal) } != 0 {
                return;
            }
            crate::guard::guard((), &f);
        }
    });
}
