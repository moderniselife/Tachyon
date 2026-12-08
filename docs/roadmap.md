# Tachyon roadmap

Everything a Plex / Silo / Jellyfin competitor needs, built for 2–10 PB streamed from local and web mounts.
Status: ✅ done · 🔨 in progress · ⬜ queued.

## Phase 0 — Streaming core ✅
- ✅ Range streaming from HTTP (WebDAV/debrid) and local sources, read-ahead, connection budgets
- ✅ Open-index cache (MKV/MP4 header + seek index), start chunks; hot first frame 0.11–0.16 s
- ✅ Postgres catalog (partitioned files, watch state, events)
- ✅ Release-name parser (172 real-world cases), ingest from path lists / walks (400k files < 1 min)

## Phase 1 — Server and web app ✅/🔨
- ✅ Client API v1, auth (argon2 + signed tokens), profiles, first-run setup
- ✅ Web app (Vite/React): home, libraries, title pages, search, player, TV mode with D-pad focus
- ✅ LAN serving with token-gated streams
- 🔨 Priority indexer: next-up episodes, recently added, on-demand, then the rest
- 🔨 SchroDrive → Tachyon file events (webhook) + scheduled re-sync
- 🔨 Keyset paging and denormalised playable flags for 10 M-file libraries

## Phase 2 — Metadata 🔨
- 🔨 Plex migration: metadata, external ids, artwork, watch history
- 🔨 TMDB provider (movies, shows, seasons, episodes, people, collections), artwork store with resizing
- ⬜ TVDB/AniDB/AniList for anime absolute numbering, fanart.tv logos
- ⬜ Manual match/fix-match UI, locked fields, NFO import

## Phase 3 — Playback everywhere 🔨
- ✅ Direct play / direct stream (remux to fMP4/HLS) / transcode decisions per client profile
- ✅ ffmpeg HLS with hardware acceleration (VAAPI/QSV/NVENC), tone-mapping, audio downmix (hardware paths untested without a GPU)
- ✅ Subtitles: embedded extraction to WebVTT, external SRT/ASS, image-subtitle burn-in
- ⬜ OpenSubtitles download
- ⬜ Trickplay thumbnails, intro/credits detection (audio fingerprint), skip buttons
- ⬜ Bandwidth/quality selection, remote access limits

## Phase 4 — Native apps 🔨
- 🔨 Android phone + Android TV (Kotlin, Compose, Media3/ExoPlayer, Leanback-style focus)
- ⬜ iOS + iPadOS + tvOS (SwiftUI, AVPlayer, built on GitHub macOS runners)
- ⬜ Jellyfin-compatible API so Infuse, Swiftfin, Findroid and Jellyfin clients work today
- ⬜ Chromecast / AirPlay, downloads for offline

## Phase 5 — Live TV and DVR ⬜
- ⬜ M3U/HDHomeRun tuners (the 7plus/10/9now tuners, Tunarr), XMLTV guide
- ⬜ Guide grid UI, channel surfing, DVR rules (series, keyword), recording to a library

## Phase 6 — Music, photos, books ⬜
- ⬜ Music: artists/albums/tracks, tags, gapless, lyrics, playlists
- ⬜ Photos: EXIF timeline, albums, thumbnails
- ⬜ Books/comics/audiobooks: EPUB/PDF/CBZ readers, audiobook chapters and progress

## Phase 7 — Households and sharing ⬜
- ⬜ Users, managed profiles, PIN, parental ratings, library access
- ⬜ Watchlist, collections, playlists, ratings, Up Next across devices
- ⬜ Requests (Radarr/Sonarr via the SchroDrive *arr bridge)
- ⬜ Admin dashboard: sessions, logs, health, indexer progress

## Phase 8 — Scale and operations ⬜
- ⬜ NATS JetStream events, horizontal workers, 10 PB load tests
- ⬜ Docker image, systemd, backups, upgrades, metrics (Prometheus)

## Phase 9 — Public release ⬜
- ⬜ Docs site, installer, signed apps, store listings
