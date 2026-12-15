# TorrentX container image — headless CLI use (--search, --sources, --json).
# The GUI needs a display and is not the point of the image.
# Built per-arch on native runners (linux/amd64 and linux/arm64) by
# .github/workflows/docker.yml, then merged into one multi-arch manifest.

FROM rust:1-slim-bookworm AS build
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      cmake libxkbcommon-dev libasound2-dev \
      libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
      libxcb1-dev libssl-dev pkg-config \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/torrentx /usr/local/bin/torrentx
COPY LICENSE-MIT LICENSE-APACHE /usr/share/doc/torrentx/
# The config (and any user indexers) live under XDG_CONFIG_HOME; mount /config
# to keep them across runs.
ENV XDG_CONFIG_HOME=/config
VOLUME ["/config"]
ENTRYPOINT ["torrentx"]
