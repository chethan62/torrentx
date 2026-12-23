# Cardigann fixtures

- `1337x.yml` — Jackett `src/Jackett.Common/Definitions/1337x.yml` (GPL-2.0, fetched as test data, not bundled in the app).
- `1337x-search-ubuntu.html` — real `1337x.to/search/ubuntu/1/` results page, 20 rows, from the
  Wayback snapshot `20241224024639` (`web.archive.org/web/20241224024639id_/...`). The live site is
  Cloudflare-gated on this host (403 challenge / IPv4 resets), so the snapshot is the fixture source.

- `thepiratebay.yml` + `thepiratebay-apibay-ubuntu.json` — TPB definition and a live `apibay.org/q.php?q=ubuntu&cat=` response (100 rows), fetched 2026-12-22. `apibay.org` is the definition's default `apiurl`; `thepiratebay.org` itself resets on this network.
- `yts.yml` + `yts-matrix.json` — YTS definition and a live `movies-api.accel.li/api/v2/list_movies.json?query_term=matrix` response (3 movies, 2 torrents in the first), fetched 2026-12-22. Rows use `attribute: torrents` + `multiple: true` and fields reach the parent movie with `..`.
- `52bt.yml` + `52bt-address-page.html` + `52bt-ubuntu.html` — 52bt definition, its rotating address page (inlined JS `CONFIG` + FNV-1a/xorshift subdomain generator), and a real search page fetched over Tor (the site's Cloudflare zone IP-bans this network).
