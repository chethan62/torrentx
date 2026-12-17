//! SIGTERM → wake the UI so it can flush pending state and close cleanly.
//!
//! `Drop for App` already flushes; the point of this module is that a plain
//! `SIGTERM` (systemd stop, `kill`) must reach that path instead of killing the
//! process outright. The handler is async-signal-safe: it sets an atomic flag
//! and writes one byte to a socketpair. A watcher thread reads it and wakes the
//! (possibly parked) egui loop via `wake_ui`; the UI loop sees `requested()` and
//! closes the viewport. No new dependencies — three libc calls are declared
//! here. Unix GUI only; Windows/macOS "Stop" equivalents are left alone.

#[cfg(unix)]
mod unix {
    use std::io::Read;
    use std::os::unix::io::IntoRawFd;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    static REQUESTED: AtomicBool = AtomicBool::new(false);
    static WAKE_FD: AtomicI32 = AtomicI32::new(-1);

    unsafe extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
        fn write(fd: i32, buf: *const std::ffi::c_void, count: usize) -> isize;
    }

    const SIGTERM: i32 = 15;

    extern "C" fn on_term(_sig: i32) {
        REQUESTED.store(true, Ordering::SeqCst);
        let fd = WAKE_FD.load(Ordering::SeqCst);
        if fd >= 0 {
            let byte = b"t";
            // ponytail: one byte may be dropped if the socket buffer is full;
            // a single pending SIGTERM is all the UI needs, so the flag wins.
            unsafe {
                let _ = write(fd, byte.as_ptr().cast(), 1);
            }
        }
    }

    pub(super) fn install() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let Ok((rx, tx)) = std::os::unix::net::UnixStream::pair() else {
                return;
            };
            // Leak the write fd: it is the handler's only handle, and closing it
            // would make a second SIGTERM write to a reused fd.
            WAKE_FD.store(tx.into_raw_fd(), Ordering::SeqCst);
            unsafe {
                signal(SIGTERM, on_term as *const () as usize);
            }
            std::thread::spawn(move || {
                let mut rx = rx;
                let mut buf = [0u8; 1];
                while rx.read(&mut buf).is_ok() {
                    crate::wake_ui();
                }
            });
        });
    }

    pub(super) fn requested() -> bool {
        REQUESTED.load(Ordering::SeqCst)
    }
}

/// Install the handler and its watcher thread (once per process; called from
/// `App::new`, i.e. GUI runs only — the CLI is short-lived and needs nothing).
pub(crate) fn install_and_watch() {
    #[cfg(unix)]
    unix::install();
}

/// Did a SIGTERM arrive? The UI loop closes the window (and thereby flushes)
/// when this turns true.
pub(crate) fn requested() -> bool {
    #[cfg(unix)]
    {
        unix::requested()
    }
    #[cfg(not(unix))]
    {
        false
    }
}
