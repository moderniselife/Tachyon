<p align="center">
  <img src="docs/brand/readme-hero.jpg" alt="Tachyon: every film you own, one press away" width="100%">
</p>

<p align="center">
  <img src="docs/brand/icon-256.png" alt="" width="96"><br>
  <b>Feels like the streaming apps you know. Holds everything you own.</b><br>
  A media server your whole household can use without a manual, built for libraries too big for
  anything else: any title starts in about a second, wherever the file lives, on every screen.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="docs/install-apps.md">Apps</a> ·
  <a href="docs/site/src/index.md">User guide</a> ·
  <a href="docs/roadmap.md">Roadmap</a>
</p>

---

Tachyon is two things at once.

**For the people watching**, it feels like the streaming services they already use: a home screen
that learns what they like (and says why: "Because you watched…"), the week's Top 10s from the
big services, Continue watching that knows what they're likely to pick up next, Watch together
with friends, kids' profiles, and a Request button for films, series, albums, audiobooks and
e-books. Apps for the phone, the tablet, the TV, the browser and the games console.

**Underneath**, it's a media server for very large libraries (aiming at 10 PB and millions of
files) whose files mostly live on remote sources: debrid services, WebDAV servers, rclone mounts
and plain local disks. It keeps a catalog in Postgres, caches the parts of each file a player reads to
open it, and streams the rest with read-ahead, so any title starts quickly however far away its
file is. It serves a web app, an admin panel, native apps for Apple and Android devices and TVs,
and a Jellyfin-compatible API.

**Status:** pre-release, running daily on a 1.5 PB home library (517k files). The
[roadmap](docs/roadmap.md) lists what is done and what is left; the user guide is in
[docs/site](docs/site/src/index.md).

<p align="center">
  <img src="docs/brand/readme-features.jpg" alt="Films and shows, live TV, and every screen" width="100%">
</p>

<p align="center">
  <img src="docs/brand/readme-phones.jpg" alt="Tachyon on iPhone: home, a film, live TV and search" width="100%">
</p>

## How it starts a title fast

A player opening a video reads several scattered parts of the file before the first frame: the
header, the seek index (often at the end), then the first media. On a source that takes 2-9 s
per request, those reads are most of the wait. Tachyon keeps each file's **open index** (just
the parts a player reads to open it, usually 30 KB to 8 MB) on local disk, plus a **start
chunk** of media, and streams the rest from the source with parallel read-ahead. Both are made
ahead of time for the next episode of anything you're watching, and the moment a title page
opens, so the file is usually ready by the time you press Play. A file nobody has opened before
still needs a round trip or two to the source first.

On a WebDAV server answering in about 5 s per request:

| How the file was read | First frame |
| --- | --- |
| rclone/FUSE mount (how Plex reads it today) | 0.2-60 s, typically about 20 s |
| Tachyon, file opened for the first time | 5-20 s, typically about 8 s |
| Tachyon, open index cached | 4.1-7.9 s |
| Tachyon, open index + start chunk cached (made ready) | **0.11-0.16 s** |

First-time opens were measured in December 2026 on the 517,000-file library; the cached rows on
a 3,434-file anime library.

## What it does

- **Sources:** WebDAV, debrid bridges (SchroDrive), plain HTTP and local folders, each with a
  connection budget, health checks, 429 back-off and a circuit breaker. New files arrive in
  seconds through a webhook or NATS JetStream; scheduled re-syncs catch the rest and give way to
  playback.
- **Catalog:** Postgres, built for millions of files. A release-name parser (title, year,
  season/episode, edition, resolution, HDR, audio, group) that trusts Plex-style folder names.
  Movies, shows, anime (absolute numbering), music, photos, books and audiobooks.
- **Metadata:** TMDB (with people, collections, trailers, keywords), fanart.tv, OMDb ratings,
  AniList, NFO files and a Plex importer. Manual fix-match, locks, split and merge; titles that
  turn out to be the same film or show merge into one with versions; an AI match assistant
  for what search can't find.
- **Playback:** direct play, remux and transcode (NVENC, QSV, VAAPI, VideoToolbox or software)
  with HLS, remote transcode workers, bitrate caps, mid-stream failover to another copy of the
  file, chapters, intro and credits markers, trickplay, loudness levelling, subtitles
  (embedded, external, OpenSubtitles, SubDL, Gestdown and SubSource, AI transcription and translation), Chromecast and AirPlay,
  and offline downloads.
