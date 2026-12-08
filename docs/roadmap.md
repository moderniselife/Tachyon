# Tachyon roadmap

Follows the ten phases of the design doc ("Tachyon: a media server for 10 PB of remote content"),
plus everything added while building. Status: ✅ done · 🔨 in progress · ⬜ queued.

## Phase 0 — The bet: sub-second starts on the Anime library ✅
- ✅ Range streaming from HTTP (WebDAV/debrid) and local sources, read-ahead, connection budgets
- ✅ Open-index cache (MKV Cues via SeekHead, MP4 moov), start chunks sized in seconds
- ✅ Gate: hot first frame 0.11–0.16 s (vs ~20 s through the mount); index ≈3 MB/file measured
- 🔨 Index everything, hottest first (priority indexer running on the server)

## Phase 1 — Catalog, ingest and API ✅/🔨
- ✅ Postgres catalog (hash-partitioned files and watch state), 420k files ingested in < 1 min
- ✅ Release-name parser (title, year, S/E, absolute, resolution, codec, HDR, audio, group)
- ✅ Client API v1, auth, profiles, first-run setup; LAN serving with token-gated streams
- ✅ Web app from the approved design (home, libraries, title pages, search, player, TV mode)
- ✅ SchroDrive file events → Tachyon within seconds (SchroDrive v0.14.7 webhook, path_map)
- ✅ NATS JetStream event intake (`[nats]` config, `tachyon.files.<source>`, durable pull consumer, replay after downtime, same path_map as the webhook); ✅ running live on the home server (NATS 2 with JetStream on localhost; SchroDrive 0.14.8 publishes on `tachyon.files.schrodrive` with `TACHYON_NATS_URL`)
- ✅ Scheduled re-sync of every source (reconcile_hours), paced so it waits while streams need the source, and a folder that can't be listed only protects its own files (the rest of the source is still cleaned up). Skipping unchanged folders by change time is left out on purpose: a WebDAV folder's time doesn't change when something deeper changes, so live changes come from SchroDrive's events instead
- ✅ Merge duplicates: every copy is a version under one item (quality score, label, edition; `fileId` on play; one Jellyfin MediaSource per version); version picker in web and native clients
- ✅ Unsure matches go to a review queue: automatic matches are confidence-scored, and unmatched or unsure titles are listed in the admin Review page (Needs a match) with one-click Fix match (TMDB search, re-match that keeps locked fields and a show's seasons and episodes)
- ✅ Trigger-maintained playable flag + partial indexes: every page 5–35 ms at 420k files (search 140 ms)

## Phase 2 — Metadata 🔨
- ✅ Plex migration: metadata, external ids, artwork, watch history (99.5% matched by path)
- ✅ TMDB provider (movies, shows, seasons, episodes, cast, images), artwork store with resizing (enable with tmdb_api_key)
- ✅ Full TMDB: collections (with missing films), people and filmographies, keywords, per-country certifications, trailers, recommendations, translations (one append_to_response call per title; people/trailer/"more like this" UI)
- 🔨 Every free source: ✅ OMDb (IMDb/RT/Metacritic ratings), ✅ fanart.tv (logos, clearart, banners), ✅ AniList (anime absolute numbering, romaji/English titles); ✅ MusicBrainz/Cover Art Archive and Open Library covers (`[media] online_lookups`); ⬜ TVDB, AniDB/Kitsu, Trakt, Wikidata
- ✅ Locked fields, NFO import, manual edit: per-title locks that enrichment and re-matching respect; Edit menu on the title page (details with lock icons, fix match, choose or upload artwork, unlock all, split a version, merge into another title); Kodi `.nfo` files win over TMDB and lock what they set; all of it works without a TMDB key
- ✅ Auto-analysis like Plex/Silo, but in parallel and never blocking Play: ✅ stream probes, ✅ chapters (scrub ticks, chapter menu, skip markers from chapter names), ✅ intro/credits fingerprints, ✅ trickplay thumbnails, ✅ loudness (EBU R128 from sampled windows; web player turns loud titles down, `loudness_per_hour`)
- ✅ Organisation better than Plex and Silo: ✅ version merging with quality-aware picking, ✅ edition detection (Director's Cut, IMAX, Extended), ✅ duplicate reports (admin page, read-only); ✅ remembered preferred edition per profile, ✅ confidence-scored matching with a review queue, ✅ mis-filed detection (AI review scan; stray helper files skipped), ✅ split/merge, ✅ renamed or re-released files re-attach to their title by name (a new copy becomes a version)
- ✅ Bring your own LLM (Anthropic, OpenAI, or any OpenAI/Anthropic-compatible endpoint): resolves ambiguous releases and mis-filed items, explains every change, all changes reviewable and undoable

## Phase 3 — Streaming and transcoding 🔨
- ✅ Direct play → remux (HLS/fMP4) → audio-only transcode → video transcode, per client profile
- ✅ ffmpeg HLS with NVENC/VAAPI/QSV, HDR→SDR tone-mapping, audio downmix; seek restarts at the segment (hardware paths untested on a GPU)
- ✅ Subtitles: embedded → WebVTT, sidecar SRT/ASS, image-subtitle burn-in, OpenSubtitles search and download (server, web and native apps)
- ✅ AI subtitles: live transcription for anything without subtitles (OpenAI-compatible speech-to-text such as Whisper, or local whisper.cpp), cached once made
- ✅ AI translation of any subtitle track into the viewer's language through the configured LLM
- ✅ Priority indexer: on-play, next-up episodes, new arrivals, then everything while idle
- ✅ Background probe of indexed files; on-demand probe on Play
- ✅ Bandwidth/quality selection; remote access limits (`remote_max_bitrate_kbps`, Phase 9)
- ✅ Stateless GPU transcode workers on other machines: `tachyon worker` registers, long-polls for jobs and uploads segments; the server schedules by encoder and free slots and falls back to a local ffmpeg when a worker dies (tested with software ffmpeg; ⬜ NVENC/VAAPI/QSV on a real GPU)

## Phase 4 — Sources layer: SchroDrive grown up 🔨  (gate: Plex can stop streaming)
- ✅ Link cache in Tachyon: HTTP sources that redirect file reads (SchroDrive's bridge, debrid WebDAVs) are read straight from the CDN link for `link_cache_secs` (default 30 min), falling back to the source when a link fails; no SchroDrive change needed since its bridge already answers with 302s
- ✅ Per-source connection budgets, source-wide 429/503 back-off honouring Retry-After, bytes-per-day counter; ⬜ pooled accounts
- ✅ Circuit breakers, live health (TTFB p50/p95, error rate) stored every minute and used to pick copies
- ✅ Failover to an identical copy (same title and size) on another source when a source fails; web player switches to another release of the same title at the same position when a stream dies (same edition first); ✅ server-side for every client (native apps, Jellyfin clients such as Infuse, web): direct-play and static streams continue from an identical copy mid-body or answer 503 with Retry-After, HLS sessions switch input (identical copy, else another version of the same edition, re-encoded from the current segment) and record the switch in Now Playing
- ⬜ Compatibility matrix: Jellyfin Web, Infuse, Swiftfin, Findroid, Jellyfin Android TV, Moonfin

## Phase 5 — Jellyfin compatibility and Plex parity 🔨
- ✅ Jellyfin-compatible API (sign-in, users, libraries, items, images, PlaybackInfo with HLS transcoding, streaming, sessions, UDP discovery); ⬜ verified on each real app
- ✅ Built-in Kometa: rule-based collections and badges (Binge Ready, New Episode, Returning)
- ✅ Built-in Tautulli: play history, stats, now playing (admin panel)
- ✅ Invites, per-user library access, profiles, profile PINs, parental rating limits (US/AU/UK/EU ratings), enforced in both the Tachyon API and the Jellyfin API (views, items, playback, streams)
- ✅ Watchlist, playlists, ratings (done); ✅ native requests with no Seerr, Radarr or Sonarr (TMDB search, approval, release picking, SchroDrive/Prowlarr/Jackett indexers, SchroDrive or qBittorrent-API clients, retries with other releases); requests via Seerr as the other mode (search, request, status, admin setup; limited profiles can't request); ✅ SchroDrive *arr bridge: Seerr → Radarr/Sonarr → SchroDrive's qBittorrent bridge → debrid → mount, and SchroDrive's file events bring new files straight into Tachyon (no extra code needed)
- ✅ Trakt scrobbling and sync: per-profile linking (device code), scrobble start/pause/stop from both APIs through a retrying queue, watched history both ways and optional watchlist import every 12 h
- ✅ Trickplay thumbnails, intro/credits detection with skip buttons
- ✅ AI features through the configured LLM: natural-language search ("90s heist films we haven't seen"), smart collections from a sentence, "previously on" recaps without spoilers
- ✅ Web admin panel (like Plex/Jellyfin/Silo server settings): dashboard, now playing, libraries and sources, users and invites, playback/transcode settings, scheduled tasks, indexer/metadata progress, source health, logs

## Phase 6 — Live TV and DVR 🔨  (gate: Plex DVR can stop)
- ✅ HDHomeRun/M3U tuners: 7plus, 10, 9now, Tunarr; XMLTV guide; live HLS; recordings, series and keyword rules (see `docs/api.md`)
- ✅ Guide grid in the web app and native clients; tuner and channel management in the admin panel (add/edit/remove tuners, refresh, hide channels, who's watching)

## Phase 7 — Native apps ✅/🔨
- ✅ Android phone + Android TV (Kotlin, Compose, Media3): HLS with capability profile, skip intro/credits, trickplay, profile PINs, watchlist/collections/playlists, Live TV guide and DVR, music with background playback, photos, audiobooks; ⬜ tested on devices
- ✅ iOS, iPadOS and tvOS (SwiftUI, AVPlayer), green on GitHub macOS runners; ⬜ tested on devices, signing
- ✅ Chromecast (web, Android phone) and AirPlay (web, iOS); untested on real devices
- ✅ offline downloads ("Plex Downloads"): the server converts one MP4 per request or hands out the original, with a queue that yields to live playback and a cache budget; web saves the file, Android (WorkManager) and iOS/iPadOS (background URLSession) keep it in app storage, play it with no network and sync offline progress later; "Wi-Fi only" by default

## Phase 8 — Music, photos and books ✅
- ✅ Music: tags, artists/albums/tracks, play queue, gapless playback, ReplayGain, AAC/Opus transcode fallback
- ✅ Lyrics: embedded/sidecar LRC and LRCLIB, time-synced view in the web player (tap a line to seek); music in global search
- ✅ Music playlists (create from albums or tracks, reorder, play/shuffle through the queue) and lyrics in the player
- ✅ Photo timelines (month/day), folder albums, EXIF, cached thumbnails, lightbox
- ✅ Books, comics and audiobooks with per-profile progress; epub.js, comic and audiobook readers

## Phase 9 — Public release 🟨
- ✅ Docker image, compose, systemd unit, CI and release workflows
- ✅ Installer: `deploy/install.sh` (Docker Compose or the release binary under systemd; idempotent, `--dry-run`, `--uninstall [--purge]`, GPU detection; shellcheck and dry runs in CI)
- ✅ First-run wizard in the web app: admin account, source (with test connection), libraries, TMDB key, restart
- ✅ Remote access: `public_url`, Remote access admin page with a browser-driven reachability test, proxy snippets (Caddy, nginx, Traefik, Tailscale), `trusted_proxies`, login rate limiting, `remote_max_bitrate_kbps` for non-LAN clients
- ✅ In-app update notice (GitHub latest release, every 12 h at most, can be turned off) with the upgrade command for the install; no self-replacing binaries
- ✅ Docs site (`docs/site`, plain static HTML built from `docs/*.md` by `build.py`; GitHub Pages workflow)
- ⬜ Signed apps and store listings, trademark check
