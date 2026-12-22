# Background threads

Every `thread::spawn` in `src/`, and what happens if the worker dies without
reporting. The failure this guards against is always the same shape: a flag is
set *before* the spawn and cleared only on the worker's normal return, so a
panic leaves it set — and whatever the flag gates is dead for the life of the
process, with no way back.

## The rule

A flag set before spawning must be cleared on **every** exit path, a panic
included. Either catch it (`catch_unwind`) or release it from a `Drop` guard.

Adding a `thread::spawn` means adding a row to the [audit table](#audit) **and**
bumping `expected` in `scripts/check-thread-audit.sh` — CI fails until both are
done.

## Audit

| thread | stuck state if the worker dies | verdict |
|---|---|---|
| RSS fetch (`rss.rs`) | `Loading` forever, blocks retry | fixed in #172 |
| indexer catalogue (`ui/mod.rs`, `app.rs`) | `indexers_loading` forever, blocks retry and "Refresh list" | fixed in #173 |
| managed Jackett start/install (`jackett.rs`) | `MANAGED_BUSY` forever, Settings button disabled | fixed in #176 |
| search fan-out, GUI + CLI (`jackett.rs`, `lib.rs`) | joins every handle; all-panic → `set_err("No indexer answered")` | ok |
| update check (`ui/mod.rs`) | `update_checked` already true, no state to unstick | benign |
| qBittorrent send (`app.rs`, used by Search detail/results menu/Favorites) | toast has a 2.5 s TTL, no flag | benign |
| qBittorrent Downloads list (`ui/downloads.rs`) | `loading` cleared by `fetch_expired` watchdog; worker catches panics and sends `Err` | ok |
| qBittorrent Downloads pause/resume/remove (`ui/downloads.rs`) | `acting` hash cleared when the worker reports; worker catches panics and sends `Err` | ok |
| tray setup (`lib.rs`) | `recv_timeout(2 s)`, so a dead thread cannot stall startup | ok |
| tray menu loop (`lib.rs`) | no flag; a dead loop only stops menu events | benign |
| "show me" socket server (`lib.rs`) | no flag; a dead loop only stops later launches raising the window | benign |
| player `list_files` (`player.rs`) | `FlightGuard` decrements on Drop, so a panic still releases it | ok |
| player stream-cache cleanup (`player.rs`) | fire-and-forget, no flag | benign |
| SIGTERM watcher (`term.rs`) | one process-lifetime thread blocked on a socketpair; handler writes a byte, thread only calls `wake_ui`; UI loop flushes + closes | ok |
| Settings connection check (`conncheck.rs`) | worker catches panics and sends `Err`, so `ConnUi::in_flight` always clears; a lost channel only matters if the app is gone | ok |
| saved-search watch poll (`watch.rs`, driven from `app.rs`) | `in_flight[i]` would stay true forever, blocking that watch's retries; `auto_refresh_watches` clears it after `FETCH_WATCHDOG` and bumps the backoff counter | ok |
| player TorrServer start + monitor (`player.rs`) | one worker: add → file list → spawn player → poll stats/position → drop. `STREAM_GEN` is read after `stop_play()` and compared before the child is stored; the monitor clears `TORR_STATS` on every exit (gen bump or player exit) | ok |

## Re-auditing

```bash
grep -rn "thread::spawn" src/ --include=*.rs
```

No `head`. The first pass of this audit piped through `| head -10` and never
reached `jackett.rs:1888`, which is how the managed-Jackett flag survived two
rounds of fixes. Filter test modules by path, not by grepping the line for
"test".

`scripts/check-thread-audit.sh` runs in CI and fails when the number of
production spawn sites changes, so a new worker cannot land unaudited.

## Patterns that are already safe

Three shapes in this codebase need no watchdog — recognise them before
"fixing" them:

- **Drop guard** — `FlightGuard` in `player.rs` decrements a counter in `Drop`,
  which runs during unwind.
- **Bounded receive** — `setup_tray` waits with `recv_timeout(2 s)`, so a
  worker that never sends costs 2 s, not a hang.
- **Join every handle** — the search fan-out joins each worker and settles the
  state from the joined results, so a panic becomes "no indexer answered".
