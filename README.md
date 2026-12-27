# TorrentX

**Torrent search for the desktop, in Rust.** One window over your Jackett/Prowlarr indexers *or* the two
sources built in (`apibay`, `knaben`), with results streaming in per tracker as each one answers.
Native egui — no Electron, no browser, and a ~17 MB AppImage.

[![Release](https://img.shields.io/github/v/release/chethan62/torrentx?label=latest)](https://github.com/chethan62/torrentx/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/chethan62/torrentx/ci.yml?branch=main&label=CI)](https://github.com/chethan62/torrentx/actions/workflows/ci.yml)
[![License](https://img.shields.io/github/license/chethan62/torrentx)](LICENSE)
[![Guide](https://img.shields.io/badge/docs-user%20guide-blue)](GUIDE.md)

**Contents** · [Screenshots](#screenshots) · [Why TorrentX](#why-torrentx) · [Features](#features) ·
[Requirements](#requirements) · [Download](#download) · [Setup](#setup) · [Usage](#usage) ·
[Build from source](#build-from-source) · [Platforms](#platforms) · [Tech](#tech) ·
[Contributing](#contributing) · [License](#license) · [Disclaimer](#disclaimer)

## Screenshots

A search with the detail panel open: per-tracker rows, health bands, and the magnet/file list for the
selected release. The layout reflows under 720 pt — the table keeps Name, Seeds and Size, the detail
panel becomes an overlay — so the same build runs on a phone.

| Desktop — 1300 pt | Phone width — 412 pt |
|---|---|
| <img width="640" alt="TorrentX — results for a search with the detail panel open" src="docs/screenshots/results-detail.png"> | <img width="190" alt="TorrentX at phone width — results, filters and pagination stacked" src="docs/screenshots/phone-width.png"> |

Results stream in per tracker, not all at once at the end:

<img width="880" alt="TorrentX — results appearing per tracker as each one answers" src="docs/screenshots/streaming.gif">

The same release listed by several indexers is one row: `alpha +2` means two more trackers carry it,
and hovering names them.

<img width="880" alt="TorrentX — one row per infohash, the Tracker column showing alpha +2" src="docs/screenshots/hash-groups.png">

<sub>Stub Jackett: overlaps are rare.</sub>

<details>
<summary>Light theme (Catppuccin Latte)</summary>

<img width="880" alt="TorrentX — light theme (Catppuccin Latte)" src="docs/screenshots/light.png">

</details>

## Why TorrentX

- **vs the Jackett web UI** — a real table (sort, resize, filters, favourites, batch copy) instead of
  a page you reload per query, and each tracker's rows appear as it answers rather than at the end.
- **vs Prowlarr** — Prowlarr feeds *other* apps; this is the search client itself.
- **vs qBittorrent's search plugin** — its own window, keyboard-driven, and it can hand a result
  straight to a player.

## Features

**Search**

- All Jackett indexers at once (100+ trackers), or one picked from the Indexer menu
- Three built-in sources, `apibay`, `knaben` and `cardigann` (the public Jackett Cardigann definitions) — Jackett is a source, not a requirement
- **Cardigann customisation** in Settings → Cardigann: per-definition `settings:` overrides, enable/disable, extra base links, and your own definition YAML ([details](#cardigann-definitions-settings-enabledisable-custom-yaml))
- Your own indexers as files: one JSON definition per site in `~/.config/torrentx/indexers/`
- Results stream in per tracker; the status bar names any tracker that failed
- **Same torrent on several trackers is one row** — grouped by infohash, best-seeded copy shown, `Tracker +2` names the rest
- Deduplication across trackers (search and RSS), search history with per-item delete
- **Saved searches (Watches)** — save a query + category + filter snapshot; background polling through the active backend (Prowlarr, Jackett, built-ins) alerts only on new releases (toast + desktop notification), with a Watches tab to enable, check, open and delete

**Results and filtering**

- Multi-column table — Name, Tracker, Size, Seeds, Leechers, Ratio, Health, Date (toggle in Settings → Columns)
- Filters: text, min seeds, max size, year, quality chips, category chips
- Sort by any column, drag separators to resize, three row densities (Compact / Normal / Roomy)
- Pagination 25/50/100/All, CSV export, batch select + copy N magnets

**Playback and picking**

- Detail panel: seeder/leecher ratio bar, health, magnet copy/open, `.torrent` download, file list
- **Send to qBittorrent** — one click hands the magnet to your client's Web API (URL/user/pass in Settings)
- Direct play — stream to **mpv** or **vlc** through `webtorrent-cli`, with an episode picker for packs
- Favourites with timestamps; RSS feeds (Jackett Torznab or Prowlarr when active) with 10-minute auto-refresh

**App and desktop**

- 19 themes plus a custom accent colour
- Keyboard-driven (see [Usage](#usage)); interface scaling for HiDPI
- System tray, a notification when a search finishes or a watch finds new releases (hidden/unfocused), release-update check (opt-out)
- **Test buttons in Settings** for qBittorrent, Jackett, Prowlarr and TorrServer — inline connectivity/credential check without blocking the window
- `--config <path>` for a portable profile; `--minimized` to start in the tray

## Requirements

| Need | Why | Optional? |
| --- | --- | --- |
| Linux x86-64, X11 or Wayland desktop | the published build | no |
| `curl` | the install command pipes a script into `sh` | no |
| Write access to `~/Applications` | default install dir; `INSTALL_DIR` overrides | no |
| [Jackett](https://github.com/Jackett/Jackett) running locally | the classic multi-indexer search. API key: Jackett's dashboard, top-right — paste it in Settings | **yes** — `apibay` and `knaben` need nothing |
| [Prowlarr](https://github.com/Prowlarr/Prowlarr) (alternative) | indexer list, searches and RSS feeds instead of Jackett when its URL is set | **no** — Jackett or Prowlarr, not both |
| [`webtorrent-cli`](https://github.com/webtorrent/webtorrent-cli) on `PATH` | fetches torrent metadata for the file list and streaming | yes — Direct play only; not needed when a TorrServer URL is set |
| [TorrServer](https://github.com/YouROK/TorrServer) (optional) | alternative to `webtorrent-cli`: streams through an existing TorrServer | yes — set its URL in Settings |
| `mpv` or `vlc` on `PATH` | plays the stream | yes — Direct play only |

No GTK, appindicator or `xdotool` libraries are needed: the tray is published over D-Bus.

## Download

One command — resolves the latest release, verifies it against that release's `sha256sums.txt`,
and installs the AppImage to `~/Applications`. Re-running it upgrades in place.

```bash
curl -fsSL \
  https://github.com/chethan62/torrentx/raw/main/scripts/install.sh \
  | sh
```

<details>
<summary>Installing elsewhere, as root, or without piping to a shell</summary>

**Another directory** — the variable has to sit on the `sh` side of the pipe, or only `curl` sees it:

```bash
curl -fsSL \
  https://github.com/chethan62/torrentx/raw/main/scripts/install.sh \
  | INSTALL_DIR=/opt/tx sh
```

**System-wide** — the same, under `sudo`. `INSTALL_DIR` must be set, because `sudo` resets `HOME` to
`/root` and the file would land in `/root/Applications`. Running as root *without* `INSTALL_DIR`
prints a warning naming that path, then installs there anyway.

```bash
curl -fsSL \
  https://github.com/chethan62/torrentx/raw/main/scripts/install.sh \
  | sudo INSTALL_DIR=/opt/tx sh
```

**By hand, no installer** — take the archive and `sha256sums.txt` from the
[releases page](https://github.com/chethan62/torrentx/releases/latest), then check before running:

```bash
sha256sum -c sha256sums.txt --ignore-missing
chmod +x TorrentX-*-x86_64.AppImage
```

</details>

| Platform | File | Size |
|----------|------|------|
| Linux (AppImage) | `TorrentX-<version>-x86_64.AppImage` | ~17 MB |
| Debian / Ubuntu | `torrentx_<version>_amd64.deb` | ~18 MB |
| Fedora / openSUSE | `torrentx-<version>-1.x86_64.rpm` | ~18 MB |
| Linux (binary) | `torrentx-v<version>-x86_64-linux.tar.gz` | ~17 MB |
| Windows (x64) | `TorrentX-<version>-windows-x64.zip` | ~14 MB (static CRT) |
| Windows (arm64) | `TorrentX-<version>-windows-arm64.zip` | ~14 MB (static CRT) |
| macOS (Apple silicon) | `TorrentX-<version>-arm64-mac.dmg` | ~14 MB |
| FreeBSD (x86-64) | `torrentx-v<version>-x86_64-freebsd.tar.gz` | ~17 MB |
| Android (arm64) | `TorrentX-<version>-arm64-android.apk` | ~13 MB (signed) |

The `.deb`/`.rpm` put the binary in `/usr/bin`, with the desktop entry, icon and metainfo, so the app
appears in the launcher. They are **built on Ubuntu 24.04**, so they need glibc ≥ 2.39 — on anything
older (Debian 12, Ubuntu 22.04) use the AppImage, which carries its own runtime.

Windows builds are compiled, packaged and **launched** on a Windows runner in CI
(`.github/workflows/windows-native.yml`), but have not been driven by hand on Windows hardware —
treat the exe as tested-by-CI only.

The `.dmg` holds a `TorrentX.app` built on an Apple-silicon runner, ad-hoc signed so macOS will start
it — **not notarised**, so the first open needs right-click → Open (or
`xattr -d com.apple.quarantine`). No Apple Developer ID is involved, so expect that Gatekeeper prompt.

<details>
<summary>Installing on macOS — Homebrew, or by hand</summary>

With Homebrew — this is the one-liner:

```bash
brew install --cask chethan62/tap/torrentx
```

Homebrew prompts once to trust the third-party tap (`brew trust --cask chethan62/tap/torrentx` does
the same non-interactively), and because it fetches without the quarantine attribute the Gatekeeper
prompt below does not appear.

By hand instead:

```bash
# latest release tag, from the /releases/latest redirect (no API, no rate limit)
ver=$(curl -sI https://github.com/chethan62/torrentx/releases/latest \
        | grep -i '^location:' | sed 's|.*/tag/v||' | tr -d '\r')
base=https://github.com/chethan62/torrentx/releases/latest/download
curl -LO "$base/TorrentX-$ver-arm64-mac.dmg"
curl -LO "$base/sha256sums.txt"
grep arm64-mac.dmg sha256sums.txt | shasum -a 256 -c -
open "TorrentX-$ver-arm64-mac.dmg"        # then drag TorrentX into /Applications
```

No drag-and-drop? The same two steps from the terminal:

```bash
hdiutil attach -nobrowse "TorrentX-$ver-arm64-mac.dmg"
cp -R /Volumes/TorrentX*/TorrentX.app /Applications/
hdiutil detach /Volumes/TorrentX*
```

First launch is refused until Gatekeeper is told otherwise — right-click → **Open**, or:

```bash
xattr -d com.apple.quarantine /Applications/TorrentX.app
```

That prompt exists because the bundle is ad-hoc signed rather than notarised; Apple silicon still
requires *a* signature, which is why it must not be stripped before copying.

</details>


> **On `curl | sh`:** the checksum comes from the same release as the binary, so it catches a
> corrupted download, not a compromised release. If that matters to you, use the manual path above,
> or build from source with cargo.

## Docker (headless CLI)

A multi-arch image (`linux/amd64` + `linux/arm64`) is built from the same source and published to GHCR
on every release:

```bash
docker run --rm -v torrentx-config:/config ghcr.io/chethan62/torrentx:latest \
  --search "ubuntu 24.04" --json --limit 10
```

`ghcr.io/chethan62/torrentx:<version>` and `:latest` are manifest lists over `<version>-amd64` and
`<version>-arm64`. Mount `/config` to keep `config.json` and `indexers/` — the config lives at
`/config/torrentx/config.json`. The image runs the CLI (`--search`, `--sources`, `--json`); the GUI
needs a display and is not available in the container.

## Setup

1. **Install** — the one command in [Download](#download).
2. **Run it.**

   ```bash
   ~/Applications/TorrentX.AppImage
   ```

3. **Search.** Type a query, press `Enter`. The built-in sources work with no configuration.

4. **Add Jackett or Prowlarr (optional).** ⚙ **Settings** → Jackett URL (default `http://localhost:9117`) and API
   Key → save. Its indexers join the same fan-out; the Indexers chip shows how many are enabled.

📖 **Full documentation**: [GUIDE.md](GUIDE.md) — every filter, RSS, settings reference, config file,
troubleshooting and privacy notes.

## Usage

1. **Search** — type a query and press `Enter`. Rows appear per tracker as each one answers; the
   status bar names any tracker that failed.
2. **Narrow it** — set Category and Indexer, then `Filters` (text, min seeds, max GB, year,
   quality) and the category chips. Click a header to sort, drag a column separator to resize.
3. **Inspect** — click a row: the detail panel shows tracker, size, ratio, health, the magnet and the
   file list.
4. **Act on the selection** — `M` opens the magnet, `P` streams it (mpv or vlc, via
   `webtorrent-cli`), `F` saves it to Favorites.
5. **Come back later** — Favorites and RSS are their own tabs; `Esc` closes the panel and `Ctrl+R`
   re-runs the last search.

### Headless mode

The same fan-out, no window — the only way to drive a search from a script (the
window is egui on Wayland: no accessibility tree, no injected clicks).

```bash
torrentx --search "slow horses" --json --limit 20   # rows as JSON on stdout
torrentx --search "dune" --indexer knaben           # one source
torrentx --search "ubuntu" --indexer cardigann      # 79 runnable public Cardigann sites
torrentx --sources                                  # what a search will hit
torrentx --audit                                    # Cardigann definition coverage
torrentx --cardigann thepiratebay --search ubuntu   # one Cardigann definition, live
```

| Flag | Does |
| --- | --- |
| `-s, --search <query>` | search every enabled source, print rows |
| `--sources` | list sources with origin tag (`built-in` / `local def` / `jackett`) and disabled state |
| `--indexer <id>` | restrict to one source id (repeatable) |
| `--cat <name>` | category, as the picker names it |
| `--timeout <secs>` | per-request timeout |
| `--limit <n>` | keep the first n rows, applied after dedupe |
| `--json` | one array on stdout; without it, a one-line summary |
| `--flaresolverr <url>` | FlareSolverr base URL for Cardigann Cloudflare sites (`docker run -d --name flaresolverr --restart unless-stopped --network host flaresolverr/flaresolverr:latest` serves `http://127.0.0.1:8191`; same as `flaresolverr_url` in `config.json`) |
| `--cardigann <id>` | run one public Cardigann definition end to end (`--search` supplies the query, `--cat` the category); live smoke for the clean-room engine |
| `--audit` | sync Jackett's Cardigann YAML definitions (cached daily, `--refresh` to force) and report which public ones the clean-room engine covers, by unsupported feature (`--dir <path>` audits a local copy, `--json` for machine output) |

Per-source rows, timings and the **full** failure reason go to stderr, ending
with `fan-out: 1.28s` — the wall time to compare against, since a fan-out ends
when its slowest source does. Exit code 2 means the search itself failed.

| Key | Does |
| --- | --- |
| `↑` `↓` | Move the selection |
| `Enter` / `M` | Open the magnet for the selected row |
| `D` | Toggle the detail panel |
| `F` | Favorite the selected row |
| `P` | Stream the selected row (needs `webtorrent-cli` on `PATH`) |
| `Esc` | Close the detail panel / clear the query |
| `Ctrl+F` | Focus the search field |
| `Ctrl+A` / `Ctrl+C` | Select all visible rows / copy the magnet |
| `Ctrl+R` | Re-run the last search |
| `Ctrl` `+` / `−` / `0` | Scale the interface up / down / back to 100% |

Shortcuts don't fire while you're typing in a field.

### Your own indexer, in one file

Drop this in `~/.config/torrentx/indexers/mysite.json` and restart the app — it appears in the
Indexer menu and rides the same fan-out as everything else (dedupe, health bands, sort, categories):

```json
{
  "id": "mysite",
  "name": "My Site",
  "category": "TV",
  "url": "https://api.example.org/search?limit=100&q={q}",
  "rows": "results",
  "fields": {
    "title": "name",
    "magnet": "magnet",
    "size": "size_bytes",
    "seeders": "seeds",
    "leechers": "peers",
    "date": "published_unix"
  }
}
```

`{q}` is the query (JSON-escaped when it goes into a POST body), `rows` is a dotted path to the
array, and each field is a dotted path inside a row. `magnet` may be omitted when the site returns
only `hash`; `headers` adds fixed headers and reads `${VAR}` from the environment at request time —
where an API key goes. `assets/indexers/eztv.json` is a working example.

### Cardigann definitions: settings, enable/disable, custom YAML

The `cardigann` source runs the public Jackett Cardigann definitions (synced to
`~/.local/share/torrentx/cardigann/definitions/`). **Settings → Cardigann** edits them
without touching files by hand:

- **Settings** — pick a definition (the list filters by id or name) and edit its
  `settings:` inputs: text, password, checkbox and select fields, with `info:` hints as help
  text. Changes are saved as overrides in `config.json` under `cardigann_config`
  (`definition id → setting → value`); an empty value masks the definition's default,
  **Reset** falls back to the default, and **Reset settings to defaults** clears every
  override for that definition.
- **Enabled** — uncheck a definition to leave it out of the multi-definition `cardigann`
  search (ids are stored in `cardigann_disabled`). Searching a single definition by id still
  runs it.
- **Extra links** — one base URL per line, tried before the definition's own `links:`
  (`config.json` `cardigann_links`, e.g. `magnetissimo=http://127.0.0.1:3333/torznab` for a
  local bitmagnet Torznab endpoint).
- **Custom definition YAML** — write your own definition right in Settings: an `id`, then
  YAML (`id:` must match the file id, `type: public`). It is validated, saved to
  `~/.config/torrentx/custom-definitions/<id>.yml`, and copied into the definitions directory
  on every start; saved ones appear as chips for reloading or deletion.

## Build from source

```bash
# Rust 1.85+ (edition 2024). Debian/Ubuntu libraries:
sudo apt-get install -y libxkbcommon-dev libasound2-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxcb1-dev libssl-dev pkg-config
cargo build --release
# Binary: target/release/torrentx
```

Gates CI runs: `cargo fmt --all --check`, `cargo test --all-targets`,
`cargo clippy --all-targets --all-features -- -D warnings`, `./scripts/ui-standards.sh`,
`cargo deny …`. Build-time measurements live in
[docs/build-performance.md](docs/build-performance.md); the Android build (APK from the same source)
in [docs/android.md](docs/android.md); the Anneal formal-verification notes (what the MIR capture
found, and where the proof stalls) in [docs/anneal.md](docs/anneal.md).

## Platforms

| Platform | Status |
| --- | --- |
| Linux x86-64 (X11 / Wayland) | **Supported** — AppImage + tarball in every release |
| Android (arm64) | **Published** as a signed APK built on every release — see [docs/android.md](docs/android.md). Player, tray, notifications and the single-instance socket are desktop-only |
| Windows x64 | **Published** as a static-CRT zip; launches in CI, not hand-tested on Windows |
| macOS (arm64) | **Published** — `.dmg` built on every release; compiles on every PR. Ad-hoc signed, not notarised (right-click → Open on first launch) |
| FreeBSD x86-64 | **Published** as a tarball, built in a FreeBSD VM on every release. The XDG autostart pill is Linux-only and absent here |

## Tech

- **GUI:** egui 0.38 + eframe (GPU-accelerated via wgpu, software-GL fallback)
- **HTTP:** reqwest (blocking)
- **Config:** `~/.config/torrentx/config.json`
- **Binary size:** ~36 MB stripped + thin LTO; ~17 MB packed as AppImage (measured)
- **Build speed:** thin LTO keeps release rebuilds parallel — measurements in
  [docs/build-performance.md](docs/build-performance.md)

## Contributing

Issues and pull requests are welcome — [open an issue](https://github.com/chethan62/torrentx/issues)
or send a PR. `main` requires a PR with a green `build + test + clippy` check; CI also reruns the
test suite 20× to catch flakes. Details in
[CONTRIBUTING.md](CONTRIBUTING.md). Minimum Rust: 1.85 (edition 2024).

## License

Dual-licensed **MIT OR Apache-2.0** © [chethan62](https://github.com/chethan62) — use whichever suits
you; Apache-2.0 adds an explicit patent grant. Every notice the binary carries (fonts, icons, the
dependency allow-list) is listed in [docs/licenses.md](docs/licenses.md).

## Disclaimer

TorrentX is a **search client**. It hosts no content and distributes nothing: it queries indexers
you configure and hands you a magnet link. What you do with a result is your responsibility —
downloading copyrighted material without permission breaks copyright law in most jurisdictions.
