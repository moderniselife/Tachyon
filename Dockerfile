# syntax=docker/dockerfile:1

# ---- Web app: web/dist --------------------------------------------------------
FROM node:22-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

# ---- Rust: dependency layer cached by cargo-chef, then the tachyon binary ------
FROM rust:1-bookworm AS chef
RUN cargo install cargo-chef --locked
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
# Compiles every dependency of the tachyon binary. Only changes to Cargo.toml/Cargo.lock rerun it.
RUN cargo chef cook --release --package tachyon --recipe-path recipe.json
COPY . .
RUN cargo build --release --package tachyon \
 && strip target/release/tachyon

# ---- Runtime -----------------------------------------------------------------
FROM debian:bookworm-slim AS runtime
# curl is for the HEALTHCHECK; ffmpeg is used for probing and transcoding.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates ffmpeg curl \
 && rm -rf /var/lib/apt/lists/*

RUN groupadd --system tachyon \
 && useradd --system --gid tachyon --home-dir /nonexistent --shell /usr/sbin/nologin tachyon \
 && mkdir -p /config /cache /app/web \
 && chown tachyon:tachyon /config /cache

# YouTube: yt-dlp needs a JavaScript runtime for YouTube's player code (yt-dlp itself is
# downloaded into /cache/tools at runtime and kept up to date).
COPY --from=denoland/deno:bin /deno /usr/local/bin/deno
COPY --from=builder /src/target/release/tachyon /usr/local/bin/tachyon
COPY --from=web /src/web/dist /app/web

WORKDIR /app
USER tachyon
# The admin panel shows the matching upgrade command (docker compose pull).
ENV TACHYON_INSTALL_METHOD=docker

# /config holds tachyon.toml; /cache holds the open-index cache.
VOLUME ["/config", "/cache"]
EXPOSE 8790

# Probes port 8790 on loopback. If listen is changed to another port, change this check too.
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8790/health || exit 1

ENTRYPOINT ["tachyon","-c","/config/tachyon.toml","serve"]
