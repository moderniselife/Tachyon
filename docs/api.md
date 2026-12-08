# Tachyon client API (v1)

The API the Tachyon web app and native apps use. Jellyfin-compatible routes (for Infuse, Swiftfin,
Findroid and Android TV) are separate and described in `jellyfin-api.md`.

- Base path: `/api/v1`. JSON everywhere, `camelCase` keys. Times are ISO 8601 UTC; durations and
  positions are milliseconds.
- Auth: `Authorization: Bearer <token>` (or `?token=` on media URLs). `POST /api/v1/auth/login`
  `{username, password}` → `{token, user, profiles}`. The active profile is sent as
  `X-Tachyon-Profile: <profileId>`; without it the user's first profile is used.
- IDs are opaque strings.
- Lists are cursor-paged: `?limit=` (default 60, max 200) and `?cursor=`; responses are
  `{items, nextCursor}` (`nextCursor` is `null` on the last page).
- Errors: `{error: {code, message}}` with 400/401/403/404/409/5xx.

## Shared shapes

```ts
type Kind = "movie" | "show" | "season" | "episode";

type Badge = "binge-ready" | "new-episode" | "new-series" | "returning" | "ended" | null;

interface Art {
  poster: string | null;    // URL, 2:3
  backdrop: string | null;  // URL, 16:9
  thumb: string | null;     // URL, 16:9 (episode still)
  // Colours picked from the artwork (or hashed from the title when there is none).
  // The UI paints these before images load, and uses them alone when there is no artwork.
  bg: string;               // "#E8DCC4"
  ink: string;              // text colour that passes 4.5:1 on bg
}

interface TitleCard {
  id: string;
  kind: Kind;
  title: string;
  year: number | null;
  badge: Badge;
  art: Art;
  meta: string;             // short line under the card: "148 eps", "2019 · 2h 11m"
  progress: number | null;  // 0..1 watched of the item (or of the next-up episode for a show)
  playable: boolean;        // at least one live file
  number?: number;          // season number (season cards only)
}

interface EpisodeCard extends TitleCard {
  showId: string;
  showTitle: string;
  seasonNumber: number | null;
  episodeNumber: number | null;
  absoluteNumber: number | null;
  code: string;             // "S02 E05" or "E1092"
  durationMs: number | null;
  positionMs: number | null;
  watched: boolean;
  ready: boolean;           // open index cached: starts in one round trip
  overview: string | null;
}
```

## Routes

