# Changelog

All notable changes to TorrentX are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versions follow [SemVer](https://semver.org/).

## [Unreleased]

## [18.18.0] — 2026-12-27

### Fixed

- **Search tail cut to ~10 s (was 30–45 s):** the Cardigann streaming fan-out
  now gives each definition one 8 s wall-clock deadline across all its mirror
  links (not 8 s per link), runs 48 workers pulling from a shared queue so a
  slow definition never blocks a chunk of others, and cancels the abandoned
  fan-out as soon as a newer search starts. Measured `matrix`: CLI wall 29.6 s
  → 10.7 s, GUI worker threads settle 12.5 s instead of >30 s, with the same
  result count; re-searching `dune` mid-tail settles in 10.0 s.

- **Details panel floats below 950 pt:** on compact desktop widths (and phones)
  the detail view is an opaque inset sheet over the content area instead of a
  right side panel that squeezed the 4-column table and filters to a sliver;
  header/version stays visible and the sheet scrolls independently. Wide
  desktop keeps the resizable side panel.
- **Focus + input contrast polish:** every theme's contrast guard now includes
  the input/header background (`hdr`) so placeholder/secondary text clears
  4.5:1 there too; custom SVG action buttons draw an accent focus ring when
  tabbed to and activate on Enter/Space.

- **Android:** the Cardigann definitions and custom-definition directories now
  resolve to the app's private storage (like `config.json`) instead of the
  unwritable `/torrentx/...` cwd fallback, so Settings → Cardigann lists the
  synced definitions and custom YAML saves on a phone; the empty catalogue
  says "No definitions synced yet" instead of "No definition matches".
- Settings tab row no longer overlays its right-hand hint text on the chips
  (which swallowed taps) in a narrow window.

### Security

- `cargo update -p zbus@6.3.0` -> 6.9.0 for notify-rust (RUSTSEC-2026-0724: a
  message with an unknown D-Bus header field could cut a client off the bus).
  zbus 5.19.0 remains via accesskit -> atspi and tray-icon -> ksni 0.3.9, which
  do not accept zbus 6 yet, and is scoped out in `deny.toml` with that reason.

## [18.17.0] — 2026-12-25

### Added

- **Per-definition enable/disable and custom YAML definitions** in Settings →
  Cardigann: an `Enabled` checkbox per definition (excluded ids live in
  `config.json` `cardigann_disabled` and go to the engine via the new
  `cardigann_set_disabled` ABI; single-id search still runs them), and a
  custom-definition editor that validates (`id:` must match the file id,
  `type: public`) and saves YAML under
  `~/.config/torrentx/custom-definitions/<id>.yml`, copied into the engine's
  definitions dir on every client build. `cardigann-rs` pin → `07ab0c3`.
- **Settings → Cardigann page.** Every public definition's `settings:` inputs
  are editable inside TorrentX (text, password, checkbox, select, info) and
  saved as per-definition overrides in `config.json` (`cardigann_config`,
  `def_id -> key -> value`); extra base links for a definition are editable on
  the same page (`cardigann_links`). The page loads the catalogue from the
  engine's new `cardigann_definitions` ABI call and passes overrides with
  `cardigann_set_config`; the `cardigann-rs` pin moves to `3a966ba`
  (per-definition settings overrides + definitions metadata).

### Fixed
- Custom-YAML materialization only touches TorrentX's own definitions dir, so
  an explicit engine dir (tests/embedders) is left untouched — this race made
  the streaming test flake in CI (`failed` picked up a concurrently saved
  custom definition).

## [18.16.0] — 2026-12-25

### Added

- **Cardigann results stream in per definition.** The `cardigann` source now
  drives `cardigann_search_stream` through the C ABI: each definition's rows
  are appended and the UI woken as they land (fast sites paint immediately
  instead of waiting for the slow FlareSolverr-backed ones), and a failed
  definition is listed by name (`cardigann/<id>`) while the rest of the source
  still succeeds. The `cardigann-rs` pin moves to `ca874af`, which also brings
  structural `:has()` row selectors (rutor), `.Query.Q` in search templates
  and solver fallback on direct fetch errors.

- **Cardigann adapter drives the C ABI.** `src/cardigann.rs` now calls the
  `cardigann-rs` `extern "C"` surface (`cardigann_client_new`/`search`/
  `search_all`/`audit`/`sync`/`add_link`/`string_free`, JSON rows) instead of
  the Rust façade; the crate pin moves to a rev that ships `ffi.rs` +
  `include/cardigann.h`. Same defs dir, config keys and CLI behaviour, plus a
  unit test that audits a temp definition through the C handle.

- **Cardigann engine lives in its own crate.** `src/cardigann/` is now a thin
  adapter over [`cardigann-rs`](https://github.com/chethan62/cardigann-rs)
  (MIT; library + CLI + HTTP server + Docker), pinned by git rev in
  `Cargo.toml` and allowed in `deny.toml`. Same definitions dir, config keys
  (`flaresolverr_url`, `cardigann_links`), `--audit` output and `--cardigann`
  behaviour; the crate carries the engine tests.

- **Cloudflare "Access denied" pages are reported, not parsed as zero rows.** A
  solver can win the challenge and land on Cloudflare's 1020 block page
  (`… used Cloudflare to restrict access`); that now counts as an error.

- **52bt rotating mirror resolution.** The 52bt definition's links are stale by
  design; its address page (`52btbt.icu`) computes an 8-char subdomain per
  30-minute slot in inlined JS (`CONFIG={domains,intervalMinutes,codeLength,salt}`,
  FNV-1a 32 + xorshift32 over `[a-z0-9]`). The engine now fetches that page,
  parses `CONFIG`, derives the live `https://<code>.<domain>` hosts for the
  current slot and tries them before the definition's links. Tests pin the
  computed hosts against the page's own JS output and extract 20 rows from a
  real 52bt search page (fetched over Tor — the site's Cloudflare zone
  IP-bans this network).

- **Cardigann cookie-primed retry for cold searches.** A plain non-2xx (403 or
  redirect to home) on a definition that is neither a Cloudflare challenge nor
  FlareSolverr-marked is retried once with a session cookie: GET `links[0]`
  first, then the search URL with that cookie jar and a Referer (`reqwest`
  `cookies` feature). `vsthouse` went from `HTTP 403` to 1 row live.

- **Cardigann link fallback reports the primary error.** When no link answers,
  the error is the first (primary) host's failure instead of the last mirror's
  — `1337x` without a solver now says `HTTP 403 Cloudflare challenge (set
  flaresolverr_url)` rather than a dead mirror's connect error.

- **Cardigann link fallback + honest solver failures.** A relative search path
  is tried against every `links:` entry in order (a dead first host no longer
  kills the definition; details resolve against the link that answered) —
  `nyaasi`, `tokyotosho`, `sukebeinyaasi` now work without a solver. A Chrome
  error page returned by FlareSolverr (`neterror`/`error-code`) counts as a
  failure, so it falls through to the next link and is reported instead of
  yielding zero rows. FlareSolverr calls are serialised (one browser at a
  time). Live with FlareSolverr on `127.0.0.1:8191`: 7 of the 34 failing
  definitions return rows (`btdirectory` 20, `damagnet` 100, `extratorrent-st`
  50, `kickasstorrents-to` 50, `limetorrents` 40, `nyaasi` 1, `tokyotosho` 3),
  11 are unblocked but have no `ubuntu` hits, 16 still fail (Cloudflare IP
  bans, unreachable hosts, localhost-only, vsthouse's own 403).

- **Cloudflare challenge fallback without the marker.** A 403 whose body is a
  Cloudflare interstitial (`Just a moment`, `cf-chl`, …) now goes through
  FlareSolverr even when the definition does not declare
  `info_flaresolverr` — magnetcat, tokyotosho, xxxtor, skidrowrepack and
  animetosho serve Cloudflare without the marker. Non-challenge 403s read
  `HTTP 403` and are not retried.
  Live `ubuntu`: 79 definitions, 45 answered, 34 failed — 26 of the failures
  are FlareSolverr-solvable (`set flaresolverr_url`), the remaining 8 are
  network/site-side: TLS connect failures on this network (nyaa.si,
  sukebei.nyaa.si, limetorrents, magnetdownload, torrentdownload, therarbg,
  filemood), dead domain anisource, localhost magnetissimo, and vsthouse's own
  403 search restriction.

- **FlareSolverr fallback for Cardigann (`info_flaresolverr`).** Set
  `flaresolverr_url` in `config.json` (e.g. `http://127.0.0.1:8191`) or pass
  `--flaresolverr <url>`: a definition that carries the FlareSolverr marker
  tries the site directly first, and on a 403/timeout/Cloudflare interstitial
  posts `request.get` to `/v1` and extracts the solved HTML. Without a URL
  configured the error says so. Audit `flaresolverr` block gone → **79 of 84
  public definitions runnable** (left: certificates 2, base64decode/
  diacritics/login 1 each). Also: definition files whose `id:` differs in case
  from the file name (`aniRena` → `anirena.yml`) now resolve.

- **Template `range` + `$raw` inputs.** `{{ range .Categories }}f[]={{.}}&{{end}}`
  loops over a list with `.` as the item (used in 417 definitions; `{{ if
  .Categories }}` empty-branch works), and a `$raw` search input is appended
  as an already-built query fragment instead of `name=value`+encode. Audit
  `tpl:range` block removed → **54 of 84 public definitions runnable**
  (remaining: flaresolverr 25, certificates 2, base64decode/diacritics/login 1
  each). Live `matrix`: 54 definitions, 38 answered, 505 rows, 27 s; the 16
  failures are all site-side (6 × 403, 6 × TLS connect failure, 3 ×
  unreachable host, 1 localhost).

- **`re_replace` as a template function + per-path `inputs`.** `{{ re_replace
  .Keywords "\s+" "-" }}` now works in paths, selectors and text templates
  (regex args keep their backslash escapes; a bad pattern leaves the value
  untouched). Path-level `search.paths[].inputs` merge with `search.inputs`
  (path wins) — nyaasi puts `q` on the path and `f/c/s/o` at search level.
  Audit `tpl:re_replace` block gone → **47 of 84 public definitions runnable**.

- **Cardigann `field:remove` and `rows:flatten`.** HTML fields drop the
  descendants a `remove: <selector>` names before taking text (0magnet's title
  `<a>` contains a `<p>`), and the JSON engine flattens `rows.attribute` +
  `multiple: true` into one row per nested item (YTS: `data.movies` →
  `movies[].torrents[]`) with `..field` resolving the parent object
  (`..title_long`, `..url`). Bare `case:` keys are substrings (`"720p": 45`)
  and `.Config.sitelink` defaults to the definition's first link (trailing
  slash kept). Audit blocks gone for both features → **41 of 84 public
  definitions runnable**. Live: YTS `matrix` → 9 rows (720p/1080p categories,
  parent movie title, `yts.pw` details); 0magnet `ubuntu` titles clean.

- **Cardigann XML rows engine (torznab/RSS feeds).** `response.type: xml` is
  now parsed with a small `quick-xml` tree: rows are elements named by the
  last component of the rows selector, fields match child tags (namespace
  prefix ignored, case-insensitive) or `[attr=value]` attribute selectors,
  and entity refs resolve (`&amp;`, numeric). Supporting pieces: `magnet:`
  field alias (enclosure url), field `case:` maps (`:contains("720p")` / `*`),
  row-level `filters` (`andmatch` drops non-matching titles), and the .NET
  date tokens `ddd`/`zzz` → 35 of 84 public definitions runnable (no `xml`
  audit block anymore). Live: showrss latest feed + `andmatch`, pornotorrent
  `brasil` (magnet rows), pandacd answers `total=0` for ubuntu; animetosho
  403s on the feed host.

- **Cardigann `search.inputs` + audit honesty for the failed definitions.**
  Inputs are now appended as URL query parameters (rendered raw, URL-encoded,
  empty dropped) — 28 of the 41 runnable definitions carry the query only
  there, so `acgrip` had been returning its unfiltered homepage and `yts`/
  `pandacd` answered 400/empty. `.Config.keys-with-dashes`, `.Query.Type`
  (`search`) and `.Today.Year` now resolve in templates. Audit flags the
  remaining unimplemented features instead of over-counting runnable:
  `xml` responses (7), `field:remove` (10), `rows:flatten` (`multiple`/
  `attribute`, 1) → **30 runnable**. Live `ubuntu`: 27 of 30 answered
  (444 rows, 381 after dedupe, 18.6 s); the 3 failures are one unreachable
  host (`asnet.pw`) and two 403 bot walls (`tokyotosho.info`, `xxxtor.com`).

- **`cardigann` meta-source: every runnable Cardigann definition under one id.**
  A third built-in source next to `apibay`/`knaben` in the picker and
  `--indexer cardigann`: the 41 definitions the audit marks clean, fanned out
  12 at a time (one request each, 12 s cap), a failing definition skipped
  rather than failing the source, category applied locally via `matches_cat`
  (Jackett's `Movies/HD` label rewritten to `Movies / HD`). Live `ubuntu`:
  32 of 41 answered, 639 rows before dedupe across 15 trackers, ~28 s.
  `reqwest/gzip` added — sites that compress broke with a decode error
  (`catorrent` now answers).

- **Cardigann extraction subset + `--cardigann <id>`.** The clean-room engine's
  first working slice: Go-template subset (`src/cardigann/tpl.rs`), HTML row
  selection with `:has()`/`:contains()`, JSON rows, the frequent filters
  (`re_replace`, `replace`, `regexp`, `dateparse`, `split`, `trim`, `tolower`,
  `urldecode`, `append`/`prepend`, `fuzzytime`, `timeago`, `validfilename`,
  `andmatch`, `querystring`), size/category/date mapping to `TorrentResult`.
  `torrentx --cardigann thepiratebay --search ubuntu` → 100 rows live in 3.2 s.
  Fixtures: 1337x HTML (20 rows) + TPB apibay JSON (100 rows) with exact-row
  tests. Adds `scraper`, `regex`, `serde_json/preserve_order`; audit now blocks
  `base64decode`/`diacritics` (unimplemented) — 84 public, 41 runnable.

- **`--audit`: Cardigann definition coverage.** Syncs Jackett's public YAML
  definitions into `~/.local/share/torrentx/cardigann/` (daily cache,
  `--refresh` to force) and reports which public ones the clean-room engine's
  subset can run, naming the blocking feature (`flaresolverr`, `tpl:range`,
  `tpl:re_replace`, `login`, `certificates`, unknown filters). Measured on the
  current 591 definitions: 84 public, 42 runnable. `--json` and `--dir <path>`
  for tests/fixtures. Adds `serde-saphyr` (safe-Rust YAML; `serde_yaml_ng`
  pulls `unsafe-libyaml`, refused by cargo-deny).
- **Downloads** tab: live qBittorrent torrent list (Name, Size, Progress,
  State, ↓/↑ speeds, ETA) with 5 s auto-refresh, Refresh button, empty/loading/
  error states, a tab count badge, and per-row **Pause / Resume / Remove**
  buttons (qBittorrent `stop`/`start`, falling back to `pause`/`resume` on
  older servers; Remove deletes the torrent from qBittorrent and keeps
  downloaded files); new `qbittorrent::torrents()/pause()/resume()/remove_torrent()` API.
  Icon-labelled row actions, a glass table card, rounded progress bars, and a
  tab-aware status bar (qBittorrent connection, favorites, feeds, watches).
- UI: shared custom-painted pill and icon buttons across all tabs — hover/press
  states, top sheen, press shrink, pointing-hand cursor, consistent rounding;
  fixed icon-button cursor advance that overlapped pagination labels.
- UI: About theme swatches wrap cleanly across rows at narrow window widths
  instead of clipping into a single vertical-letter column; swatches are now
  clickable and switch+save the theme. Header switches to its compact 3-row
  layout below 980 px so tabs/controls no longer overlap.
- UI: Downloads table switches to compact columns below 900 px (drops upload
  and ETA so Pause/Remove actions stay on-screen without horizontal scroll);
  below 700 px it collapses further to Name/Progress/Actions for phone widths.
- Favorites: each row now has a Send to qBittorrent action (shared with the
  Search detail panel and results context menu).
- Downloads: Remove now opens a confirmation dialog with an opt-in
  "Also delete the downloaded files from disk" checkbox (hidden when the
  torrent has no downloaded data); Cancel/Esc/scrim dismiss without changing
  anything, and the dialog actions are right-aligned.
- Downloads: click any column header (Name, Size, Progress, State, ↓, ↑, ETA)
  to sort the list; click again to reverse. A sort arrow marks the active
  column, and the order stays client-side across 5 s refreshes.
- Downloads: filter box under the title narrows the list by torrent name or
  state label (case-insensitive, e.g. `seeding`, `paused`), with a clear
  button, a `shown of total` count, and a no-match message. The text is
  saved to `config.json` (400 ms debounce, flushed on blur/quit) and restored
  on next launch.
- Downloads: the chosen sort column and direction are persisted to
  `config.json` (`downloads_sort_col`/`downloads_sort_desc`) and restored on
  next launch; a click saves immediately. A **Reset sort** button in the
  filter row (shown only while a sort is active) returns the list to
  qBittorrent's own order and clears the saved sort.

### Changed
- UI: liquid-glass treatment on top of the frosted surfaces — beveled lens rim,
  top sheen, feather-ended specular glint that follows the pointer on hover,
  chromatic accent inner edge and bottom refraction shadow on Settings and
  the idle recent-search card; hover/press light-shift on buttons; glow +
  specular sheen on switches; rounder widget corners.
- UI: frosted-glass surfaces (translucent header, status bar, filter card,
  detail panes, RSS/Watches cards, idle recent-search card and modals) over a
  soft accent/ambient glow; COSMIC-style pill switches, segmented controls and
  rounded inputs/buttons across Settings and the other tabs.
- Settings: reorganized into **Connections / Display / Columns** tabs with
  cards, a sticky **Close / Save** footer and compact COSMIC-style controls.
- RSS feeds: when Prowlarr is configured, feeds are fetched through Prowlarr's
  `/api/v1/search` instead of Jackett's Torznab endpoint (query, numeric
  category and indexer name are carried over); Jackett stays the path when
  Prowlarr is not set.
- Result filters: removed the Tracker text field and the Health chips from the
  filter bar. Tracker matching overlaps the Indexer menu (and the Text filter
  already searches tracker names); seeder health is still visible in the
  Health column and detail panel. Legacy `filter_tracker`/`filter_health`
  values in config.json and saved-watch snapshots are ignored.
- Saved searches: renaming a watch now debounces the config write (400 ms
  after typing stops, flushed on blur/close/SIGTERM) instead of fsync+rename
  on every keystroke.

### Fixed
- **Indexers popup anchors below its button:** the chip's window now launches
  directly under the `Indexers n/m` chip, clamped inside the window (width
  260–360 pt, remaining height with vertical scroll) instead of opening at
  egui's default top-left and covering the app header/version; verified at
  850×1052 Light theme.

- **Accessibility (UI UX Pro Max checklist):** text and semantic colours now
  clear WCAG AA 4.5:1 on every surface they are painted on (window bg, panel,
  input/surface2, striped rows) instead of only on `bg`; fixed seed-band and
  category chip colours (`seed_col_on` / `cat_col_on`) are lifted per theme
  toward the palette's text colour, so green/red/amber status values and
  category tags stay readable on Light, Gruvbox Light and Catppuccin Latte.
  New tests assert all text/status/accent tokens and seed/category colours
  against all five surfaces for all 19 themes.

- Row text pass: cell labels now reuse cached `Arc<Galley>`s keyed by
  (text, font, colour, width, wrap, alignment, ppp) instead of rebuilding
  `RichText` + `LayoutJob` (a `String` allocation per label per frame);
  numeric/size/date/tracker/ratio text formats into a 128-byte stack buffer,
  and Tracker/Ratio tooltips format only while hovered. Controlled 50-step
  scroll benchmark on the debug build: 23.1 → 12.3 → **7.6 ticks/step**
  (~67% below baseline; ~38% below the icon cache alone).
- Scroll/repaint cost cut ~47% in a controlled 50-step scroll benchmark
  (23.1 → 12.3 CPU ticks/step, debug build): SVG icons are tinted once into a
  `(icon, color)` cache with colour-baked static SVG bytes/URIs, instead of
  rebuilding `replace("currentColor", …)` + `Bytes` allocations for every icon
  on every frame.
- Actions column width raised 190 → 210 pt (desktop) and its floor 150 → 202
  pt: five 32 pt buttons + gaps + padding now fit, so the leftmost Info/details
  button no longer overlaps the column separator line at fullscreen/any width.
- Titles from upstream feeds are cleaned before display: double-encoded UTF-8
  (`PortuguÃªs`, The Pirate Bay via Jackett) is repaired and literal HTML
  entities (`&eacute;`, `&atilde;`) are decoded, at the single `fetch_rows`
  funnel so GUI and CLI agree; checked across apibay, knaben, cardigann and the
  Jackett indexers (0 remaining mojibake in dune/ubuntu/português/матрица/тест/
  café/日本語 runs).
- Cardigann titles no longer show mojibake: responses are decoded with the
  definition's `encoding:` label (e.g. windows-1251 for BigFANGroup →
  `Дюна: Пророчество / Dune: Prophecy`), instead of lossy UTF-8; cardigann-rs
  bumped to 0.2 (`634efdd`).
- Results Actions column: every row renders the same five 32 pt slots
  (Info, Star, Download, Copy, Magnet); unavailable links show a dimmed
  disabled button instead of disappearing and shifting the row.
- Performance: idle CPU is now 0% instead of ~90% of a core after a search —
  `apply_theme` was re-registering the visuals/widget theme every frame,
  `finalize_results` was cloning and re-deduping the full result list on every
  frame, and `search_state_area` called `close_detail` (and its `wake_ui`)
  every frame while nothing was selected. Theme setup now runs only when
  theme/accent/font size change, dedupe runs once on the search-settled
  transition, and `close_detail` only runs when a selection was dropped or
  something is actually open.
- Results table at wide/fullscreen windows: leftover width is now spread
  proportionally across all data columns (Actions stays fixed) even when
  column widths were stored/dragged — previously the table stopped at ~1045 pt
  on a 1920 px screen leaving a third of the window empty and truncating
  titles; dragging still changes the proportions.
- AppImage build: `build_torrentx.py` now sets `AWS_LC_SYS_USE_SYSTEM=0`, so
  AWS-LC is always statically bundled instead of linking a stray
  `/usr/lib/aws-lc/libcrypto-awslc.so.1` that the AppImage does not ship
  (app failed to launch with `libcrypto-awslc.so.1: cannot open shared object`).
- Results table at compact desktop widths (< 950 pt, e.g. 850 px): shows the
  four essential columns (Name, Size, Seeds, Actions) instead of squeezing
  nine, so torrent titles are fully readable; 950 pt+ keeps the full column
  set.
- Results table (narrow desktop, e.g. 850 px): the shrink now uses per-column
  readable floors — Size 78 pt (monospace `1.86 GB` no longer clips to
  `1.86 …`), Seeds 74 pt, Tracker 56, Leech/Ratio 52, Health 64, Date 100 —
  and only compresses the remaining columns proportionally when the font is
  too large for the window, so Size and the Seeds header stay intact without a
  horizontal scrollbar (Name ellipsizes).
- Results table: when even the baseline/stored widths exceed the card (narrow
  desktop window), the data columns and Actions now shrink proportionally
  toward their floors (60 pt / 150 pt) so the horizontal scrollbar is gone
  below ~1150 px; Name ellipsizes instead of hiding Actions. Stored widths are
  restored when the window widens again.
- Results table: when the window cannot hold the font-scaled default widths,
  the font's extra room is given back toward the unscaled 14 pt baseline
  (proportionally, unstored columns only) before Name shrinks or the table
  starts scrolling — so at 18 pt a 1300 px window keeps Actions visible with no
  horizontal bar instead of clipping it.
- Downloads table: the fixed column widths (Size, Progress + bar, State, ↓, ↑,
  ETA) now scale with `font_size` from the 14 pt baseline too (e.g. State 96 →
  110 pt, Progress 112 → 128 pt at 16 pt); the Actions pill column stays fixed
  because its buttons use a 12 pt label and 28 pt height. Name yields to its
  floor and the table still fits the card without a horizontal bar.
- Results table: desktop default column widths scale with `font_size` from the
  14 pt baseline (e.g. Size 96 → 110 pt, Name 295 → 337 pt at 16 pt) so values
  like `23.23 GB` no longer clip at larger fonts; user-dragged widths are kept
  as stored, and a font change rebuilds the defaults (font size is part of the
  column-width cache signature).
- Results table (phone): column widths now scale with `font_size` (Size 78 pt
  and Seeds 74 pt at the 14 pt baseline), so the Size cell shows `1.86 GB`
  instead of `1.86 …` at 16 pt; on narrow windows at a large font the scaled
  data columns shrink together instead of pushing Name under its floor.
- Results table (phone): the Seeds column is 74 pt (was 62) so the full
  "Seeds" header + sort arrow no longer truncates to `Se…`.
- UI tables: the implicit gap egui_extras reserves around every column is now
  read from the live table style (`cell_margin` + separators, `table_gaps`)
  instead of `item_spacing`, and is subtracted on the results table's phone
  layout too — so the columns + gaps can never exceed the card width and clip
  the last column (Actions) at any width or theme.
- Downloads: the table is now sized to the scroll area's inner width minus
  the column gaps and scrollbar reserve, so at ~1084 px the horizontal
  scrollbar is gone and the Remove button is fully visible; the fixed columns
  were also tightened (Size/Progress/State/speed/ETA/Actions) so Name stays
  readable at the default window instead of collapsing to an ellipsis.
- qBittorrent: an explicit localhost `qbittorrent_url` (e.g. `http://localhost:8080`)
  now reuses the matching native config's WebUI API key / localhost bypass
  quietly, so selecting the native config connects without raw-password login
  or a duplicate-config warning. A Flatpak config with no `[WebUI]` section is
  ignored, and when several configs match the URL the one with an API key wins
  (so a running Flatpak default `LocalHostAuth=false` config cannot shadow the
  native keyed one).
- RSS through Prowlarr: comma-separated numeric categories (`2000,5000`) are
  sent as repeated `categories` parameters; Prowlarr 3.2.1 rejects the joined
  value with a 400. Verified live against Prowlarr + Knaben.
- Settings: **Save** now validates Prowlarr, qBittorrent, and TorrServer URLs
  (http:// or https:// plus a host, same rules as Jackett) and reports the
  failing field inline instead of accepting a malformed URL that fails later
  in Test; empty optional URLs are allowed and all four URLs are stored trimmed.
- Settings: **Esc** closes the Settings window (it previously stayed open while
  the key cleared the search query behind it); Esc also cancels the RSS
  add/edit form.
- RSS feeds: fetch results are matched by a per-fetch token instead of list
  index, so deleting a feed no longer drops a surviving feed's in-flight
  result or shifts its refresh timestamp onto the wrong feed; deleting also
  keeps the selected feed and edit-form index pointing at the same entries.
- Saved searches (Watches): deleting one keeps the remaining watches' status,
  backoff, unseen count and in-flight flag aligned with their own entries
  instead of shifting onto the next watch.
- Settings: each server row keeps its own inline **Test** result; testing
  another service no longer clears the previous row's pass/fail message, and
  editing that server's URL/key/credentials clears its stale result.
- Results table: stale narrow column widths stored in older configs (60/72 pt)
  no longer clip Seeds, Size, Health and Date with ellipses. Stored widths are
  raised to each column's readable default on load, drag-resizing uses the same
  floor, and Name shrinks to absorb the difference when stored widths exceed
  the window instead of forcing horizontal scroll.
- Result filters: `Max GB` now keeps fractional values (`0.5 GB` no longer
  becomes 0 bytes / no limit; `1.5 GB` is 1.5 GB, not 1 GB). Numeric filter
  inputs ignore surrounding spaces.

## [18.15.0] — 2026-12-18

### Added
- Settings connection checks: every server row (qBittorrent, Jackett, Prowlarr,
  TorrServer) has a **Test** button that reports pass/fail inline without
  blocking the window (one background worker, audited; panic-safe). Checks are
  `GET /api/v2/app/version` (qBittorrent, reusing the normal auth/API-key/login
  path), the Jackett Torznab indexer list (configured count), Prowlarr
  `GET /api/v1/system/status` (app name/version), and TorrServer `GET /echo`
  (typed build string, Basic auth aware). Errors are scrubbed of keys.
- Saved searches (Watches): save a query, category and the nine-field filter
  snapshot from the results summary (`Save search`); background polling goes
  through whichever backend is active (Prowlarr, Jackett, built-in sources,
  user JSON indexers), respects disabled indexers, seeds existing releases
  silently on the first poll, and alerts only on new titles (toast; desktop
  notification when the window is hidden or unfocused, Android in-app only).
  New `Watches` tab (bell icon + unseen badge): editable name, Enabled,
  Check now, Open results (restores filters into Search), Delete, status line.
  Per-watch seen keys are capped at 500; polling shares `rss_refresh_secs` and
  the RSS backoff/watchdog (Settings label now `Feed & watch refresh`). Config
  gains `watches` and `next_watch_id`.
- Quality filter chips in the filter bar: 4K / 1080p / 720p, HDR and x265,
  classified from the release title by a small pure module (`src/filters.rs`,
  whole-token matches only). Persisted in the config (`filter_res`,
  `filter_hdr`, `filter_x265`) and restored on the next launch.
- The rest of the filter bar — text, seeds, max GB, year, tracker and health —
  is persisted too (`filter_text`, `filter_seed`, `filter_size`, `filter_year`,
  `filter_tracker`, `filter_health`), kept across searches, cleared by Reset.
  Typing is debounced (400 ms) and flushed on blur, window close, quit and
  SIGTERM (handled via a socketpair wake, no new dependencies).
- Prowlarr as an alternative to Jackett: set `prowlarr_url` + `prowlarr_key`
  and the indexer picker and search fan-out use Prowlarr's v1 API
  (`/api/v1/indexer`, `/api/v1/search` with `X-Api-Key`) while RSS feeds stay on
  Jackett. Empty URL = Jackett, exactly as before.
- Optional TorrServer playback backend: with `torrserver_url` set, Play adds the
  magnet to TorrServer (`POST /torrents`), lists files from its status, and hands
  mpv/vlc the `/stream?link=…&index=…&play` URL instead of using webtorrent-cli.
  Stop kills the player and drops the torrent. Also: optional HTTP Basic auth
  (API header + mpv/vlc stream credentials), a peers/state line in the detail
  pane while streaming, mpv-only resume (`--input-ipc-server` + `--start`)
  backed by a local position store and mirrored to TorrServer's `viewed` store
  (which only stores the timecode when the server's Track timecode option is
  on), and an M3U playlist mode for multi-file torrents. No new dependencies
  beyond libc (already in the dependency tree) for the SIGTERM watcher.

### Fixed
- Results table follow-up: numeric/date columns (Size, Seeds, Leech, Ratio,
  Date) are right-aligned in both the header and cells; Ratio shows the seeds-per-leecher
  number (`10.0`, `∞`, `—`) instead of an unlabelled bar; Seeds/Leech/Date columns
  widened so `Seeds` + sort arrow and full `2026-12-01` dates fit; the filter bar (including
  Select) is hidden on the idle screen; Settings/Settings guide call the
  category chip row "Category bar" instead of "Cat bar".
- UI polish pass: the results table now stretches Name only within the
  scroll-area budget minus egui_extras' inter-column gaps, so the horizontal
  scrollbar is gone and the Actions column no longer clips; Size/Date columns
  are wide enough for `23.23 GB` and full dates; `1 tracker` / `1 result`
  pluralise correctly; per-source counts read `name: 93`; Settings rows for
  Jackett / Prowlarr / Timeout+RSS+player / TorrServer are grouped with labels
  beside their fields and placeholder URLs that fit; the idle "Try searching"
  chips share a column with their heading; Quality chips sit further from the
  Health group; Select has a tooltip; idle copy no longer says Jackett-only.
- TorrServer playback polish: the mpv IPC socket directory is created before
  launch (a missing directory silently disabled resume), stats are polled every
  ~6 s and wake the parked UI when the line changes, and the resume/stats path
  is covered by a live test against a real TorrServer + mpv (play → position
  saved → replay carries `--start=`).

## [18.14.0] — 2026-12-15

### Added
- Windows arm64 zip: `TorrentX-<version>-windows-arm64.zip`, built natively on
  GitHub's `windows-11-arm` runner with the same static-CRT flags as x64 and
  included in `sha256sums.txt` and the release completeness check (10 assets).
- Docker images for `linux/amd64` and `linux/arm64` on GHCR
  (`ghcr.io/chethan62/torrentx:<version>` and `:latest`, multi-arch manifest):
  `Dockerfile` (headless CLI, `/config` volume) and `.github/workflows/docker.yml`
  build each arch on a native runner and merge them on a tag.

## [18.13.1] — 2026-12-15

### Fixed
- The man page shipped in the 18.13.0 .deb/.rpm still named `torrentx 18.12.0`
  in its header (version and date were hard-coded when the page was written);
  they are now filled from the release version at package time.

## [18.13.0] — 2026-12-15

### Fixed
- **The release "heal" job could never work.** It called `gh run rerun` from inside
  the very run it wanted to re-run, and GitHub refuses that ("cannot be rerun; This
  workflow is already running") — both times it fired it exited 1 and left the
  release incomplete until someone pressed re-run by hand. It is gone; the watchdog
  workflow now also triggers on `workflow_run` completion of Release, which is a
  separate run and is allowed to re-run the failed one, while the 30-minute cron
  stays as the fallback.

### Changed
- One `send_text` helper replaces six copies of the request → status → body error
  chain in the native sources and JSON indexers; every failure still reads
  `<source>: <why>` with the URL stripped.
- The `uuid` dependency is gone — the About panel's install ID is 32 hex chars from
  std's OS-seeded `RandomState`, which is the only thing it was used for.
- Player and Jackett share one `free_port`; the theme table is one data table
  instead of four parallel 19-arm matches (palettes verified byte-identical).
- Column layout is one `columns` list in the config (`name`, `shown`, `width`)
  instead of `col_order` + `col_widths` + six `col_*` booleans; an old config is
  folded into it on load, and the Settings reorder swaps entries in the list
  directly (no `apply_col_order` pass).
- One `sha256sums.txt` for the whole release, covering all seven binaries, built
  once by `scripts/release-checksums.sh` after the four build jobs — they publish
  binaries only. The per-platform `sha256sums-{macos,windows,freebsd}.txt` files
  are gone; the macOS and generic `sha256sum -c` lines in the README use the one
  file.
- Deleted the three egui-probe tests that never imported `torrentx`
  (`click_repro`, `row_hit_bands`, `favorites_row_hit`) and the stale
  `.interface-design/` note (it described egui 0.36 on a 0.38 tree).
- The Android APK is published on every release as
  `TorrentX-<version>-arm64-android.apk`: a `build-android` job in `release.yml`
  builds it signed (keystore in the `ANDROID_KEYSTORE_BASE64` /
  `ANDROID_KEYSTORE_PASSWORD` repo secrets), verifies the signature and manifest
  version with `apksigner`/`aapt2`, and uploads it; `sha256sums.txt` and the
  completeness gate now cover it too.
- Package metadata: the .deb carries `copyright` and the nfpm-generated
  `changelog.Debian.gz`; the .rpm marks `/usr/share/doc/torrentx/*` `%doc` and
  has a `%changelog`, produced from CHANGELOG.md by `scripts/changelog-yaml.py`
  (`packaging/changelog.yaml`, checked by CI). The changelog entry carries the
  RPM release (`18.12.0-1`) so rpmlint no longer reports
  `incoherent-version-in-changelog`, and both packages ship a compressed
  `torrentx.1` man page (`packaging/torrentx.1`). lintian and rpmlint now exit
  0 (were 2 and 64).

## [18.12.0] — 2026-12-14

### Added
- **FreeBSD x86-64 build.** Published as `torrentx-v<version>-x86_64-freebsd.tar.gz`
  with its own checksum file. There is no hosted FreeBSD runner, so the build runs
  inside a FreeBSD VM on a Linux runner; a cross-compile is not possible because
  `aws-lc-sys` compiles C against the target's headers. The XDG autostart pill is
  Linux-only and stays absent here rather than being a control that does nothing.

### Fixed
- **A long history scrolled with no visible scrollbar.** The dropdown inherited
  the theme's floating bars — dormant until hovered — so 30 entries showed 14
  rows with nothing to say the rest existed. The list now uses solid bars with
  the `dim` handle, the same treatment the results table already had.
- **The Recent searches list drew a scrollbar for entries that fit.** The cap
  was a fixed `max_height(320.0)`, but 12 rows measure 332 pt — so a 12-entry
  history overflowed by 12 pt and showed a bar inside a dropdown that had 260 pt
  of empty window under it. The cap now follows the space under the search bar,
  so a list that fits the window never scrolls; a longer one still does.
- **Recent searches drifted right and sat centred in the dropdown.** Each
  history row reserved 18 px for its remove button but the button is
  `18 + 2 × button_padding` wide (34 px), so every row overflowed by
  `item_spacing` (8 px); inside the `ScrollArea` that fed back — the next row's
  `available_width()` grew by 8, so the list marched right row by row and the
  `×` column ended 90 px off. The label was also centred because egui's
  `Button` lays out with `main_align: Center`; it now sits in a left-aligned
  layout. Measured: text x=37 and `×` x=1261 on every row (was text x 556→642,
  `×` 1266→1354).
- **Phone width clipped the Actions header and wrapped the pager.** The column
  fit was computed from the panel width minus the scrollbar, while the table
  itself is sized to `panel − bar − 20`; `base_w.max(...)` then won, leaving the
  columns 20 pt wider than the scroll area, so `Actions` read `Action:` at 412 pt
  and 360 pt. Both numbers now come from `table_width_budget`, and the test
  asserts columns + reserves fit the panel (feeding the raw panel width used to
  pass while the app still overflowed).
- **The pager's `Page N of M` wrapped onto a second line at phone width.** Prev,
  the page pills and Next already fill the row; the label is now drawn only when
  it fits, which costs nothing there because the current page pill is
  accent-filled.

## [18.11.0] — 2026-12-01

### Added
- **Send to qBittorrent works without typing anything.** With no URL configured,
  TorrentX reads the local client's own `qBittorrent.conf` and uses what it
  offers: the API key (5.2+, stateless `Bearer`, no cookie and no CSRF check), the
  localhost auth bypass, or the existing login. A client whose Web UI is off is
  not offered — the row action names the setting to change instead of reporting
  "unreachable", which was the wrong story for both causes.
- **Settings says what it found.** One line under the qBittorrent row
  (`detected http://localhost:8080 — API key`) and one under the Jackett row
  (`detected http://localhost:9117 — API key matches`), so a key that is not the
  one the client accepts, or a URL on the wrong port, shows before a search 401s.

### Fixed
- **EZTV no longer puts its newest releases in every search.** `get-torrents`
  ignores `q`, `query` and `search` — the same 1,106,813 newest rows come back
  whatever you ask — so searching "ubuntu" listed Sweetpea episodes. A definition
  can now opt into `require_query_match`, and a row survives only if its title
  contains every query token; EZTV opts in. "ubuntu" went from 308 results (100 of
  them EZTV noise) to 215 real ones.
- **A wrong qBittorrent password says so.** The login's `Set-Cookie` was required
  before the body was read, so qBittorrent's real answer — `200 Fails.` with no
  cookie — surfaced as "did not return a session cookie", blaming the protocol for
  a bad credential.
- **`url` 2.5.9** for RUSTSEC-2026-0592 (stack overflow in `Url::origin()` on
  nested `blob:` URLs); chrono's unmaintained advisory is accepted in `deny.toml`
  with the migration path named, since no patched release exists.

### Changed
- **CI runs `cargo audit` next to `cargo-deny`.** The two disagree by design —
  deny treats `unsound` as a warn-level kind — so an unsoundness advisory could sit
  in `Cargo.lock` through green CI.
- **Buttons paint from classes** via egui's `StyleProvider`, and the Search button
  reserves the width its wider label needs, so "Scanning…" fits at 125% font.
- `tray-icon` 0.26.1, `android_logger` 0.15.1 and the minor/patch group.
- `scripts/qbt-clear.sh` clears a local qBittorrent and proves it: a short hash is
  accepted by `torrents/delete` and deletes nothing, so it sends full hashes and
  re-reads `torrents/info`.

## [18.10.0] — 2026-11-14

- **A dead runner heals itself.** Three releases in a row lost their macOS job to
  the queue: assigned, not one step executed, cancelled at 15 minutes. Two halves
  now cover it — a `heal` job inside `release.yml` re-runs the failed jobs
  immediately (once: a second failure is a real problem and fails loudly), and a
  cron watchdog (`release-watchdog.yml`, every 30 min) re-runs *stalled* release
  runs as a backstop. Both refuse to retry a genuine build failure: only a job
  cancelled with zero steps counts. `scripts/test-release-watchdog.sh` pins the
  decision over eight stalling shapes with a stub `gh` — removing the zero-steps
  guard makes it report a third candidate and fail. `scripts/test-check-release-assets.sh`
  does the same for the completeness gate: a full release passes, a release
  missing the dmg and its checksum is rejected by name, and a tag with no release
  fails instead of passing quietly.

- **Right-click the query field: Cut / Copy / Paste / Select all / Clear.** The
  clipboard rows go through the platform clipboard (`RequestCut`/`RequestCopy`/
  `RequestPaste`), so TextEdit applies them to the selection it computed itself —
  the saved cursor state is already a caret by the time a popup draws, which is
  why reading it out copied nothing. Select all replays a Ctrl+A one frame before
  the field draws; a unit test pins that contract.
- **The CLI searches the same sources as the window.** `--search` took Jackett's
  configured list alone whenever the server answered — 7 sources out of 11 — while
  the GUI merged the native/local ones in. `sources::with_native` now feeds both.
  `tests/cli.rs` spawns the binary against a std-only mock Jackett and fails on the
  `apibay` assertion if that regresses (proven by reverting the one-line fix), and
  `scripts/smoke-search.sh` reads the native ids out of `--sources` and disables
  them so its mock stays hermetic — otherwise three mock indexers drowned in ~190
  real rows from the internet.

### Changed
- **The in-field clear button is 28 px (was 18) and sits on the text line** instead
  of the widget rect, which put the × about 8 px low: measured text ink y 78–93
  against × ink y 81–90, a 0.0 px centre delta, on the installed build.
- **Less chrome**: the result count on the Search tab (the summary row and the
  status line already say it) and the status bar's `Keys:` strip (documented in
  About) are gone.

### Security
- `cargo deny` failed on yanked `async-executor 1.14.0`; `cargo audit` on
  `quinn-proto 0.11.18` (RUSTSEC-2026-0523, RUSTSEC-2026-0524) and `rustix 1.1.4`
  (RUSTSEC-2026-0486, xattr unsoundness). Patch-bumped to 1.14.1, 0.11.19 (+
  `quinn-udp` 0.5.16) and 1.1.6. Four `unmaintained` advisories remain —
  ttf-parser, zbus_names, zvariant, zvariant_derive — with no patched version
  upstream.

## [18.9.2] — 2026-11-02

### Added
- **A source that answers nothing, slowly, is dropped like a dead one.** The
  fan-out ends when its slowest source does, so 19 s for zero rows (measured:
  `anisource` on "ubuntu") is 19 s of somebody's life. Three consecutive runs
  that either fail to connect or spend at least 8 s returning nothing count
  toward the same streak, and the third switches the source off — persisted, so
  the next launch skips it. `scripts/smoke-unproductive.sh` pins the whole
  chain: 3 runs at ~9 s, demoted, next run 83 ms.

- **`--sources` says why a source is off**: `(disabled — 3 bad run(s) in a row)`
  when the app gave up on it, plain `(disabled)` when you switched it off
  yourself. The distinction is the whole point: one is yours to re-enable, the
  other is a symptom.
- **A release is checked for completeness before it is called done.** 18.9.1's
  first run published without the `.dmg` (macOS job cancelled with zero steps
  executed) and `bump the cask` was merely skipped — nothing failed.
  `scripts/check-release-assets.sh` asserts all nine artefacts are on the
  release, runs `if: always()`, and `bump-cask` now waits on it, so a half
  release never reaches `brew`.


### Fixed
- **The release `heal` job could not re-run anything.** `release.yml` grants only
  `contents: write`, and `gh run rerun` is an Actions write, so the job that
  exists to recover a dead-runner release would itself have failed with a 403.
  It now carries `permissions: actions: write` (job-scoped, not workflow-wide).
- The headless run never seeded the failure streaks from the config, so "three
  in a row" could not happen across invocations: each `--search` started from
  zero and paid the slow source's full timeout every time.

## [18.9.1] — 2026-11-02

### Added
- **A headless mode: `torrentx --search "slow horses"`.** Same sources, same
  fan-out rules, no window — and the only honest end-to-end hook, because the
  egui window publishes no accessibility tree and ignores injected clicks on
  Wayland. `--json` prints rows, `--sources` lists what a search will hit with
  where each one comes from (`built-in` / `local def` / `jackett`), and
  `--indexer`, `--cat`, `--timeout` and `--limit` narrow it. stderr carries
  per-source rows, per-source timings, `fan-out: 1.28s`, and the **full** failure
  reason — the status line only has room for 40 characters.
- **The status line says who was thin or dead.** Per-source row counts, and a
  hover with every source's rows and time plus each failure's whole exception.
  A fan-out ends when its slowest source does, so the slow one is now nameable.
- **One retry for a source that is merely rate-limited** — HTTP 429/502/503/504,
  or `TooManyRequests` arriving inside a 200 body, which a status check alone
  never sees. 401/403/404 never retry: a walled indexer still costs one attempt.
- **Sources that keep failing switch themselves off** after three consecutive
  connection errors, named in the status line. The streaks persist, so a walled
  source does not earn its three failures again on every launch.

### Changed
- **Dedupe keeps quality variants.** The key carries resolution, source and HDR
  (not codec), so `2160p` no longer collapses into `1080p`: one query went from
  419 raw rows to 344 kept instead of 290.
- **`--search` fans out in parallel**, like the app: 3.07 s → 1.49 s for `dune`,
  where the slowest source alone is 1.9 s. Rows keep target order, so output
  stays deterministic for a script.
- **The search box remembers last session's query** (pre-filled, never re-run).
- Clear button gets its full hit box and a hover fill; the Search button shows
  busy and disabled states with reasons; the indexer picker tags each source
  `built-in`, `local def` or `Jackett`.
- RSS feed errors wrap, toasts wrap at 280 px and keep the whole message on
  hover, and a refused open (no `magnet:` handler) says so instead of doing
  nothing.

### Fixed
- Streak persistence sat below an early return, so it only ran when a source was
  being switched off — a source that failed twice last session restarted at zero.
- The indexer picker refetches Jackett's list when it opens (once per session)
  instead of trusting the on-disk cache: removing an indexer used to need
  `rm ~/.cache/torrentx/indexers-*.xml` and a relaunch before the picker agreed.

## [18.9.0] — 2026-10-30

### Added
- **A macOS build — `TorrentX-<version>-arm64-mac.dmg`.** `TorrentX.app` with an
  `Info.plist`, ad-hoc signed (Apple silicon refuses to start an unsigned
  executable) and packed with `hdiutil` on a `macos-latest` runner. The job mounts
  the dmg it just wrote and runs `--version` from inside it, so the artefact is
  checked rather than assumed; `ci.yml` also compiles macOS on every PR. Not
  notarised — first open needs right-click → Open (`xattr -d com.apple.quarantine`).
- **Homebrew cask.** `brew install --cask chethan62/tap/torrentx`. The tap pins the
  version and sha256 and installs the cask on a macOS runner to prove the pin is
  right, and re-pins itself hourly in case a release slips past.
- **A cask bump the moment a release lands.** Publishing dispatches to the tap, so
  a new version reaches `brew` in minutes instead of up to an hour. Pre-release
  tags (`v18.9.0-rc.1`) are marked as such, so they never become "latest" and
  never reach cask users.


## [18.8.0] — 2026-10-29

### Added
- **Results grouped by infohash.** The same torrent listed by five indexers is now
  one row: the best-seeded copy survives and the Tracker cell reads `knaben +2`
  (hover lists them, the detail panel has an "Also on" line). Exact where the
  name-based merge is not — it joins the same release even when a tracker appends
  its own tag, and it never merges two different torrents that share a title.
  Rows without a magnet or a `btih` pass through untouched. Grouping runs before
  name dedupe, so a merged row keeps the other trackers instead of losing them.
- **Send to qBittorrent.** The row menu and the detail panel hand a magnet to a
  qBittorrent Web API: `qbittorrent_url`, `qbittorrent_user` and
  `qbittorrent_pass` in Settings (an empty URL hides the action). Works with the
  4.x and 5.x API shapes — 4.x answers `200 Ok.` to `auth/login`, 5.x answers
  `204` with an empty body and names the cookie `QBT_SID_<port>` instead of
  `SID`, both handled. Verified against a real qBittorrent 5.3 in a container:
  the magnet lands with the right infohash. Unit tests cover the request shape
  (form encoding of the magnet, `Referer`, session cookie carried to
  `torrents/add`) and the wrong-password path.

## [18.7.1] — 2026-10-28

### Added
- **`.deb` and `.rpm` packages.** The release job builds both with nfpm from the
  same binary the AppImage wraps: `/usr/bin/torrentx`, the desktop entry, the PNG
  and SVG icons, the AppStream metainfo and the licences under
  `/usr/share/doc/torrentx`. Built on the Ubuntu 24.04 runner, so they need
  glibc ≥ 2.39; older distributions keep the AppImage. Verified by installing
  both in `debian:stable` and `fedora:latest` and running `torrentx --version`.

### Changed
- **README rewritten around what the app does**, not around its themes: a
  platform table, a requirements table marking Jackett/`webtorrent-cli`/mpv as
  optional, one install command with the `INSTALL_DIR`/`sudo` cases collapsed,
  a working custom-indexer example, a `curl | sh` caveat and a disclaimer. The
  Android and licence material moved to `docs/android.md` and `docs/licenses.md`.

### Fixed
- **Phone width: the results table now fits the window.** At 412 pt it kept the
  stored desktop column widths, so it overflowed and showed a horizontal
  scrollbar with every title clipped to `Slow Hors…`. Under the 720 pt
  breakpoint it now keeps Name, Seeds and Size fitted to the scroll area (Name
  takes the remainder), drops the Copy and Detail row buttons — a tap on the row
  opens the panel — and the horizontal bar is gone. `phone_col_widths` has a
  test pinning both constraints: no column under `COL_MIN_W` (below that
  `Column::exact` panics inside egui_extras) and the sum never exceeding the
  available width. Under ~326 pt the Actions column gives up its own width first
  (`phone_action_w`), so at 360 pt the header still reads `Actions` instead of
  `Actio`.
- **Android: the app no longer draws under the status bar.** egui-winit publishes
  safe-area insets on iOS only, so on a phone the header sat behind the clock and
  notification icons. The frame now reserves that strip (and the gesture strip at
  the bottom) from `android_inset_top` / `android_inset_bottom` in the config, in
  points: 40 and 16, measured with `dumpsys window` on a 1080x2376 density-480
  device (status bar 120 px, navigation 48 px). Verified on that device: header
  text starts at y=141 px, below the 120 px status bar.

## [18.7.0] — 2026-10-28

### Added
- **Two native sources — searching no longer requires Jackett.** `apibay` (The Pirate Bay's public
  JSON API) and `knaben` (a meta search over ~700 trackers) are built in, on the same fan-out as the
  Jackett indexers: same picker, same tracker column, same dedupe and sort. Measured with Jackett
  pointed at a dead port — apibay answered `ubuntu` in 0.55 s with 88 rows, 82 alive, 339 seeders;
  knaben returned 100 rows in 1.95 s. A native source is one id in the fan-out list (`src/sources.rs`),
  so `fetch_into` dispatches to it before any URL is built. Jackett stays a source, not a requirement.
- **Your own indexers, as files.** A site whose search is already JSON is now one
  small definition in `~/.config/torrentx/indexers/<id>.json` — a URL with a `{q}`
  slot, a dotted path to the rows, and a field map — instead of a patch to the app
  (`src/indexers.rs`). Definitions ride the same fan-out as everything else: picker
  entry, category bucket, tracker column, dedupe, health bands, sort. `magnet` is
  optional when the site returns only an infohash (the magnet is synthesised with
  public trackers, as apibay's rows already were), counts and sizes may arrive as
  numbers or numeric strings, and dates as unix seconds or strings. A definition
  with a built-in's id replaces it; an invalid file is skipped, never guessed at.
  `eztv-api` ships as the worked example (deliberately not `eztv`, which is a
  Jackett indexer id — shadowing it would silently replace Jackett's).
  Measured live with Jackett running: the picker reads `12/15`, `tpb-books` (a
  user definition over apibay's `cat=601`) answers `ubuntu` with 93 rows all
  badged **Books**, and `eztv-api` answers `slow horses` with 100 rows, 75 active,
  604 seeds, all badged **TV**. GUIDE gained a "Your own indexers" section, and the
  "Jackett only" limitation now says Jackett is optional (Prowlarr still unsupported;
  the definition mechanism is JSON-only, so an HTML site still needs Jackett).
- **An Android APK builds from the same source.** `src/main.rs` is now a two-line
  desktop shell over `src/lib.rs` (crate-type `cdylib` + `rlib`), so the identical
  code also links as `libtorrentx.so` for `NativeActivity`. Build with
  `cargo apk build --lib` — the `--lib` is required because cargo-apk rejects a
  package that has both a `bin` and a `cdylib`. Desktop-only pieces (tray, desktop
  notifications, single instance) are `cfg`-gated, the tray/notify crates are
  Android-absent dependencies, the config directory moves to the app's private
  storage (there is no XDG dir on a phone), and TLS moved to rustls with bundled
  Mozilla roots — cross-compiling native-tls would need an OpenSSL for the NDK.
  Release signing is set up through `CARGO_APK_RELEASE_KEYSTORE` /
  `_PASSWORD` (cargo-apk reads those before `Cargo.toml`), so no key or password
  is in the tree; `scripts/build-apk.sh` sources `~/.config/torrentx/signing.env`
  and builds. Measured: release APK **12.7 MB** signed with `CN=TorrentX`
  (SHA-256 `406f42fa…`, `debuggable=false`), debug APK 84.7 MB, both `arm64-v8a`,
  minSdk 26 / targetSdk 34, package `org.chethan.torrentx`, INTERNET permission,
  `android_main` exported.
  **Not run on a device yet** — no phone was reachable (no wireless debugging),
  so install/runtime behaviour is unverified beyond the package being structurally
  valid and signed.
- **Definitions can carry an API key.** `headers` sends fixed headers with every
  request, and a `${VAR}` value is read from the environment at request time — in
  `url` as well as in a header, for sites that take the key as a query parameter.
  A missing variable is an error naming the variable and never its value, so the
  failure is fixable instead of a mystery 401. Substitution is a single forward
  scan: several references in one value work, and an expansion containing `${` is
  not re-expanded (that would be injection, not convenience).
- **Definitions can POST — knaben is now expressible as a file.** `method: "POST"`
  plus a `body` template (and an optional `content_type`, `application/json` by
  default) covers every JSON API that wants a body instead of a query string.
  `{q}` is **JSON-escaped** in a body rather than URL-encoded, so a query
  containing a quote cannot close the string and earn a 422 — the test asserts the
  produced body parses as JSON, not that it looks right. `category_field` reads the
  category from each row (dotted path) instead of pinning one bucket, so a meta
  search that returns films and books in one answer filters like the built-in
  `knaben` does. Measured live: a `knaben-api` POST definition (id kept distinct
  from the built-in) answered `ubuntu` with 100 rows — PC 79 / Books 5 / Other 4 /
  TV 4 / Audio 2 / Movies 2, the same distribution the built-in returns — and
  Movies + `1080p` with the same 30 rows.


### Changed
- **The window reflows at phone width.** Below 720 px the header splits into
  logo / controls / tabs rows, the category and indexer pickers share a row at
  96 px each, the indexer chip joins the Filters row, the filter cells become two
  aligned columns, and the category chips become one side-scrolling strip. The
  filter card folds behind a `Filters` toggle there — at 360x520 the expanded card
  plus the summary and pager left the results table zero usable rows (measured:
  291 results, no row on screen). The detail panel becomes a full-width overlay
  with the table behind it, Settings and the file-chooser windows are capped to
  the screen, and the status bar drops its keyboard-shortcut hint and lists
  failed indexers by count only. Verified at 360x520, 360x800 and 412 px wide,
  with the wide layout unchanged at 864 and 1300 px.

### Fixed
- **A fresh launch reads Jackett's indexer list again.** The fetch was gated on
  `net.indexers.is_empty()`, and seeding that list with the native sources made the
  condition permanently false — so with Jackett healthy and running, the picker showed
  `Indexers 2/2` and no Jackett indexer was searchable until "Refresh list" was clicked.
  The gate now asks about `net.catalogue`, which only the Jackett fetch fills.
- **apibay rows carry their category, and "Movies" no longer means all video.** TPB's numeric
  category was dropped at parse time, so apibay rows had a blank category and a "Movies" search
  (request `cat=200`, which is every video subcategory) listed TV episodes. The number is now
  mapped to the same label shape knaben uses (`205`/`208` → TV, the rest of `2xx` → Movies) and
  `matches_cat` filters on it. Both video buckets request the group rather than a leaf id: asking
  for `205` alone emptied a "TV" + `1080p` search while 57 of the 100 video hits were HD TV shows.
- **The Category picker now narrows the native sources.** It only ever reached Jackett's
  request (`Category[]=`), so with `apibay` or `knaben` selected the picker changed nothing —
  a "Movies" search still listed books and software. Each source now narrows the way it can:
  `apibay` maps the label onto its own numeric category (`Movies` and `TV` both request `200`, the
  whole video group — `205` alone is TV shows only and drops HD TV shows; `Music`→100, `PC Games`→400,
  `Software`→300, `Books`→601, `XXX`→500, `Anime`→All because TPB has no anime category), while
  `knaben` publishes each hit's own category and filters the parsed
  rows on its leading group ("Movies / HD" → Movies, "PC / Games" → PC Games but "PC / Unix"
  → Software); its `categories` request field takes undocumented numeric ids, so it is not
  guessed at. Measured live on knaben: `ubuntu` → Software 79 rows, PC Games 1; `1080p` →
  Movies 30 — each equal to that category's share of the same query's 100 hits. On apibay:
  `ubuntu` → Music 7, the same 7 the API returns for `cat=100`.

  All three sources verified side by side on one build with Jackett live (`10/13` enabled),
  Movies + `1080p`: apibay **43**, knaben **30**, thepiratebay through Jackett **43**; apibay
  TV **57** with dedupe off — every row badged TV — and **55** with it on, because dedupe
  collapses the two releases that page lists twice. Both numbers come from the same 43/57 split.

### Security
- **tokio 1.53.1 → 1.54.1 (RUSTSEC-2026-0386).** `cargo audit` flagged the pinned
  tokio as **unsound**: `AsyncFd::new` and related constructors violate I/O safety
  (`memory-corruption` / `use-after-free` categories, patched in `>= 1.53.3`). It came in
  transitively through `reqwest → hyper → h2`, so the bump is lockfile-only; no API the app
  uses changed. `cargo audit` drops from 5 warnings to 4 — and those four are the
  already-documented unmaintained crates (ttf-parser via egui, zbus_names / zvariant /
  zvariant_derive via accesskit) that deny.toml deliberately ignores.

### Changed
- **A missing seeder count reads "—", not `0`.** Indexers that publish no swarm data at all
  (btdig and other DHT indexes) used to arrive with `seeders: None`, which the table rendered as
  `0` and labelled **DEAD** — a claim about the swarm that the source never made. Those rows now
  show `—` in Seeds, Leechers and Health, and only match the **All** health chip: `Hlth::ok_opt`
  keeps unknown out of every band while a real `Some(0)` still lands in DEAD.
- **The installer warns when it is about to install nowhere useful.** Run as root without
  `INSTALL_DIR` (the `| sudo sh` case), it prints that the file is going to `/root/Applications`
  and suggests `/opt/tx` before downloading.
- **One-command install.** `curl -fsSL .../scripts/install.sh | sh` resolves the latest release,
  verifies the AppImage against the release's `sha256sums.txt` and drops it in `~/Applications`
  (`INSTALL_DIR` overrides). A checksum mismatch aborts before anything is written into place.
- **Every push to `main` now gets a CI verdict.** `cancel-in-progress` applied to every event, so a
  push that landed while the previous run was still building cancelled it: one commit reached `main`
  with UI standards, Test, Clippy, Format, Lock and cargo-deny all skipped (a real clippy failure).
  Cancellation is now limited to pull requests, where the superseded attempt genuinely does not matter.
- **No more grid lines down the results table.** Every column boundary had a permanent
  full-height rule, so the table read as a spreadsheet and the lines ran on past the last row
  into the empty area. A divider is now drawn only while the pointer is on the boundary (1 px
  `sub`) or dragging it (2 px accent, plus the rubber band); the resize cursor is what
  advertises the grab when nothing is drawn. The rule is also clipped to the list itself —
  header through the last row — instead of the whole scroll viewport, so it no longer runs on
  into the empty space under the results. Verified: no divider at rest, `(169,177,214)` line
  on hover at x=600, 2 px accent at 679-680 mid-drag, width persisted 545.45 → 618.18; after
  the clip the hover line and the drag guide both span y 313–501 (header + 171 pt of content),
  not the 615 px viewport.

## [18.6.25] — 2026-10-25

### Added
- **Rubber-band guide while dragging a column divider.** The grabbed divider now lights up in
  the accent colour and a full-height guide line with a grip tab follows the pointer, so it
  is obvious which of several dividers you took hold of. The drag is measured from the press
  point (`press_origin`) instead of the first drag frame, so the guide and the live column
  edge coincide instead of trailing by a few pixels. Verified mid-drag from a screenshot:
  accent run at the pointer x, divider moved, widths persisted on release.

### Fixed
- **The horizontal scrollbar now exists when the columns don't fit.** It was never missing — it
  was egui's default `ScrollStyle::floating()`, which draws a dormant 2 px line in the handle
  colour (this theme sets that to the border colour) that only grows while hovered. A table
  1426 pt wide in a 985 pt viewport therefore looked like it had no scrollbar and could not be
  scrolled sideways at all. The results table now uses solid 6 px bars (HSCROLL_ROOM already
  reserved the space), restored afterwards so the rest of the UI keeps its floating bars.
  Verified live: bar visible at the table bottom, dragging it scrolled the columns (dividers
  795/921/998 → 310/437/514/602/676/764/866) with **no** width written, and a divider drag just
  above the bar still resizes.
  The handle also takes `dim` instead of `surface`, scoped to the bar: measured on every theme,
  `surface`-on-`background` was 1.06:1 (Light) and ~1.1:1 (Latte, Gruvbox Light) — a 6px band
  you cannot see. With `dim` every theme lands between 4.50:1 and 4.66:1 — `Pal::from` heals
  `dim` to at least 4.5:1 against `bg` on all 19 themes (`every_theme_passes_aa_for_all_three_text_tiers`
  already enforces it), so the light and dark themes needed no per-theme colours. The table's own
  widget fills are untouched (surface pixel count in the body identical before/after: 90,265).
- **Column dividers are draggable along their whole line.** The grab band was the 30 px
  header strip only, while the divider was painted top to bottom — so every line below the
  header looked draggable and did nothing. The band now runs to the bottom of the table
  (stopped above the reserved scrollbar room, which is what forced the header-only band).
  Handles also take their x from the header cells' rendered rects instead of the stored
  widths, and a drag scales its delta by stored/rendered so the line tracks the pointer on a
  width-squeezed layout. Verified live: divider at 990 px dragged from 400 px and again from
  520 px down the column, widths persisted both times.
- **Stored column widths load inside the render bounds.** A width saved by an older build
  (Name stretched to 1143) made the first drag jump to the clamp instead of following the
  pointer; `heal_col_widths` clamps on load, with a test.

## [18.6.24] — 2026-10-24

### Added
- **Columns can be reordered.** `Config::col_order` already drove the table, but nothing
  could edit it — the GUIDE listed a fixed order. The Settings → Columns chips now carry
  ◀ ▶ arrows that move a column, saved immediately. Name and Seeds stay pinned (Name owns
  the row's full-cell click layer, Seeds anchors the sort arrow). The reorder writes the
  movable run back into the slots those columns already held, so the saved order stays a
  permutation — a test covers that, and caught the first cut writing lowercase keys where
  `col_order` stores display names (which would have dropped every movable column on
  reload). Verified live: a Tracker swap moved the header to Leech/Name/Seeds/Tracker and
  persisted to `config.json`.
- **Export CSV honours the row ticks.** Ticking rows and pressing "Export CSV" used to write
  the whole filtered view anyway (the GUIDE called that deliberate); now the ticks decide —
  nothing ticked still means every page of the filtered view, so the old behaviour is one
  click away and unchanged when you do not use Select. The toast names the row count.
  Verified live on Kumbalangi Nights (no ticks → header + 2 rows) and pinned by a test for
  the tick/stale-index cases.

### Fixed
- **The UI-scale base follows the monitor.** It was captured once, so moving the window to
  a screen with a different DPI kept the first screen's base. The base now tracks
  `native_pixels_per_point` (measured `Some(1.0)` on this box) and never the value the app
  itself applied — reading that back would fold the user's zoom into its own base and creep
  larger every frame. Test pins both halves; live check: two Ctrl+= presses took the title
  text 12 → 30 px and nothing changed over the next 3 s.


- **A `downloadmeta` that dies without metadata is retried once.** The same magnet
  measured 4 s → file, 1 s → "0 peers", and a 40 s hang within minutes, so a transient
  failure used to surface as "No metadata — the peers are unreachable". The retry runs
  inside the same 30 s budget, is skipped when the listing was cancelled, and waits 700 ms
  first. webtorrent-cli 6 has no timeout/retry flag (`downloadmeta --help`), so the loop
  lives in the app.
- Each attempt gets its own **12 s cap** inside the 30 s budget, so the retry is
  reachable for a magnet that *hangs* instead of exiting. A real 0-peer magnet hangs on
  "fetching torrent metadata from 0 peers"; with one 30 s attempt the budget was spent
  before the retry could run. Measured live: two `downloadmeta` starts 12.71 s apart.
- **The retry now only covers a run that ends early without metadata** ("0 peers", exit 1),
  and attempt 1 keeps the whole 30 s budget. Per-attempt caps were wrong: an 12 s cap cut a
  genuinely slow swarm (timing 108 low-seed magnets gave 5.6–10.0 s successes, one at
  15.9 s, the rest dead), while a hang on a dead swarm gains nothing from being retried.
  Verified with a 17 s fetch: one `downloadmeta`, metadata at 17 s, picker lists the files.
- The two tests that rewrite `PATH` now take a shared lock — they were racing, which made
  `a_metadata_run_that_exits_empty_is_retried_once` fail in a full run.


- Two callers asking for the same torrent's metadata now share **one** fetch
  (per-infohash single flight): the detail pane's listing and a picker click used to
  run `downloadmeta` twice on one magnet, cost 10.2 s instead of 5.2 s and throw the
  first result away. Different torrents still fetch in parallel.
- That shared slot now carries a **lease**: a leader that wedges past 35 s is taken
  over by the next caller instead of owning the slot forever, a waiter gives up
  instead of hanging the picker behind someone else's fetch, and a panicking fetch
  releases the slot (it used to leave every waiter blocked on a condvar nobody
  would notify).
- The leader's `webtorrent downloadmeta` child is **killed when nobody is waiting**:
  the slot counts waiters and the fetch polls a cancel flag, so switching to another
  row stops the old fetch at its next 100 ms tick instead of polling a dead swarm for
  the full 30 s. A killed child never leaves a partial `.torrent` behind as a result.
- The picker's loading row has a **Cancel** button: it abandons the fetch and leaves
  `Cancelled — Retry to list files`, so a slow swarm can be given up on in place. The
  late "no metadata" answer is ignored rather than overwriting the cancelled state.
- **Every dismissal of the detail pane abandons a running listing**: Escape, the ✕,
  Cancel, picking another row, a page change, a filter change, a tab switch and a new
  search all route through `close_detail()` (view changes already went through
  `clear_row_selection`, which now calls it too).
- Any dismissal that kills a listing says so: "Stopped listing files". The toast lives in
  `close_detail()` itself, so Escape, the ✕, Cancel, a row switch, a view change and a
  new search all get it from one place (a spinner vanishing with no word reads as a bug).
  Paging no longer closes the pane itself — it lets the view-signature path do it, so the
  message fires there too.
- Switching rows also says so, and it cannot stack: `toast()` replaces a toast with the
  same text, so six quick switches show one "Stopped listing files", not six.
- Closing the detail pane now finishes while the app is idle: the fade used to freeze
  mid-way because the UI loop parks, so the pane stayed on screen (and kept the table
  narrowed) until the next event. The animation drives its own repaints and the cached
  row is dropped once it reaches zero.


## [18.6.23] — 2026-10-24

### Changed
- **The file list loads when a row is selected, not when you click "Choose
  episode/file…".** The metadata round trip is the whole cost of the picker
  (5.2 s cold on a live swarm; 0.4 s to reuse it), so it now starts while you are
  reading the detail pane — the chooser opens in under 0.4 s, and a cold list is
  ready in 1.7–4.1 s. The loading label counts up instead of claiming "up to 30 s".

### Fixed
- A metadata fetch that finishes under an unexpected filename no longer hands back
  the **previous** pick's `.torrent` (or a 46-byte stub): the fallback only trusts a
  file this run wrote, so the picker cannot list another film's files.
- Only two listings run at a time, so arrowing through results cannot leave a dozen
  `webtorrent` processes each waiting 30 s for peers.


## [18.6.22] — 2026-10-24

### Fixed
- **A failed indexer is named, not counted as "no results".** Jackett's aggregate
  `results?Query=` route answers **200** and reports per-indexer failures inside the
  body (`Indexers[].Error`), which the app never read — so a Cloudflare-blocked tracker
  looked exactly like a tracker with nothing for the query. Those bodies are parsed
  now, the error text is scrubbed of the API key, and the status line ends with
  `· 1 failed: 1337x`. Measured live with 1337x re-enabled: `26 results for "RRR 2022"
  (3.0s) · 1 failed: 1337x`.
- **`"Error": null` no longer breaks a search.** Jackett sends null for a healthy
  indexer; typing the field as `String` made serde reject the whole body, so every
  working indexer came back as an error (caught by the new test before it shipped).

### Added
- `fan_out_records_which_indexer_failed` and `a_null_indexer_error_still_parses` pin
  both behaviours; `scrub_indexer_error` keeps the .NET message to one line and strips
  `apikey=…`.


### Added
- **Catalogue groups in the indexer window.** With 635 unconfigured entries the real
  question is "which one is worth adding", so the catalogue now opens with group chips
  and counts — Popular 8, Anime 6, Indian / Desi 2, Games 2, Books / Audio 4, Music 3 —
  and a chip narrows the list (the filter box narrows it further). A group only lists
  ids Jackett actually returns, so a removed indexer disappears instead of advertising
  a dead name.

  Honest limit: Jackett ships **no Telugu, Tamil or Malayalam indexer** — the only desi
  definitions in its 644-entry catalogue are `desigaane` and `desitorrents-api`. The
  Indian / Desi group says so in the window, because those releases arrive through the
  general trackers (1337x, knaben, TPB) rather than a language-specific one.

## [18.6.21] — 2026-10-24

### Added
- **A Windows artefact is built and published from the tag.** `release.yml` gained a
  `windows-latest` job that builds the MSVC binary with a static CRT (so the zip needs
  no VC++ redistributable), asserts `--version` answers, and packages
  `TorrentX-<ver>-windows-x64.zip` (exe, both licences, a README stating the tray and
  `Play` are Linux-only) plus its own `sha256sums-windows.txt`
  (`scripts/package-windows.ps1`). `windows-native.yml` runs the same packaging step
  on a dispatch, so the zip is provable without cutting a release. The first run
  caught a pre-existing Windows-only build break: `extern "system"` needs `unsafe`
  under Rust 2024, and the workflow's two-command build step had been reporting only
  its last command's exit code, so the failing release build looked green.

## [18.6.20] — 2026-10-24

### Fixed
- **The search bar is on one grid.** Row 1: the field and the Search button are the
  same box (y=64–99, 36 px). Row 2: Category, its 120 px dropdown, Indexer, its 120 px
  dropdown, and `Indexers 9/9` are all 28 px tall on one baseline, with 4 px from a
  label to its control and 12–16 px between groups. `item_spacing.x` is zeroed in both
  rows because egui added its own spacing around every `add_space`, so the same token
  rendered as 12 px in one place and 20 px in another. The combos used to be 115 and
  130 px wide, which pushed every downstream edge out of line.
- **The Search button no longer jumps to a second line.** The search field's width
  came from `available - 505`, a number that had to be re-measured every time a
  control was added beside it; the indexer chip pushed the button onto its own row,
  where it rendered at x=5. The row is now split: the field and a **fixed-width**
  (132 px) Search button on line one, and Category / Indexer / the indexer button on
  line two. Field width is derived from the button, not guessed. Measured: field fill
  spans x=24–1768, the button x=1784–1916 at the same y, window 1920 wide.

### Changed
- **The indexer list is cached on disk for a day.** Every launch fetched Jackett's
  whole `t=indexers` document — 644 entries, 2.34 MB — just to learn which nine are
  configured. It is now read from `~/.cache/torrentx/indexers-<hash>.xml` (hash of
  URL+key, so another Jackett or key cannot inherit a stale list, and the key never
  appears in a path) and refetched when older than 24 h or unparseable. "Refresh
  list" in the indexer window always bypasses it. Measured against a stub server
  serving the real 2.34 MB body: launch 1 = one request + cache written; launch 2 =
  zero requests, chip still `9/9`; "Refresh list" = one request and the cache
  rewritten; a cache aged two days = one request, timestamp refreshed.

## [18.6.19] — 2026-10-24

### Added
- **Indexer catalogue in the chip window.** The app already downloads Jackett's full
  indexer list for `t=indexers` (644 ids, 2.3 MB, ~0.09 s), so the unconfigured ones
  are now listed too — 635 on this install — behind a filter box. Clicking one copies
  its id and opens Jackett's dashboard, which is the only place an indexer can be
  added (every write on `/api/v2.0/indexers*` is behind Jackett's cookie session).
- **The indexer control is a labelled button.** It read `9/9`, which said nothing
  about what it did; it is now `Indexers  9/9`, bordered, tinted when some are off,
  with a tooltip naming enable/disable, add-in-Jackett and the catalogue. Escape
  closes its window.
- **The chip opens a small window, not a menu.** A menu popup closes on the first
  click, which made the checkboxes and the filter field unusable; the window keeps
  its state and its position.
- **The Indexers chip also gets you to Jackett's own dashboard.** Adding an indexer
  needs Jackett's web UI: `/api/v2.0/indexers/*` is UI-session gated (a POST or even
  a DELETE there redirects to `/UI/Login` with a valid API key; the only API-key route
  is the Torznab search/list endpoints), and each indexer wants its own credentials,
  cookies or FlareSolverr. So the popup carries "Add indexer in Jackett…" (opens the
  dashboard) and "Refresh list" (re-reads Jackett's configured indexers without a
  restart). Indexer credentials stay in Jackett, not in TorrentX's config.
- **Indexers can be switched off.** The `N/M` chip next to the Indexer picker opens a
  checklist of the configured indexers; an unticked one is skipped by the "All"
  fan-out (and by the `n/m` counter), so a laggard or a broken tracker stops costing
  every search. The choice is saved immediately to `disabled_indexers` and survives
  restarts. Never fans out over nothing: if the list empties, the first configured
  indexer is kept.

### Fixed
- **Column resizing behaves like a spreadsheet.** The results table used to squeeze
  the `Name` column to absorb a resize (and had no horizontal scroll at all, so wide
  columns were simply clipped). Widths are now owned by the app: dragging a divider in
  the header changes exactly that column and everything to its right shifts, and when
  the columns outgrow the window a horizontal scrollbar appears instead of the trailing
  columns disappearing. Measured: separators `[407, 477, 557, …]` → `[407, 477, 597,
  667, 735, …]` after a +40 drag of the third divider; scrollbar pixel row 813 appears
  only when the sum exceeds the viewport, and dragging it moved the header labels
  +65 px, revealing the scrolled-out `Tracker` column.
- **Column widths are remembered, per column.** Widths are stored keyed by column
  name (`{"name": 754, "size": 152, …}`), so hiding a column in Settings or reordering
  them keeps the rest, and a config written before the field existed simply has no
  keys. Saved once per drag end (`save_cfg` fsyncs — not per frame), clamped to
  60–900 px, NaN discarded.
- **The table still fills a fresh window.** With fixed widths the table ended where
  the columns ended and left a dead gap; `Name` now absorbs the leftover until the
  user resizes it, after which the widths are exactly what was dragged (Excel-like).
- Column dividers are drawn by the app now (egui_extras only paints them on a
  resizable table), so the header keeps its grid lines.



### Changed
- **Dedupe is on by default.** The same release routinely comes back from two
  indexers (TheRARBG and The Pirate Bay, for instance) and both rows took a slot in
  the table. The merge keeps the best-seeded copy; existing configs that pin
  `dedupe: false` keep their choice, and a config without the field now reads as on.

## [18.6.18] — 2026-10-23

### Fixed
- **Dragging a column separator resizes the column again.** Every table cell —
  header and body — puts a full-rect click layer on top (row selection, sort,
  right-click menu). egui_extras registers its resize handle *before* the cell
  content, so that layer covered the divider: the drag selected a row or re-sorted
  the column and the width never changed. The hit rect now stops at the handle band
  (`cell_rect`), which gives the drag back to the table. `Name` stays the column that
  absorbs a resize (it is the table's only remainder), so widening any other column
  makes it narrower by the same amount.

### Changed
- **egui 0.36 → 0.37** (eframe and egui_extras with it). One source change: `Id::new`
  is now an alias for `Id::unique`. `clipboard-win`, pulled in by egui-winit, had to
  move off a yanked release (5.4.1 → 5.4.3). Column resizing is unchanged: 0.37 still
  builds the table without horizontal scrolling, and double-click-to-autosize already
  existed.

## [18.6.17] — 2026-10-23

### Fixed
- **Streamed data no longer accumulates.** webtorrent keeps every piece it
  downloads in `--out`, and nothing ever removed it: one season-pack session left
  **3.1 GB** in `~/.cache/torrentx/stream`, and the next Play then stalled
  re-verifying it. The directory belongs to the single stream the app runs, so it is
  now cleared when a stream stops (off-thread — it can be gigabytes) and once at
  startup, which also cleans up after a crash or a kill.

## [18.6.16] — 2026-10-23

### Fixed
- **The episode/file picker actually lists files.** `webtorrent <src> --select` with no
  index used to print the list and exit; webtorrent-cli 6 ignores it and starts
  DOWNLOADING (measured: a local pack printed "torrent downloaded successfully", and a
  real 546-seeder magnet sat at "verifying existing torrent data" until the 30 s
  deadline — the picker was silently pulling the whole torrent). The list now comes from
  `webtorrent info <torrent>`, which prints JSON and exits.
- **Magnet-only results can be listed at all.** With no Jackett `.torrent` (most
  private/public indexers redirect to a magnet) the app now runs
  `webtorrent downloadmeta` into its own cache and reads that — 14 s on the first
  request, instant afterwards.
- **The picker appears on its own.** The listing thread never woke the UI loop, which
  parks when idle, so the picker only opened once the mouse moved.
- **Play streams into the cache partition, not `/tmp`.** `/tmp` here is a 7.8 GB tmpfs;
  a season pack either filled RAM or stalled re-verifying gigabytes of sparse files.
- **Play passes a free `--port`.** webtorrent's default 8000 was held by a leftover
  WebTorrent, and a squatter there hangs the stream with no player and no error.
- **The cached `.torrent` is keyed on the infohash everywhere**, so Play reuses the file
  the picker fetched instead of paying the metadata round trip again.

### Measured (real swarm, 411-seed season pack, 8 files)
- picker: 8 entries with real names and sizes (cold 14 s, warm 6 s); picking
  "S01E01 - Pilot" showed `…Silence).mkv (1.56 GB)` in the panel; Play opened **mpv in
  0.66 s** from the cached `.torrent` over a free port, and webtorrent reported data
  arriving from 7/10 peers.

## [18.6.15] — 2026-10-23

### Changed
- **One slow tracker no longer defines the search.** The "All" fan-out joins every
  indexer before reporting Done, so a laggard *is* the search duration — and with a
  raised timeout the worst case was two minutes. Each indexer now gets at most 20 s
  in an All search (a single-indexer search still honours the Timeout setting). The
  status line also names the wait: `Searching "x" — 36 so far  2.5s · 8/9 indexers`.
- Default **Timeout** is 30 s (was 45); the field is still 5–120 and now says the
  All-search cap in its tooltip.

### Measured
- Live Jackett, 9 configured indexers, cold queries: 8 answer in ≤1.2 s, `anisource`
  takes 12.3–17.6 s and returns nothing for TV/movie queries. A fresh query showed
  `8/9 indexers` at 2.5 s and finished at 12.65 s with 36 rows — previously that wait
  read as an unexplained `Scanning…`.

## [18.6.14] — 2026-10-23

### Changed
- **The smallest text grew a step.** Settings section headings (CONNECTION /
  DISPLAY / COLUMNS / PLAY WITH), the Category and Indexer labels, the version
  badge and the status-bar key hints were 10–10.5 px — the last tier that still read
  as fine print. They are 11–11.5 px now, and the headings moved out of the dimmest
  colour tier.
- **Settings › DISPLAY is two lines.** Seven groups (Rows, Scale, Page, Updates, At
  login, Cat bar, Accent) on one row read as a dense wall; the toggles now sit on
  their own line.
- The category sub-label under a result name went from `fs − 2.5` to `fs − 1.5` —
  11.5 px at the default size, for a value people actually read.

### Fixed
- **The Search button wrapped onto a second line.** The row's field is
  `available − 505`, and the constants had drifted: after the labels grew, the total
  (`field + chrome`) overflowed by a few pixels, which is all egui needs to wrap the
  button. Re-measured; verified one line with the button ending 15 px inside the
  right padding.

## [18.6.13] — 2026-10-23

### Added
- **A Scale control, so the whole interface can be made bigger.** Settings › DISPLAY
  gets 80 / 90 / 100 / 110 / 125 / 150 % presets, and **Ctrl +** / **Ctrl −** step by
  5 % (Ctrl 0 resets). It is applied as pixels-per-point, so text, rows, icons and
  spacing grow together — the old Font S/M/L buttons only moved body text and left
  the 10 px section labels, chips and toolbar at their fixed sizes. Verified at 160 %
  with results on screen: no clipped tracker names, badges or action icons, and the
  search row still fits on one line.

### Changed
- The Font S/M/L buttons are gone (Scale supersedes them); a saved text size stays
  as the base the scale multiplies.

### Fixed
- Zoom keys count key events rather than `key_pressed`, so several presses in one
  frame (a fast double tap, a held key) no longer collapse into a single step.

## [18.6.12] — 2026-10-23

### Fixed
- **Clicking a past search did nothing.** The recent-searches popup is drawn at the
  end of the search row, but the field's focus-loss handler ran first and closed it
  — and clicking the popup IS a focus loss, so the popup was never drawn in that
  frame and the click never landed. It now stays up when the pointer is inside the
  rect it reported last frame, and still closes on any other focus loss so a click
  meant for a filter cannot silently re-run an entry. The entry sets the query,
  fills the search box and runs the search.
- **The clear button sits inside the field and clears the search.** It used to come
  after the Search button in a wrapping row and fell onto a second line; and it
  cleared only the text, leaving the table and the status line still describing the
  old query. It is now the usual in-field × at the field's right edge, and it drops
  the results, returns to the welcome screen and invalidates any search still in
  flight. Esc uses the same reset.
- Removed-history buttons were laid out on the line below each entry, so every row
  of the popup was double height and misaligned.

## [18.6.11] — 2026-10-23

### Fixed
- **A failed RSS fetch no longer passes for a healthy, empty feed.** The Torznab body
  is now checked before parsing: an HTML login wall or a truncated `<item>` used to
  read to EOF as zero items, so the pill showed a green "ok · 0 items" — indistinguishable
  from a feed that is simply empty. Non-feed bodies report "Jackett did not return an
  RSS feed" (or "malformed"), while a genuinely empty `<channel>` stays a success.
- **A failing feed backs off instead of being retried on every tick.** Each consecutive
  failure doubles the wait before the next attempt (×1, ×2, ×4, ×8, ceiling 30 minutes)
  and a success resets it, so a dead indexer costs a handful of requests a day instead
  of one per interval. At a 2 s interval the pill also oscillated Loading→Error on
  every tick; it now settles on the error.
- **"Choose episode / file…" looked like it did nothing.** The listing can take the
  full 30 s deadline and its only progress line lives in the detail panel, which the
  context-menu item did not open. It now opens the panel, and the line reads
  "Listing files — up to 30 s" beside a spinner instead of "Listing files…" in the
  dimmest text tier.
- **`--version` no longer panics on a Windows release build.** Those binaries are
  GUI-subsystem, so they start with no console and `println!` aborted with
  "failed printing to stdout: The pipe is being closed" (os error 232, exit 101)
  whenever a shell captured the output. `print_cli()` attaches to the parent
  console (kernel32 `AttachConsole`, declared inline — no new dependency) and
  ignores the write error: the version prints in a terminal and exits 0 when
  nothing is listening.
- **A config save cannot come back empty after a crash.** The temp file is written
  through a `File` and `sync_all()`ed, then renamed, then the directory is synced —
  temp+rename alone stops a torn file but not a zero-byte one on ext4
  `data=writeback`.
- **`--minimized` is a round trip, not a one-way door.** The tray's Show/Hide read
  focus as the visibility source, and a hidden window keeps its last focus state, so
  "Show" hid it again. Visibility is tracked explicitly, and the flag is ignored
  entirely when the tray could not be created.

### Added
- **One instance per profile.** Two copies shared `config.json` and each save
  rewrites the whole file, so the second silently clobbered the first one's
  favourites and history (and both polled RSS). A Unix socket beside the config is
  the lock: launching again asks the running copy to show its window and exits
  with a message. A socket left by a crash is reclaimed on the next start, and
  `--config <path>` keeps its own instance.
- **`--minimized`** — start with no window (tray icon and RSS polling only). The
  At login entry now uses it, so logging in no longer opens a window over
  whatever you were doing. On Wayland it starts minimised, since hiding a window
  is impossible there.
- **`windows-native` workflow** — builds the `.exe` natively on a GitHub-hosted
  Windows VM, checks `--version`, and asserts a window titled TorrentX actually
  appears (wgpu adapter, embedded fonts, `%APPDATA%` config). Dispatch-only,
  because it costs ~8 minutes and proves a claim rather than gating every push.
- `tests/cli.rs` spawns the binary and pins `--version` (exact string) and
  `--help` (every flag listed) — the CLI had no automated check on Linux.

### Changed
- **Edition 2024** (rustc 1.97), with the let-chains it unlocks. `gen` is a reserved
  keyword now (the search epoch guard uses `generation`), and `env::set_var` is unsafe.

## [18.6.10] — 2026-10-23

### Fixed
- **The "At login" pill is Linux-only now.** It was compiled on every target but
  writes an XDG autostart file, so on Windows/macOS it was a control that silently
  did nothing. Hidden there rather than left lying (no build ships for either).

## [18.6.9] — 2026-10-23

### Fixed
- **The Jackett API key could appear on screen.** A failed decode printed reqwest's
  error verbatim, which appends ` for url (…&apikey=<KEY>…)` — an HTML login wall
  or a schema change therefore showed the key in the results area, and in any
  screenshot or pasted bug report. Decode errors now use `without_url()` and name
  the likely cause instead, with a test that answers with HTML and asserts the
  message carries neither `apikey` nor the key.
- "At login" is compiled only on Linux (XDG autostart); elsewhere it is absent
  rather than a control that writes a file nothing reads.

### Verified
- Fault-injection pass against the stub (500 / 401 / HTML / 30 s / empty /
  garbage / all-500): every other path already reported a plain-language message.

## [18.6.8] — 2026-10-23

### Added
- **Settings → At login** writes `~/.config/autostart/torrentx.desktop` so the app
  starts with your session and RSS feeds keep polling (no daemon exists, so a
  closed window never polls). The entry names the AppImage, not the temporary
  mount path inside it, and quotes `Exec` for paths with spaces.

### Changed
- CI gains a "Lock convention" step: `if let Ok(..) = X.lock()` and
  `.lock().map(..)` fail the build — both silently drop an update on a poisoned
  mutex.

### Fixed
- **A poisoned state lock no longer strands the UI.** 21 sites used `if let Ok(...)`
  / `.map(..).unwrap_or(0)`, which silently dropped the update: the status stayed
  "Searching" after an error, the result counter read 0 over a populated table,
  and Stop Stream found no child. Every lock now goes through one crate-root
  `lock_or_recover()`; no raw `lock()` remains outside tests.
- Test poisons the search-state mutex and asserts the error still lands.

## [18.6.6] — 2026-10-23

### Fixed
- **Right-click menu works on every column.** The tracking cell was the only
  cell with a full-rect hit layer; the other data cells had one too but never
  handed their response to the menu, so right-clicking Seeds, Size, Health or
  Date did nothing. Actions keeps its own buttons.
- **A panicking worker thread no longer kills the app** — the state mutexes in
  `jackett.rs` and the Settings spinner are locked through `lock_or_recover()`,
  which takes the data out of a poisoned lock instead of panicking again on the
  next search.

### Changed
- GUIDE: named two more limits — Jackett-only endpoints (Prowlarr will not
  connect) and one request per indexer per search (the page buttons slice the
  returned set, they do not fetch more).

## [18.6.5] — 2026-10-22

### Changed
- **Release builds use thin LTO.** Measured on this 8-core machine: an
  edit-rebuild drops from 311.7 s to 262.1 s (−49.6 s, −16 %) for +1.2 MB of
  AppImage (17.3 MB). Time to first painted frame is unchanged (85/97 ms fat vs
  74/100 ms thin, three runs each). `lto = true` goes back if download size ever
  becomes binding. Measurements, method and reproduce commands:
  [`docs/build-performance.md`](docs/build-performance.md).
- **The two 1000-line UI screens are split by concern** — `ui/results.rs`
  1019 → 503 lines and `ui/search.rs` 885 → 483, with the welcome screen,
  detail panel, filter band, recent-searches dropdown and pagination bar in
  their own modules. Pure moves; no behaviour change.

### Added
- **The view logic is tested** — filtering (seed floor, max size, minimum year
  in both ISO and RFC 2822 form, tracker, free text, health bands), sorting
  (every column, both directions, parsed dates, ratio with zero leechers) and
  paging (`All`, partial last page, stale page index, empty set) are now pure
  functions with tests, and `heal_col_order` is covered too. 58 → 62 unit tests.

### Fixed
- **Dual licence shipped properly.** MIT *and* Apache-2.0 texts both travel in
  the AppImage next to the font and icon notices; the licence section is
  readable secondary text at 2.0× and selectable, so it can be copied.
- **Settings is one pill with a wide enough dialog**, and the idle screen says
  when Jackett is unreachable instead of looking empty.
- **The result count, the badge and the table agree** — deduplication runs once
  when results are finalised instead of per frame only.
- **The build script never calls `sudo`** and treats the Windows bundle as
  best-effort, so a Linux build cannot be derailed by a missing cross toolchain.

### Security
- **`deny.toml` licence allow-list wired into CI.** `cargo deny` gates both
  advisories and licences on every push, alongside `cargo audit`.

## [18.6.4] — 2026-10-22

### Added
- **Settings are a floating dialog** — Preferences opens over the workspace and
  no longer reflows it, so the search results stay where you left them.
- **Labelled search pickers** — the category and indexer combos carry visible
  `Category` / `Indexer` labels instead of relying on their contents.

### Changed
- **The table header is the only sort control** — the filter band's duplicate
  "Sort: …" strip is gone; click a header to sort, click again to flip ASC/DESC.
- **Batch selection moved to the right end of the filter row** — Select with
  Copy/All/Clear sits by the results, Health chips keep the left edge.
- **The search row stays on one line**, with the button pinned to the window
  edge, and idle-state recent-search pills are centred.

### Fixed
- **9 RUSTSEC advisories cleared** by lockfile-only dependency bumps: `rustls`
  0.23.46, `rustls-webpki` 0.103.16, `quinn-proto` 0.11.18, `webpki-root-certs`
  1.0.10, and `chacha20` 0.10.2 (0.10.1 was yanked). `cargo audit` now reports
  0 vulnerabilities. Four unmaintained-crate warnings remain (`ttf-parser` via
  `egui`; `zbus_names`/`zvariant`/`zvariant_derive` via `accesskit`) — no patched
  release exists, so clearing them needs an upstream major bump.

## [18.6.3] — 2026-10-22

### Added
- **Design tokens module** (`src/ui/tokens.rs`) — one source of truth for spacing,
  radii, icon sizes and the selected-row accent, replacing literals scattered
  across the widgets.
- **`scripts/ui-standards.sh`** — a CI gate that fails the build when a widget
  hardcodes a spacing, radius or icon-size value instead of using a token.
- **Filled star for saved results** — a saved row is now visibly distinct at a
  glance instead of sharing the outline icon with unsaved ones.
- **Dedicated sort arrows** — `SortAsc`/`SortDesc` replace the recycled
  ArrowUp/ArrowDown glyphs, so a sort indicator no longer reads as navigation.
- **Accent focus ring** — keyboard focus is drawn as a ring in the accent colour.
- **Selected-row accent bar** — the active row carries a bar on its leading edge.

### Changed
- **Spacing, radii and icon sizes unified** — a 4 px grid, 3 radii and 4 icon
  sizes; cell insets follow the grid instead of per-widget padding.
- **Header tabs are one clickable pill** (icon included) rather than an icon and
  a separate label hit target.
- **Row hover is instant and pointer-driven** — it follows the pointer instead of
  fading in behind it.
- **Icons repinned to Lucide 1.61** and the `.torrent`/Play path from 18.6.2 is
  unchanged.

### Fixed
- **WCAG AA contrast in all 19 themes.** Dim/secondary text measured 1.9–3.4:1
  against its background (One Dark's `sub` was 3.98:1) — all below the 4.5:1 AA
  floor for body text. `src/themes.rs` now clamps every theme's muted tones to AA
  at load time, so a theme added later cannot regress below it.

## [18.6.2] — 2026-10-22

### Changed
- **Play starts from the result's `.torrent`, not the magnet.** Jackett already
  caches the torrent file for results that carry a link, so webtorrent gets the
  file names immediately instead of waiting for a metadata round trip: mpv
  opened in 1.0 s vs 3.0 s on a real swarm, and the episode picker now lists
  files on swarms that never hand out metadata.

## [18.6.1] — 2026-10-22

### Fixed
- **Tracker column no longer truncates** — 84 px -> 104 px, so names like
  "The Pirate Bay" fit instead of rendering as "The Pirat…".
- **"Actions" header right-aligned** over its icon buttons (it was stranded on
  the left edge of a right-aligned column).
- **Health filter chips are colour-coded** (Hot/Good green, Slow/Dying yellow,
  Dead red) instead of uniformly grey.

### Changed
- **Search results arrive as each indexer answers.** A search used to be one
  aggregate Jackett request that waited for the slowest tracker before showing
  anything. It now fans out one request per configured indexer and appends each
  answer as it lands, so the first page is usable while the rest is still
  scanning. One chosen indexer is still a single request; a tracker that fails
  does not hide the others (the error only shows if every one failed).
- **One status line while scanning** — the status bar now reads
  `Searching "q" — 127 so far  2.4s`; the extra banner row above the table is
  gone, so the layout no longer jumps when the last indexer lands.
- **Icon stroke weight unified** at 2.0 across all 21 SVGs (8 were 2.4).

## [18.6.0] — 2026-10-22

### Added
- **Episode picker for multi-file torrents.** Direct play streamed a pack's largest
  file and nothing else, so a season pack gave you whichever episode happened to be
  biggest. The detail panel now lists the torrent's files (index, name, size) in a
  filterable chooser, and Play passes `--select <index>`. "Largest file (default)"
  restores webtorrent's behaviour; the list needs peers (it comes from torrent
  metadata) and reports that when the swarm is unreachable.
- **Stop stream** in the detail panel while a stream is running; the button only
  appears when a streamer we started is still alive.

## [18.5.1] — 2026-10-22

### Fixed
- **A silent Play gave no way to diagnose it.** The streamer's output went to
  `/dev/null`, so when no player window appeared the user saw nothing — and the one
  line that explains it (webtorrent's `Peers: 0/0`) was discarded. Output now goes to
  `~/.cache/torrentx/webtorrent.log`, GUIDE's troubleshooting covers "nothing plays",
  and the spawn test asserts the redirect (reverting to `Stdio::null()` fails it).

## [18.5.0] — 2026-10-22

### Fixed
- **Korean titles rendered as □□□□.** The embedded font was Noto Sans CJK **JP**,
  which has Han and kana but no Hangul, while the README promised "CJK torrent titles".
  A Hangul subset (11,172 syllables + jamo, 1.1 MB) is now embedded next to it and
  registered as a second per-character fallback, and a unit test asserts every promised
  script resolves to a real glyph (a wrong face fails the test instead of a screenshot).
- **The font notice raised a licence doubt it could not settle.** It instructed the
  reader to rename the subset "if Google's notice for this face reserves 'Noto'". The
  face declares no Reserved Font Name (its copyright string is only
  "© 2014-2021 Adobe"), and the upstream Noto Sans CJK licence is the plain OFL with no
  reserved name either — so OFL condition 3 does not apply and the family name stays.
  The notice now records that evidence and the exact pyftsubset commands.
- **RSS dates rendered as "Tue, 07 Ma".** Jackett's torznab `pubDate` is RFC 2822
  (`Tue, 07 May 2024 10:20:30 +0000`), but `time_ago` only parsed RFC 3339, so every
  RSS row (and the item detail panel) fell back to chopping the first 10 bytes of the
  raw string. RFC 2822 is now parsed.
- **RSS items wrapped in CDATA disappeared.** quick-xml reports `<![CDATA[…]]>` as
  `Event::CData`, not `Event::Text`; the feed parser ignored it, so such items parsed
  with an empty title and were dropped as invalid. CDATA content is now accumulated
  like text.
- **RSS deduplication merged different episodes.** The feed list still keyed on
  `normalize(title)` (first four words), the exact heuristic fixed for search results
  in 18.4.1 — so episodes 1177/1178 or two films sharing an opening collapsed into
  one row. RSS now uses the same content-marker `dedupe_key` (guid when present) and
  keeps the best-seeded copy in feed order.

### Added
- **Direct play.** A **Play** button in the detail panel (and `P`) streams a result's
  largest file to mpv or vlc through `webtorrent-cli`, without waiting for the whole
  torrent — seeking works because webtorrent serves the file over localhost HTTP with
  range requests. The player is chosen in **Settings → Play with**; a second Play
  replaces the first stream and quitting the app stops it. Missing `webtorrent-cli` is
  reported as an actionable toast, not a silent failure.

### Changed
- **Embedded CJK font data shrank by 3.2 MB** (9.23 MB → 6.03 MB: JP 4.90 MB +
  KR 1.13 MB). The subsets drop vertical-layout tables and hinting, which egui never
  uses, so the shipped bytes track what the app renders.

## [18.4.1] — 2026-09-15

### Fixed
- **Deduplication was hiding real results.** The key was `normalize(title)` — the first
  four words once quality noise is stripped — so different releases sharing an opening
  collapsed into one row and only the best-seeded survived. Measured against live
  Jackett output:
  - `One Piece Episode of East Blue (2017)`, `… Sabo (2015)` and `… Skypiea (2018)` —
    three different films, one visible row;
  - episodes **1177 and 1178** merged; episodes **227-259, 260-292 and 293-325** merged;
  - `ubuntu 22.04.3` merged with `ubuntu 23.10`.

  That sample had 12 such merges out of 382 results, and 10 out of 141 for `ubuntu`.
  The key is now the same normalised title **plus content markers** — episode numbers in
  any of their usual forms (`s02e07`, `ep1178`, `1x02`, bare `1177`), years, and other
  numbers that are not encoding — so those cases separate (0 wrong merges in both
  samples) while the same release in another encoding still collapses.

  Resolutions and codec numbers (`1080`, `720`, `264`, `265`, …) are explicitly
  excluded from the markers, because they differ between two copies of the *same*
  release and must not split them.

## [18.4.0] — 2026-09-15

### Added
- **Settings can start a local Jackett for you.** No more installing and running one
  by hand: if nothing answers at the configured URL, the button starts the Jackett
  copy already on your machine, or — with a single click — downloads the official
  build once into `~/.local/share/torrentx`. It waits for it to come up, fills in the
  URL, and reads the generated API key from Jackett's own `ServerConfig.json`. It
  binds localhost only, reuses your existing Jackett config when there is one (so
  your indexers come with it), and is stopped when the app exits — the app only ever
  kills the instance it started itself.
  Jackett is deliberately **not** bundled: 48MB packed / 116MB unpacked and GPL-2.0
  against this MIT app, and an AppImage payload is a read-only squashfs that Jackett
  could never update itself from.
- An **Open Jackett** button beside it, for adding indexers in Jackett's own page.

### Changed
- The "cannot reach Jackett" message now points at Settings → Start Jackett before
  falling back to the systemd command.

## [18.3.1] — 2026-09-15

### Fixed
- **Scroll-list rows gave their clicks to the wrong row — 18.3.0's fix for this was
  incomplete.** `ui.max_rect()` is the *available* rect, not the row's rect: inside a
  Frame inside a ScrollArea it reaches the bottom of the list, so **every** row's
  click layer covered every later row as well. egui settles a hit on the last layer
  registered, so:
  - the Favorites list still opened the **last** favourite's magnet when you clicked
    any row (18.3.0 only moved the layer inside the frame, which shortened it but did
    not make the layers disjoint), and its Magnet/Download/Remove buttons only worked
    on the last row;
  - the RSS feed list selected the **last** feed on any click, and the selected
    feed's Refresh/Edit/Delete buttons never fired unless it happened to be the last
    feed.

  Rows now allocate their own band up front and draw into it, so the layers are
  disjoint *and* the row's own buttons still win their clicks. Regression-tested:
  `tests/row_hit_bands.rs` asserts disjoint bands, correct routing and that an inner
  button receives its click — and asserts that the previous pattern *fails* those
  same expectations, so the test cannot silently stop covering the bug.

## [18.3.0] — 2026-09-14

### Changed
- **The app no longer uses GTK at all.** The tray now uses `tray-icon`'s `ksni`
  backend, which publishes the StatusNotifierItem straight over D-Bus. 45
  packages left the dependency graph (all 20 gtk-family crates gone), there is no
  `libgtk`/`libappindicator` runtime requirement, and the security advisory
  against `glib 0.18.5` is gone with it. Cost: +1.19 MB in the binary.
- On Wayland the tray item reads **Minimize**, not "Show / Hide": a Wayland client
  cannot un-minimize itself, so the old label promised something the platform
  refuses to do. Documented in README/GUIDE.
- `quick-xml` 0.41 → 0.42 (parser API migration).

### Fixed
- **The tray item had a different identity on every launch.** Its SNI `Id` defaulted
  to `"<pid>-<n>"`, but the spec says `Id` is how the host identifies an item across
  sessions — it is what per-item placement state is keyed on. It is now the stable
  `"torrentx"`.
- **The tray icon was effectively invisible on a dark panel.** It was a
  near-black tile with thin strokes; measured in the panel it rendered as dim
  slate with no trace of the icon colour, because the tile merged into the panel
  once Plasma scaled 32px down to tray size. It is now a transparent-background
  glyph with bold, bright strokes.
- **Tray menu actions did nothing until you clicked the window.** The app only
  repainted while a search was running, so menu events — including Quit — sat
  unprocessed while idle. Tray events now wake the UI.
- **RSS feeds never auto-refreshed while the app was idle.** The refresh timer was
  polled from the UI loop without scheduling a repaint, so a 5-second interval
  produced zero fetches in 35 seconds; feeds only updated after some input event.
  Now 8 fetches in 35 seconds, exactly on schedule.
- **Favorites: clicking a row opened the wrong torrent.** The row click layer
  covered the entire list viewport, so egui delivered every click to the last row:
  clicking the first favorite opened the *last* one's magnet, and the per-row
  Download/Remove buttons were dead on every row but the last.
- Row selection survived sorting, filtering and paging, so the highlight — and
  F/Enter/M plus "Copy N magnets" — could act on a different torrent than the one
  you picked. Selection is now dropped when the view changes.
- Escape cleared the search query while an RSS panel was open, and fired while
  typing in a filter field.
- **The Jackett API key appeared in error messages.** reqwest's error text appends
  the request URL, so an unreachable Jackett printed your key on screen.
- **An unreadable config was silently replaced by defaults**, destroying
  favorites, history and the API key. It is now copied to
  `config.json.corrupt-<timestamp>` beside the config before defaults are used,
  with a message in the UI, and saves are atomic (temp file + rename).
- Settings: numeric fields mangled typed values (typing `10` landed on 50) and the
  Save button reported "Settings saved" even when the write failed.
- Settings: a padded Jackett URL passed validation and then failed every request;
  a custom accent colour was discarded unless you clicked Done.
- Magnet links with `dn=` before `xt=urn:btih:` were rejected, hiding the
  copy/open buttons on valid links; BitTorrent v2 (`urn:btmh:`) magnets are
  recognised now too.
- URL validation accepted `http://`, `http://:9117` and `http:///api`.
- **Deduplication kept whichever tracker answered first** rather than the
  best-seeded copy, so a 1-seeder row could survive while a 900-seeder copy was
  discarded. It now keeps the best-seeded copy per title.
- Date sorting compared raw strings, which is wrong even within one format
  ("07 May" sorts before "12 Apr"); dates are parsed now.
- The health filter chip **DEAD** also selected rows badged **DYING**; there is a
  separate DYING chip, and a test pins the chips to the row badges.
- A partial column order hid columns permanently — their Settings toggles flipped
  and nothing appeared.
- The search-history dropdown listed 10 of the 20 stored entries.
- "Search complete" notifications fired even while the window was focused.
- Deleting an RSS feed left the item panel showing a different feed's item.
- Category-bar toggle appeared twice, so the second click undid the first.

### Internal
- CI: `Cargo.lock` is committed and used for the cargo cache key, the workflow
  has read-only permissions and concurrency cancellation, and dependabot no longer
  has to be told to ignore gtk.
- Real-feed parser tests added against live Torznab output (175 items, HTML
  entities, attribute coverage).

## [18.2.2] — 2026-08-30

### Fixed
- **Actions column clipped off-screen** (search + RSS tabs): at narrow window
  widths the fixed columns plus the Actions icon buttons exceeded the table
  viewport. egui_extras hardcodes horizontal scroll OFF inside tables, so the
  buttons were pushed past the right edge — unreachable. The search results
  table is now wrapped in a both-axis scroll area (narrow windows scroll
  horizontally), and the RSS Title remainder column is non-resizable so it
  re-fills after resize (regression-tested offscreen).

## [18.2.1] — 2026-08-30

### Fixed
- **Results table dead space**: after a window resize/maximize, the table
  ended early and left a large empty band after the Actions column. The Name
  remainder column is now non-resizable, so egui re-computes it every frame
  to fill the window (regression-tested via offscreen render).
- **Settings Save button**: right-aligned on its own row — no more orphaned
  button floating mid-panel on wide windows.

## [18.2.0] — 2026-08-25

### Fixed
- **Search race**: a slow older search could overwrite a newer one's results;
  stale threads are now discarded via a per-search epoch
- **Ctrl+A / Ctrl+C hijack**: shortcuts no longer fire while a text field has
  focus (select-all works in inputs again; clipboard isn't clobbered)
- **Software-GL fallback**: the retry now actually lands on Mesa software GL
  (`WGPU_BACKEND=opengl` + low power pref — eframe 0.36 defaults to wgpu)
- **Indexer list**: re-fetches when Jackett URL/key changes; retries 60 s
  after a failed attempt instead of never (e.g. Jackett still booting)
- **CSV injection**: exported cells beginning with `= + - @` tab/CR are
  neutralized so spreadsheet apps don't execute them
- **URL safety**: indexer-supplied links/details are scheme-checked
  (http/https/magnet only) before opening
- **RSS titles**: HTML entities (`&ldquo;` …) decode correctly under
  quick-xml 0.41's split-event model; numeric refs resolve, unknown refs
  stay literal
- CI: install `libxdo-dev` (lld hard-fails without it); rustfmt gate is
  now blocking

### Added
- Window-size persistence (restored on launch, throttled writes)
- Last-active tab restored across restarts
- Update-check opt-out in Settings
- Anonymous per-install ID (UUID v4) in About — click to copy, for bug reports
- Credits, platform/build info, and link buttons in the About tab
- CSV export feedback toast (filename on success, error on failure)
- User guide (`GUIDE.md`), bug-report & feature templates, dependabot,
  automated release workflow (binary + AppImage + sha256sums per tag)

### Changed
- Performance: one filter/sort pass per frame shared by all consumers;
  results shared via `Arc` (refcount bumps instead of deep copies);
  per-frame `Config` clone removed from the table hot path
- Dependencies: reqwest 0.13, quick-xml 0.41, tray-icon 0.24

## [18.1.5] — 2026-08-22

- SVG-only controls and data typography finished

## [18.1.4] — 2026-08-22

- Replaced all remaining font glyphs with Lucide SVG icons

## [18.1.3] — 2026-08-21

- HTML entity decoding in titles + design-review fixes

## [18.1.2] — 2026-08-21

- Full-row clickability on favorites; headless click-registration tests

## [18.1.1] — 2026-08-21

- First public release: Jackett/Torznab search, 19 themes, filters, sorting,
  favorites, RSS feeds, batch magnets, CSV export, tray, update checker

[18.18.0]: https://github.com/chethan62/torrentx/releases/tag/v18.18.0
[18.17.0]: https://github.com/chethan62/torrentx/releases/tag/v18.17.0
[18.16.0]: https://github.com/chethan62/torrentx/releases/tag/v18.16.0
[18.15.0]: https://github.com/chethan62/torrentx/releases/tag/v18.15.0
[18.14.0]: https://github.com/chethan62/torrentx/releases/tag/v18.14.0
[18.13.1]: https://github.com/chethan62/torrentx/releases/tag/v18.13.1
[18.13.0]: https://github.com/chethan62/torrentx/releases/tag/v18.13.0
[18.12.0]: https://github.com/chethan62/torrentx/releases/tag/v18.12.0
[18.11.0]: https://github.com/chethan62/torrentx/releases/tag/v18.11.0
[18.10.0]: https://github.com/chethan62/torrentx/releases/tag/v18.10.0
[18.9.2]: https://github.com/chethan62/torrentx/releases/tag/v18.9.2
[18.9.1]: https://github.com/chethan62/torrentx/releases/tag/v18.9.1
[18.9.0]: https://github.com/chethan62/torrentx/releases/tag/v18.9.0
[18.8.0]: https://github.com/chethan62/torrentx/releases/tag/v18.8.0
[18.7.1]: https://github.com/chethan62/torrentx/releases/tag/v18.7.1
[18.7.0]: https://github.com/chethan62/torrentx/releases/tag/v18.7.0
[18.6.25]: https://github.com/chethan62/torrentx/releases/tag/v18.6.25
[18.6.24]: https://github.com/chethan62/torrentx/releases/tag/v18.6.24
[18.6.23]: https://github.com/chethan62/torrentx/releases/tag/v18.6.23
[18.6.22]: https://github.com/chethan62/torrentx/releases/tag/v18.6.22
[18.6.21]: https://github.com/chethan62/torrentx/releases/tag/v18.6.21
[18.6.20]: https://github.com/chethan62/torrentx/releases/tag/v18.6.20
[18.6.19]: https://github.com/chethan62/torrentx/releases/tag/v18.6.19
[18.6.18]: https://github.com/chethan62/torrentx/releases/tag/v18.6.18
[18.6.17]: https://github.com/chethan62/torrentx/releases/tag/v18.6.17
[18.6.16]: https://github.com/chethan62/torrentx/releases/tag/v18.6.16
[18.6.15]: https://github.com/chethan62/torrentx/releases/tag/v18.6.15
[18.6.14]: https://github.com/chethan62/torrentx/releases/tag/v18.6.14
[18.6.13]: https://github.com/chethan62/torrentx/releases/tag/v18.6.13
[18.6.12]: https://github.com/chethan62/torrentx/releases/tag/v18.6.12
[18.6.11]: https://github.com/chethan62/torrentx/releases/tag/v18.6.11
[18.6.10]: https://github.com/chethan62/torrentx/releases/tag/v18.6.10
[18.6.9]: https://github.com/chethan62/torrentx/releases/tag/v18.6.9
[18.6.8]: https://github.com/chethan62/torrentx/releases/tag/v18.6.8
[18.6.6]: https://github.com/chethan62/torrentx/releases/tag/v18.6.6
[18.6.5]: https://github.com/chethan62/torrentx/releases/tag/v18.6.5
[18.6.4]: https://github.com/chethan62/torrentx/releases/tag/v18.6.4
[18.6.3]: https://github.com/chethan62/torrentx/releases/tag/v18.6.3
[18.6.2]: https://github.com/chethan62/torrentx/releases/tag/v18.6.2
[18.6.1]: https://github.com/chethan62/torrentx/releases/tag/v18.6.1
[18.6.0]: https://github.com/chethan62/torrentx/releases/tag/v18.6.0
[18.5.1]: https://github.com/chethan62/torrentx/releases/tag/v18.5.1
[18.5.0]: https://github.com/chethan62/torrentx/releases/tag/v18.5.0
[18.4.1]: https://github.com/chethan62/torrentx/releases/tag/v18.4.1
[18.4.0]: https://github.com/chethan62/torrentx/releases/tag/v18.4.0
[18.3.1]: https://github.com/chethan62/torrentx/releases/tag/v18.3.1
[18.3.0]: https://github.com/chethan62/torrentx/releases/tag/v18.3.0
[18.2.2]: https://github.com/chethan62/torrentx/releases/tag/v18.2.2
[18.2.1]: https://github.com/chethan62/torrentx/releases/tag/v18.2.1
[18.2.0]: https://github.com/chethan62/torrentx/releases/tag/v18.2.0
[18.1.5]: https://github.com/chethan62/torrentx/releases/tag/v18.1.5
[18.1.4]: https://github.com/chethan62/torrentx/releases/tag/v18.1.4
[18.1.3]: https://github.com/chethan62/torrentx/releases/tag/v18.1.3
[18.1.2]: https://github.com/chethan62/torrentx/releases/tag/v18.1.2
[18.1.1]: https://github.com/chethan62/torrentx/releases/tag/v18.1.1
