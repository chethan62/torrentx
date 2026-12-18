//! Settings connection checks: one small worker per service, reported back to
//! the UI over an mpsc channel so a slow/unreachable server never blocks the
//! egui thread.

use crate::config::Config;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Service {
    Jackett,
    Prowlarr,
    Qbittorrent,
    TorrServer,
}

impl Service {
    /// Blocking connectivity + credential check for one service.
    pub(crate) fn check(&self, cfg: &Config) -> Result<String, String> {
        match self {
            Service::Jackett => crate::jackett::check(&cfg.jackett_url, &cfg.api_key),
            Service::Prowlarr => crate::prowlarr::check(&cfg.prowlarr_url, &cfg.prowlarr_key),
            Service::Qbittorrent => crate::qbittorrent::check(cfg),
            Service::TorrServer => crate::torrserver::echo(cfg),
        }
    }
}

/// Spawn one check worker (audited in docs/background-threads.md). A panic is
/// caught and sent as an error, so the UI's in-flight flag can never wedge on
/// a dead worker.
pub(crate) fn start(svc: Service, cfg: Config, tx: Sender<(Service, Result<String, String>)>) {
    std::thread::spawn(move || {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| svc.check(&cfg)))
            .unwrap_or_else(|_| Err("connection check worker panicked".to_string()));
        let _ = tx.send((svc, res));
        crate::wake_ui();
    });
}
