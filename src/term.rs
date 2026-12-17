//! SIGTERM / SIGINT / SIGHUP → wake the UI so it flushes pending state and
//! closes cleanly.
//!
//! `Drop for App` already flushes; the point of this module is that a plain
//! `SIGTERM` (systemd stop, `kill`) must reach that path instead of killing the
//! process outright. The handler is async-signal-safe: it sets an atomic flag
//! and writes one byte to a socketpair. A watcher thread reads it and wakes the
//! (possibly parked) egui loop via `wake_ui`; the UI loop sees `requested()` and
//! closes the viewport. `sigaction` comes from libc (already in the tree via
//! reqwest) so the struct layout stays per-platform correct. Unix GUI only.

#[cfg(unix)]
mod unix {
    use std::io::Read;
    use std::os::unix::io::IntoRawFd;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    static REQUESTED: AtomicBool = AtomicBool::new(false);
    static WAKE_FD: AtomicI32 = AtomicI32::new(-1);

    extern "C" fn on_term(_sig: i32) {
        REQUESTED.store(true, Ordering::SeqCst);
        let fd = WAKE_FD.load(Ordering::SeqCst);
        if fd >= 0 {
            let byte = b"t";
            // ponytail: one byte may be dropped if the socket buffer is full;
            // a single pending SIGTERM is all the UI needs, so the flag wins.
            unsafe {
                let _ = libc::write(fd, byte.as_ptr().cast(), 1);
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
            // would make a later signal write to a reused fd.
            WAKE_FD.store(tx.into_raw_fd(), Ordering::SeqCst);
            unsafe {
                let mut sa: libc::sigaction = std::mem::zeroed();
                sa.sa_sigaction = on_term as *const () as libc::sighandler_t;
                sa.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut sa.sa_mask);
                for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                    libc::sigaction(sig, &sa, std::ptr::null_mut());
                }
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

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The async-signal-safe part: the handler only flips the flag + pokes
        /// the socketpair (no fd installed under test, so just the flag).
        #[test]
        fn handler_sets_the_flag() {
            REQUESTED.store(false, Ordering::SeqCst);
            on_term(libc::SIGTERM);
            assert!(requested());
            REQUESTED.store(false, Ordering::SeqCst);
        }
    }
}

/// Install the handler and its watcher thread (once per process; called from
/// `App::new`, i.e. GUI runs only — the CLI is short-lived and needs nothing).
pub(crate) fn install_and_watch() {
    #[cfg(unix)]
    unix::install();
}

/// Did a termination signal arrive? The UI loop closes the window (and thereby
/// flushes) when this turns true.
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