| Route | Returns |
| --- | --- |
| `GET /home` | `{hero: Hero \| null, rows: Row[]}` |
| `GET /libraries` | `Library[]` |
| `GET /libraries/{id}/titles?filter=&sort=` | paged `TitleCard[]` |
| `GET /titles/{id}` | `TitleDetail` |
| `GET /titles/{id}/children` | `TitleCard[]` (seasons) or `EpisodeCard[]` (episodes) |
| `GET /titles/{id}/next` | `EpisodeCard \| null`: resume or next unwatched |
| `POST /titles/{id}/play` | `PlaySession`; optional body `PlayRequest` ([Playback](#playback-profiles-hls-and-subtitles)) |
| `POST /sessions/{id}/progress` | `{positionMs, paused}` → 204 |
| `POST /sessions/{id}/stop` | `{positionMs}` → 204 |
| `POST /titles/{id}/watched` / `DELETE` | mark/unmark watched → 204 |
| `GET /search?q=` | `{items: TitleCard[]}` |
| `GET /status` | `ServerStatus` |
| `GET /art/{key}?w=` | image bytes, see below |
| `GET /hls/{session}/{master.m3u8,index.m3u8,init.mp4,{n}.m4s}` | HLS fMP4 for a remuxed/transcoded session (session id is the credential) |
| `GET /subtitles/{session}/{index}.vtt` | a subtitle track as WebVTT |

```ts
interface Hero extends TitleCard {
  overview: string | null;
  label: string;            // "New episode", "Continue watching"
  next: EpisodeCard | null; // what Resume/Play starts
}

interface Row {
  id: string;               // "continue", "recently-added:<libraryId>", "up-next"
  title: string;            // "Continue watching"
  style: "landscape" | "poster";
  items: (TitleCard | EpisodeCard)[];
}

interface Library {
  id: string;
  name: string;
  kind: "movies" | "shows" | "anime" | "music" | "photos" | "books" | "live";
  count: number;
  countLabel: string;       // "41,902", "2.1M"
}
// `music`, `photos` and `books` libraries are browsed with the routes in "Music, photos and books";
// their count is albums, photos and books respectively.

interface TitleDetail extends TitleCard {
  overview: string | null;
  genres: string[];
  runtimeMs: number | null;
  firstAired: string | null;
  lastAired: string | null;
  seasonCount: number | null;
  episodeCount: number | null;
  readyCount: number | null;     // episodes/files with a cached index
  tags: string[];                // ["1080p", "Dolby Digital 5.1"]
  next: EpisodeCard | null;
  seasons: TitleCard[];          // for shows; [] otherwise
}

interface PlaySession {
  id: string;
  title: EpisodeCard | TitleCard;
  url: string;                   // direct stream: /stream/{source}/{path}?token=…, Range-capable
  mime: string;                  // "video/x-matroska", "video/mp4"
  container: "mkv" | "mp4" | "other";
  startMs: number;               // where to resume
  durationMs: number | null;
  ready: boolean;                // open index cached
  tracks: { index: number; type: "video" | "audio" | "subtitle"; codec: string; language: string | null; title: string | null; default: boolean }[];
  video: { codec: string; width: number | null; height: number | null; bitrateKbps: number | null } | null;
  sourceLabel: string;           // "WebDAV · indexed"
  next: EpisodeCard | null;      // warmed in the background when playback starts
  method: "direct" | "remux" | "transcode";
  hlsUrl: string | null;         // HLS master playlist when method != "direct" (and then equal to url)
  reasons: string[];             // why the file is not played directly; [] for direct play
  subtitles: SubtitleTrack[];    // text subtitles, as WebVTT
}

interface SubtitleTrack {
  index: number;                 // embedded: the stream index (as in tracks[]); sidecar files: 1000, 1001, ...
  language: string | null;       // three-letter code ("eng")
  title: string | null;          // "Forced", "SDH", or a sidecar's extra name parts
  codec: string;                 // "subrip", "ass", "webvtt", "mov_text"; sidecars: "srt", "ass", "vtt"
  url: string;                   // /api/v1/subtitles/{session}/{index}.vtt (WebVTT)
  external: boolean;             // a file next to the media
  forced: boolean;
  default: boolean;
}

interface ServerStatus {
  version: string;
  indexedBytes: number;
  totalBytes: number;
  sources: { name: string; online: boolean; latencyMs: number | null }[];
  medianStartMs: number | null;
  // Present while the TMDB metadata worker runs: titles enriched of all movies and shows.
  metadataDone?: number;
  metadataTotal?: number;
}
```

## Artwork

`art.poster`, `art.backdrop` and `art.thumb` are URLs of the form `/api/v1/art/<key>`, where `<key>` is
the first 40 hex characters of the SHA-256 of the original image. Fetch them like any media URL: with
`Authorization: Bearer` or `?token=` (so `<img>` tags work).

- `?w=<pixels>` returns the image at the next size up from `160, 320, 480, 780, 1280, 1920` (the largest
  for anything bigger), never upscaled. Photos are JPEG (quality 82); images with transparency (logos)
  stay PNG. Without `w` the original is returned untouched.
- Responses carry `ETag` and `Cache-Control: public, max-age=31536000, immutable` (keys are content
  hashes, so a URL never changes meaning). `If-None-Match` gets `304`.
- `art.bg` / `art.ink` are picked from the poster when there is one (ink passes 4.5:1 on bg); otherwise
  they are hashed from the title.
- Unknown keys are `404`; the route is `404` when the server has no artwork store.

## Filters and sort

- `filter`: `all` (default), `unwatched`, `in-progress`, `binge-ready`, `returning`.
- `sort`: `added` (default, newest first), `title`, `year`, `released`.

## Playback: profiles, HLS and subtitles

Browsers can't direct-play most of a real library (MKV, HEVC, AC-3/E-AC-3/DTS/TrueHD audio, PGS
subtitles), so `POST /titles/{id}/play` can take a description of the client and decide how to deliver
the file. **No body, no change:** the response is the file played directly, as before.

```ts
interface PlayRequest {
  profile?: {
    containers: string[];        // "mp4" "mkv" "webm" "ts" ... what the client opens directly
    videoCodecs: string[];       // "h264" "hevc" "av1" "vp9" ...
    audioCodecs: string[];       // "aac" "ac3" "eac3" "opus" "dts" "truehd" ...
    maxHeight?: number;          // transcodes scale down to this
    maxBitrateKbps?: number;     // network/decoder cap; a source above it is transcoded
    hdr: boolean;                // can show HDR; false = HDR is tone-mapped to SDR when transcoding
    subtitles: string[];         // "vtt" "srt" "ass" "pgs"; empty = WebVTT only
    hls: boolean;                // plays HLS fMP4 (default true)
  };
  audioIndex?: number;           // a tracks[].index of type audio
  subtitleIndex?: number;        // the subtitle the client will show (tracks[] or subtitles[] index)
  startMs?: number;              // overrides the saved position
}
```

An empty list means "not declared": that dimension is not restricted (so `{"profile": {}}` direct-plays
everything). Codec and container names are case-insensitive and accept the usual aliases (`h265` =
`hevc`, `matroska` = `mkv`).

### The decision

| `method` | Means | `url` |
| --- | --- | --- |
| `direct` | Container, video, audio and bitrate all fit, and the default audio track is the one asked for. | `/stream/{source}/{path}?token=...` (Range-capable), as before |
| `remux` ("direct stream") | The video is copied; only the container changes (and the audio is copied, or turned into AAC stereo, or AC-3 up to 5.1 when the client lists `ac3`). | `/api/v1/hls/{session}/master.m3u8` |
| `transcode` | The video is re-encoded: H.264, or HEVC when the client lists it and the source is HEVC, scaled to `maxHeight`, capped at `maxBitrateKbps` (default 8 Mbit/s at 1080p), HDR tone-mapped for SDR clients. | `/api/v1/hls/{session}/master.m3u8` |

`reasons` says why, in words: `container mkv is not supported by the client`, `video codec hevc is not
supported by the client`, `audio codec truehd is not supported by the client`, `2160p is taller than
the client's 1080p limit`, `bitrate 40000 kbps is above the client's 20000 kbps limit`, `HDR needs
tone-mapping to SDR for this client`, `PGS subtitles must be burned in`, `audio track 2 selected`. For
`method != "direct"`, `url` equals `hlsUrl` and `mime` is `application/vnd.apple.mpegurl`.

Other rules:

- Asking for an audio track other than the file's default needs HLS, so it is never `direct`. A client
  switches audio by calling `play` again with `audioIndex` and `startMs` set to its position.
- Image subtitles (PGS, VobSub, DVB) the client doesn't list in `profile.subtitles` are burned into the
  picture when `subtitleIndex` selects them, which forces a `transcode`. Text subtitles never do:
  they are served as WebVTT (`subtitles[]`).
- A client that sends `hls: false` gets direct play with the reasons it could not have, as a last resort.
- A file with no track info yet is probed on the spot (ffprobe through the server's own stream, which
  uses the cached open index) and the tracks are stored, so later plays decide instantly. A background
  worker probes files that already have a cached open index at `probe_per_minute`.
- Remuxing cuts segments at the file's keyframes, read from the Matroska Cues in the cached open index.
  A file without them (MP4, or not indexed yet) is transcoded instead, with a reason saying so.
- `503 unavailable` when `max_transcodes` video re-encodes are already running.
- Without ffmpeg (or without `database_url`) every play is direct, and `reasons` says transcoding is not set up.

### HLS routes

Authentication: the **session id is the credential** (96 random bits from `play`, valid until
`/sessions/{id}/stop` or a long idle): playlists, segments and `<track>` files are fetched by players
that can't attach a token to every request. No `Authorization` header is needed.

| Route | Returns |
| --- | --- |
| `GET /api/v1/hls/{session}/master.m3u8` | One rendition (`BANDWIDTH`, `RESOLUTION`) pointing at `index.m3u8` |
| `GET /api/v1/hls/{session}/index.m3u8` | VOD playlist listing **every** segment up front (`#EXT-X-MAP:URI="init.mp4"`, `#EXTINF`, `#EXT-X-ENDLIST`), so a player can seek anywhere |
| `GET /api/v1/hls/{session}/init.mp4` | fMP4 init segment |
| `GET /api/v1/hls/{session}/{n}.m4s` | Media segment `n` (about 4 s; for remux, one keyframe-aligned stretch of at least 4 s). Timestamps are on the file's own timeline |
| `GET /api/v1/subtitles/{session}/{index}.vtt` | A `subtitles[]` track as WebVTT |

Segments are produced on demand. A request for segment `n` starts ffmpeg at that segment's time when no
process is producing it (so seeking is a restart, not a download), and the process is killed when:

- the session stops (`POST /sessions/{id}/stop`), which also deletes its temp files;
- the client has not fetched anything for 60 s (the next fetch restarts it);
- it gets more than 15 segments ahead of the client (the next fetch restarts it);
- the session has been untouched for 30 minutes.

`404` for an unknown session or segment, `504` if ffmpeg doesn't produce a segment within 60 s,
`502` if ffmpeg keeps failing.

ffmpeg reads the file from the server's own `http://127.0.0.1:<port>/stream/...`, so every read uses the
read-ahead and open-index cache, and loopback needs no token.

### Subtitles

`subtitles[]` lists the text tracks of a play session:

- **Embedded** text tracks (SRT/SubRip, ASS/SSA, WebVTT, mov_text) keep their stream index. The first
  request extracts every embedded text track of the file in one ffmpeg pass (the whole file is read once)
  and caches the WebVTT on disk, per file and track. If ffmpeg refuses a track as WebVTT it is
  extracted as SRT, then ASS, and converted by the server.
- **Sidecar** files next to the media with the same base name, `.srt`/`.ass`/`.ssa`/`.vtt`, with an
  optional language and flags in the name (`Movie (2020).en.srt`, `Movie (2020).forced.fre.ass`,
  `Movie.English.SDH.vtt`) are numbered from 1000 with `external: true`. The folder is listed once
  (a directory read for local sources, one `PROPFIND` for WebDAV) and cached for five minutes.
- **Image** tracks aren't in `subtitles[]`; they stay in `tracks[]` and are selected for burn-in with
  `subtitleIndex`.

### Server configuration

| Key | Default | |
| --- | --- | --- |
| `ffmpeg_path` | `ffmpeg` | ffmpeg binary |
| `ffprobe_path` | next to ffmpeg, else `ffprobe` | ffprobe binary |
| `transcode_dir` | `<cache_dir>/transcode` | segments (`sessions/`) and extracted subtitles (`subs/`); put it on fast local disk |
| `hwaccel` | `none` | `none`, `vaapi`, `qsv` or `nvenc`. A missing encoder falls back to software |
| `hwaccel_device` | | render node for vaapi/qsv (`/dev/dri/renderD128`), GPU number for nvenc |
| `max_transcodes` | `4` | video re-encodes at once; remux and direct play are not counted |
| `probe_per_minute` | `30` | background probe budget (0 = off) |

HDR to SDR uses `zscale` + `tonemap` (software), `tonemap_vaapi` or `tonemap_cuda`, or `vpp_qsv=tonemap=1`. Without
the needed filter the picture is converted without tone mapping, and a warning is logged at start-up.

## Music, photos and books

Three more library kinds, `music`, `photos` and `books`, share the machinery of video libraries (sources,
rules, per-user library access) but have their own tables and routes. Hidden items are `404`, as everywhere.
Ids are opaque strings. Media URLs in responses are tokenless (`/api/v1/...`); add `?token=` like any media URL.
`GET /libraries` counts albums, photos and books for these kinds.

What goes in which library is decided by file extension (the library's rules still pick the folders):

| Kind | Extensions |
| --- | --- |
| `music` | mp3 flac m4a aac ogg oga opus wav aif aiff ape wv mpc wma alac mka |
| `photos` | jpg jpeg png gif webp bmp tif tiff heic heif avif |
| `books` | epub pdf (ebook), cbz cbr (comic), m4b and other audio (audiobook) |

In a `books` library one `.m4b` (or any single audio file next to nothing else) is one audiobook; several audio files
in a folder are the parts of one audiobook, ordered by track number and then natural file name. Hidden names
(starting with `.`, `@` or `#`, and `$RECYCLE.BIN`) are skipped.

### How files are read

Ingest only lists files and queues them (table `media_files`); it never reads them. A background tagger then
reads tags with a budget (`[media]` below), so browsing never waits on it and a freshly added folder fills in over
a few minutes. Local and HTTP/WebDAV sources are read the same way, by byte ranges only:

- audio: ID3, Vorbis comments, MP4 atoms and APE tags via `lofty`; duration, codec, bit rate, sample rate, channels,
  bit depth, ReplayGain, MusicBrainz ids, lyrics, and the LAME or iTunSMPB encoder delay and padding for gapless playback.
  Embedded cover art goes to the art store (content-addressed, same as posters). A `cover.jpg`, `folder.jpg`,
  `front.jpg` or `albumart.jpg` next to the files is used when nothing is embedded.
- photos: EXIF via `kamadak-exif` (taken date, camera, lens, exposure, GPS, orientation). The image size comes from the
  header. A photo with no EXIF date is placed by the file's modification time (`takenExif: false`).
- EPUB: the OPF package (title, author, series, language, ISBN, cover) read from the zip's central directory.
- CBZ: the page list (natural order) and `ComicInfo.xml`; the first page is the cover. CBR is listed but has no page images.
- M4B: `chpl` and QuickTime chapter tracks.

A file that cannot be read is retried up to three times and then left as an untagged entry (named after the file).

Optional online lookups (off by default, `media.online_lookups`): missing album covers from MusicBrainz and the Cover
Art Archive, missing book covers from Open Library. One request per second, a `User-Agent` naming Tachyon and its version,
and a quiet skip when the network is not reachable.

### Server configuration

```toml
[media]
enabled = true            # run the tagger
tag_workers = 2           # files tagged at once
files_per_minute = 1200   # background budget (0 = unlimited)
read_budget_mb = 16       # most that is read from a source to tag one file
online_lookups = false    # MusicBrainz / Cover Art Archive / Open Library
```

### Music

```ts
interface ArtistCard { id; name; albumCount; trackCount; art: Art; meta: string }
interface AlbumCard  { id; title; artist; artistId; year: number | null; genre: string | null; compilation: boolean;
                       trackCount; durationMs; art: Art; meta: string }
interface TrackDto   { id; title; artist; albumArtist; artistId; album; albumId; disc; track: number | null;
                       durationMs: number | null; codec: string | null; bitrateKbps; sampleRate; channels; bitDepth;
                       year; genre; art: string | null }          // art is the album's cover URL
interface Gapless    { encoderDelay: number | null; encoderPadding: number | null; sampleRate: number | null }
interface ReplayGain { trackGain; trackPeak; albumGain; albumPeak }  // dB and linear peak, each nullable
interface QueueItem extends TrackDto {
  url: string;               // stream URL, ready for <audio src> after adding ?token=
  mime: string;
  method: "direct" | "transcode";
  continuesToNext: boolean;  // the next item follows on from this one: no gap should be audible
  replayGain: ReplayGain | null;
  gapless: Gapless | null;   // direct items only
}
```

| Route | Purpose |
| --- | --- |
| `GET /music/artists?library=&q=&limit=&cursor=` | Artists, A to Z (`ArtistCard`, paged). |
| `GET /music/artists/{id}` | `ArtistCard` plus `albums: AlbumCard[]` (by year). |
| `GET /music/albums?library=&artist=&genre=&q=&sort=` | Albums, paged. `sort` is `title` (default), `artist`, `year` or `added`. |
| `GET /music/albums/{id}` | `AlbumCard` plus `discs` and `tracks: TrackDto[]` (disc, then track number). |
| `GET /music/tracks?library=&genre=&q=` | Tracks, paged (by artist, album, disc, track). |
| `GET /music/tracks/{id}` | `TrackDto` plus `lyrics`, `replayGain`, `gapless`, `mbid`, `path`. |
| `GET /music/search?q=` | `{artists, albums, tracks}` matched by fuzzy name (trigram similarity), best first. |
| `GET /music/tracks/{id}/stream` | The audio. Direct: the original file, `Range`-capable (`206`, `Accept-Ranges`). With `?codec=opus` or `?codec=aac` (and optional `bitrate=` kbps, default 160): ffmpeg re-encodes to Ogg Opus or fragmented MP4 AAC and streams it; the response is not range-seekable, so pass `?start=<seconds>` to begin later. `503` when ffmpeg is not set up or four transcodes are already running. |
| `POST /music/queue` | Build a play queue (below). |

`POST /music/queue` takes `{albumId | artistId | trackIds | libraryId, shuffle?, startTrackId?, limit?, profile?}` and
returns `{items: QueueItem[], index}`. `profile` is `{audioCodecs: string[], maxBitrateKbps?}`, the codecs the client plays
directly (`mp3 aac flac opus vorbis wav ...`). Each item is `direct` when its codec is in the list (or no profile is sent)
and `transcode` otherwise, with `url` already carrying `codec`. Queues are capped at `limit` (default 500, at most 2000); a shuffled library queue samples the whole library.
`continuesToNext` is true for consecutive tracks of the same album in album order, never for shuffled queues.

Gapless playback: the client keeps two `<audio>` elements, preloads the next item into the idle one, and for items with
`continuesToNext` switches `encoderPadding / sampleRate` seconds (plus a small margin) before the end, starting the next
element at `encoderDelay / sampleRate`. Everything else switches on `ended`. Transcoded items carry no gapless data.

### Photos

```ts
interface PhotoCard   { id; takenAt: string; takenExif: boolean; width: number | null; height: number | null;  // as displayed
                        folder: string; name: string; thumb: string }
interface PhotoDetail extends PhotoCard {
  path; sizeBytes; cameraMake; cameraModel; lens; iso; fNumber; exposure: string | null; focalLength;
  gps: { latitude; longitude; altitude: number | null } | null;
  orientation: number;       // EXIF 1-8
  exif: object;              // everything else that was read
  original: string;          // the file
  large: string;             // screen-sized upright JPEG
}
interface PhotoBucket { key: string; count: number }            // "2024-05" or "2024-05-17"
interface PhotoFolder { path; name; count; latest; coverId; cover: string }
```

| Route | Purpose |
| --- | --- |
| `GET /photos?library=&month=YYYY-MM&day=YYYY-MM-DD&folder=&deep=&sort=` | The timeline, newest first (`sort=oldest` reverses), paged. `folder` lists one folder; `deep=true` includes subfolders. |
| `GET /photos/months?library=` | Photos per month, newest first. |
| `GET /photos/days?library=&month=` | Photos per day (within `month` when given). |
| `GET /photos/folders?library=` | Albums by folder: count, newest date and a cover. |
| `GET /photos/{id}` | `PhotoDetail`. |
| `GET /photos/{id}/thumb?w=` | A JPEG at the nearest width of 160, 320, 480, 780, 1280, 1920 or 2560 (default 320), EXIF rotation applied, cached on disk. `ETag`, `304` and a one-year `immutable` cache. |
| `GET /photos/{id}/image?w=` | The original file with `Range` support. With `w=` the same upright resized JPEG as `thumb`. Browsers rotate JPEGs by EXIF themselves, so the original needs no processing. Formats the image decoder cannot read (HEIC, AVIF) are served as-is; `415` for `w=` on them. |

### Books

```ts
interface BookCard {
  id; kind: "ebook" | "comic" | "audiobook"; title; author: string | null; series: string | null; seriesIndex: number | null;
  format: string;            // "epub" "pdf" "cbz" "cbr" "m4b" "mp3" ...
  year; pages: number | null; durationMs: number | null; art: Art; meta: string;
  progress: number | null;   // 0..1 for the current profile, null when not started
  finished: boolean;
}
interface BookDetail extends BookCard {
  description; publisher; language; isbn;
  fileUrl: string | null;    // ebooks, comics, single-file audiobooks (Range-capable)
  mime: string;
  pagesUrl: string | null;   // comics: /api/v1/books/{id}/pages/{n}, n from 0
  chapters: { index; title; startMs; endMs: number | null }[];       // audiobooks
  parts: { index; title; durationMs; startMs; url; mime }[];         // audiobooks: the audio files, in order
  resume: { position: string; percent: number; finished: boolean; updatedAt: string } | null;
}
```

| Route | Purpose |
| --- | --- |
| `GET /books?library=&kind=&filter=&sort=&q=&author=&series=` | Books, paged. `kind` is `ebook`, `comic` or `audiobook`; `filter` is `reading`, `unread` or `finished`; `sort` is `title` (default), `author`, `series`, `added` or `recent` (last read first). |
| `GET /books/series?library=` | Series with their count, author and a cover. |
| `GET /books/continue?library=` | Books the profile has started and not finished, most recent first. |
| `GET /books/{id}` | `BookDetail`. |
| `GET /books/{id}/file` | The EPUB, PDF, CBZ or audiobook file, `Range`-capable (`206`). PDFs are served inline so the browser's own viewer can show them; EPUBs are read by the client (epub.js). |
| `GET /books/{id}/parts/{n}` | Audio part `n` of a folder audiobook, `Range`-capable. |
| `GET /books/{id}/pages/{n}?w=` | Page `n` (from 0) of a CBZ as the original image, or an upright JPEG at width `w` (same widths as thumbnails). `404` past the last page, `415` for CBR. |
| `PUT /books/{id}/progress` | Save `{position, percent, finished?}` for the current profile; `204`. `position` is opaque to the server: an EPUB CFI, a comic page index, or milliseconds into an audiobook. `finished` defaults to `percent >= 0.985`. |
| `DELETE /books/{id}/progress` | Forget it; `204`. |

Reading progress is per profile, so two profiles on one account keep their own place.

## Admin

Everything under `/api/v1/admin/*` needs an admin bearer token (`Authorization: Bearer`, or `?token=` for the SSE log stream). A signed-in non-admin gets `403 forbidden`; no token gets `401`. Admin status is read from the database on every request, so promoting or demoting a user takes effect immediately. Errors use the usual `{error:{code,message}}` envelope. `users` in the login response carries `admin: true` for admins.

Library access is stored per user in `users.permissions` (jsonb): `{"admin": bool, "libraries": [id,...] | null, "maxRating": string | null}`. `libraries: null` means every library. Non-admins only see titles whose root library is in the list (home rows, library lists, search, detail, children, next-up, play and watched all enforce it; a hidden title is a `404`, never a `403`). `maxRating` is stored and returned for clients; it is not yet enforced server-side.

| Route | Purpose |
| --- | --- |
| `GET /admin/dashboard` | Server (name, version, uptime, listen), system (CPU %, load, RAM, process RSS, cache disk), cache, per-library counts, unassigned titles, totals, indexer stats, sources with health and connections, now playing, recent plays and additions. Library counts are cached for 20 s. |
| `GET /admin/sessions` | Live sessions (seen within 150 s): user, profile, title, state, delivery method (`direct`/`remux`/`transcode`), position, client, IP, bitrate. |
| `GET /admin/activity/history?q=&user=&cursor=&limit=` | Paged play history (the built-in Tautulli). Names are snapshotted, so history survives deleting titles or users. |
| `GET /admin/activity/stats?days=` | Plays and minutes per day, top titles, per user, by client, by delivery method. |
| `GET /admin/libraries` | `{libraries, unassigned, sources}`; each library has `rules` of `{sources, pathPrefixes, excludePrefixes, all}`. |
| `POST /admin/libraries` | Create `{name, kind, rules}`. |
| `PUT /admin/libraries/{id}` | Replace name, kind and rules. |
| `DELETE /admin/libraries/{id}` | Delete. Titles are kept (unassigned) and the id is removed from users' access lists and invites. |
| `POST /admin/libraries/refresh` | Re-evaluate library rules for every title; `{reassigned}`. |
| `GET /admin/sources` | `{sources, jobs}`. Never includes credentials: only `hasAuth`, `baseUrl` (userinfo stripped), `root`, limits, health, latency p50/p95, live connection use. |
| `POST /admin/sources/{name}/test` | Live probe (PROPFIND with HEAD fallback, or `read_dir`); `{ok, health, status, latencyMs, error, method, checkedAt}`. Also updates stored health. |
| `POST /admin/sources/sync`, `POST /admin/sources/{name}/sync` | Start a re-sync (body `{sources?: string[]}` for the first); returns `{jobs}`. |
| `GET /admin/sync` | Sync jobs with progress (`scanned`, `stats`, `state`). |
| `GET /admin/users` | Users with admin flag, library access, `maxRating`, profiles, last played. |
| `POST /admin/users` | Create `{name, password, admin, libraries, maxRating?}` with a first profile. `409` on a taken name. |
| `PATCH /admin/users/{id}` | Change `name`, `admin`, `libraries`, `maxRating`. The last admin cannot be demoted. |
| `POST /admin/users/{id}/password` | Reset `{password}` (8+ characters). |
| `DELETE /admin/users/{id}` | Delete. The last admin cannot be deleted. |
| `POST /admin/users/{id}/profiles`, `PATCH /admin/profiles/{id}`, `DELETE /admin/profiles/{id}` | Profile CRUD. A user keeps at least one profile. |
| `GET /admin/invites`, `POST /admin/invites`, `DELETE /admin/invites/{code}` | Create `{expiresInHours, maxUses, libraries, note?}`. Codes are 12 unambiguous characters. Each invite has `status` of `active`, `used` or `expired`, and a `path` (`/invite/{code}`) to turn into a link. |
| `GET /admin/settings`, `PUT /admin/settings` | Typed settings (`server_name`, `invites_enabled`, `index_workers`, `reconcile_hours`, `transcode_*`, `remote_access_enabled`, `public_url`) with `min`/`max`, defaults and `restart` flags, plus a read-only, secret-redacted view of the config file. `PUT` takes `{key: value}`, validates every value, and returns `{saved, restartRequired}`. Stored in the `settings` table. |
| `GET /admin/tasks`, `POST /admin/tasks/{id}/run` | Scheduled tasks (re-sync, indexer, health checks, library refresh, ...) with last/next run and result. "Run now" returns `409` for a task that is already running or cannot be run by hand. |
| `GET /admin/logs?level=&q=&after=&limit=` | The last 5,000 server log lines (ring buffer fed by a tracing layer), filtered by minimum level and text; `after` is a sequence number for polling. |
| `GET /admin/logs/stream?level=&q=&token=` | Server-sent events: one `log` event per new line (JSON `LogLine`). |
| `GET /admin/about` | Version, license, OS/arch, uptime, database version, cache dir, log buffer fill. |

Public (no token): `GET /auth/invite/{code}` returns `{valid, expiresAt, serverName}` (`404` for an invalid, expired or used-up code, or when invites are off), and `POST /auth/invite/{code}` with `{username, password}` creates the account with the invite's library access, redeems one use atomically, and returns the same body as `POST /auth/login`.

Clients may send `X-Tachyon-Client: <name>` on play and progress requests; it is shown in Now Playing and history (otherwise the `User-Agent` is summarised).
