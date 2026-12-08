# Tachyon

Tachyon is a media server for very large libraries (aiming at 10 PB and millions of files) whose
files mostly live on remote sources: debrid services, WebDAV servers, rclone mounts and plain
local disks. It keeps a catalog in Postgres, caches the parts of each file a player reads to
open it, and streams the rest with read-ahead, so any title starts quickly however far away its
file is. It serves a web app and a client API, and the native apps are in progress.

**Status:** pre-release. Phase 0 (fast starts) is proven and the catalog, API and web app are
running. The [roadmap](docs/roadmap.md) lists what is done and what is queued. The
[Phase 0 notes](docs/phase0.md) and the [design doc](https://claude.ai/artifact/HybguWPHTLKzi24fwcJdg9)
describe the core bet.

## How it starts a title fast

A player opening a video reads several scattered parts of the file before the first frame: the
header, the seek index (often at the end), then the first media. On a source that takes 2-9 s
per request, those reads are most of the wait. Tachyon keeps each file's **open index** (just
the parts a player reads to open it, usually 30 KB to 8 MB) on local disk, plus a **start
chunk** of media for titles likely to be played next, and streams the rest from the source
with parallel read-ahead.

Measured on a 3,434-file anime library on a WebDAV server answering in about 5 s per request:

| How the file was read | First frame |
| --- | --- |
| rclone/FUSE mount (how Plex reads it today) | 0.2-60 s, typically about 20 s |
| Tachyon, open index cached | 4.1-7.9 s |
| Tachyon, open index + start chunk cached | **0.11-0.16 s** |

## What works today

From the [roadmap](docs/roadmap.md):

- **Streaming:** range streaming from HTTP (WebDAV, debrid) and local sources, with read-ahead
  and per-source connection budgets. Open-index cache for MKV and MP4, with start chunks sized
  in seconds.
- **Catalog:** a Postgres catalog of files and titles. 420k files were ingested in under a
  minute. A release-name parser extracts title, year, season/episode, resolution, codec, HDR,
  audio and release group.
- **Client API and auth:** API v1 with tokens, profiles, first-run setup, and token-gated
  streams for LAN use.
- **Web app:** home, libraries, title pages, search, a player and a TV mode.
- **In progress:** metadata from Plex migration and TMDB, transcoding and subtitles, the
  Android phone and TV apps, and the indexer for the whole library.

## Quick start with Docker Compose

Requires Docker with the Compose plugin.

```
cd deploy
mkdir -p config && cp tachyon.example.toml config/tachyon.toml
cp .env.example .env
# Edit config/tachyon.toml: sources, token_key and the database password.
# Set POSTGRES_PASSWORD in .env to the same password.
docker compose up -d --build
```

Open <http://localhost:8790> and create the first user. Any player that takes a URL can play
`http://host:8790/stream/<source>/<path>`.

The compose file runs Postgres 17 with a health check and a named volume, and Tachyon
with `/config` (read-only) and `/cache` volumes. For bare-metal installs, see
[deploy/tachyon.service](deploy/tachyon.service).

## Configuration

Tachyon reads a TOML file (`tachyon -c <file> serve`, default `tachyon.toml`; the
`TACHYON_CONFIG` variable also sets it). [deploy/tachyon.example.toml](deploy/tachyon.example.toml)
documents every key.

| Key | Default | What it does |
| --- | --- | --- |
| `listen` | `0.0.0.0:8790` | Address to bind. |
| `cache_dir` | (required) | Directory for cached open indexes (about 1 MB per file). |
| `segment_mb` | `8` | Read-ahead segment size, in MB. |
| `prefetch_segments` | `4` | Segments fetched ahead of the one being read. |
| `parallel_per_stream` | `3` | Connections one stream may use at once. |
| `start_chunk_mb` | `0` | Media bytes after each header cached with its index. `0` caches the index only. |
| `start_chunk_seconds` | off | Alternative to `start_chunk_mb`: seconds of media, sized from each file's bitrate. Takes precedence when set. |
| `auto_index` | `true` | Build a file's index in the background the first time it is opened. |
| `database_url` | off | Postgres URL. Setting it enables the client API (`/api/v1`), the web app and token-gated streams. |
| `token_key` | off | Secret for signing API tokens. Required with `database_url`. |
| `token_days` | `90` | API token lifetime, in days. |
| `web_dir` | off | Built web app (`web/dist`), served at `/` with SPA fallback. |
| `sources` | (required) | List of sources (below). |

Each `[[sources]]` entry:

| Key | Default | What it does |
| --- | --- | --- |
| `name` | (required) | Name used in stream URLs (`/stream/<name>/<path>`). |
| `kind` | `"http"` | `"http"` (WebDAV or HTTP server, optional `user`/`password`) or `"local"` (a folder). |
| `base_url` | (http) | Base URL that every path is appended to. |
| `root` | (local) | Folder that paths are relative to, for example a disk, NAS share or FUSE mount. |
| `max_connections` | `16` | Most connections open to this source at once, across all streams. |
| `start_chunk_seconds` | off | Per-source start chunk, in seconds. |

## Development

Requirements: a recent stable Rust toolchain, Node.js 22, and Postgres 16 or 17 for the tests.

Rust:

```
cargo build --release -p tachyon
cargo clippy --workspace --all-targets -- -D warnings

# Postgres for the tests (any role that can CREATE DATABASE works)
docker run -d --name tachyon-pg -p 5432:5432 \
  -e POSTGRES_USER=tachyon -e POSTGRES_PASSWORD=tachyon -e POSTGRES_DB=postgres postgres:17
TACHYON_TEST_DATABASE_URL=postgres://tachyon:tachyon@localhost:5432/postgres cargo test --workspace
```

Tests that need the database print `SKIP` and pass when `TACHYON_TEST_DATABASE_URL` is unset.

Web app (in `web/`):

```
npm ci
npm run dev:mock    # UI with mock data, no server needed
npm run dev         # UI against a local server on 127.0.0.1:8096
npm run lint && npm test && npm run build
```

## Layout

```
crates/
  source-client/   range reads from HTTP/WebDAV and local folders, connection budgets, retries
  container/       open-index extraction for Matroska and MP4
  index-cache/     open-index entries on disk
  catalog/         Postgres catalog: sources, files, titles, watch state (sqlx migrations)
  ingest/          adds a source's files to the catalog, from a path list or by walking it
  release-parser/  release-name parser (title, year, S/E, resolution, codec, HDR, audio, group)
  api/             client API v1, auth and the web app routes
  jellyfin-api/    Jellyfin-compatible API (Phase 5, queued)
  server/          the `tachyon` binary: stream server, read-ahead, index builder, API host
web/               React/Vite web app (served from web_dir)
deploy/            example configuration, Docker Compose, systemd unit
docs/              roadmap, Phase 0 notes, API notes
```

## License

Tachyon is licensed under the GNU Affero General Public License v3.0 or later
(AGPL-3.0-or-later). See the `license` field in [Cargo.toml](Cargo.toml).
