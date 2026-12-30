# Configuration

Tachyon reads one TOML file: `tachyon -c /path/to/tachyon.toml serve` (or the `TACHYON_CONFIG` environment variable; the default is `tachyon.toml` in the working directory). Paths used by the installer: `/etc/tachyon/tachyon.toml` (binary) and `/opt/tachyon/config/tachyon.toml` (Docker). Restart after editing. Tachyon does not read environment variables for individual values.

Keep the file private: it holds the token key, the database password and source logins. A fully commented example is [deploy/tachyon.example.toml](https://github.com/moderniselife/Tachyon/blob/main/deploy/tachyon.example.toml).

Almost every key can be changed in **Admin, Server settings** instead of by hand: see [Server settings](#server-settings-in-the-admin-panel) below. What is saved there wins over the file and is written back into it, so the file always shows what the server runs with.

## Minimal file

```toml
listen = "0.0.0.0:8790"
cache_dir = "/var/lib/tachyon/index"
web_dir = "/opt/tachyon/web"
database_url = "postgres://tachyon:PASSWORD@127.0.0.1:5432/tachyon"
token_key = "a long random secret"      # openssl rand -hex 32
sources = []                            # add them in the web app, or [[sources]] below
```

## Server

| Key | Default | Meaning |
| --- | --- | --- |
| `listen` | `"0.0.0.0:8790"` | Address and port. Inside a container it must be `0.0.0.0`. Use `127.0.0.1:8790` when a reverse proxy on the same machine fronts it. |
| `cache_dir` | required | The data folder: open indexes (about 0.65 MB per file), start chunks, artwork, scrub previews and downloads. Created if missing. Settings > Storage can move it to another disk later (see below). |
| `web_dir` | none | The built web app, served at `/` with a single-page fallback. The Docker image sets `/app/web`. |
| `server_name` | `"tachyon"` | Name shown to Jellyfin apps and in discovery. Settings overrides it for the admin panel. |
| `database_url` | none | Postgres URL of the catalog. Setting it turns on the client API, the web app, the Jellyfin API and token-gated streams. Without it only the stream server runs. |
| `token_key` | none | Secret that signs sign-in tokens. Required with `database_url`. Changing it signs everyone out. |
| `token_days` | `90` | Token lifetime in days. |
| `ingest_key` | none | Shared secret for `POST /api/v1/events` from other machines (calls from this machine need none). |
| `path_map` | `[]` | `[[path_map]]` entries `prefix` (an absolute local path) and `source`, for events that carry only a path. |

## Streaming

| Key | Default | Meaning |
| --- | --- | --- |
| `segment_mb` | `8` | Size of each read-ahead segment fetched from a source. |
| `prefetch_segments` | `4` | Segments fetched ahead of the one being read. |
| `parallel_per_stream` | `6` | Most connections one stream may read ahead over: what the file needs, and its fair share of the source, up to this. |
| `start_chunk_mb` | `0` | Media bytes cached after each file's header with its index (0 = index only). |
| `start_chunk_seconds` | `0` | Instead of megabytes: seconds of media cached after the header, sized from the file's bitrate. Wins over `start_chunk_mb`; a source's own value wins over both. |
| `auto_index` | `true` | Build a file's index in the background the first time it is opened. |
| `index_workers` | `4` | Open indexes built at once by the priority indexer (0 = off). Settings overrides it. |
| `reconcile_hours` | `12` | Hours between full re-syncs of every source (0 = off). Settings overrides it. |
| `art_dir` | `<cache_dir>/art` | Artwork cache (originals and resized copies). |

## Sources

`[[sources]]` tables; see [Sources](sources.html).

| Key | Default | Meaning |
| --- | --- | --- |
| `name` | required | Unique; used in stream addresses. |
| `kind` | `"http"` | `"http"` or `"local"`. |
| `base_url` | | http only: every path is appended to it. |
| `user`, `password` | none | http only: basic auth. |
| `root` | | local only: the folder paths are relative to. |
| `max_connections` | `16` | Most connections open to this source at once. |
| `start_chunk_seconds` | none | Per-source start chunk. |
| `slow_ms` | `8000` | p95 time to first byte above which the source counts as degraded. |
| `link_cache_secs` | `1800` | HTTP sources that redirect file reads (SchroDrive, debrid WebDAVs): how long to read straight from the CDN link before asking the source again. `0` = always ask. |

## Playback

| Key | Default | Meaning |
| --- | --- | --- |
| `ffmpeg_path` | `"ffmpeg"` | Name on `PATH` or a full path. |
| `ffprobe_path` | next to ffmpeg, else `PATH` | |
| `transcode_dir` | `<cache_dir>/transcode` | Transcode segments and extracted subtitles. Use fast local disk. |
| `hwaccel` | `"none"` | `none`, `vaapi`, `qsv` or `nvenc`. The admin setting `transcode_hw_accel` can prefer one at run time. |
| `hwaccel_device` | none | Render node for vaapi/qsv (`/dev/dri/renderD128`) or the GPU number for nvenc. |
| `max_transcodes` | `4` | Video re-encodes at once (remux is not counted). |
| `probe_per_minute` | `30` | Files probed per minute by the background worker (0 = off). |
| `worker_key` | none | Secret that `tachyon worker` processes authenticate with; setting it turns remote transcode workers on. See [Transcode workers](workers.html). |
| `prefer_workers` | `true` | Give transcodes to a worker whenever one has a free slot (`false`: only past `max_transcodes`). |
| `worker_dead_secs` | `15` | A worker silent this long is dead and its jobs run on the server. |
| `worker_stall_secs` | `15` | A worker job that uploads no segment for this long is taken back. |
| `trickplay_per_hour` | automatic | Ceiling on scrub-preview thumbnail sheets started per hour. Left out: automatic, see [Background analysis pace](#background-analysis-pace). `0` = off. |
| `markers_per_hour` | automatic | Ceiling on episodes and films analysed per hour for intro and credits markers. Left out: automatic. `0` = off. |
| `loudness_per_hour` | automatic | Ceiling on files measured per hour for volume levelling. Left out: automatic. `0` = off. |
| `trickplay_dir` | `<cache_dir>/trickplay` | Where the sheets go. |

### Background analysis pace

Scrub previews, intro and credits markers and volume levelling run in the background and pace themselves to what the server can sustain, instead of a fixed number an hour. The next job starts when the last one finishes, unless one of these says wait:

- **Viewers.** Nothing starts while someone is watching (intro and credits detection tolerates two players), and a job already running is stopped within about two seconds of a viewer starting.
- **Requests.** A source's request budget (the one set by hand or learned from "too many requests" answers). Background work waits while the provider has pushed back in the last ten minutes or the last minute used 80 % of the budget; reads inside a job still come out of the background half of it.
- **Bandwidth.** The speed of background reads is measured. Background traffic is kept under half of the best speed seen lately, and jobs back off when reads run at less than half of it.
- **CPU.** ffmpeg runs at low priority, and jobs only start while the cores busy with other work leave room (80 % of the cores, at most three jobs at once).
- **Errors.** After errors or timeouts from a source the next try waits 1, 4, 16 and at most 60 minutes, and each good job steps one back down.

The `*_per_hour` keys are only ceilings on top: leave them out (blank in the admin panel) for automatic, `0` turns the job off, a number caps how many start an hour.

## Metadata

| Key | Default | Meaning |
| --- | --- | --- |
| `tmdb_api_key` | none | Enables TMDB enrichment and its background worker. A key entered in the first-run setup is used when this is not set. |
| `metadata_language` | `en-US` | Language of titles, overviews, trailers and artwork from TMDB (`de`, `fr-CA`, ...). Missing translations fall back to English. |
| `metadata_country` | `AU` | Country whose age rating is shown first. Order: this country, then AU, then US, then any. |
| `omdb_api_key` | none | Turns on IMDb, Rotten Tomatoes and Metacritic ratings on title pages (free key from omdbapi.com; the free tier allows 1000 requests a day, and Tachyon backs off for hours when it is used up). Needs `tmdb_api_key`, which supplies the IMDb ids. |
| `fanart_api_key` | none | Turns on fanart.tv clear logos, clear art and banners (the logo replaces the title text on the home hero and title page). |
| `anilist` | `false` | Turns on AniList lookups for anime shows (no key): romaji and English titles, and absolute episode numbers. |
| `plex_url`, `plex_token` | none | The Plex server to migrate from (`tachyon metadata plex-import`). |
| `plex_path_rules` | `[]` | `[[plex_path_rules]]` with `plex_prefix`, `source`, optional `strip` and `add`: how Plex file paths map to Tachyon paths. |

With a TMDB key, titles also get cast and crew (with people pages), keywords, trailers, recommendations and TMDB collections (a Tachyon collection is made for each collection with two or more films, and the films you lack are listed on it). Titles enriched by an older version are fetched once more. OMDb, fanart.tv and AniList run in the same background worker, politely rate limited, with answers cached for days; none of them is ever on a playback path.

## Music, photos and books

A `[media]` table.

| Key | Default | Meaning |
| --- | --- | --- |
| `enabled` | `true` | Read tags of music, photo and book libraries in the background. |
| `tag_workers` | `2` | Files tagged at once. |
| `files_per_minute` | `1200` | Files tagged per minute (0 = no limit). |
| `read_budget_mb` | `16` | Most megabytes read from a source to tag one file. |
| `online_lookups` | `false` | Look missing covers up on MusicBrainz, the Cover Art Archive and Open Library (one request a second). |

## Jellyfin clients

| Key | Default | Meaning |
| --- | --- | --- |
| `network_discovery` | `true` | Tachyon apps list this server by name on their first screen: mDNS (`_tachyon._tcp`, TXT `id`, `name`, `v`) and a UDP probe on 7391 for networks that block mDNS. Needs `database_url`. Also a setting in the admin panel (General). |
| `jellyfin_discovery` | `true` | Answer Jellyfin apps' auto-discovery on UDP 7359. Needs `database_url`. |
| `jellyfin_public_url` | none | The address to announce in discovery replies instead of the LAN address (behind a reverse proxy). |

## Remote access and updates

See [Remote access](remote-access.html).

| Key | Default | Meaning |
| --- | --- | --- |
| `public_url` | none | Where people reach this server from outside, for example `https://tachyon.example.com`. Used in invite links and the Remote access page. The value saved in Settings wins. |
| `trusted_proxies` | `["127.0.0.0/8", "::1/128"]` | Addresses or CIDR ranges of reverse proxies whose `X-Forwarded-For` is believed. `[]` trusts none. |
| `remote_max_bitrate_kbps` | `0` | Bitrate cap for clients outside the local network (0 = no cap). Settings overrides it once saved. |
| `update_check` | `true` | Ask GitHub for the latest release at most every 12 hours. Settings has a second switch; either one off stops the check. |

## AI

An `[ai]` table with keys `provider`, `base_url`, `model`, `api_key`, `stt_provider`, `stt_base_url`, `stt_model`, `stt_api_key`, `stt_language`, `tts_provider`, `tts_base_url`, `tts_model`, `tts_api_key`, `tts_voice`, `tts_region`, `dubbing_cache_path`, `timeout_secs` and `retries`. Everything stays off until features are switched on in **Admin, AI**, which also overrides these. See [AI features](ai.html).

## Live TV

See [Live TV and DVR](live-tv.html).

| Key | Default | Meaning |
| --- | --- | --- |
| `[[tuners]]` | none | `name`, `kind` (`hdhomerun` or `m3u`), `url`, optional `xmltv_url` and `tuner_count`. |
| `recordings_dir` | none | Where recordings go. Without it live TV works but recording does not. |
| `recording_container` | `"mkv"` | `mkv` or `ts`. |
| `guide_refresh_hours` | `6` | Hours between lineup and guide refreshes (0 = on demand only). |
| `dvr_pad_before_secs` | `60` | Seconds recorded before a programme starts. |
| `dvr_pad_after_secs` | `180` | Seconds recorded after it ends. |
| `live_dir` | `<cache_dir>/live` | Live HLS segments. |

## Moving the data folder

The data folder grows with the library (indexing 500,000 files takes about 340 GB). To move it to a bigger disk, open **Settings > Storage**, type the new folder and choose **Move data folder**. Tachyon then:

1. copies everything across in the background, pausing whenever someone is watching;
2. waits until nobody has watched anything for three minutes;
3. copies what changed meanwhile, saves the new folder (it goes over `cache_dir` from then on) and restarts, which takes a few seconds.

The old folder stays where it was, so the move can be undone, until you choose **Delete old folder** on the same page. Under Docker the new folder must be mounted into the container first (for example `-v /mnt/big/tachyon:/mnt/big/tachyon`); Tachyon refuses a folder that would only live inside the container. A restart needs Tachyon to run under systemd or Docker; otherwise the page says to restart it yourself.

## Server settings in the admin panel

**Admin, Server settings** holds every key of `tachyon.toml` you might want to tune, in groups (Playback and streaming, Sources and read-ahead, Background jobs, Live TV, Email, Security, Library and metadata, General). Each setting has a one-line explanation, its default, what it may be and its unit, a **Reset to default** button, and a note when it **applies after a restart**. A search box looks through all of them. Saving a setting that needs a restart offers **Restart now** or **Later**; a banner stays up until the server has restarted. If someone is watching, their apps are warned and Tachyon restarts 30 seconds later. Keys, passwords and tokens are shown only as set or not set, with a field to replace them; they are never sent to the browser or written to the logs.

How values flow:

1. The database holds the value the server runs with, and it wins over the file. The first time Tachyon starts with this feature, what the file says is copied into the database once, so nothing changes. A value the panel would refuse (out of range, say) stays in the file and keeps working from there.
2. Saving in the panel also writes the value into `tachyon.toml`, keeping its comments and layout and replacing the file in one step. If the file cannot be written (a read-only mount, say) the save still works and the page says `could not write tachyon.toml: <why>`. Edit a value in the file by hand and the database value still wins at the next start, so change it in the panel, or reset it there first.
3. Every change is kept in a **change history** (who, when, old value and new value; a key or password only as "changed") and can be undone, which is itself a history entry.

**Backups of tachyon.toml.** Before a change is written, the file's previous version is copied into a `tachyon-config-backups` folder next to it (named `tachyon.toml.bak-<UTC time>`), with the same owner and no more open than the file. You choose how often (at most one per change, hour, day or week; the default is daily) and how long they are kept (days, weeks or months; the default is 30 days; the newest copy is always kept). The page lists them with **Back up now**, **Download** (keys, passwords and tokens are hidden in the download) and **Restore** (the file is checked, the current one is backed up, then the backup replaces it and its settings are applied; keys it does not mention go back to their defaults). A backup holds what the file holds, secrets included, so keep that folder as private as the file.

**What stays in the file.** The few keys the server needs before it can reach the database, which the page shows read only with "change in tachyon.toml": `database_url`, `listen`, `token_key`, `web_dir` and the folders (`cache_dir`, `art_dir`, `trickplay_dir`, `transcode_dir`, `live_dir`, `recordings_dir`). So do the lists and tables that have a page of their own: `[[sources]]` (Admin, Sources), `[[tuners]]` (Admin, Live TV), `[[path_map]]`, `[[plex_path_rules]]`, `[nats]`, and `[ai]` (Admin, AI overrides it). Requests and AI are set on their own pages and stored in the database there.

**Which settings apply at once.** Settings marked "applies after a restart" are read once when the server starts (the streaming and read-ahead numbers, the background job rates, the ffmpeg and worker settings, keys, discovery, Live TV picture size); the rest apply as soon as you save.

The settings below are stored in the database and take effect without a restart unless marked.

| Setting | Default | Meaning |
| --- | --- | --- |
| `server_name` | Tachyon | Shown in clients and on the dashboard. |
| `index_workers`, `reconcile_hours` | 4, 12 | Apply at the next start. |
| `trickplay_per_hour`, `markers_per_hour`, `loudness_per_hour` | blank | Ceilings on the background analysis (see [Background analysis pace](#background-analysis-pace)). Blank = automatic, `0` = off, a number = at most that many an hour. Scheduled tasks in the admin panel shows each job's current pace and what holds it back ("Waiting: someone is watching", "Limited by CPU"). Apply at the next start. |
| `invites_enabled` | on | When off, invite links stop working. |
| `link_previews` | on | When on, a shared link to a film, show or watch party shows a picture card (name, poster, synopsis) in chat apps. Hidden, adult and unrated titles always get a plain Tachyon card; off gives every link the plain card. |
| `update_check_enabled` | on | The update notice. |
| `transcode_enabled` | on | Allow transcoding. |
| `transcode_max_sessions` | 2 | Transcodes at once (0 = none). |
| `transcode_max_bitrate_kbps` | 20000 | Cap for transcoded video (0 = none). |
| `transcode_hw_accel` | auto | `auto`, `none`, `nvenc`, `vaapi`, `qsv`. |
| `transcode_threads` | 0 | Threads for software encodes (0 = let ffmpeg decide). |
| `public_url`, `remote_access_enabled` | | See Remote access. |
| `remote_max_bitrate_kbps` | 0 | Cap for clients outside the local network. |