- **Live TV and DVR:** HDHomeRun and M3U tuners, XMLTV guides, recordings and series rules, a
  green, amber or red health dot on every channel, and Watch together for live channels.
- **Discovery:** recommendations that learn from what each profile watches, rates and scrolls
  past, what people on the same server watch together, and the time of day, with a check that
  measures them against real viewing. New & Hot with the streaming services' Top 10s per
  country, and anything missing from them requested automatically.
- **People:** users, profiles with PINs and rating limits, invites, watchlist, favourites,
  ratings, playlists, Watch together (films, shows and Live TV), Trakt sync, and requests for
  films, series, albums, whole artists, audiobooks and e-books (on its own through an indexer and
  a download client such as SchroDrive, or through Seerr for films and series).
- **Apps:** the web app (with a 10-foot TV mode) and admin panel, iOS, iPadOS, tvOS and watchOS
  with CarPlay (SwiftUI), Android, Android TV and Fire TV (Compose), Xbox, and desktop apps for
  Windows, macOS and Linux. A Jellyfin-compatible API lets Jellyfin clients (Infuse, Swiftfin,
  Findroid …) connect too.
- **AI, bring your own model:** Anthropic, OpenAI or any OpenAI-compatible server (a local one
  works) for natural-language search, recaps, subtitle translation and library organisation.
  Off until you configure it.

## Install

On a Linux machine with Docker, the installer sets up Tachyon and Postgres with Docker Compose:

```
curl -fsSL https://raw.githubusercontent.com/moderniselife/Tachyon/main/deploy/install.sh | sudo sh
```

`--dry-run` shows what it would do; `--uninstall` removes it and keeps your data.

### Apps

iPhone, iPad and Apple TV builds go to TestFlight testers. Sideloadable iOS, tvOS, Android,
Android TV, Fire TV and desktop builds are on the
[Releases page](https://github.com/moderniselife/tachyon/releases) (rolling `nightly` prerelease
and tagged releases). Steps are in [docs/install-apps.md](docs/install-apps.md).

## Docker Compose by hand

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
documents every key; the most common ones are below, and most settings can also be changed
in the admin panel.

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

Working with an AI coding agent (or are one)? Start with [AGENTS.md](AGENTS.md): the rules,
commands and layout in one page, plus step-by-step skills in `.agents/skills/`.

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
  source-client/   range reads from HTTP/WebDAV and local folders, connection budgets, health, retries
  container/       open-index extraction for Matroska and MP4
  index-cache/     open-index entries on disk
  catalog/         Postgres catalog (sqlx migrations, locked by migrations.lock)
  ingest/          walks sources and applies file events to the catalog
  release-parser/  release-name and folder parser
  metadata/        TMDB, fanart.tv, OMDb, AniList, NFO and Plex import
  analysis/        loudness, intro and credits detection
  playback/        playback decisions, ffmpeg sessions, HLS, failover, subtitles, downloads
  media/           music, photos and books
  livetv/          tuners, guide, DVR
  ai/              bring-your-own-model features
  api/             client API v1, admin API, requests
  jellyfin-api/    Jellyfin API types
  jellyfin-server/ Jellyfin-compatible API
  server/          the `tachyon` binary
web/               React/Vite web app and admin panel
apps/apple/        iOS, iPadOS and tvOS app (SwiftUI)
apps/android/      Android and Android TV app (Compose)
deploy/            installer, Docker Compose, example configuration, systemd unit
docs/              roadmap, API notes, user guide (docs/site)
```

## Credits

The screenshots show films from the Blender Foundation's open movie projects (Sintel, Tears of
Steel, Big Buck Bunny, Elephants Dream, Cosmos Laundromat, Spring, Sprite Fright, Charge,
Caminandes and Glass Half), © Blender Foundation, www.blender.org, used under Creative Commons
Attribution licences. Details are in [docs/site/marketing/CREDITS.md](docs/site/marketing/CREDITS.md).
The brand files and App Store images are in [docs/brand](docs/brand).

## License

Tachyon is licensed under the GNU Affero General Public License v3.0 or later
(AGPL-3.0-or-later). See the `license` field in [Cargo.toml](Cargo.toml).
