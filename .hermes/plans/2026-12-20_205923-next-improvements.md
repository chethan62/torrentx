# Next improvements (post-18.15.0)

Baseline: `main` at `9e388d9` (#247). Releases done; TV/Flatpak/skip-intro remain
optional. Priority = small user-visible fixes first, then the two real gaps.

## 1. Debounce watch-name saves
- **Why:** `src/ui/watches.rs` calls `save_cfg` on every keystroke in a watch
  name (fsync + rename per character; same class of problem the filter bar
  already fixed with a 400 ms debounce). On Android/phone storage this stutters.
- **Do:** reuse the existing pending-save timer pattern (`filter_change_at` +
  `FILTER_SAVE_DEBOUNCE` flush on blur/close/SIGTERM); track a separate
  pending-watch-name flag or share the same debounce hook with the right target.
- **Verify:** type a long name, confirm one/few writes (mtime/inode check or log)
  and that blur/close flushes; unit test the debounce helper if extracted.
- **Size:** small (~1 PR).

## 2. Validate all service URLs on Save
- **Why:** Settings Save validates only the Jackett URL. A malformed Prowlarr,
  TorrServer or qBittorrent URL is accepted and silently fails later in Tests.
- **Do:** reuse/adapt `validate_jackett_url` for the other three URL fields
  (trim, require http/https, host; allow empty only where "auto-detect/off"
  is valid); show the same inline toast on failure.
- **Verify:** unit tests for valid/empty/invalid URLs per field; X11 Settings
  probe saves invalid URL and shows error toast.
- **Size:** small (~1 PR).

## 3. RSS feeds through Prowlarr
- **Why:** Prowlarr replaces Jackett for search/indexers, but RSS tab hard-codes
  Jackett Torznab URLs (`rss::build_rss_url`), so Prowlarr-only users have no
  RSS. This is the biggest real integration gap left.
- **Do:** when `prowlarr_active()`, build the Torznab URL from Prowlarr's
  base/key (`{prowlarr}/api/v1/search?...` or Prowlarr torznab proxy per its
  API); confirm the exact Prowlarr feed endpoint live with the installed
  service, then share one URL builder with the RSS fetcher; keep Jackett path
  when Prowlarr is inactive.
- **Verify:** live Prowlarr probe (if not installed, use the existing mock
  shape), unit tests for URL selection + auth header scrubbing; RSS smoke test.
- **Size:** medium (~1–2 PRs).

## 4. Player skip-intro/recap/credits (deferred polish)
- **Why:** mpv IPC watcher + resume already exist; chapter-based skip is the
  next player feature, but only worth doing if the user actually wants it.
- **Do:** mpv script or IPC chapter-list query + seek on chapter markers;
  optional TheIntroDB lookup behind a setting; never block playback.
- **Verify:** toggle on a chaptered test file; no skip when chapters absent.
- **Size:** medium; **defer until requested**.

## Explicitly skipped / deferred
- Android TV D-pad layout (user decision).
- Flatpak packaging (only if users ask).
- Prowlarr Torznab RSS is item 3; DoH/proxy/TMDB/in-process engine remain skip.

## Gates for every PR
`cargo fmt --all --check`, `cargo test --all-targets`, `cargo clippy --all-targets --all-features -- -D warnings`, `./scripts/ui-standards.sh`, `./scripts/check-thread-audit.sh`, doc anchors, changelog diff, smoke-search; CI + macOS pass.
