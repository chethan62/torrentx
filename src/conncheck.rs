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
    /// Hash of the config fields this service's check reads. Settings hides a
    /// row's previous result once its URL/key/user/password changes, so an
    /// edited URL never shows the old server's pass/fail line.
    pub(crate) fn signature(&self, cfg: &Config) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        match self {
            Service::Jackett => {
                cfg.jackett_url.hash(&mut h);
                cfg.api_key.hash(&mut h);
            }
            Service::Prowlarr => {
                cfg.prowlarr_url.hash(&mut h);
                cfg.prowlarr_key.hash(&mut h);
            }
            Service::Qbittorrent => {
                cfg.qbittorrent_url.hash(&mut h);
                cfg.qbittorrent_user.hash(&mut h);
                cfg.qbittorrent_pass.hash(&mut h);
            }
            Service::TorrServer => {
                cfg.torrserver_url.hash(&mut h);
                cfg.torrserver_user.hash(&mut h);
                cfg.torrserver_pass.hash(&mut h);
            }
        }
        h.finish()
    }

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
