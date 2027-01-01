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
- Errors: `{error: {code, message}}` with 400/401/403/404/409/429/5xx (`429` carries `Retry-After`).

## Playback errors

When a title or a channel can't be played, the answer carries one of these `error.code` values.
Apps show the words below (the server's `error.message`, which is exactly this text) instead of a
spinner or a black screen, and use the same words as their own default when no message arrived.
`error.data.reason` (when present) is the technical reason, for logs and the admin panel, never
for viewers.

| `code` | Status | Words for the viewer | When |
|--------|--------|----------------------|------|
| `channel_unavailable` | 424 (or 404 for a channel that no longer exists) | This channel isn't available right now | `POST /livetv/channels/{id}/play`: the channel's source refused (403, "channel not found"), sent nothing playable, broke the connection or didn't answer in time. Channels that keep failing are marked down and left out of the lists and the guide until a later check finds them working again. |
| `title_missing` | 404 | This title isn't in the library any more | `POST /titles/{id}/play`: the title was merged, removed or has no playable file left. |
| `session_ended` | 410 | "This playback session has ended; start playing again" | A request for a playback session that no longer exists: the server restarted (sessions live in memory) or the session's files were removed. Answered on `/hls/{session}/...` (playlists, `init.mp4`, segments, dub renditions) and `/subtitles/{session}/...`. Players start a new session at the same position (`POST /titles/{id}/play` with `startMs`) and carry on; a segment past the end of the file is still a plain 404. |
| `stream_stopped` | 410 | The admin's message, or "This stream was stopped by the server" when it is blank | A session an admin stopped: answered on the next progress report and any later request on that session. |
| `tuner_busy` | 409 | Every tuner is in use (the server's message) | Live TV with no free tuner. |

Not an error code, a client-side text: when a title or channel has not started playing after
**5 seconds**, apps show "Still starting. This can take up to a minute on a slow connection."
(with the spinner; a 4K or HDR file says so first: "This is a 4K HDR file, so it can take longer to
start.") and after **20 seconds** "Still working. Large 4K or HDR files take longer, and a slow
connection makes it worse. You can keep waiting or go back." They keep trying. A stall after
playback had started still says "The source is slow, still trying…" after 10 seconds.
It goes away when playback starts. Other errors keep their `code` and `message` as before
(`bad_request`, `unauthorized`, `forbidden`, `not_found`, `conflict`, `internal`, ...). Apps that
don't know a code show `error.message`.

### Admin: Playback errors

`GET /admin/playback-errors?days=7` (1 to 30, admin or the diagnostics account) answers
`{days, totals: {bug, source}, groups: [...]}`. Every failed `POST /titles/{id}/play` (a server
error, `title_missing`) and `POST /livetv/channels/{id}/play`, and every health-check failure that
isn't one of those, is kept for 30 days (web addresses taken out). The same error on different
titles and channels is one **group**: same `code` and same text once names, addresses, numbers and
paths are left out (`title_missing` is one group however it came about). A group is
`{key, class: "bug" | "source", classLabel: "Tachyon bug" | "Source problem", code, message
(the latest), kinds ("title", "channel", "health"), count, subjectCount, subjects: [{kind, id, name,
count}] (the five most affected), clients, firstAt, lastAt}`. Tachyon bugs come first, then the
most frequent.

How a group is classified (the first rule that fits):

1. code `internal` (an unexpected server fault): **Tachyon bug**;
2. ffmpeg failed to open its **input** ("Error opening input"): **source problem**, even when it
   also complains about its output;
3. our own pipeline failing (a filter that would not start, "Output file does not contain any
   stream", an empty channel schedule, a programme that never started, a database error) or
   `title_missing`: **Tachyon bug**;
4. codes that blame an outside service (`channel_unavailable`, `bad_gateway`, `timeout`,
   `unavailable`), and text that reads like the source's fault (403 Forbidden, "channel not
   found", I/O errors, timeouts, no answer, nothing playable, "provider pushing back"):
   **source problem**;
5. anything else: **Tachyon bug**, so an unknown failure stands out instead of being hidden.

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
  // Where to keep in view when `backdrop` is cropped to a taller shape (faces, else the busiest
  // part), x and y from 0 (left, top) to 1. Worked out in the background, so absent until the
  // server has looked: centre the crop then. Older servers never send it.
  backdropFocus?: { x: number; y: number };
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
  overview: string | null;  // plain text (any markup in the stored text is taken out)
  overviewRich?: RichBlock[];  // formatted overview, only when it has formatting; see "Rich text"
}
```

### Rich text

Descriptions (a title's or episode's `overview`, a book's `description`, a person's `biography`) are
often stored with Markdown or HTML in them. The server never sends that markup on. The plain field
(`overview`, `description`, `biography`) is always plain text, with the markup taken out. When the
text has any formatting (bold, italic, a link, a heading, a list, a quote) a second field next to it
(`overviewRich`, `descriptionRich`, `biographyRich`) carries it as blocks; it is left out otherwise,
and older servers never have it, so apps draw it when present and fall back to the plain field.

```ts
interface RichSpan {
  text: string;             // "\n" is a line break
  bold?: true; italic?: true;
  href?: string;            // an http(s) address; open it in the system browser
}
type RichBlock =
  | { type: "paragraph"; spans: RichSpan[] }
  | { type: "heading"; level: 1..6; spans: RichSpan[] }
  | { type: "quote"; spans: RichSpan[] }                         // one per paragraph; draw neighbours together
  | { type: "list"; ordered: boolean; start: number; items: RichSpan[][] };  // nested lists are flattened
```

The text is read by an allow-list: only paragraphs, headings, lists, quotes, line breaks, bold,
italic and links survive. Scripts, styles, frames, images, forms, comments and every attribute are
dropped; links must be `http` or `https` (`javascript:`, `data:`, `file:`, relative and the like
lose the link and keep the text); bare web addresses in the text become links. At most 64 KiB of
the text is read, with a cap on nesting, blocks and spans. Apps must draw the blocks natively (never
as HTML) and check a link is `http(s)` again before opening it. Music albums and artists carry no
description today.

## Routes

| Route | Returns |
| --- | --- |
| `GET /home` | `{hero: Hero \| null, rows: Row[], about?, moods?, band?}`: see "Categories" for the last three |
| `GET /libraries` | `Library[]` |
| `GET /libraries/{id}/titles?filter=&sort=&categories=&match=` | paged (`sort`: see Filters and sort) `TitleCard[]`. `categories` is category ids, comma separated (`action,britain`); `match=all` (default) keeps only titles in all of them, `match=any` titles in at least one. |
| `GET /titles/{id}` | `TitleDetail` |
| `GET /people/{id}` | `PersonDetail`: a person's page ([People and deeper metadata](#people-and-deeper-metadata)). `404` for an unknown id. |
| `GET /titles/{id}/children` | `TitleCard[]` (seasons) or `EpisodeCard[]` (episodes) |
| `GET /titles/{id}/next` | `EpisodeCard \| null`: resume or next unwatched |
| `POST /titles/{id}/play` | `PlaySession`; optional body `PlayRequest` ([Playback](#playback-profiles-hls-and-subtitles)) |
| `POST /sessions/{id}/progress` | `{positionMs, paused}` → 204. `410 stream_stopped` once an admin stopped the stream ([Stopped by an admin](#stopped-by-an-admin)). |
| `POST /sessions/{id}/quality` | `{stalls, bufferingMs}` → `QualityAdvice` ([Picture quality](#picture-quality)) |
| `POST /sessions/{id}/stop` | `{positionMs}` → 204 (also for a stream an admin already stopped) |
| `POST /titles/{id}/watched` / `DELETE` | mark/unmark watched → 204 |
| `GET /collections` | `CollectionSummary[]` visible to the profile (empty ones are left out) |
| `GET /collections/{id}` | `CollectionSummary` |
| `GET /collections/{id}/titles` | paged `TitleCard[]` (offset cursor) |
| `GET /watchlist` | paged `TitleCard[]`, newest first. `kind=movie` or `kind=show` keeps one kind (My List tabs). |
| `PUT /titles/{id}/watchlist` / `DELETE` | add/remove (an episode or season maps to its show) → 204 |
| `GET /favorites` | paged `TitleCard[]` |
| `PUT /titles/{id}/favorite` / `DELETE` | favourite/unfavourite → 204 |
| `PUT /titles/{id}/rating` | `{rating: 1..10}` → 204; `DELETE` clears it |
| `GET /marks` | `{watchlist: id[], favorites: id[], ratings: {id: n}}` for the profile, for painting buttons on cards |
| `GET /playlists`, `POST /playlists` | `PlaylistSummary[]`; create with `{name, description?, titleIds?}` |
| `GET/PATCH/DELETE /playlists/{id}` | `PlaylistDetail`; patch `{name?, description?}` |
| `POST /playlists/{id}/items` | `{titleIds}` appended; a show expands to its episodes |
| `DELETE /playlists/{id}/items/{itemId}` | → 204 |
| `PUT /playlists/{id}/order` | `{itemIds}` the new order |
| `POST /queues` | start a play queue, see [Collections, lists and queues](#collections-lists-and-queues) |
| `GET /queues/{id}` | `PlayQueue` |
| `POST /queues/{id}/next`, `/previous` | `QueueStep`; moves and returns the entry to play |
| `PUT /queues/{id}/position` | `{index}` → `QueueStep` |
| `GET /titles/{id}/markers` | `Markers` (`{}` when none) |
| `GET /titles/{id}/trickplay` | `TrickplayManifest`, or 404 until generated |
| `GET /titles/{id}/trickplay/{n}.jpg` | sheet `n` (from 0), needs the token |
| `GET /titles/{id}/frame/{ms}.jpg` | one thumbnail (the one at or before `ms`) cut from the trickplay sheets, as a JPEG of its own; 404 without sheets. Continue watching cards that have no picture at all get it as `art.thumb`, at the position where the person stopped. A title that has no previews yet gets a frame the server grabbed from the file with one seek when the person stopped (stored as artwork, so `art.thumb` is then an `/api/v1/art/{key}` address); once the previews exist their frame takes over |
| `GET /search?q=&categories=` | `{items: TitleCard[], hidden: TitleCard[]}`. `categories` and `match` as on a library. `hidden` holds matches left out of `items` only because they sit in a category this profile hid (not a rating or library limit); apps list them in a collapsed "Hidden by you" section at the very bottom of the results. Older apps ignore it. |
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
  overviewRich?: RichBlock[];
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
  inWatchlist: boolean;
  watched: boolean;       // a film or episode that is played, a show or season with every episode played
  favorite: boolean;
  userRating: number | null;     // this profile's 1..10
  rating: number | null;         // community rating (TMDB)
  versions: Version[];           // movies and episodes: every available copy, best first (see "Versions"); [] otherwise
  // Deeper metadata (movies and shows; see "People and deeper metadata")
  cast: Credit[]; crew: Credit[];
  keywords: string[];
  trailers: Trailer[];
  ratings?: { imdb?: number; imdbVotes?: number; rottenTomatoes?: number; metacritic?: number };  // OMDb, when configured
  collection?: { id: string; name: string };  // films: the Tachyon collection ("Part of the X collection")
  moreLikeThis: TitleCard[];     // TMDB recommendations and similar titles that are in the library
  logo?: string; clearArt?: string; banner?: string;  // fanart.tv, else TMDB's logo
  certifications?: Record<string, string>;     // age rating per country, e.g. {"AU": "MA15+", "US": "R"}
  originalTitle?: string; localizedTitle?: string;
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
  tracks: { index: number; type: "video" | "audio" | "subtitle"; codec: string; language: string | null; title: string | null; default: boolean;
            generated?: "ai-dub"; state?: "pending" | "ready" }[];   // a dub: audio track of the HLS audio group, index 5000 (with the original underneath) and 5001 (voices only)
  video: { codec: string; width: number | null; height: number | null; bitrateKbps: number | null } | null;
  sourceLabel: string;           // "WebDAV · indexed"
  fileId: string;                // the version being played
  versions: Version[];           // all versions when the title has more than one; [] otherwise
  next: EpisodeCard | null;      // warmed in the background when playback starts
  method: "direct" | "remux" | "transcode";
  hlsUrl: string | null;         // HLS master playlist when method != "direct" (and then equal to url)
  reasons: string[];             // why the file is not played directly; [] for direct play
  note?: string;                 // the same in one plain sentence to show in the player; absent when nothing is converted
  subtitles: SubtitleTrack[];    // text subtitles, as WebVTT
  markers?: Markers;             // present when intro/credits were detected
  trickplay?: TrickplayManifest; // present when scrub thumbnails exist
  quality?: PlayQuality;         // present when the file can be converted; see "Picture quality"
}

// Millisecond positions; each field is left out when unknown.
interface Markers { introStartMs?: number; introEndMs?: number; creditsStartMs?: number }

// One thumbnail every intervalMs, row by row in columns x rows JPEG sheets.
// Thumbnail i is in sheet floor(i / (columns*rows)), at tile i % (columns*rows).
interface TrickplayManifest {
  intervalMs: number; tileWidth: number; tileHeight: number;
  columns: number; rows: number; thumbCount: number; sheetCount: number;
  sheetUrl: string;              // ".../titles/{id}/trickplay/{n}.jpg": replace {n}; add ?token=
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
  generated?: "ai-transcription" | "ai-translation"; // made by the configured LLM / speech-to-text
  state?: "pending" | "ready";   // generated tracks only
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

## People and deeper metadata

With a TMDB key the metadata worker fetches, in one `append_to_response` call per title: credits, keywords, videos,
recommendations, similar titles, translations, per-country certifications and the collection a film belongs to. Titles enriched
by an older server are fetched once more to fill this in. Keywords, trailers (YouTube ids only), recommendation ids and
certifications are kept in the title's metadata; credits go to the `people` and `credits` tables; collections to
`tmdb_collections` (every film of the collection, so missing ones can be listed) and, once, a Tachyon collection of kind `tmdb`
(only when the collection has two or more films). A person's own page (biography, dates, filmography) is fetched afterwards,
a few at a time.

```ts
interface Credit { personId: string | null; name: string; photo: string | null;
                   character: string | null;   // cast
                   job: string | null }        // crew: Director, Writer, Screenplay, Creator
interface Trailer { key: string; name: string; type: "Trailer" | "Teaser" }  // play from https://www.youtube-nocookie.com/embed/{key}
interface PersonDetail {
  id: string; tmdbId: number; name: string; photo: string | null; biography: string | null; biographyRich?: RichBlock[];
  birthday: string | null; deathday: string | null; placeOfBirth: string | null; knownForDepartment: string | null;
  knownFor: { tmdbId: number; kind: "movie" | "show"; title: string; year: number | null; poster: string | null; titleId: string | null }[];
  filmography: { inLibrary: FilmographyItem[]; notInLibrary: FilmographyItem[] };
}
interface FilmographyItem { tmdbId: number | null; kind: "movie" | "show"; title: string; year: number | null; poster: string | null;
                            department: "cast" | "crew"; character: string | null; job: string | null;
                            titleId: string | null;       // set for titles in the library (that the profile may see)
                            card?: TitleCard }            // in-library items only
interface MissingFilm { tmdbId: number; title: string; year: number | null; releaseDate: string | null; poster: string | null; overview: string | null }
```

`filmography.inLibrary` lists playable titles the profile may see (newest first); `notInLibrary` is capped at 120 entries.
`GET /search?q=` also returns titles carrying `q` as a keyword (the keyword chips on a title page link to it). `GET /home`'s
`hero` has an optional `logo` (a clear logo, shown in place of the title text). Rating limits apply to every list above.

Optional sources, each off without its key or setting, all run in the metadata worker (never on a playback path, rate limited,
responses cached in `external_cache`): OMDb (`ratings`), fanart.tv (`logo`, `clearArt`, `banner`) and AniList (romaji and English
titles in the title's metadata, and absolute episode numbers for anime episodes that have none). See [Configuration](../deploy/tachyon.example.toml).

## Collections, lists and queues

```ts
interface CollectionSummary {
  id: string; name: string; description: string | null;
  kind: "smart" | "manual" | "tmdb";
  pinned: boolean;          // shown as a Home row
  count: number;
  art: Art[];               // up to 4, for a mosaic
  missing?: MissingFilm[];  // GET /collections/{id} on a "tmdb" collection only: films of it the library lacks, oldest first
}
interface PlaylistSummary { id: string; name: string; description: string | null; count: number; durationMs: number; art: Art[] }
interface PlaylistDetail extends PlaylistSummary { items: { itemId: string; title: TitleCard | EpisodeCard }[] }
interface PlayQueue { id: string; index: number; count: number; shuffle: boolean; items: (TitleCard | EpisodeCard)[] }
interface QueueStep { index: number; count: number; item: TitleCard | EpisodeCard | null }  // item is null past the end
```

Collections are evaluated per request against the libraries the user may see, so counts and members differ between users. Pinned
collections appear on `GET /home` after "Continue watching", in the admin-set order, as rows with id `collection:{id}`; a non-empty
watchlist adds a row with id `watchlist` before them.

Playlists hold movies and episodes in a user-chosen order and are private to the profile. Adding a show adds its episodes.

`POST /queues` body: one source of `playlistId`, `collectionId`, `titleId` (a show plays its episodes) or `titleIds`;
optional `shuffle` and `startTitleId` / `startItemId` (shuffle plays the start first). The queue lives on the server
(`play_queues`), so any client can resume it with `GET /queues/{id}`. `next` and `previous` clamp to the ends; `next` from the
last entry returns `item: null`.

### Smart collection rules

`rules` is JSON; every field is optional and they are ANDed. Unknown fields are ignored.

| Field | Meaning |
| --- | --- |
| `library` | library id |
| `kind` | `movie` or `show` |
| `genres` | any of these genres |
| `yearMin`, `yearMax` | release year range |
| `ratingMin`, `ratingMax` | community rating range |
| `addedWithinDays` | added to the catalog in the last N days |
| `networks` | any of these networks or studios |
| `keywords` | any of these keywords |
| `status` | show status is one of (`Ended`, `Returning Series`, ...) |
| `watched` | `watched`, `unwatched` or `in-progress`, for the requesting profile |
| `titleRegex` | case-insensitive regular expression on the title (invalid pattern is a 400) |
| `tmdbCollection` | the TMDB collection name |
| `sort` | `added` (default), `title`, `year`, `year-asc`, `rating`, `random` (stable for a day) |
| `limit` | at most 500 |

Rules are turned into one SQL query with every value bound as a parameter. Manual collections store ordered title ids; TMDB
collections are smart collections on `tmdbCollection`, created by a sync (hourly, or from the admin page) for every collection
shared by two or more movies.

### Badges

`badge` on cards comes from the badge rules in the `badge_rules` setting (`GET/PUT /admin/badges`). The first enabled
matching rule wins. "New" always goes by air dates, never by when files reached the server. Defaults: New Episode (an episode in
the library first aired within 7 days, more than a day after the premiere), New Series (the show premiered within 60 days), Binge
Ready (status Ended or Canceled), Returning (Returning Series or Continuing).
`tags` on `TitleDetail` (resolution, HDR, audio) can be switched off per kind.

### Trickplay and intro detection

Both are background jobs (see the config keys below) that run only for files with a cached index, and not while someone streams.
Trickplay sheets are 10 x 10 tiles of 160 px wide thumbnails, one every 10 s, cut by ffmpeg from the loopback stream URL and
kept under `<cache_dir>/trickplay/{file id}/`. Markers come from comparing the first minutes of the episodes of a season
(Chromaprint when ffmpeg has it, else a built-in spectral fingerprint); credits from black frames and silence near the end
combined with matching audio in other episodes. A season needs at least two episodes with a matching intro.
Films (longer than 40 minutes) get a turn after every few seasons: `markers` holds `creditsStartMs` when the film's chapters
name the credits, or when the picture is black (credits rolling on black) for at least a minute, running to within 90 s of
the end. That is found by sampling single frames of the last ten minutes, one every five seconds (a seek and one decoded frame
each, read from the source as small ranged requests with no read-ahead: `/stream?bg=1&sparse=1`), not by decoding the window.
Three frames settle a film whose end is not black, about one frame per five seconds of black settle the others, and no film
takes more than 140. Credits over a picture give nothing: a wrong "Skip credits" is worse than none. Films have an intro
marker only from a chapter named like "Opening".

**Where credits can start (a rule for the server and every client).** `creditsStartMs` is only taken when it is at or after
`max(75% of the length, length - 20 min)` for anything 40 minutes or longer, and at or after
`max(80% of the length, length - 5 min)` for shorter things, and before the end. The server drops a stored marker that breaks
the rule when it serves it (so markers found by older versions are fixed at once) and the detection never picks one. Clients
check it again against the length the player reports and ignore a credits marker that fails it, so no "Next episode" or
"Skip credits" button shows mid-episode. An unknown length can't be checked and passes. The Next episode card still shows in
the last 20 to 30 seconds without a marker.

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

## Link previews

Chat apps (iMessage, Discord, WhatsApp) never sign in, so what a shared link shows comes from public
routes. No sign-in, no token:

- `GET /title/{id}` and `GET /party/{code}` (at the server's root, where the web app lives) answer the
  web app's `index.html` with Open Graph and Twitter card tags added to its head (`og:title`,
  `og:description`, `og:image` 1200x630, `og:type`, `og:url`, `og:site_name`, `twitter:card` =
  `summary_large_image`). Albums, books, live TV channels and the rest keep the plain page.
- `GET /api/v1/share/title/{id}/card.jpg`, `GET /api/v1/share/party/{code}/card.jpg` and
  `GET /api/v1/share/card.jpg` (the plain Tachyon card): a 1200x630 JPEG with `ETag` and
  `Cache-Control: public, max-age=3600`. Cards are drawn on the server from the poster and backdrop
  in its artwork store (two at a time, the last 64 kept in memory).

Only a film or a show (an episode or season speaks for its show) that is not hidden and has a known
age rating below 18 gets its own card: its name, year, genres, score, a short synopsis, poster,
director and top cast. A missing, hidden, adult, unrated or unreadable link, and every link when
the `link_previews` setting is off (on by default), gets the plain Tachyon card, byte for byte. An
address that asks for more than 90 pages and cards a minute gets `429` on cards and the plain web app
page without tags.

## Filters and sort

- `filter`: `all` (default), `unwatched`, `in-progress`, `binge-ready`, `returning`.
- `sort`: `added` (default, newest first), `title`, `year`, `released`, `rating` (TMDB's score, highest first; titles without one last) or `watched` (how many profiles on this server have played it, a show counting through its episodes, then by score). There is no award data, so there is no award sort.

## Versions, editions and picking

Every available file of a movie or episode is a *version*. Tachyon scores each one in SQL (the
`file_quality` view, migration 0900) from the probe results (streams) and falls back to the parsed
release name for whatever was not probed yet:

| Part | Points |
| --- | --- |
| Resolution (4K / 1080p / 720p / 576p / 480p / unknown) | 400 / 300 / 200 / 120 / 100 / 150 |
| HDR (Dolby Vision / HDR10+ / HDR10 / HDR / HLG) | 60 / 55 / 50 / 45 / 35 |
| Video codec (AV1 / HEVC / VP9 / H.264 / VC-1) | 30 / 25 / 15 / 10 / 5 |
| Release type (Remux / Blu-ray / WEB-DL / WEBRip / HDTV / DVD / SDTV / unknown) | 150 / 120 / 100 / 80 / 60 / 50 / 30 / 70 |
| Screener / Telecine / Telesync / CAM | -200 / -300 / -400 / -500 |
| Bitrate (size / duration) | 1 per Mbit/s, at most 60 |
| Audio channels (7.1+ / 5.1 / 3+ / stereo) | 20 / 15 / 8 / 5; lossless (TrueHD, DTS-HD MA, DTS:X, FLAC, PCM) +10; Atmos / DTS:X +15 |

Which version plays when the client does not name one (the play endpoint, `files_for` of the Jellyfin
API and every "ready" or "tags" lookup use the same order):

1. a file on a source that is not `down`;
2. a file that does not look incomplete (`suspect`, below);
3. when the request carries a capability `profile`: a file that direct-plays on it, before a higher
   scored file that would need a remux or transcode;
4. the higher score;
5. the bigger file.

`POST /titles/{id}/play` with `fileId` plays exactly that version (`404` when it is not an available
file of that title, `400` for a non-numeric id). Choosing a version of another edition remembers that edition for the profile and title; later plays without `fileId` pick the best copy of it (unless every copy of it is on a source that is down).

```ts
interface Version {
  fileId: string;                // pass to POST /titles/{id}/play
  label: string;                 // "4K HDR10 · Remux · Atmos", or "Director's Cut · 1080p · Blu-ray · 5.1"
  edition: string | null;        // Director's Cut, Extended, IMAX, Theatrical, Final Cut, Remastered, ...
  source: string | null;         // release type: remux, bluray, webdl, webrip, hdtv, dvd, cam, ...
  storage: string;               // name of the Tachyon source holding the file
  size: number;                  // bytes
  score: number;                 // higher is better; can be negative (CAM)
  resolution: number | null;     // 2160, 1080, 720, 576, 480
  hdr: string | null;            // dv, hdr10+, hdr10, hdr, hlg
  videoCodec: string | null;
  audioChannels: number | null;
  atmos: boolean;
  bitrateKbps: number | null;
  preferred: boolean;            // the version played by default
  suspect?: boolean;             // only when true: looks cut short or incomplete (see below)
}
```

A copy that looks **incomplete** (an interrupted copy, a file still uploading) is flagged
`suspect`, listed after the others and never the default while a good copy exists. It is worked out
on every read, never stored, so a copy that finishes loses the flag by itself. A copy is suspect
when, compared with other copies of the same edition: its probed duration is under 85% of theirs
(or under 70% of the title's runtime when it is the only copy), or its bitrate is under a floor for
its resolution and codec (900 kbps for H.264 1080p, 500 for HEVC/AV1 1080p, ...) **and** another copy
of the same edition at the same or a lower resolution is at least twice as big. A lone copy is never
judged by size, and is never hidden: it is only marked. Apps decode `suspect` if present.

Editions come from the release name or any folder above the file (`Movie (2010) {edition-Director's
Cut}`, `Movie.2010.EXTENDED.1080p...`); the web app groups the picker by edition.

Jellyfin API: `MediaSources` has one entry per version, in the same order, and `Name` is the same
label (the file name when nothing is known about the file). The first source carries the item id.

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
    hardwareH264Only?: boolean;  // convert 10-bit, 4:2:2 and 4:4:4 H.264, which hardware decoders can't play (default false)
    maxAudioChannels?: number;   // 2 = the client plays stereo: surround is mixed down on the server with the dialogue kept at full level (a player's own downmix makes it about 8 dB quieter); absent keeps surround as it is
  };
  audioIndex?: number;           // a tracks[].index of type audio
  subtitleIndex?: number;        // the subtitle the client will show (tracks[] or subtitles[] index)
  startMs?: number;              // overrides the saved position
  fileId?: string | number;      // play this version (Version.fileId) instead of the best one
  quality?: "auto" | "original" | "high" | "medium" | "low";   // see "Picture quality"; absent = original
  qualityReason?: "connection" | "server";  // set by a player that followed the server's advice to step down
}
```

An empty list means "not declared": that dimension is not restricted (so `{"profile": {}}` direct-plays
everything). Codec and container names are case-insensitive and accept the usual aliases (`h265` =
`hevc`, `matroska` = `mkv`).

### Picture quality

The original file is the default. `quality` on the play request chooses a lower step: `high` (1080p, up
to 8 Mbit/s), `medium` (720p, 4 Mbit/s) and `low` (480p, 1.5 Mbit/s). It is a cap on the same decision as
`maxBitrateKbps` and `maxHeight` (the lower of the two wins, so the remote bitrate cap still applies) and
needs a free transcode slot. `auto` plays the original and lets the server advise a step down; `original`
never changes by itself. A level that would play the file exactly as it is counts as `original`.

```ts
interface PlayQuality {
  setting: string;               // what was asked for ("auto", "original", ...; "original" when nothing was)
  level: "original" | "high" | "medium" | "low";   // what plays
  automatic: boolean;            // the player followed the server's advice (qualityReason was sent)
  reason?: string;               // "connection" | "server"
  message?: string;              // a plain sentence to show when automatic
  options: { id: string; label: string }[];   // the levels this file can be played at, original first ("Auto" is the player's own)
}
```

To change the quality while playing, start a new play with `quality` and `startMs` at the current
position (the same way as changing audio), then stop the old session.

`POST /sessions/{id}/quality` takes the player's stalls so far, as running totals since this session began:
`{stalls: number, bufferingMs: number, bandwidthKbps?: number, bufferAheadMs?: number}` (stalls: the picture froze waiting for data; `bandwidthKbps`: the player's own estimate of its line; `bufferAheadMs`: picture buffered ahead of the playhead). Players that asked for
`auto` send it when a stall ends, when a stall lasts 10 s, and every 15 s while playing; it
answers (also `200 {"action":"none"}` for any session that did not ask for `auto`):

```ts
interface QualityAdvice {
  action: "none" | "lower" | "raise";
  level?: "original" | "high" | "medium" | "low";  // for lower / raise
  cause?: "connection" | "server" | "storage";
  message?: string;              // a plain sentence to show
}
```

The server judges the whole path. The player's own measurement of its line comes first: when its bandwidth estimate is under about 1.15 times the bitrate playing and the buffer is thin (or it stalls), the answer is `lower` to the highest level that line carries (80% of the estimate), whatever the storage does. After that come the server's own measurements: how long the first segment took, whether
segments are made as fast as they play, how many are ready ahead of the playhead, and the stalls the
player reports. Two or more stalls (or 8 s of buffering) in two minutes lead to `lower` only when a lower
quality helps: `connection` (segments wait ready and the player still stalls) and `server` (a
conversion that can't keep up). `storage` (a file copied as it is whose source is too slow to read) is
reported with `none` and a message, because a lower quality would read the same bytes (a re-encode reads
every byte of the file in real time too). It is also reported, without waiting for stalls, while the first
segment is still missing and the source's measured speed (one connection times the connections a stream
may use) cannot carry the file's bitrate. The limits are derived from that source's own measurements: the
spare speed it needs and how long a missing first segment is waited for come from its request times
(median and 95th percentile) and how long its plays usually take to the first segment; a source with no
measurement yet gets fixed defaults (1.3 times the bitrate, 8 s), as before. No fields were added. In that
case the server itself moves the session to a smaller copy the source can carry, when the title has one,
and picks such a copy to start with when it chooses among copies (kept for a few minutes, set by the
source's own numbers, so the choice does not flip-flop; `fileId` in a play request still wins). After 8
calm minutes at a level the server chose, it answers `raise` with `original`; the player offers the
way back, it never switches by itself. The reason is also written to the server log
("playback quality advice").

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
| `GET /api/v1/hls/{session}/dub/{mix}/{index.m3u8,init.mp4,{n}.m4s}` | The AI dub's audio renditions (`mix` is `duck` or `voice`; `original` is the original sound, for the fallback below). A VOD playlist of AAC fMP4 segments of 4.096 s (192 AAC frames, so they join without a gap), the whole film listed up front. Asking for a playlist, init or segment starts the dub. A segment that is not ready in 3 s, or that has nothing to dub, is the original sound for that stretch |
| `GET /api/v1/hls/{session}/master.m3u8?originalAudio=separate` | When the session offers a dub, the master playlist has an audio group `dub`: `Original` (default, no URI: it is the sound in the video stream) and one entry per mix, `LANGUAGE="ar-EG"`, `NAME="Arabic (Egyptian) (dub, voice only)"`, `URI="dub/voice/index.m3u8"`, and the stream's `AUDIO="dub"`. With `originalAudio=separate` the original is listed as a rendition of its own (`dub/original/index.m3u8`) for a player that mishandles a default entry without a URI (the video variant still carries its own audio then) |
| `GET /api/v1/subtitles/{session}/{index}.vtt` | A `subtitles[]` track as WebVTT |
| `GET /api/v1/sessions/{session}/start` | Where the start of a play is, for a loading screen: `{"stage": 2, "steps": 3, "label": "Fetching the first part", "ready": false}`. Poll it every second or two while the player has not begun. A converted (remux or transcode) start has 3 steps: `1` "Contacting storage" (nothing has come back yet), `2` "Fetching the first part" (storage is answering the converter), `3` "Preparing the stream" (the first part is being turned into a segment); `ready` turns true once the first segment has gone out. A direct play has 2 steps and the server only knows the second ("Fetching the first part": the player reads the file itself). No percentage is given because none can be measured. `410 session_ended` for an unknown session; apps that get any error (an older server answers 404) keep their plain spinner. Not covered: the wait inside `POST /titles/{id}/play` itself, before there is a session id |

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

### Stopped by an admin

An admin can end a stream from Now Playing (`POST /admin/sessions/{id}/stop`, optionally with a
message such as "Server maintenance, back in 10 minutes") or every stream at once
(`POST /admin/sessions/stop-all`). The server ends the session and everything it holds: the ffmpeg
transcode or remux, a live TV run and the tuner slot it uses, a friend's server slot, a YouTube session.

The viewer is told on its next request on that session:

- `POST /sessions/{id}/progress` (films, episodes, lessons), and `POST /youtube/videos/{id}/progress`
  for a stopped YouTube video of that profile;
- any playlist, segment or subtitle request: `/hls/{session}/...`, `/subtitles/{session}/...`,
  `/livetv/hls/{session}/...`, `/youtube/hls/{session}/...`.

The answer is `410 Gone`:

```json
{ "error": { "code": "stream_stopped", "message": "Server maintenance, back in 10 minutes", "data": { "custom": true } } }
```

`message` is what the admin wrote, shown to the viewer as it is, or **"This stream was stopped by the
server"** when they left it blank (`data.custom` is then `false`). It is never empty, so a client can
show `error.message` as it is. On this code every app shows the message and goes back to the title page
(live TV: the channel list). The stream is not retried and nothing is saved as the new position beyond
what earlier reports said.

`POST /sessions/{id}/stop` (the player closing) still answers 204, so cleaning up never fails. A direct
play can't be cut mid-file, since the player reads the file from its source without the server in between;
it is told on its next progress report, a few seconds later. Playing the title again starts a new
session, which is not stopped.

### When a source dies mid-stream

Every client is covered server-side, so the Tachyon apps, the web player and Jellyfin clients (Infuse and
others) keep playing without doing anything.

**Direct play and static streams** (`/stream/{source}/{path}`, also behind Jellyfin's `/Videos/{id}/stream`).
A read that fails, at the start or in the middle of the body, continues from an identical copy (same title and
size) on another source, from the byte where it stopped; the client sees one uninterrupted response. When no
copy answers, the request ends in `503` with a `Retry-After` header (seconds: the provider's back-off, or 30 s
while the source's circuit breaker is open, else 10 s) rather than hanging or a broken body. A file that takes
over 20 s to open counts as failing.

**HLS sessions.** When ffmpeg exits with an error, ends before the segment the client asked for, or makes no
progress for 15 s (`stall_secs`) while reads of its file are failing, the session asks for another input, in
this order:

1. an **identical copy** on a source that is not down: only the input URL changes and the playlist stays exactly
   valid;
2. else the best **other version of the same title and the same edition** whose duration is within 1 % of the
   file the session started with. Its keyframes differ, so the session switches to a transcode from the
   current segment on: ffmpeg re-encodes (to the codec and height the session started with, audio in the same
   language, copied only when it is the same codec) and cuts at the playlist's existing segment boundaries.
   Segments already served stay valid. Burned-in subtitles are dropped on such a switch.

ffmpeg restarts at the segment the client needs next. Each `(source, path)` is tried once per session; when
all are tried the segment request fails (`502`) and the session stays failed rather than looping. The switch is
logged (`warn`) and recorded in the session: Now Playing (`GET /admin/dashboard` `nowPlaying[]` and
`GET /admin/sessions`) carries

```ts
failover: null | {             // null until the stream switched or gave up
  switches: { from: string; to: string;     // "source:path"
              kind: "identical" | "version";
              reason: string;               // what failed
              segment: number;              // where ffmpeg restarted
              atMs: number;                 // unix ms
              summary: string }[];          // "switched from a:m/F.mkv to b:m/F.mkv because ..."
  exhausted: boolean;                       // every alternative was tried
  current: string;                          // "source:path" read now
}
```

Jellyfin's PlaybackInfo lists a title's versions with those on healthy sources first (live circuit-breaker
state, not only the value stored each minute), so a client never starts on a source known to be down.

### Transcode workers

With `worker_key` set, video transcodes can run on other machines (`tachyon worker`; see the site page
"Transcode workers"). Clients are not affected. The routes below are for workers; every one needs the
key as `Authorization: Bearer <worker_key>` (or `X-Worker-Key`), compared in constant time, and answers
`401` without it. They exist only when `worker_key` is set (otherwise `404`). Bodies are JSON, camelCase.

| Route | |
| --- | --- |
| `POST /api/v1/workers/register` | `{name, serverUrl, hwaccel, device?, encoders[], filters[], slots, version?}` returns `{workerId, heartbeatSecs, pollSecs}`. `serverUrl` is how the worker reaches the server; job inputs are built from it. Registering again under the same `name` replaces the entry and takes its jobs back. `400` for no name/URL or `slots` 0. |
| `POST /api/v1/workers/{id}/heartbeat` | `204`; `404` when the server does not know the worker (restarted): register again. |
| `GET /api/v1/workers/{id}/poll?wait=10` | Long poll (at most 30 s). Returns an array of messages, empty on timeout; also counts as a heartbeat. `404` for an unknown worker. |
| `PUT /api/v1/workers/jobs/{job}/segments/{name}` | Body: the raw bytes of a completed segment, `name` = `raw_00012.mp4` (five digits, at least the job's `firstSegment`). Written atomically into the session folder. `204`; `410` when the job was cancelled, finished or its session is gone (stop ffmpeg); `404` unknown job; `400` bad name. |
| `POST /api/v1/workers/jobs/{job}/finish` | `{ok, error?}` when ffmpeg ended. A failed job is run on the server instead. |

Messages from `poll`:

```json
{"type": "job", "jobId": "j1-3", "session": "<hls session>", "firstSegment": 12, "args": ["-hide_banner", "...", "-i", "https://server/stream/src/file.mkv?token=...", "...", "raw_%05d.mp4"]}
{"type": "cancel", "jobId": "j1-3"}
```

A job is one ffmpeg run starting at `firstSegment`: the exact arguments the server would have run, with
the input rewritten to an absolute server URL carrying a signed, two-hour stream token (valid for
`/stream` only, it belongs to no account) and the output pattern relative, to be run in a scratch folder.
The worker uploads each `raw_%05d.mp4` once the next one has started (or ffmpeg has ended). The init
segment and finished HLS segments are derived by the server from those files as for a local ffmpeg.

`GET /api/v1/admin/workers` (admin) returns `{enabled, workers: [{id, name, hwaccel, encoders[], slots,
slotsInUse, online, lastHeartbeatAgoSecs, connectedSecs, version, jobs: [{id, session, firstSegment,
segmentsUploaded, runningSecs}]}]}`. A worker is `online` until it has been silent for
`worker_dead_secs` (default 15).

Scheduling: a session whose video is re-encoded goes to the best live worker with a free slot and a suitable
encoder (hardware before software, then most free slots) when `prefer_workers` is `true` (default), or
only once `max_transcodes` is exceeded when `false`. Worker slots add to the `max_transcodes` limit. A
worker silent for `worker_dead_secs`, or a job that uploads nothing for `worker_stall_secs` (twice that
before its first segment), is taken back: the server starts a local ffmpeg at the next segment that is
missing.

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
- **AI** tracks (see [AI features](#ai-features-bring-your-own-llm)) carry `generated: "ai-transcription"` or
  `"ai-translation"` and `external: true`; their `state` is `pending` or `ready`.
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
| `worker_key`, `prefer_workers`, `worker_dead_secs`, `worker_stall_secs` | off, `true`, `15`, `15` | remote transcode workers, see [Transcode workers](#transcode-workers) |
| `probe_per_minute` | `30` | background probe budget (0 = off) |
| `trickplay_per_hour` | automatic | ceiling on files given scrub thumbnails per hour (absent = the server paces itself, 0 = off) |
| `markers_per_hour` | automatic | ceiling on episodes and films scanned for intro and credits per hour (absent = automatic, 0 = off) |
| `loudness_per_hour` | automatic | ceiling on files measured for volume levelling per hour (absent = automatic, 0 = off) |
| `trickplay_dir` | `<cache_dir>/trickplay` | thumbnail sheets |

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
| `GET /music/tracks/{id}/lyrics` | `{ synced: [{ms, text}] \| null, plain, source, instrumental }`. Tries the embedded tag (LRC in a tag counts as synced), a sidecar `.lrc`/`.txt` next to the file, then [LRCLIB](https://lrclib.net) (free, no key). Results and misses are cached; a miss is retried online after 30 days. Switch online lookups off with the `lyrics` setting `{"online": false}` (`lrclibUrl` points at a mirror). `source` is `embedded`, `sidecar`, `lrclib` or null. |
| `GET /music/playlists`, `POST /music/playlists` | The profile's music playlists: `{items: [{id, name, description, trackCount, durationMs, covers: [artUrl ≤4], updatedAt}]}`. `POST {name, description?, trackIds?}` returns the playlist with `items`. |
| `GET /music/playlists/{id}`, `PATCH`, `DELETE` | A playlist with `items: [TrackDto + itemId]` (a track may appear twice). `PATCH {name?, description?}`. Other profiles' playlists answer `404`. |
| `POST /music/playlists/{id}/tracks` | `{trackIds, position?}` inserts before `position` (default the end). Unknown or hidden tracks are `404`. |
| `DELETE /music/playlists/{id}/tracks/{itemId}`, `PUT /music/playlists/{id}/order` | Remove an entry; reorder with `{itemIds}` listing every entry once. |
| `GET /music/imports`, `POST /music/imports` | Playlist import (YouTube and YouTube Music links today). `POST {url, name?, syncMode?}` (`syncMode`: `off` (default), `add` (only new songs) or `mirror` (add and remove so it matches)) makes the music playlist at once and returns the import; asking again for the same link returns the existing import (and retries one that couldn't be read). The list answers `{enabled, youtube, limit: {daily, used, remaining, resumesAt}, imports: [...]}`. An import: `{id, playlistId, source, url, title, syncMode, state: fetching\|working\|done\|failed, error, truncated, maxTracks, lastSyncedAt, progress: {total, ready, requested, queued, finding, notFound}, progressText, limitMessage, resumesAt, unmatched: [{position, title, artist, reason, status}]}`. Songs the library has join the playlist at once; the others are looked up on MusicBrainz and requested through the music requests, at most `limit.daily` songs per person per 24 hours (the rest stay `queued` and are requested over the following days, in playlist order, by a background job); each joins the playlist in its place when it arrives. A music playlist's own page has `importId` and `waiting` when it came from an import. Needs the same permission as music requests; at most 6 new imports an hour and 3 at a time. |
| `GET /music/imports/{id}`, `PUT`, `DELETE` | One import with `limit`. `PUT {syncMode}` changes whether it follows its source (re-read every few hours; a source that comes back empty never removes anything). `DELETE` stops the import; the playlist and what is in it stay. |
| `GET /admin/playlist-import`, `PUT` | Admin: `{enabled, dailyLimit (200), maxTracks (2000), syncHours (6)}`. `PUT /admin/users/{id}/playlist-import-limit {limit: n\|null}` sets one person's songs-a-day (null: the server's default); `GET /admin/users` shows it as `playlistImportLimit`. |
| `POST /music/queue` with `playlistId` | Queues a playlist (with `shuffle`, `startTrackId`). |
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
  description; descriptionRich?: RichBlock[]; publisher; language; isbn;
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

## Courses

A library of kind `courses` holds video courses (Udemy downloads, "100 Days of Code", a folder of lectures). `GET /libraries` lists it like any library with `kind: "courses"` and the number of courses as `count`; open it with `GET /courses?library={id}`.

A course is stored as a **show**, its sections as **seasons** and its lessons as **episodes**. So everything that works for an episode works for a lesson, and apps should reuse it:

- **Play** a lesson with `POST /titles/{lessonId}/play` (same body, same session, same subtitles, same `/sessions/{id}/progress` and `/sessions/{id}/stop` as any episode). Progress and "watched" are the normal ones: a lesson counts as done at 92% (or 3 minutes before the end of anything over 30 minutes).
- **Autoplay**: the play response's `next` is the lesson after this one (the first of the next section after a section's last); it is empty after the last lesson.
- **Subtitles** next to a lesson (`.srt`, `.vtt`) are attached to its play session like those of an episode.
- The title routes (`/titles/{courseId}`, `/children`) work too, for old apps that do not know courses, but the routes below give what a course page needs.

```ts
interface CourseCard {
  id: string;                 // the course's title id
  libraryId: string | null;
  title: string; instructor: string | null; category: string | null;   // "Programming", "Design", "Business" ...
  art: Art;                   // the cover; poster is null when there is none (use art.bg / art.ink)
  sectionCount: number; lessonCount: number; completedLessons: number;
  percent: number;            // whole percent of lessons done; 100 only when all are
  durationMs: number;         // all lessons together
  continueLessonId: string | null;  // what "Continue course" opens
  completed: boolean;
  lastPlayedAt: string | null;      // this profile's last play in the course (ISO 8601)
  addedAt: string;
  speed: number;              // playback speed chosen for this course, 1.0 when none
}
interface CourseDetail extends CourseCard {
  description: string | null;
  continue: { lessonId; sectionId; sectionTitle; title; index: number; positionMs: number | null; resuming: boolean } | null;
  sections: {
    id; number: number; title; lessonCount; completedLessons; percent; completed: boolean; durationMs;
    resources: Resource[];    // files for the whole section
    lessons: {
      id;                     // play it with POST /titles/{id}/play
      number: number;         // inside its section, from 1
      index: number;          // in the whole course, from 1
      title; durationMs: number | null; positionMs: number | null;
      watched: boolean; progress: number | null;   // 0..1 for a lesson part-way through
      resources: Resource[];  // files for this lesson
    }[];
  }[];
  resources: Resource[];      // files for the whole course (syllabus, source code)
}
interface Resource {
  id; name; kind: "pdf" | "archive" | "code" | "document" | "image" | "subtitle" | "other";
  mime; size: number;         // bytes
  url: string;                // /api/v1/courses/{courseId}/resources/{id}/file
}
```

`continue` and `continueLessonId` follow the same rule as "Continue watching" for a show: the lesson you stopped part-way through, else the one after the last lesson you finished, else the first one not done. When every lesson is done it is the first lesson, `completed` is true and an app says "Watch again". `resuming` is true when it is part-way through (the button says "Continue", otherwise "Start").

Only lessons whose file is currently available are listed and counted; a course with none is not listed.

| Route | Purpose |
| --- | --- |
| `GET /courses?library=&q=&category=&status=&sort=&limit=&cursor=` | `{items: CourseCard[], nextCursor}`. `q` searches title, instructor and category; `category` is exact (case-insensitive); `status` is `inprogress`, `notstarted` or `completed`; `sort` is `recent` (added, default), `name`, `lastPlayed` or `progress`. A "Continue learning" row is `?status=inprogress&sort=lastPlayed`. |
| `GET /courses/categories?library=` | `{categories: [{name, count}]}`, most courses first, for filter chips. |
| `GET /courses/{id}` | `CourseDetail`. `404` when it is not a course or in a library the profile cannot see. |
| `PUT /courses/{id}/speed` | Body `{speed: 1.25}` (0.25 to 4); remembered per profile and course; answers `{speed}`. Apps offer 0.5 to 3. Apply it to the player when a lesson of the course starts. |
| `DELETE /courses/{id}/speed` | Back to 1.0; `204`. |
| `POST /courses/{id}/done`, `DELETE ...` | Mark every lesson done, or forget all progress; `204`. |
| `POST /courses/{id}/sections/{sectionId}/done`, `DELETE ...` | The same for one section. |
| `POST /courses/{id}/lessons/{lessonId}/done`, `DELETE ...` | The same for one lesson (`POST /titles/{lessonId}/watched` does the same). `404` when the section or lesson is not in that course. |
| `GET /courses/{id}/resources/{resourceId}/file` | Download a resource: `Range`-capable, `Content-Disposition: attachment` with its name. Apps without a way to open the file (TVs) list the names only. |

Example (shortened):

```json
{
  "id": "812", "libraryId": "7", "title": "Rust for Beginners", "instructor": "Ada Lovelace", "category": "Programming",
  "art": { "poster": "/api/v1/art/9f2c...", "backdrop": null, "thumb": null, "bg": "#1b2a41", "ink": "#e8eef7" },
  "sectionCount": 2, "lessonCount": 4, "completedLessons": 2, "percent": 50, "durationMs": 2400000,
  "continueLessonId": "820", "completed": false, "lastPlayedAt": "2026-03-02T19:40:11Z", "addedAt": "2026-02-11T08:00:00Z", "speed": 1.25,
  "description": "A first course in Rust.",
  "continue": { "lessonId": "820", "sectionId": "817", "sectionTitle": "Ownership", "title": "Borrowing", "index": 3, "positionMs": null, "resuming": false },
  "sections": [{
    "id": "813", "number": 1, "title": "Getting started", "lessonCount": 2, "completedLessons": 2, "percent": 100, "completed": true, "durationMs": 1200000,
    "resources": [],
    "lessons": [{
      "id": "814", "number": 1, "index": 1, "title": "Welcome", "durationMs": 600000, "positionMs": null, "watched": true, "progress": null,
      "resources": [{ "id": "31", "name": "slides.pdf", "kind": "pdf", "mime": "application/pdf", "size": 482113, "url": "/api/v1/courses/812/resources/31/file" }]
    }]
  }],
  "resources": [{ "id": "32", "name": "code.zip", "kind": "archive", "mime": "application/zip", "size": 90211, "url": "/api/v1/courses/812/resources/32/file" }]
}
```

### How a course folder is read

Everything in a courses library is read by folder, never by file name as a film or show, so none of it goes to TMDB or Review. A folder is a course when it holds videos, has `Section 01`, `Chapter 3`, `Day 12`, `01 - Introduction` style folders in it, or is named like a course ("Udemy - ...", "... Bootcamp"); a category folder around courses (`Programming/`) is looked through, and videos straight in the library's folder make one more course. Sections are the folders with videos, lessons are the videos, both in natural order (2 before 10). Names are tidied: `[FreeCourseSite.com]`, `Udemy -`, site names, quality tags, numbering (`001`, `10.`, `Lecture 12 -`) and dots used as spaces are dropped. PDFs, zips, code, documents, pictures and `.srt`/`.vtt` files are attached to the lesson with the same name (or number), else to the section, else to the course; a picture named `cover`/`poster`/`folder` (or the only one) is the cover, otherwise the first lesson's video gives one. Lessons are identified by their file, so a rescan that adds or renumbers sections keeps every lesson's progress. The downloads are only read while a courses library exists.

Admin: a `courses` library is created like any other (`POST /admin/libraries` with `kind: "courses"`); files in it are never sent to TMDB and never listed for review. `GET /admin/libraries/suggestions` lists folders that look like a good home for a library (today: course folders such as `misc/edu`, as `{kind: "courses", name, source, pathPrefix, files, bytes, currentLibrary, rules}`; `rules` is ready to post as the new library's rules, and `currentLibrary` names the library the files are in now; a courses library with a folder rule wins over an earlier library, so nothing has to be excluded there), which the setup screen offers as one-click libraries.

### AI help with courses (admin, optional)

With an AI model set up in Settings (the same AI settings, "organise" on), the server looks at each course the scan made: it suggests a clean title, the instructor (only if the names say it), a short description and a category (one of Programming, Web Development, Data Science, IT & Software, Design, Photography & Video, Business, Marketing, Finance, Music, Personal Development, Health & Fitness, Language, Science & Maths, Other); it offers sections for a course whose lessons sit in one flat folder (12 or more lessons); and it looks at courses that share a folder for parts of one course and for a few loose lessons that belong to another course. Suggestions at or above 0.85 confidence (the match assistant's threshold) are applied at once; the rest wait in the Courses tab of Review. A change of title, description, instructor or category by the AI or by hand is kept when the folder is scanned again; sections and groupings are kept as hints. Every applied suggestion can be undone.

```ts
interface CourseSuggestion {
  id: number;
  kind: 'details' | 'sections' | 'merge' | 'stray';
  status: 'pending' | 'accepted' | 'rejected' | 'undone';
  auto: boolean;                 // applied by itself
  courseId: string | null;
  course: { title: string | null; instructor: string | null; category: string | null; description: string | null; lessons: number | null };
  source: string; folder: string;
  confidence: number;            // 0..1
  explanation: string; model: string | null;
  proposal: unknown;             // by kind, below
  createdAt: string; decidedAt: string | null;
}
// details: { title, instructor|null, description, category }
// sections: { sections: [{ title, start /* path of the first lesson */ }], preview: [{ title, firstLesson }] }
// merge:   { root /* the folder that becomes the course */, courses: [{ id, title }] }
// stray:   { from: { id, title }, into: { id, title }, lessons: string[], assignments: [{ path, course /* folder */ }] }
```

| Route | |
|---|---|
| `GET /admin/courses/review?status=&limit=&offset=` | `{items: CourseSuggestion[], counts: {pending, accepted, rejected, undone}}`; status is `pending` (default list for the tab), `accepted`, `rejected`, `undone` or `all`; pending first, most confident first |
| `POST /admin/courses/review/{id}/accept` | applies it (courses are rebuilt from their folders, so lessons keep their progress) → `{id, status, note}` |
| `POST /admin/courses/review/{id}/reject` | → 204 |
| `POST /admin/courses/review/{id}/undo` | puts back what was there (accepted only); 409 otherwise |
| `POST /admin/courses/review/scan?limit=` | runs the assistant now and waits: `{queued, autoApplied, failed, stopped}`; 503 when AI is not set up; the server also runs it every 30 minutes as the "AI course assistant" task |

Lessons moved into another course by a `stray` suggestion start as new lessons there (their old progress stays with the lesson that was removed). Courses never appear in `GET /admin/review/matches`.

## Admin

Everything under `/api/v1/admin/*` needs an admin bearer token (`Authorization: Bearer`, or `?token=` for the SSE log stream). A signed-in non-admin gets `403 forbidden`; no token gets `401`. Admin status is read from the database on every request, so promoting or demoting a user takes effect immediately. Errors use the usual `{error:{code,message}}` envelope. `users` in the login response carries `admin: true` for admins.

Library access is stored per user in `users.permissions` (jsonb): `{"admin": bool, "libraries": [id,...] | null, "maxRating": string | null}`. `libraries: null` means every library. Non-admins only see titles whose root library is in the list (home rows, library lists, search, detail, children, next-up, play and watched all enforce it; a hidden title is a `404`, never a `403`). `maxRating` is stored and returned for clients; it is not yet enforced server-side.

| Route | Purpose |
| --- | --- |
| `GET /admin/dashboard` | Server (name, version, uptime, listen), system (CPU %, load, RAM, process RSS, cache disk), cache, per-library counts, unassigned titles, totals, indexer stats, sources with health and connections, now playing, recent plays and additions. Library counts are cached for 20 s. |
| `GET /admin/sessions` | Live streams (seen within 150 s): films and episodes, plus live TV channels and YouTube videos (`kind` `live` / `youtube`, no position): user, profile, title, state, delivery method (`direct`/`remux`/`transcode`), position, client, IP, bitrate, `failover` (see [When a source dies mid-stream](#when-a-source-dies-mid-stream)). |
| `POST /admin/sessions/{id}/stop` | Admin only (not the look-only diagnostics account). Body `{message?}` (up to 300 characters, shown to the viewer; blank = the standard wording). Ends one stream of any kind (film or episode, live TV, YouTube) and what it holds, see [Stopped by an admin](#stopped-by-an-admin). `{stopped: 1, streams: [{id, kind, title, user}]}`, or `404` when it has already ended. |
| `POST /admin/sessions/stop-all` | Admin only. Body `{message?}`. Stops every stream listed by `GET /admin/sessions`, for maintenance. `{stopped, streams}`. |
| `GET /admin/activity/stops?limit=` | Who stopped which stream, newest first: `{items: [{id, stoppedAt, admin, kind, title, user, profile, client, message, all}]}` (`all`: by "Stop all streams"). Also in the server log. |
| `GET /admin/activity/history?q=&user=&cursor=&limit=` | Paged play history (the built-in Tautulli). Names are snapshotted, so history survives deleting titles or users. |
| `GET /admin/activity/stats?days=` | Plays and minutes per day, top titles, per user, by client, by delivery method. |
| `GET /admin/libraries` | `{libraries, unassigned, sources}`; each library has `rules` of `{sources, pathPrefixes, excludePrefixes, all}`. |
| `POST /admin/libraries` | Create `{name, kind, rules}`. |
| `PUT /admin/libraries/{id}` | Replace name, kind and rules. |
| `DELETE /admin/libraries/{id}` | Delete. Titles are kept (unassigned) and the id is removed from users' access lists and invites. |
| `POST /admin/libraries/refresh` | Re-evaluate library rules for every title; `{reassigned}`. |
| `GET /admin/libraries/unassigned` | The files no library takes, grouped by source and top folder (a folder holding both films and shows gives the odd sub-folder a group of its own, and the main group lists it in `excludePrefixes`). Per group: `files`, `bytes`, `guess` (`shows`, `movies`, `music`, `books`, `courses` or null, from the release parser and file types), `counts`, the `libraries` of that kind, `newLibraryName`, `leftOut`. `totals` has `needRule`, `leftOut` and `waitingForRefresh` (a rule already takes them). `copies` lists the files that are copies of files a library holds through another source (same size, and the same name, which covers the same path under another source's mount, or from 1 MB up the same release read from the name) as `{files, bytes, leftOut, groups: [{source, pathPrefix, files, bytes, via, leftOut}]}`; they are not in `groups` or the totals, and the dashboard's "unassigned" does not count them. Aggregated in SQL; the answer is reused for 5 minutes (changes to rules and left-out clear it). |
| `POST /admin/libraries/suggestions/add` | `{source, pathPrefix, excludePrefixes?, libraryId}` (or `{kind, name}` for a new library): adds the rule and files only those files; `{reassigned}`. |
| `POST /admin/libraries/left-out`, `DELETE /admin/libraries/left-out?source=&pathPrefix=` | Keep a folder out of the suggestions (remembered), or suggest it again. With `copiesOnly` (body or query) it is the copies found under the folder that are left out, and the folder itself is untouched. |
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
| `GET /admin/invites`, `POST /admin/invites`, `DELETE /admin/invites/{code}` | Create `{expiresInHours, maxUses, libraries, note?}`. Codes are 12 unambiguous characters. Each invite has `status` of `active`, `used` or `expired`, and a `path` (`/invite/{code}`) to turn into a link. `url` is that page on the public URL, and `joinLink` is the link that opens the apps, `https://<landing domain>/join#s=<server URL>&c=<code>&n=<server name>` (what follows `#` never leaves the browser; see `landing/README.md`). Both are null until the `public_url` setting is set; `publicUrlSet` says whether it is (the admin screens warn that friends outside the home network can't reach the server when it isn't). |
| `GET /admin/settings`, `PUT /admin/settings` | Typed settings with `min`/`max`, `unit`, `default` (the built-in one), `section` (where the Server settings page shows it), `fileKey` (its key in `tachyon.toml`, when the file has one), `restart` (applies after a restart) and `restartPending` (saved, but the running server still uses the old value). Types are `string`, `bool`, `int`, `number`, `select`, `list` and `secret`. A secret is never sent: only `isSet`. The answer also has the startup part of the config file, read only and secret-redacted (`config`), `restartPending` (keys), `canRestart` and `configFile` (`{name, writable, note, backupFolder}`). `PUT` takes `{key: value}`, validates every value (one bad value saves none, `400` with a plain message), and returns `{saved, restartRequired, unchecked, canRestart, file}`; `file` is `{written, backup, error}`: a save also writes the value into `tachyon.toml` (comments and layout kept, atomic), and when that is not possible the save still succeeds in the database and `error` says why (`could not write tachyon.toml: ...`). Stored in the `settings` table, which wins over the file. Settings with `nullable: true` (`trickplay_per_hour`, `markers_per_hour`, `loudness_per_hour`) may be sent as `null` or an empty string: blank means automatic, `0` means off, a number caps starts per hour. |
| `DELETE /admin/settings/{key}` | Back to the built-in default (and out of the config file). Same answer as `PUT`, plus `reset` and `value`. |
| `GET /admin/settings/history?key=&limit=` | Who changed what, newest first: `{history: [{id, at, by, key, label, secret, old, new, action, canUndo}]}` (`action`: `change`, `reset`, `undo` or `restore`). A secret is recorded as changed only (`old` and `new` are `null`, `canUndo` false). |
| `POST /admin/settings/history/{id}/undo` | Put the setting back to the value it had before that change (a history entry of its own). `400` for a secret, `404` for an unknown id. Answers like `PUT`. |
| `GET /admin/settings/backups`, `POST /admin/settings/backups` | The copies of `tachyon.toml` kept before changes were written, newest first (`{backups: [{name, at, bytes}], cadence, keep, keepUnit}`); `POST` makes one now. They live in a `tachyon-config-backups` folder beside the file, as private as the file. How often one is made and how long they are kept are the settings `config_backup_cadence` (`change`, `hourly`, `daily`, `weekly`), `config_backup_keep` and `config_backup_keep_unit` (`days`, `weeks`, `months`); the newest copy is always kept. |
| `GET /admin/settings/backups/{name}` | A backup to download as text, with passwords, keys, tokens and the credentials in addresses hidden. `404` for a name that is not a backup. |
| `POST /admin/settings/backups/{name}/restore` | Validate the backup, back the current file up, put the backup in its place and apply the settings it holds in the database (each a history entry; a key it does not mention goes back to its default). `400` when it holds a value the settings would refuse. Answers like `PUT` plus `startupChanged` (the part of the file only a restart reads differs). |
| `POST /admin/settings/restart` | Restart so changes that need it apply. Nobody watching: at once. Otherwise `restart-notice.json` is written so the apps show "Tachyon is restarting", and the server restarts 30 seconds later: `{warned, inSecs}`. `409` when nothing would start it again (`canRestart: false`). |
| `GET /admin/workers` | Remote transcode workers: capabilities, slots in use, last heartbeat; see [Transcode workers](#transcode-workers). |
| `GET /admin/tasks`, `POST /admin/tasks/{id}/run` | Scheduled tasks (re-sync, indexer, health checks, library refresh, ...) with last/next run and result. "Run now" returns `409` for a task that is already running or cannot be run by hand. The background analysis tasks (`trickplay`, `markers`, `loudness`) also carry `pace`: `{mode: "automatic"|"ceiling"|"off", ceilingPerHour, state: "running"|"waiting"|"idle"|"off", limit, message, perHour}`. `limit` says what holds the job back (`viewers`, `errors`, `requests`, `cpu`, `slow_reads`, `bandwidth`, `ceiling`, else null) and `message` says it in words ("Waiting: someone is watching", "Limited by Real-Debrid requests", "Limited by CPU"); `perHour` is jobs started per hour at the current pace. Those tasks also carry `last24h: {made, stopped}`: items finished (for `trickplay`, sets of preview thumbnails) in the last 24 hours, and how many times a running job was stopped to give way to a viewer on its own source or a source that pushed back (counted since the server started). Preview sets are cut one sheet at a time and kept, so a stopped job carries on after the sheets it made; viewers on other sources only slow it down. `pace.backlog` (once counted) is `{waiting, episodes, films, etaSecs, countedAt}`: what the job would pick next (indexed, available files without a result), and `etaSecs`, the seconds to get through it at the current pace (`null` while nothing is getting done). The server counts only while the panel is being looked at, and at most every 15 minutes. |
| `GET /admin/logs?level=&q=&after=&limit=` | The last 5,000 server log lines (ring buffer fed by a tracing layer), filtered by minimum level and text; `after` is a sequence number for polling. |
| `GET /admin/logs/stream?level=&q=&token=` | Server-sent events: one `log` event per new line (JSON `LogLine`). |
| `GET /admin/duplicates?offset=&limit=` | Read-only duplicate report: titles with redundant copies, i.e. a file of the same edition for which another copy has a higher score and is the same or better in resolution, HDR, release type, codec, bitrate and audio. `{titles, redundantFiles, reclaimableBytes, offset, limit, items}`, items sorted by space used (`limit` 1..200, default 50). Each item is `{titleId, kind, title, showTitle, code, year, reclaimableBytes, copies}`; every copy is a `Version` plus `path`, `redundant` and `keptBy` (the `fileId` that makes it redundant). Nothing is deleted. |
| `GET /admin/setup`, `POST /admin/sources/test`, `POST /admin/sources`, `DELETE /admin/sources/{name}`, `POST /admin/setup/tmdb`, `POST /admin/restart` | First-run setup and sources added in the web app; see [Setup](#setup-remote-access-and-updates). |
| `GET /admin/remote`, `POST /admin/remote/nonce`, `POST /admin/remote/check` | Remote access page and reachability test. |
| `GET /admin/update` | Latest release and the upgrade command for this install. |
| `GET /admin/about` | Version, license, OS/arch, uptime, database version, cache dir, log buffer fill. |

Public (no token): `GET /auth/invite/{code}` returns `{valid, expiresAt, serverName}` (`404` for an invalid, expired or used-up code, or when invites are off), and `POST /auth/invite/{code}` with `{username, password}` creates the account with the invite's library access, redeems one use atomically, and returns the same body as `POST /auth/login`.

### Signing in a TV from a phone

The TV asks for a code, shows it (with a QR code holding the server address and the code), and polls. A signed-in phone approves it and the server makes a **new** session for the TV (its own name and address, so it shows under the person's devices and can be signed out there); the phone's own token is never handed on. Codes live ten minutes, in memory.

- `POST /auth/pair/start` (no token): `{code, secret, expiresIn}`. `code` is six characters (no 0/O/1/I/L); `secret` stays on the TV.
- `GET /auth/pair/{code}?secret=...` (no token, the TV): `{status: "pending"}`, or once, `{status: "approved", login}` (the same body as `POST /auth/login`). `404` when the code ran out.
- `GET /auth/pair/{code}/info` (signed in, the phone): `{valid: true, device}` ("Apple TV"), or `404`. Wrong codes are slowed like sign-in.
- `POST /auth/pair` (signed in) with `{code}`: approves; `{ok: true, device}`. `404` for a wrong or old code, `409` when already answered.

The QR holds `tachyon://pair?s=<server URL>&c=<code>`. The TV's session is on the profile the phone is using.

### Email sign-in

An email on an account is used only once its link has been opened. Passwords stay optional: an admin can create an account with an `email` and no `password` (its hash is `!`, which matches nothing), and that person signs in by email only. The `email_signin_enabled` setting (off by default) turns sign-in links on or off; the server's `public_url` must be set, because the links point at it. Sign-in links go out through the sign-in relay when `email_relay_url` is set and this server is registered with it (the relay mails them, so the server needs no mail setup); otherwise, and for confirmation links, mail goes through the `Mailer` trait (`ApiState::with_mailer`) and, until a real sender is plugged in, nothing is sent.

- `GET /me/email` (signed in): `{email, confirmed, pending, signInEnabled}`. `PUT /me/email {email}` mails a confirmation link (`202`, same body); five a hour at most. `DELETE /me/email` removes it (`409` for an account with no password: it would lock them out).
- `GET /admin/users/{id}/email`, `PUT` and `DELETE`: the same for an admin on someone else's account (admins only).
- `GET /auth/email` (no token): `{enabled, relayUrl}`, so apps know whether to show "Email me a sign-in link". `relayUrl` is the sign-in relay this server is registered with (else null): a TV shows a QR code for `<relayUrl>/tv#c=<pair code>`. Setting `email_relay_url` (admin) turns the relay on; the server then registers its confirmed emails with it, signed with its own key (see docs/design/sign-in.md).
- `POST /auth/email/confirm {token}` (no token): opens a confirmation link. Single use, 24 hours. `409` if another account has the address.
- `POST /auth/email/link {email, pairCode?}` (no token): `pairCode` is a TV's sign-in code; the link then ends `&pair=CODE` and the web page also approves that TV once it has signed in. Always `200 {ok, message}` whether or not the address has an account or the setting is on, so addresses can't be probed. Rate limited per address and per email; only the newest link works; it works once, for 15 minutes.
- `POST /auth/email/redeem {token, code?}` (no token): the same body as `POST /auth/login`; a session of its own that shows under the person's devices. An account with two-factor answers `two_factor_required` (the link is not used up) until `code` is sent.

The links in the mail are `<public_url>/confirm-email?token=...` and `<public_url>/email-sign-in?token=...` (web pages that call the two routes above; the sign-in page needs a button press so mail scanners that open links do not use it up). Only the SHA-256 of a token is stored.

Clients may send `X-Tachyon-Client: <name>` on play and progress requests; it is shown in Now Playing and history (otherwise the `User-Agent` is summarised).


### Setup, remote access and updates

**First run.** `GET /auth/setup` answers `{needed: true}` while the server has no users; `POST /auth/setup` `{username, password}` (8+ characters) then creates the admin account and signs it in (`409` afterwards). The web app's wizard (`/setup`) goes on with admin routes: sources, libraries, a metadata key, restart.

| Route | Purpose |
| --- | --- |
| `GET /admin/setup` | `{sources, addedInWebApp, libraries, tmdb: {configured, pendingRestart}, restartRequired, canRestart}`. |
| `POST /admin/sources/test` | Try a source without saving it. Body `{kind: "local"\|"http", root, baseUrl, user?, password?}`; answers like `POST /admin/sources/{name}/test`. `400` for a malformed source. Credentials are never echoed. |
| `POST /admin/sources` | Add a source `{name, kind, root \| baseUrl, user?, password?, maxConnections?}` (`name`: lowercase letters, digits, `-`, `_`, 40 characters). It is registered in the catalog at once, so libraries can use it, and starts serving after the next restart: `201 {name, kind, restartRequired: true}`. `409` on a taken name. The config is stored in the `settings` table (key `extra_sources`) and added to the config file's sources at startup; it is never shown by `GET /admin/settings`. |
| `DELETE /admin/sources/{name}` | Forget a source added this way (`204`; `404` for one from `tachyon.toml`). Its catalog entry and files stay. |
| `POST /admin/setup/tmdb` | `{apiKey}` (v3 key or v4 read token). Checked against TMDB (`400` if rejected; kept, with `verified: false`, if TMDB cannot be reached), stored, used at the next start unless `tmdb_api_key` is in the file. An empty key removes it. |
| `GET /admin/backups`, `POST /admin/backups` | The database backups (`dir`, `running`, `lastError`, `items` with `name`, `bytes`, `at`), and making one now in the background. The settings `backups_enabled` (on), `backups_keep` (7) and `backups_dir` decide the rest. |
| `POST /admin/restart` | `202`; the process exits cleanly a moment later so systemd or Docker starts it again. `409` when neither supervises it (`canRestart: false`). |

**Remote access.** Config keys (all in `tachyon.toml`): `public_url`, `trusted_proxies` (addresses or CIDR ranges; default loopback only; `[]` trusts none), `remote_max_bitrate_kbps` (0 = no cap), `update_check`. The Settings values `public_url` and `remote_max_bitrate_kbps` override the file once saved.

- **Client address.** `X-Forwarded-For` (then `X-Real-IP`) is believed only when the connection comes from a trusted proxy; the chain is read from the right, skipping trusted proxies, so a client cannot invent its address. Anyone else is judged by the connection itself.
- **Local network.** Loopback, RFC 1918 (`10/8`, `172.16/12`, `192.168/16`), link-local and IPv6 unique-local / link-local addresses are LAN. Tailscale (`100.64.0.0/10`) is not.
- **Remote bitrate cap.** `POST /titles/{id}/play` from a non-LAN client gets `profile.maxBitrateKbps = min(client's, cap)` (an empty profile if it sent none), so the normal decision transcodes what is above the cap, when transcoding is available.
- **Sign-in limits.** `POST /auth/login` counts failures per address and user name (5 free, then locked 5 s, 10 s, 20 s ... up to 15 min) and per address across names (20 free). A locked caller gets `429 too_many_requests` with `Retry-After` even with the right password; a good sign-in clears the pair. Counters live in memory.

| Route | Purpose |
| --- | --- |
| `GET /admin/remote` | `{listen, lanUrls, publicUrl, publicUrlSource, trustedProxies, remoteMaxBitrateKbps, you: {ip, lan, viaTrustedProxy, host}, warnings: [{level, text}], snippets: {caddy, nginx, traefik, tailscale}, healthPath}`. `you` is how the server sees this request; `warnings` flag plain-http public URLs and forwarded headers from untrusted peers. |
| `POST /admin/remote/nonce` | Optional body `{publicUrl}` (else the saved one; `400` if none). Returns `{nonce, url, expiresInSecs}`: a one-time code (10 minutes) and `<publicUrl>/api/v1/health?nonce=...` for the browser to fetch. |
| `GET /health?nonce=` | Public. `{ok: true, nonce}` where `nonce` echoes only a code this server issued (else `null`); CORS `*`, never cached. Notes the host and address the request arrived from. |
| `POST /admin/remote/check` | `{nonce, ok, error?}` where `ok` says the browser read the nonce back. Returns `{reachable, arrived, arrivedVia, arrivedFrom, message, browserError, note}`; `reachable` needs both the browser's `ok` and the server having seen the request arrive. |

**Updates.** `GET /admin/update` returns `{enabled, current, latest, updateAvailable, url, notes, checkedAt, error, install: {method, command, alternative?, note}}`. The server asks `https://api.github.com/repos/moderniselife/Tachyon/releases/latest` lazily, at most once every 12 hours (an hour after a failure); `update_check = false` in the file or `update_check_enabled = false` in Settings turns it off (nothing is fetched). Pre-releases and drafts are ignored. Nothing is downloaded or replaced: `install.method` is `docker` (`docker compose pull && docker compose up -d`), `script` (re-run `install.sh`) or `unknown`, from `TACHYON_INSTALL_METHOD`, set by the Docker image and `install.sh`.

### Server updates decided by a poll

A new server build waits for a quiet moment. With polls on (the default), Tachyon asks the people watching and the Discord channel when it should go in, so it does not wait for hours. `deploy/auto-update.sh` stages a build and writes `update-staged.json` beside the server (`{commit, stagedAt, changes[], urgent}`; `urgent` when one of the commits has an `Urgent:` line in its body). Tachyon posts a Discord poll (through the notification webhook, or as the bot) and shows the same choices in the apps' "restart coming" banner. The choices are `now`, `1h` (in 1 hour), `3h` (in 3 hours), `night` (tonight at 3 am in the admin's time zone, Australia/Sydney unless changed) and `tomorrow` (24 hours after the build was staged). The vote closes after an hour, or as soon as everyone who is watching has voted. The most votes win, a tie goes to the later time, no votes means `3h`. Nothing waits longer than 24 hours after staging, it goes in earlier when nobody is watching, and a newer build replaces a waiting one but keeps its poll and deadline. An urgent build skips the poll: it is announced and goes in five minutes later. Tachyon writes the decided time to `deploy-at` (unix seconds); `deploy/deploy-when-idle.sh` installs at that time with the usual 30 second warning.

| Route | Purpose |
| --- | --- |
| `GET /server/notice` | Public. `{restartAt, update}`: `restartAt` as before (unix seconds, the restart that is about to happen; also set five minutes ahead for an urgent fix), and `update`, `null` or `{state: "voting"\|"decided"\|"urgent", closesAt, installAt, summary[], choices: [{id, label, at, votes}], decided}`. `at` is when a choice would install if decided now (unix seconds): show it in the viewer's own time zone. Older servers send no `update`: show the plain notice. |
| `GET /update/poll` | Signed in. `{update, myVote}`. |
| `POST /update/vote` | Signed in. `{choice}`; one vote per account, changeable until the vote closes. Answers like `GET /update/poll`. `404` no update waits, `409` the vote has closed, `400` unknown choice. In-app votes count together with Discord's. |
| `GET /update/watching` | This machine only (`404` for anyone else, and for anything that came through a proxy): `{watching, streams, quietSecs}`. `watching` stays true for three minutes after the last stream. The deploy script asks it. |
| `GET /admin/update-poll` | `{config, waiting, poll, installAt}`: the settings (`enabled`, `timezone`, `roughMatch`, `bot: {hasToken, guildId, channelId}`, `discord: "bot"\|"webhook"\|"none"`; the token is never sent back), the build that waits (`commit`, `stagedAt`, `changes`, `urgent`), the poll (`open`, `closesAt`, `deadline`, `choices` with votes, `decided: {choice, install_at, by}`, `postedToDiscord`, `postError`, `countsUnreadable`). |
| `PUT /admin/update-poll/config` | Any of `enabled`, `timezone` (an IANA name, `400` otherwise), `roughMatch`, `bot: {token?, guildId?, channelId?, clearToken?}`. The token is write-only. Returns the new `config`. |
| `POST /admin/update-poll/install-now`, `POST /admin/update-poll/postpone` | Install now, or an hour later than planned (never past 24 hours after staging). `404` when nothing waits. |
| `GET /admin/update-poll/discord/guilds`, `GET /admin/update-poll/discord/channels?guild=` | The bot's servers and a server's text channels: `{items: [{id, name}], error?}`. |
| `POST /admin/update-poll/discord/test` | `{ok, error?, missing: [names]}`: checks the token, the channel, and that the bot may view the channel, send messages, read history and create polls. |
| `GET /admin/users/discord`, `PUT /admin/users/{id}/discord` `{discordId}`, `DELETE /admin/users/{id}/discord` | Link a person's Discord account so their votes there match them exactly. |

With a bot, Tachyon reads who voted (matched through the links above), closes the poll as soon as it is decided and edits the message with the time. With only a webhook, Discord's message carries just the number of votes per choice: those are counted against the number of people watching (`roughMatch`, on by default), Discord closes the poll itself after its hour, and Tachyon edits the message to say what was decided.

### Collections and badges

| Route | |
| --- | --- |
| `GET /admin/collections` | `{collections: AdminCollection[], sorts: string[]}`; all collections, pinned first in home order |
| `POST /admin/collections` | `{name, description?, kind?, rules?, pinned?, titleIds?}` → 201 `AdminCollection` |
| `PUT /admin/collections/{id}` | same body; replaces the collection |
| `DELETE /admin/collections/{id}` | → 204 |
| `PUT /admin/collections/order` | `{ids}` home order |
| `POST /admin/collections/preview` | `{kind, rules, titleIds}` → `{count, items: TitleCard[]}` (first 24), nothing saved; the editor's live preview |
| `POST /admin/collections/sync-tmdb` | `{created, existing}` |
| `GET /admin/badges` | `{config, defaults}` |
| `PUT /admin/badges` | `BadgeConfig`; applied to cards within seconds |

```ts
interface AdminCollection { id: string; name: string; description: string | null; kind: "smart" | "manual" | "tmdb"; rules: object;
  pinned: boolean; homePosition: number; count: number; titleIds: string[] /* manual members, in order */ }
interface BadgeConfig {
  rules: { badge: "new-episode" | "new-series" | "binge-ready" | "returning" | "ended"; enabled: boolean;
           withinDays?: number; minGapDays?: number; statuses?: string[] }[];
  tags: { resolution: boolean; hdr: boolean; audio: boolean; minHeight4k: number };
}
```

### Editing metadata

Admin only. Everything here works without a TMDB key except the three routes marked *TMDB*, which answer
**503** (`unavailable`) with a message saying to set a TMDB key. See the roadmap for what is built.

**Locked fields.** Each title has a set of locked field names: `title`, `sortTitle`, `originalTitle`, `year`,
`overview`, `tagline`, `genres`, `contentRating`, `studios`, `poster`, `backdrop`, `logo`, `tmdbId`, `imdbId`,
`tvdbId`. TMDB enrichment, the deeper-metadata passes, fanart.tv and re-matching never overwrite a locked field.
Editing a field locks it; fields set from a `.nfo` file are locked too. An episode or season can edit `title`,
`overview` and `poster` only.

| Route | |
| --- | --- |
| `GET /admin/titles/{id}/edit` | `EditView`: the editable values, `lockedFields`, `match` and `files`, `tmdbConfigured` |
| `PATCH /admin/titles/{id}` | any of the field names above; empty text, `[]` or `null` clears a field. Every field sent is locked. `poster`/`backdrop`/`logo` accept only `null` (remove); set artwork with the routes below. `tmdbId` must be a positive number (a clash with another title is **409** `duplicate_match`); to remove a match use `unmatch`. Returns the `EditView`. **409** when another title already has that name and year |
| `POST /admin/titles/{id}/unlock` | `{fields: string[]}` or `{fields: ["all"]}`; returns the `EditView` |
| `GET /admin/titles/{id}/images` | *TMDB.* `{posters, backdrops, logos}`, each `{path, thumb, width}` (English and language-neutral images, best first). **409** when the title is not matched |
| `POST /admin/titles/{id}/artwork` | *TMDB.* `{slot: "poster"|"backdrop"|"logo", tmdbPath}` downloads that TMDB image into the art store and locks the slot |
| `POST /admin/titles/{id}/artwork/upload?slot=` | multipart, the image in the field `file` (JPEG, PNG, WebP, GIF, up to 20 MB), stored in the art store; locks the slot. **415** when it is not an image |
| `GET /admin/titles/{id}/match/search?q=&year=` | *TMDB.* `{query, year, kind, results: [{tmdbId, title, year, overview, poster}]}`; `q` defaults to the title's name and `year` to its year |
| `POST /admin/titles/{id}/match` | *TMDB.* `{tmdbId, kind}` (`kind` must be the title's own) re-matches and refreshes metadata. What TMDB filled in before is replaced, locked fields stay, a show keeps its seasons and episodes (attached by number, so their watch state is untouched). Title and year take TMDB's unless locked. The `tmdbId` is set and locked: choosing it is your decision. **409** `duplicate_match` (with `error.data.titleId`) when another title already has that TMDB id: merge instead |
| `POST /admin/titles/{id}/unmatch` | detach from TMDB (locked fields stay); the title then shows in the review list |
| `POST /admin/titles/{id}/match/dismiss` | keep the match (or the missing match) as it is and take the title off the review list |
| `POST /admin/titles/{id}/nfo` | read the `.nfo` next to the files again; the `EditView` plus `nfoFound`, `nfoFields` |
| `POST /admin/titles/{id}/merge` | `{into}`: fold this title into another of the same kind (movie into movie, show into show). Files, watch state (furthest position, played if either, plays added), favourites, watchlist, ratings, preferred editions, collection and playlist entries move; for shows seasons and episodes merge by number. This title is deleted; `into` keeps its own metadata. Returns the `into` title's `EditView` |
| `POST /admin/files/{fileId}/split` | `{name?, year?}`: move one version of a movie into a title of its own (named from the file's release name unless given). **409** when a title with that name and year exists. Returns `{titleId, from, title, year}` |
| `GET /admin/review/matches?limit=&offset=&threshold=` | titles TMDB found nothing for and automatic matches below `threshold` (default 0.7), unmatched first then least sure: `{total, threshold, tmdbConfigured, items: [{titleId, kind, title, year, reason: "unmatched"|"low-confidence", confidence, tmdbId, poster, files, path, ai}]}`; only titles in a library are listed; `ai` is what the AI match assistant made of it (`{guess, reason, confidence, tmdbId, at}`) or null |

```ts
interface EditView {
  id: string; kind: "movie" | "show" | "season" | "episode";
  title: string; sortTitle: string; originalTitle: string | null; year: number | null; overview: string | null;
  tagline: string | null; genres: string[]; contentRating: string | null; studios: string[];
  poster: string | null; backdrop: string | null; logo: string | null;
  tmdbId: number | null; imdbId: string | null; tvdbId: number | null;
  lockedFields: string[];
  match: { matched: boolean; source: "auto" | "manual" | null; confidence: number | null; needsReview: boolean;
           reason: "unmatched" | "low-confidence" | null; nfo: boolean };
  files: number; tmdbConfigured: boolean;
}
```

**Match confidence.** The automatic matcher scores each match 0 to 1 and stores it as `matchConfidence` (with
`matchSource: "auto"`): the same year as the file scores 0.95, a year off by one 0.75, no year to compare 0.6, and
two equally good candidates take 0.3 off. Matches under 0.7 and titles TMDB found nothing for are listed by
`/admin/review/matches` (the web admin shows them in the **Needs a match** tab of Review). Matching by hand, or by
an id from Plex or an NFO, is not scored.

**Ingest keys stay put.** Editing a title or re-matching it does not change the name and year its files were filed
under (`match_key`, `match_year`), so later files with the same release name still land on the edited title.

**NFO files.** The server reads Kodi-style NFOs next to the files, without a TMDB key: `<name>.nfo` or `movie.nfo`
next to a movie; `tvshow.nfo` in the show's folder (or the one above a season folder) and `<episode>.nfo` next to
an episode (episodes are only looked at when their show has a `tvshow.nfo`). Each title is looked at once, in the
background, and again on `POST /admin/titles/{id}/nfo`. Read: `title`, `originaltitle`, `sorttitle`, `year` (or
`premiered`), `plot` (or `outline`), `tagline`, `mpaa` (`Rated PG-13`, `US:PG-13` and `PG-13` all give `PG-13`),
`genre`, `studio`, `uniqueid type=tmdb|imdb|tvdb` (and the older `<id>`, `<tmdbid>`, `<imdbid>`, `<tvdbid>`),
episode `season`, `episode`, `aired`. A `thumb` (poster) or `fanart` that names a file next to the NFO is stored in
the art store; web URLs are ignored. The NFO wins over TMDB and the fields it sets are locked; an admin's own edit
to a field beats a later NFO. A TMDB id in an NFO starts the match over from that id. A file that is only a
themoviedb.org, imdb.com or thetvdb.com link works too. Broken XML, bare `&`, a BOM and several `<episodedetails>`
in one file are tolerated.

## AI features (bring your own LLM)

Everything here is off until an admin configures a provider **and** switches the feature on. The API key lives
on the server only (in the `ai` row of the settings table): no route returns it, only `hasKey`, and it is
masked as `****` in logs and error messages. The kill switch stops every call at once.

### Configuration

Admin settings (`PUT /admin/ai/config`) win over the optional `[ai]` table of the config file:

```toml
[ai]
provider = "anthropic"   # anthropic | openai | openai-compatible | anthropic-compatible
base_url = ""            # required for the *-compatible providers (LM Studio, Ollama, OpenRouter, vLLM, a gateway)
model = "claude-sonnet-4-5"
api_key = ""
stt_provider = "openai-compatible"   # openai | openai-compatible | whisper-cpp
stt_base_url = "http://localhost:8080"
stt_model = "whisper-1"
stt_api_key = ""
stt_language = ""        # optional ISO code; empty detects it
tts_provider = "openai-compatible"   # openai | openai-compatible | elevenlabs | azure | google | piper (AI dubbing)
tts_base_url = ""
tts_model = ""
tts_api_key = ""
tts_voice = ""
tts_region = ""          # Azure
dubbing_cache_path = ""  # where dubbed audio is kept (a dub folder is made inside); empty = beside the AI cache
timeout_secs = 90        # 5..600
retries = 2              # 0..6, for 429, 5xx and timeouts (honours Retry-After)
```

Providers: Anthropic Messages (`POST /v1/messages`), OpenAI Chat Completions, or any endpoint that speaks either, by
`base_url`. Speech to text: `POST /v1/audio/transcriptions` (OpenAI and compatible) or a whisper.cpp server (`/inference`).

Budgets are counted per calendar month and feature: audio minutes for `subtitles`, tokens for the rest. `null` is
unlimited, `0` blocks the feature. A feature over budget answers 429 `budget` and falls back (plain search, no recap).

| Route | |
| --- | --- |
| `GET /admin/ai/config` | `{config, usage, proposals}` |
| `PUT /admin/ai/config` | partial update, see below; answers like GET. An empty or missing `apiKey` keeps the saved key |
| `POST /admin/ai/test` | `{target: "llm"\|"stt"\|"tts"\|"all", ...same fields as PUT}` (tries unsaved values) → `{llm?: {ok, ms, model?, reply?, error?}, stt?: {ok, ms, error?}, tts?: {ok, ms, mime?, bytes?, audio? (base64), error?}}`; for `tts` the optional `text`, `voice` and `lang` say the phrase |
| `GET /admin/ai/dub/cache` | `{files, bytes, limitGb, clonedVoices}`: what dubbing keeps, and how many voices cloned from films' audio exist at the provider |
| `GET /admin/ai/dub/predub` | `{enabled, popularCount, schedule, readyDubs, progress: {state: "off" \| "waiting" \| "working" \| "paused" \| "budget" \| "done" \| "failed", current, chunksDone, chunksTotal, dubbed, cached, wanted, message}}`: pre-dubbing of popular titles (the `ai-predub` task): the title in hand, how many dubs are ready ahead of time, and the last pass |
| `DELETE /admin/ai/dub/cache` | deletes every dubbed chunk (files and index rows) and the voices cloned for films at the provider → `{files, bytes}` removed |
| `GET /admin/ai/dub/voices?lang=ar-EG` | `{voices: [{id, name, lang, gender}]}` from the text-to-speech provider |
| `GET /admin/ai/proposals?status=&limit=&offset=` | `{items: Proposal[], counts}`; status is `pending`, `accepted`, `rejected`, `undone` or `all`; pending first, most confident first |
| `POST /admin/ai/proposals/{id}/accept` | applies it (relinks the file, creating titles if needed), writes the audit log |
| `POST /admin/ai/proposals/{id}/reject` | → 204 |
| `POST /admin/ai/proposals/{id}/undo` | restores the previous link, removes titles the accept created if unused; 409 unless accepted |
| `POST /admin/ai/organise/scan` | → 202 `{started}` (`?wait=true` waits and returns the summary); 409 while one runs. Also runs every six hours |
| `GET /admin/ai/organise/status` | `{running, last}` |
| `GET /admin/ai/reviewer` | the match assistant's progress: `{enabled, threshold, checked, total, matched, needYou, toReview, proposalsApplied, lastRunAt, lastResult, spendUsd, capUsd, capReached, pace}` |
| `GET /admin/ai/audit` | `{items: Audit[]}` newest first |
| `POST /admin/ai/collection-rules` | `{sentence}` → `{rules, name, explanation, count}`; 422 if the model's answer is not valid rules |

```ts
interface AiConfig {
  killSwitch: boolean; configured: boolean; sttConfigured: boolean;
  llm: { provider: string | null; baseUrl: string; model: string; hasKey: boolean };       // never the key
  stt: { provider: string | null; baseUrl: string; model: string; hasKey: boolean; language: string };
  tts: { provider: string | null; baseUrl: string; model: string; hasKey: boolean; voice: string; region: string };  // dubbing's speech
  ttsConfigured: boolean;
  dubbing: { enabled: boolean; languages: string[]; voices: Record<string, string>; voiceCloning: boolean; leadSecs: number;
    preDub: { enabled: boolean; popularCount: number; schedule: string }; firstSecondsOnDemand: number; kidsProfiles: boolean;
    cacheGb: number; cachePath: string; budgetUsd: number | null; knownLanguages: {code: string; name: string}[] };  // off by default
  timeoutSecs: number; sttTimeoutSecs: number; retries: number;
  features: Record<"subtitles" | "translation" | "organise" | "search" | "recap" | "posters" | "dubbing", boolean>;
  budgets: Record<Feature, number | null>;
  available: Record<Feature, boolean>;                 // switched on AND usable right now
  autoApply: { enabled: boolean; threshold: number };  // off by default; threshold 0.5..1, default 0.95
  spendCapUsd: number | null;  // what all model calls may cost a month (from token prices); default 10, null = no cap
  reviewer: { enabled: boolean; threshold: number };  // the match assistant, on by default; threshold default 0.85
}
// PUT body: any of {killSwitch, llm: {provider, baseUrl, model, apiKey, clearKey}, stt: {...same, language},
//   tts: {...same, voice, region}, dubbing: {enabled, languages, voices, voiceCloning, leadSecs, preDub: {...}, firstSecondsOnDemand,
//   kidsProfiles, cacheGb, cachePath, budgetUsd}, timeoutSecs, retries, features: {...}, budgets: {...}, autoApply: {enabled, threshold}}
interface Proposal { id; status; reason: "unmatched" | "misfiled" | "low-confidence"; fileId; path; source;
  current: {id, name, kind, year} | null; confidence: number; explanation: string; auto: boolean;
  proposal: { action: "match" | "create" | "none"; titleId?; titleName?; kind?; name?; year?; show?; season?; episode?; episodeName? } }
```

Proposals are made by a scan of unmatched files, files whose release name disagrees with their title (an episode
in Movies), and low-confidence matches. Nothing is applied unless an admin accepts it, or `autoApply` is on and
the confidence is at least `threshold`. Every accept, auto-apply and undo is in the audit log.

### Viewer routes

| Route | |
| --- | --- |
| `GET /ai/status` | `{enabled, features: {subtitles, translation, search, recap, dubbing}, languages: [{code, iso3, name}]}`; never an error |
| `POST /ai/search` | `{query}` → `{mode: "ai", rules, explanation, items}` or `{mode: "text", fallback: true, reason, items}`. The model's rules are validated strictly (unknown keys are rejected); any failure falls back to plain title search |
| `GET /titles/{id}/recap` | `{available, text?, cached?}`: a spoiler-free "previously on" from what the profile has watched, cached per profile and episode |
| `GET /preferences`, `PUT /preferences` | `{subtitleLanguage: string \| null, autoSubtitles, noKids, dubLanguage: string \| null, dubMix: "duck" \| "voice"}`: the profile's preferred subtitle language (`null` clears it) and AI dub (a language tag such as `ar-EG`, and how it is mixed) |
| `GET /ai/dub/languages` | `{enabled, languages: [{code, name, voice}], mixes: [{id, name}], preferred: {language, mix}, kidsBlocked?}`: what this profile can be dubbed into. `enabled: false` with an empty list when dubbing is off or not set up, or `kidsBlocked: true` on a children's profile (one with a rating limit) when the owner keeps dubbing from those |
| `POST /ai/dub/start` | `{session, language, mix?, positionMs?}` starts (or joins) the dub of a play session → `DubStatus` plus `reloadPlaylist` (true when the language differs from the one the master playlist lists: load it again). 400 for a language that is not on the list, 403 on a children's profile the owner keeps dubbing from, 409 when the session is not HLS, 503 when dubbing is off or not set up (a used-up budget is not an error here: the status says `stopped`) |
| `GET /ai/dub/{session}/status` | `DubStatus = {state: "off" \| "idle" \| "preparing" \| "ready" \| "stopped" \| "failed", leadSecs, etaSecs, error, language, mix}`. While `preparing` the original sound plays; `stopped`: the monthly budget is used up (what is already made still plays); `failed`: a provider failed |
| `POST /ai/subtitles/translate` | `{session, from, language}` → `SubtitleTrack` (`generated: "ai-translation"`) |
| `GET /ai/subtitles/{session}/{file}` | WebVTT (the session id is the credential, as for `/subtitles`) |

**AI subtitles.** When the subtitles feature is available and the file has no track in the viewer's language,
A profile with a `dubLanguage` (and dubbing on, the language on the owner's list, and not a children's profile the owner keeps dubbing from) is played over HLS even when the file could be played as it is, and `PlaySession.tracks` gains two audio tracks `{index: 5000 | 5001, type: "audio", codec: "aac", language, title: "Arabic (Egyptian) (dub)" | "... (dub, voice only)", generated: "ai-dub", state}`. They are renditions of the master playlist's audio group (see HLS above): a player that lists audio tracks from the playlist (AVPlayer, hls.js, ExoPlayer) shows them with no extra request; `POST /ai/dub/start` warms the dub up and `GET /ai/dub/{session}/status` says how far it is. A play of a profile with a dub language also starts making the first `firstSecondsOnDemand` seconds at once (before any `start`), so the status is `preparing` or `ready` straight after the play, not `idle`.

`PlaySession.subtitles` gains `{index: 2000, external: true, generated: "ai-transcription", state}`. Fetching its
URL starts transcription: the audio is extracted with ffmpeg in chunks (60 s, then 120 s, then 300 s), each chunk
is sent to the speech-to-text endpoint, and the results are stitched with the chunk offsets into one WebVTT that
grows as it is made and is cached per file. While it runs the response carries `x-tachyon-ai-state`
(`running`, `done`, `failed`), `x-tachyon-ai-progress` (0..1) and, on failure, `x-tachyon-ai-error`.

**AI translation.** Any text track can be translated: cues are sent in batches, the model must answer a strict JSON
array with the same numbering, which is validated and retried (a failing batch is split down to single cues; one
that still fails keeps its original text). Translated tracks are indices `3000 + n`, cached per file and language,
and progressive like AI subtitles.

## Live TV and DVR

Tuners, a programme guide, live playback and a DVR. All routes are under `/api/v1/livetv` (admin ones
under `/api/v1/admin/livetv`) and need a token, except the HLS files, where the session id is the
credential. Without Live TV set up, `GET /livetv/status` answers `{enabled: false, ...}` and the other
routes `404`.

### Config

```toml
recordings_dir = "/mnt/recordings"      # enables recording; added as local source "recordings" + a "Recordings" TV library
recording_container = "mkv"             # or "ts"
guide_refresh_hours = 6                 # lineup + guide refresh (0 = only on demand); old guide data is pruned after 24 h
dvr_pad_before_secs = 60                # default padding for new recordings and rules
dvr_pad_after_secs = 180
# live_dir = "/var/cache/tachyon/live"   # live HLS segments; default <cache_dir>/live

[[tuners]]                               # HDHomeRun-style device (also the emulators for 10 Play, 9Now, 7plus)
name = "10 Play"
kind = "hdhomerun"
url = "http://192.168.1.124:5005"        # /discover.json (TunerCount), /lineup.json and /epg.xml are read from here
# xmltv_url = "..."                      # default for hdhomerun: <url>/epg.xml
# tuner_count = 2                        # default: TunerCount from discover.json

[[tuners]]                               # M3U playlist (Tunarr)
name = "Tunarr"
kind = "m3u"
url = "http://192.168.1.124:8010/api/channels.m3u"
xmltv_url = "http://192.168.1.124:8010/api/xmltv.xml"
tuner_count = 4                          # default for m3u: 4
```

Tuners can also be added at runtime with the admin routes below (they are stored in the database;
tuners from the config file are read-only there).

**Guide matching.** A lineup channel takes its guide from the XMLTV channel whose id equals its
`lineupIdentifier` / `tvg-id`, else its guide number, else whose `<display-name>` equals the channel name
(letters and digits only, case-insensitive, with or without "HD"), else the guide number. XMLTV times like
`20261209063000 +1100` are converted to UTC. A programme without a stop time ends when the next one starts.

**Tuner slots.** A slot is a channel, not a connection: any number of viewers and recordings of the same
channel share one. A tuner with `tuner_count = 2` can stream two different channels at once.

### Shapes

```ts
interface Channel {
  id: string; tunerId: string; tunerName: string;
  number: string;            // "10", "7.1"; channels are sorted numerically
  name: string; logo: string | null; hd: boolean; groupTitle: string | null;
  enabled: boolean;
  favourite: boolean;        // per profile
  now?: Programme | null; next?: Programme | null;   // with ?nowNext=true
}

interface Programme {
  id: string; channelId: string;
  start: string; stop: string;                 // ISO 8601 UTC
  title: string; subtitle: string | null; description: string | null;
  episodeNum: string | null;                   // "S02E05"
  categories: string[]; icon: string | null;
  isNew: boolean; isPremiere: boolean;
  recordingId: string | null;                  // the recording covering it, if any
  recordingState: RecordingState | null;
}

type RecordingState = "scheduled" | "conflict" | "recording" | "recorded" | "failed" | "cancelled";

interface Recording {
  id: string; ruleId: string | null; channelId: string | null; programmeId: string | null;
  channelName: string; title: string; subtitle: string | null; description: string | null;
  episodeNum: string | null; icon: string | null; isNew: boolean;
  start: string; stop: string;                 // the programme; the recorder adds the padding
  padBeforeSecs: number; padAfterSecs: number;
  state: RecordingState;
  detail: string | null;                       // why it is in conflict or failed
  filePath: string | null;                     // relative to recordings_dir
  sizeBytes: number | null;
  titleId: string | null;                      // catalog episode once ingested: play it with POST /titles/{id}/play
  startedAt: string | null; finishedAt: string | null; createdAt: string;
}

interface Rule {
  id: string; kind: "series" | "keyword";
  title: string | null;       // series: exact title, case-insensitive
  keyword: string | null;     // keyword: substring of title, subtitle, description or a category
  channelId: string | null;   // only on this channel
  newOnly: boolean;           // only programmes flagged new or premiere
  padBeforeSecs: number; padAfterSecs: number;
  keepLast: number | null;    // keep the newest N recorded episodes, delete older ones
  enabled: boolean; createdAt: string;
}

interface LivePlaySession {
  id: string; live: true;
  channel: Channel; now: Programme | null; next: Programme | null;
  url: string; hlsUrl: string;     // /api/v1/livetv/hls/{session}/index.m3u8 (equal)
  mime: "application/vnd.apple.mpegurl";
  method: "remux" | "transcode";   // remux = the video is copied
  reasons: string[];               // why the video is re-encoded
  startMs: 0; durationMs: null;
}
```

### Routes

| Route | Returns |
| --- | --- |
| `GET /livetv/status` | `{enabled, canPlay, canRecord, tuners: [{id, name, tunerCount, inUse, recordings, enabled, channels}]}` |
| `GET /livetv/channels?nowNext=&favourites=` | `{items: Channel[]}` (enabled channels, in number order; channels marked down are left out, see `GET /admin/livetv/down-channels`) |
| `GET /livetv/channels/{id}` | `Channel` with `now` and `next` |
| `PUT` / `DELETE /livetv/channels/{id}/favourite` | the `Channel`, favourited or not for the active profile |
| `POST /livetv/channels/{id}/play` | `LivePlaySession`; optional body `PlayRequest` (only `profile` is used). Starts ffmpeg for the channel or joins the one that is running. `409 tuner_busy` when every slot of the tuner is used by other channels; `424 channel_unavailable` when the stream does not start (see "Playback errors"). |
| `GET /livetv/hls/{session}/{index.m3u8,init.mp4,seg_N.m4s}` | The live HLS fMP4 stream: a sliding-window playlist (about 16 s, no `ENDLIST`), segments of about 2 s. Video is copied when the client plays the stream's codec (the codec is probed once per channel and cached), otherwise encoded to H.264 with the configured hardware path; audio is always AAC stereo. One ffmpeg serves all viewers of a channel with the same client class. |
| `POST /livetv/sessions/{id}/stop` | 204. A viewer left; the ffmpeg stops about 10 s after the last viewer and its files are deleted. Viewers that fetch nothing for 30 s are dropped. |
| `GET /livetv/guide?start=&end=&channelIds=` | `{start, end, channels: [{channelId, programmes}]}` for programmes overlapping the window (default: from 1 h ago for 6 h; at most 72 h; `channelIds` comma separated, default all enabled channels). Indexed by channel and start. |
| `GET /livetv/now?channelIds=` | `{items: [{channelId, now, next}]}` |
| `GET /livetv/programmes/{id}` | `Programme` |
| `GET /livetv/recordings?state=` | `{items: Recording[]}`, newest first; `state` is a comma separated list, for example `conflict` to list the recordings that could not get a tuner |
| `POST /livetv/recordings` | `201 Recording`. Body `{programmeId, padBeforeSecs?, padAfterSecs?}` or by hand `{channelId, start, stop, title, ...}`. A recording that fits no tuner slot at some moment is stored with `state: "conflict"` and a `detail` naming what blocks it; it is scheduled automatically when a slot frees up. `503` without `recordings_dir`. |
| `GET /livetv/recordings/{id}` | `Recording` |
| `DELETE /livetv/recordings/{id}` | 204. Cancels a scheduled one, stops a running one (keeping what it has), deletes a finished one with its file (and from the catalog). |
| `GET /livetv/rules`, `POST /livetv/rules` | `{items: Rule[]}`; `POST` takes `{kind?, programmeId? \| title? \| keyword?, channelId?, newOnly?, padBeforeSecs?, padAfterSecs?, keepLast?, enabled?}` and returns `201 Rule`. With a `programmeId` the rule is a series rule for that programme's title. |
| `PATCH /livetv/rules/{id}` | Change any field except `kind`; returns the `Rule`. |
| `DELETE /livetv/rules/{id}` | 204. Its not-yet-started recordings are removed; recorded ones stay. |

**Rules and the scheduler.** Rules are resolved against the guide after every refresh, when a rule changes,
and every 10 minutes. A programme is scheduled once: not again when a recording for that channel and start
time exists (even a cancelled one), and not for an episode (same title and episode number) that is already
scheduled or recorded. Conflicts are decided by priority: a running recording, then one asked for by hand,
then rule recordings (older rules first), then earlier start. A recording starts `padBeforeSecs` before and ends
`padAfterSecs` after the programme, with `ffmpeg -c copy` into `recordings_dir/Show/Season 02/Show - S02E05 - Subtitle.mkv`
(programmes without an episode number: `Show/Show - 2026-12-09 1930.mkv`). When it finishes the file is added
to the catalog through the ingester (library "Recordings", kind shows, created when missing), then
`keepLast` is applied. A recording that starts while live viewers hold the tuner stops those viewers.

### Admin

| Route | Returns |
| --- | --- |
| `GET /admin/livetv/tuners` | `{items: [Tuner + {inUse, liveViewers, recordings}], recordingsDir}`; a tuner has `id, name, kind, url, xmltvUrl, tunerCount, enabled, origin ("config" or "admin"), lastRefreshAt, lastError, channelCount, programmeCount` |
| `POST /admin/livetv/tuners` | `{name, kind: "hdhomerun" \| "m3u", url, xmltvUrl?, tunerCount?}` → `201 Tuner`; refreshes in the background. `409` on a taken name. |
| `PATCH /admin/livetv/tuners/{id}` | `{name?, url?, xmltvUrl?, tunerCount?, enabled?}`. Tuners from the config file only accept `enabled`. |
| `DELETE /admin/livetv/tuners/{id}` | 204; removes its channels and guide. `409` for a config tuner. |
| `POST /admin/livetv/tuners/{id}/refresh`, `POST /admin/livetv/refresh` | Refresh lineup and guide now. `202 {started}`; with `?wait=true` it waits and returns `{items: [{tuner, channels, matched, programmes, error}]}`. |
| `GET /admin/livetv/channels` | All channels including disabled ones (and ones marked down). |
| `GET /admin/livetv/down-channels` | `{items: [{id, name, number, tuner, downUntil, failures, timesDown, lastError, lastFailAt}], downAfter}`: channels marked down. A channel whose source fails `downAfter` (3) times in a row (403, "channel not found", I/O errors, no answer within 30 s, nothing playable; not a full tuner or a Tachyon fault) is left out of `GET /livetv/channels`, the guide (`/livetv/guide`, `/livetv/now`) and the networks until `downUntil`: 1 hour the first time, then 2, 4, 8, 16 and at most 24. Internet (playlist) channels are checked again every hour while down; one check or play that works brings the channel back at once, and every other channel comes back for another try when `downUntil` passes (one more failure puts it down again, for longer). Channels already shown as "Not working" when this shipped start down for an hour. A down channel can still be played by its id. |
| `PATCH /admin/livetv/channels/{id}` | `{enabled}`. |
| `GET /admin/livetv/sessions` | Running live ffmpeg processes: channel, tuner, viewers, method, age. |

## Profiles: PINs and rating limits

- `ProfileDto` has `hasPin`, `maxRating`, `color` (`#RRGGBB`: the one picked, else one of eight derived from the profile's id) and `icon` (an emoji; absent = the first letter of the name).
- `POST /auth/profile` `{profileId, pin?}` → `LoginResponse` with a token bound to that profile. Switch
  profiles this way: `X-Tachyon-Profile` to a PIN-protected profile other than the token's own answers
  `403 pin_required`. A wrong PIN is `403` after a one-second delay.
- `PUT /profiles/{id}/pin` `{pin: "1234" | null, currentPin?}`: 4–8 digits. Changing or clearing an
  existing PIN needs `currentPin`, unless the caller is an admin on an unrestricted profile.
- `PATCH /profiles/{id}` `{name?, color?, icon?}`: edits one of your own account's profiles. `name` is 1 to 40
  characters, trimmed, no two of an account alike; `color` is one of `#7C9CFF #5EEAD4 #F0B35A #F472B6 #A78BFA
  #F87171 #4ADE80 #38BDF8`; `icon` is one of `U+1F98A U+1F43C U+1F680 U+1F319 U+1F525 U+1F33F U+2B50 U+1F3A7` (fox,
  panda, rocket, moon, fire, herb, star, headphones) or `""` for the first letter. What is left out stays; 400
  for nothing at all or a value that isn't offered. Never the account's sign-in name. A profile with a rating
  limit can change only itself. Answers like `/auth/me`.
- `PUT /profiles/{id}/rating` `{maxRating: "PG" | null}`: only from an unrestricted profile (a limited
  profile is treated as the child, even on an admin account); admins may set any account's profiles.
- The limit is the stricter of the user's `permissions.maxRating` and the profile's. A title's rating is
  its own `contentRating`, else its show's; unrated titles are hidden from limited profiles. Hidden
  titles are left out of lists, search, home rows and collections, and answer `404` directly.

## Requests

Requests for titles the library doesn't have. `mode` picks who does the work:

- `native`: no Seerr, Radarr or Sonarr. Search is TMDB's (the server's own key). A request is approved automatically
  (`autoApprove`, and always for admins) or by an admin. A worker then searches the indexer (SchroDrive, Prowlarr or
  Jackett), picks a release (title and year or season must match; cams, telesyncs, screeners and samples are skipped; the
  preferred resolution wins, then seeders), and hands it to the download client (SchroDrive, or anything speaking the
  qBittorrent API: qBittorrent, rdt-client, Decypharr). Series get season packs, or single episodes when a season has no
  pack. If nothing arrives within 12 hours another release is tried; a request that finds nothing retries with backoff
  (1h, 2h, 4h … a day) and stops after 10 tries until an admin retries it. It becomes `available` once the title is in
  the library.
- `seerr`: everything goes through Seerr (Overseerr and Jellyseerr work too). The default for servers set up before
  native requests existed.

#### Download progress

Every item of `GET /requests`, `GET /music/requests` and `GET /books/requests` has a `progress`
object, or `null` (declined requests, an artist request, and Seerr's requests):

```json
{ "state": "downloading", "label": "Downloading", "percent": 40, "speedBps": 20000000, "etaSecs": 120,
  "episodes": { "done": 3, "total": 10 },
  "parts": [{ "name": "Show.S01.1080p", "state": "downloading", "label": "Downloading", "percent": 40, "speedBps": 20000000, "etaSecs": 120 }] }
```

- `state` is one of `waiting` (needs approval, or the show hasn't aired), `searching`, `failed`,
  `sent` (sent to the download client, nothing more known), `queued`, `downloading`, `copying`
  (finished at the provider, not in the library yet) and `available` (in the library). `label`
  says it in words, ready to show: "Queued at Real-Debrid", "Downloading, 5 seeders",
  "Ready at Real-Debrid, adding it to the library",
  "In the library".
- `percent` (0 to 100), `speedBps` and `etaSecs` are `null` when not known. Several torrents behind
  one request (a pack in parts) are one bar: percent by size, speed added up. `parts` lists them,
  each with its own `seeders` (what the provider sees, `null` when not known; SchroDrive 0.19.1).
- `episodes` is only on series: how many of the episodes the request covers (aired ones) the
  library has, for "3 of 10 episodes in".
- The percentage, speed and time left come from SchroDrive 0.19 or newer with
  `PROGRESS_API_ENABLED=true` (`GET /api/progress`), matched to the request by the release names
  Tachyon sent. Without it the bar is left out (`percent` is `null`, `state` is `sent`): older
  apps and servers without it keep working, and apps must treat every field as optional.

| Route | |
|---|---|
| `GET /requests/status` | `{enabled, canRequest}`. |
| `GET /requests/search?q=&page=` | Films and series: `{items: [{mediaType: "movie"\|"tv", tmdbId, title, year, overview, poster, status, titleId}]}`. `status`: `none`, `pending` (waiting for approval), `processing`, `partial`, `available`; `titleId` is set when this library already has it (and the caller may see it). `404` when requests aren't set up, `403` for a limited profile. |
| `POST /requests` | `{mediaType, tmdbId, seasons?: number[]}` (series default to every aired season). Returns `{id, title, status}`. |
| `GET /requests?scope=all` | The caller's requests (admins: everyone's with `scope=all`), newest first: `{items: [{id, user, mediaType, tmdbId, title, year, poster, seasons, status, createdAt, titleId, backend, detail}]}`. `status`: `pending`, `approved`, `searching`, `sent`, `declined`, `failed`, `available`. `detail` says what was sent, or why nothing fit. `progress`: see Download progress above. |
| `DELETE /requests/{id}` | Removes a request (yours, or any as admin); a Seerr one still waiting for approval is withdrawn in Seerr too. |
| `POST /admin/requests/{id}/approve\|decline\|retry` | Native requests: approve, decline, or search again now. `409` once available. |
| `GET /requests/{id}/releases?part=&q=` | For people who manage requests: what the indexer has for a native request that found nothing fitting, best first. `part` is `S01E02` or `S01` (shows); `q` searches other words. Each release has `title`, `size`, `seeders`, `indexer`, `fits` and, when it doesn't, `why`. |
| `POST /requests/{id}/first` | For people who manage requests: past whatever the request waits behind. One still being looked for is next in line; one in TorBox's own queue (`progress.canSkipQueue`) is started now (SchroDrive 0.20). Answers with a `message`; `409` when it waits for nothing. |
| `POST /requests/{id}/seeders` | How many people really seed releases from that list, asked of public trackers (`{ part?, q?, releases: [{ title, indexer }] }`, 40 at most). `seeders` is in the same order, `null` where it isn't known; `checked` is false without SchroDrive 0.23 and its `CHECK_SEEDERS=true`. |
| `POST /requests/{id}/release` | Sends the release picked from that list (`{ part?, q?, title, indexer?, fallback? }`; `fallback`: `true` debrid first and then SchroDrive's own disk, `false` debrid only, left out the server's setting) to the download client even if it doesn't fit the quality settings; the request then waits for it to arrive. `409` if it is no longer listed. |
| `GET /admin/requests/config`, `PUT /admin/requests/config` | `{enabled, mode, url, hasKey, autoApprove, indexer: {kind, url, hasKey}, client: {kind, url, username, hasPassword, category}, quality: {resolution, maxMovieGb, maxEpisodeGb, minSeeders, exclude}}`. `PUT` takes any part, with secrets as `apiKey`, `indexer.apiKey`, `client.password` (write-only; empty clears, missing keeps). |
| `POST /admin/requests/test` | `{target?: "indexer"\|"client"\|"tracker", ...unsaved settings}`: tests Seerr (default), the indexer (`{ok, results}`) or the download client (`{ok, version}`), with `{ok: false, error}` on failure. |
| `GET /admin/requests/health` | Whether searching for requests works, since the server started: `{state: "ok"\|"partial"\|"broken", message, problems, searchedAt, foundAt}`. `broken` is nothing at all found for 4 different titles in a row, or 3 failed searches in a row; `partial` is some of SchroDrive's indexers failing. The people who manage requests get `search_failing` once when it breaks. |

`trackers` in the config are private trackers, searched along with the indexer: `[{id, name, kind: "torznab"\|"unit3d"\|"gazelle", url, hasKey, enabled, always, ratio, hours, both, keepRatio}]`. `PUT` replaces the list; `apiKey` is only sent to set it, and has to be given again when the address moves to another host. Testing with `target: "tracker"` takes `tracker`, its place in the list. Their releases are handed over as `.torrent` files, never as links or magnets.

### Downloads (SchroDrive's own torrents)

Passed through from SchroDrive (0.16 or newer) when it is the download client.

| Route | |
|---|---|
| `GET /admin/torrents` | `{configured, enabled, status, torrents, trackers}`. `need` is what a private torrent's tracker asks for (`{ratio, minutes, both}`), `needMet` whether that is done. |
| `POST /admin/torrents` | `{magnet}` or `{torrent}` (a base64 `.torrent` file). |
| `POST /admin/torrents/{hash}/pause\|resume` | |
| `DELETE /admin/torrents/{hash}?files=&keepOwing=` | `files=true` deletes its files too. With `keepOwing=true` one that still owes its tracker seeding goes after that (`{removed: false}`). |
| `PUT /admin/torrent-limits` | `{downKbps, upKbps}`, 0 for none, until SchroDrive restarts. |
| `PUT /admin/torrent-trackers/{host}` | `{name, ratio, minutes, both, keepRatio, siteUp?, siteDown?}`: a tracker's rules, and your totals on its site in bytes. |
| `GET /admin/torrent-vpn` | The VPN or proxy torrents go through (needs SchroDrive 0.18): `{enabled, vpn: {state, from, kind, server, dns, error}}`. `state` is `off`, `connecting`, `connected` or `failing`; while it is `failing`, torrents are stopped. Never the keys. |
| `PUT /admin/torrent-vpn`, `DELETE /admin/torrent-vpn` | `{config, username?, password?, dns?}` with the text of a WireGuard or OpenVPN file, or `{proxy}`. Answers with the new `vpn` once it is connected or has failed. |
| `POST /admin/torrent-vpn/check` | `{hidden, inside: {address, dnsSeenAs}, outside: {address, dnsSeenAs}}`: how the world sees torrents, and this machine. |
| `GET /admin/indexers` | The tracker sites SchroDrive searches itself (needs SchroDrive 0.17): `{configured, searched, localTorrents, indexers, problems, prowlarr}`. An indexer's `state` is `ok`, `untested`, `failing`, `resting` (left alone until `retryAt`), `off` or `gone`; a saved secret comes back as `••••••••`. |
| `GET /admin/indexers/available` | `{available}`: every tracker that can be added, with its `links` and `settings`. |
| `POST /admin/indexers`, `PUT /admin/indexers/{id}` | `{definition, url?, settings?}`, or `{url?, enabled?, settings?}`. Tried straight away; `error` says why it doesn't work. A secret sent as `••••••••` stays as it is. |
| `POST /admin/indexers/{id}/test`, `DELETE /admin/indexers/{id}` | A test answers `{results, error}`. |
| `POST /admin/indexers/import` | Adds what SchroDrive's Prowlarr has: `{added, needsLogin, already, notAvailable}`. |

### Music requests

Music requests need native requests (an indexer and a download client). Artists, albums and songs come from MusicBrainz;
an artist's most played songs from Deezer.

| Route | |
|---|---|
| `GET /music/catalog/search?q=` | `{artists: [{mbid, name, disambiguation, country, requested}], albums: [album]}`. |
| `GET /music/catalog/artists/{mbid}` | An artist's page: `{artist: {mbid, name, image, disambiguation, country}, requested, songs: [song], albums: [album], otherAlbums: [album], singles: [album]}`. `songs` are their ten most played (when Deezer knows them); `albums` the studio albums, `otherAlbums` live albums, compilations and soundtracks, `singles` singles and EPs, newest first. |
| `GET /music/catalog/albums/{mbid}` | An album's page: `{album, songs: [song]}`, the songs of its first official release in order. |
| `GET /music/catalog/artists/{mbid}/albums` | The studio albums alone: `{albums: [album], requested}`. |
| `POST /music/requests` | `{kind: "album"\|"artist"\|"track", mbid, watch?}`. A `track` is a single song: its MusicBrainz recording id, or `dz:<id>` for one of the `songs` above. It's searched for as a release of its own, then as the album it's on. `watch` (artists): also request albums released from now on. Returns `{id, status, title}`. |
| `GET /music/requests?scope=all` | `{requests: [{id, kind, mbid, title, artist, year, cover, watch, parentId, status, detail, progress, userName, createdAt}], canManage}`. |

`album` is `{mbid, title, artist, artistMbid, year, type, studio, cover, inLibrary, requested}` and `song` is `{id, title,
artist, album, seconds, cover, position, inLibrary, requested}`; `requested` is the caller's request's status, when there is
one. On Music and Books Discover, `requestRows[].items[].requested` says the same for the cards to request.

## Trakt

Per-profile Trakt.tv linking, scrobbling and sync. An admin creates a free API app at trakt.tv/oauth/applications and saves its client ID and secret; until then every route below answers `404` (except `GET /trakt/status`, which says `configured: false`). Linking uses Trakt's device flow, so no redirect address is needed. Tokens are kept per profile and never returned by any route.

| Route | What it does |
|---|---|
| `GET /trakt/status` | `{configured, linked, username?, scrobble?, syncWatchlist?, syncing?, lastSyncAt?, lastSync?, error?}`. `error` is set when Trakt refused the saved login (link again). |
| `POST /trakt/link/start` | Starts linking: `{userCode, verificationUrl, expiresIn, interval}`. Show the code and the address; the person enters it at Trakt. |
| `POST /trakt/link/poll` | One check of the pending code: `{status}` is `pending`, `slow_down`, `linked`, `expired` or `denied`. Call it every `interval` seconds. |
| `DELETE /trakt/link` | Revokes the token at Trakt (best effort), forgets it and drops queued scrobbles. `204`. |
| `PUT /trakt/prefs` | `{scrobble?, syncWatchlist?}`; returns the status. |
| `POST /trakt/sync` | Starts a sync in the background: `202 {started}`, `409` when one is already running. Poll `GET /trakt/status` for `syncing` and `lastSync`. |
| `GET /admin/trakt/config`, `PUT /admin/trakt/config` | `{enabled, clientId, hasSecret}`; `PUT` takes `{enabled?, clientId?, clientSecret?, baseUrl?}` (an empty `clientSecret` clears it; `baseUrl` overrides `https://api.trakt.tv`). |
| `POST /admin/trakt/test` | Asks Trakt for a device code with `{clientId?}` (or the saved one): `{ok, error?}`. |

Scrobbling: the progress and stop reports of both the Tachyon API (`/sessions/{id}/progress`, `/stop`) and the Jellyfin API (`Playing`, `Playing/Progress`, `Playing/Stopped`) become `/scrobble/start`, `pause` and `stop` for movies and episodes, with the progress percentage, identified by tmdb, imdb and tvdb ids (episodes by show ids plus season and episode numbers). Repeated progress reports while playing send nothing new. Events go into a queue and a background task sends them in order per profile; Trakt being down, slow or rate limiting (`429` with `Retry-After`) only delays them (backoff up to an hour, dropped after 10 tries or 24 hours) and never affects playback.

Sync (on demand, and every 12 hours for each linked profile): Trakt's watched movies and episodes are marked watched here for titles in the library, matched by tmdb, imdb or tvdb id; what is watched here and missing on Trakt is sent with `/sync/history`; and, when `syncWatchlist` is on, the Trakt watchlist is added to the Tachyon watchlist. It is idempotent. `lastSync` is `{importedMovies, importedEpisodes, exportedMovies, exportedEpisodes, watchlistAdded, notInLibrary, skipped}` or `{error}`.

## What to watch

"I don't know what to watch": a few questions and a pick. It is Discover's ranking (taste, history, what the apps showed) narrowed by the answers; only titles the profile hasn't watched, and only what its libraries and rating limit allow. Every app opens it from a card on Home ("Not sure what to watch?").

`GET /what-to-watch` takes, all optional:

| Query | Values |
|-------|--------|
| `kind` | `movie`, `show`, or nothing for either |
| `mood` | `cozy`, `feel-good`, `laugh`, `edge`, `mind-bending`, `date-night`, `scary`, `adventure` |
| `time` | `quick` (a film of 90 minutes or less, a show with episodes of 30 minutes or less), `evening` (a film up to 2 h 30), `weekend` (a show that has ended and takes 14 hours or less), `long` (a bigger show), or nothing |
| `audience` | `solo` (default), `partner` (nothing made for children), `family` (rated for 12 and under, no horror) |
| `like` | title ids, comma separated: "More like this" |
| `exclude` | title ids, comma separated: "Not this" |

An id or word it doesn't know is a `400` with a sentence to show. Answer: `{picks, loosened, shelves, personalised}`.

- `picks`: up to 12, best first. A title card (as in `GET /discover`) plus `reason` (a sentence: "Because you loved X. A cozy pick, easy to settle into."), `detail` ("1 h 24 min", "8 episodes · 7 h") and `overview`. The first is the big pick; "Something else" shows the next. The poster taps send the ids back in `like` and `exclude`.
- `loosened`: `"time"` and/or `"mood"` when fewer than two titles fit all the answers, so they were set aside (the film-or-show and who's-watching answers never are). Say so: "Nothing fit that exactly, so I loosened the time."
- `shelves`: rows like Discover's (`id`, `title`, `subtitle`, `items` with an optional `reason`), left out when they have under three titles: `started` ("Ones you started and forgot"), `rewatch` ("Rewatch comfort"), `gems` ("Hidden gems you never opened"). They follow `kind` and `audience` only.

The mood and time buttons are the same in every app; the words are in the table above (Cozy, Feel-good, Make me laugh, Edge of my seat, Mind-bending, Date night, Scary, Big adventure).

## Categories and New & Hot

Categories are ways into the library the way the big streaming services do it: genres, moods (from TMDB's tone keywords: "suspenseful", "hilarious"), where it was made, how long it is, decades and collections (book adaptations, true crime, hidden gems). Counts and items respect the profile's libraries and rating limit.

| Route | What it does |
|---|---|
| `GET /categories?kind=all\|shows\|movies` | `{groups: [{id, name, items: [{id, name, count}]}]}`: Genres, Moods, Made in, How long you have, Collections. Empty categories are left out. |
| `GET /categories/{id}?kind=&with=&sort=best\|newest\|added\|name&limit=&cursor=` | `{id, name, description, libraryCount, requestCount?, only?, narrow: [{id, name, count}], items: TitleCard[], nextCursor, toRequest?: RequestSuggestion[]}`. `with` is a `narrow` chip's id. `toRequest` (first page only, for profiles that may request) is what TMDB has in the category that the library doesn't, with `requestCount` its estimate of how many more. `only` is `shows` or `movies` when the category is one kind. |
| `GET /categories/hidden` | `{categories: [{id, name, group, hidden}]}`: every category this profile may hide (genres, moods, countries) and whether it has. |
| `PUT /categories/hidden` `{ids: string[]}` | Replace this profile's hide list; answers like the GET. 400 for an id that doesn't exist or can't be hidden (lengths, decades, collections). Titles in a hidden category leave Home, the libraries, search, the sheet and every other list for that profile only; opening one by its link still works. Changes show within a few minutes for titles added since the last library scan. |
| `GET /new-hot?chip=&region=&days=` | New & Hot's For you: `{region, regionName, chips, chip, coming: [{date, title, reason, tags, backdrop, titleId?, mediaType, tmdbId?, action}], top?: {title, subtitle, items: [{rank, item: ChartItem, status, detail}]}, watching: [{card, people}], arrived: [{card, tag}]}`. `chip` is `all`, `shows`, `movies` or a genre chip from `chips`; it filters every part. `coming` looks `days` ahead (7, up to 60 for Coming soon): new episodes of shows the profile watches (action `remind` puts the show on My List, `listed` when it's there), what it requested arriving (`requested`) and films out soon like ones it finished (`request`). `top` merges the country's charts (the services' own Top 10s count double); `status` is `library`, `requested` or `none`. `watching` is what at least two profiles here played this week. `arrived` is what was added this week (`New`) and shows with new episodes (`New episodes`). |

`GET /home` adds, after the recommendations, a row picked from the profile's taste (`category:{id}`) and four more category rows. Older apps show them as ordinary rows. Newer ones also read:

- `about`: row id → `{subtitle?, category?, tags?, requests?}`. The line under the title, the category its title opens, card id → a short label ("84 min", "New episodes") and one title the library lacks, marked Request, to show after the third card.
- `moods`: `{after, title, tiles: [{category, name, color, art}]}`. The "In the mood for something…" tiles, shown after the row `after`.
- `band`: `{after, eyebrow, title, subtitle, category, backdrop, items: Card[], details}`. "Watch in one weekend", shown big after the mood tiles. `details` maps card id → "8 episodes · 7 h".

## Tune your recommendations

- `GET /api/v1/taste/next?count=10` (1 to 30): `{ "items": [...] }`, films and shows the profile hasn't watched, rated or dismissed, to ask about one at a time. Each is a title card (`id`, `kind`, `title`, `year`, `art`, ...) plus `overview`, `runtimeMin`, `rating` and `trailerKey` (a YouTube video id), any of which may be null. An empty list means there is nothing left to ask. No two from one franchise come in a row.
- `POST /api/v1/taste/rate` `{ "titleId": "123", "rating": "love" }` (204). `love` hearts the title, `like` and `dislike` rate it 8 and 2 out of 10, `unseen` ("Haven't seen it") notes mild interest without marking it watched and doesn't ask again, `skip` asks again after a month. Ratings count on the next `GET /home`.
- `GET /api/v1/taste/prompt`: `{ "show": true }` when Home should offer the card "Help Tachyon pick better: rate a few titles". Never on a profile's first day or a kids' profile, and at most once every two weeks (usually six; two after "Not interested" or several titles dropped early).
- `POST /api/v1/taste/prompt` `{ "action": "shown" }` when the card is put on screen, or `"never"` for "Don't ask again" (204).

## Watch history from other services

A profile can bring in what it watched elsewhere so recommendations know its taste: Netflix's viewing activity download (`NetflixViewingHistory.csv` from Account, Profile, Viewing activity, or the "Download all" `ViewingActivity.csv` from Account, Download your personal information), or any CSV with a title column and, ideally, a date. Rows are matched to TMDB in the background. Films in the library are marked watched, and so are episodes the file names. Everything matched is kept as the profile's outside watches. They seed recommendations, add "Because you watched …" rows of titles to request in Search, and keep titles it has already seen out of those rows. Importing the same source again adds to it (another Netflix profile's file joins the first; a title in both keeps the larger play count and the later date), and importing one file twice changes nothing. A Trakt sync also keeps everything Trakt says was watched, as source `trakt`.

| Route | What it does |
|---|---|
| `POST /history/imports` | `{source?: "netflix" \| "csv", text, profileName?, mode?: "add" \| "replace"}`, where `text` is the file's contents (16 MB at most). `mode` defaults to `add`: the titles join what that service already imported for the profile (a title in both keeps the larger play count and later date). `replace` forgets that service's earlier imported titles first, in the same transaction as the save; any other value is `400`. Returns `202 {started, rows, titles}`. A "Download all" file holding more than one profile gets `400` with code `choose_profile` and `data.profiles`; send it again with `profileName`. Returns `409` while an import runs for this profile, and `503` when TMDB isn't set up. |
| `GET /history/imports` | `{running, source?, done?, total?, last?, error?, sources: [{source, titles, lastWatched}]}`. `last` is `{source, rows, titles, matched, notFound, notFoundSample, inLibrary, markedWatched, at}`; `notFoundSample` lists up to 100 of the titles that matched nothing. |
| `DELETE /history/imports/{source}` | Forgets what that source added (titles marked watched stay watched). `204`. |

## Subtitle downloads (OpenSubtitles)

An admin saves an OpenSubtitles.com API key (and, for more than 5 downloads a day, an account).
Downloads are stored as WebVTT for one file and appear in that file's `PlaySession.subtitles`
from index 2000 (`external: true`, title `OS <release>`).

| Route | |
|---|---|
| `GET /subtitles/status` | `{enabled}`. |
| `GET /titles/{id}/subtitles/search?lang=en,fr` | Films and episodes (by TMDB/IMDb ids, else name and year): `{items: [{osFileId, language, release, downloads, hearingImpaired, machineTranslated, aiTranslated, trusted, fps}]}`, human-made and trusted first, then most downloaded. `404` when not set up. |
| `POST /titles/{id}/subtitles/download` | `{osFileId, language, fileId?, label?}`: downloads for that version (default the best copy). Returns `{saved, remaining, resetTime}`. Start a new play session to see the track. `503` when the day's quota is used up. |
| `GET /admin/subtitles/config`, `PUT /admin/subtitles/config` | `{enabled, hasKey, username, hasPassword}`; `PUT` takes `{enabled?, apiKey?, username?, password?}` (empty strings clear). |
| `POST /admin/subtitles/test` | `{ok, account, remaining?, error?}`. |

### Chapters

`PlaySession.chapters` lists the chapters of the file being played (`[{startMs, endMs, title}]`,
read with the probe). Where intro/credits detection has no marker for a title (the intro pair,
or the credits), chapters named like "Opening"/"Intro"/"OP" (at most 4 minutes) and
"Credits"/"Ending"/"ED" fill it in.

### Loudness

`PlaySession.loudness` is `{integratedLufs, truePeakDb, gainDb}` once the background job has
measured the file (EBU R128 over five 30-second windows, paced automatically; `loudness_per_hour`
is an optional ceiling). `gainDb` levels it to -20 LUFS without pushing the true peak over -1 dBTP; the web
player applies it only when negative (turning loud titles down); Android also turns quiet titles up (a
`LoudnessEnhancer`, at most 9 dB), because a player volume cannot go above 100%.

When the server converts a track's audio (DTS, DTS-HD and TrueHD cannot be carried in HLS) it mixes 5.1 and 7.1 down
to stereo without ffmpeg's normalising attenuation (about 8 dB quieter than the source) and turns it up: to -20 LUFS
when the file is measured (at most 9 dB), by 6 dB for DTS and TrueHD that is not, through a gentle compressor and a
limiter (`crates/playback/src/audio_level.rs`). `loudness` then describes what is sent, so players do not
apply the same gain twice. Offline downloads get the same downmix.


## Offline downloads

Like Plex Downloads: a profile asks for a movie or an episode in a quality, the server prepares one file, and the device copies it and plays it with no network. Web, Android and iOS/iPadOS use these routes. A job belongs to the profile that asked (`X-Tachyon-Profile`); the same library access and parental limits as playback apply (`404`/`403`).

| Route | |
|---|---|
| `POST /titles/{id}/downloads` | `{quality, profile, fileId?}` with `quality` one of `original`, `high`, `medium`, `low`, `profile` the capability profile sent to `/play`, and `fileId` a version (default: the one `/play` would pick). Returns the job (`201`, or `200` with the existing one when the same title, version and quality is already queued, being made or ready). `400` for a show or season (ask for episodes), `503` when ffmpeg is not set up and the quality needs a conversion, `403` when transcoding is turned off. |
| `GET /downloads` | The profile's jobs, newest first: `[Download]`. |
| `GET /downloads/{id}/file` | The file, with `Range` support (`206`, `416` with `Content-Range: bytes */size`). Token as `Authorization: Bearer` or `?token=` (so a browser can save it). `409` until the job is `ready`. For `original` jobs this answers `307` to the source's `/stream/...?token=` URL (the normal stream path). |
| `GET /downloads/{id}/subtitles/{index}.vtt` | A text subtitle of the file as WebVTT (the sidecars listed in `subtitles`). |
| `DELETE /downloads/{id}` | Cancels a running job (its ffmpeg is stopped) or removes a finished one and its files. `204`. |
| `POST /titles/{id}/progress-offline` | `{positionMs, played, at}`: what a device watched while offline; `at` is when (RFC 3339 or epoch milliseconds). Returns `{applied}`. |
| `GET /admin/downloads` | Admin: every profile's jobs (`+ profileId, profile, user`) with `usedBytes`, `budgetBytes`, `transcodes`, `running` and `paused`. `DELETE /admin/downloads/{id}` removes one. Shown on the admin Playback page. |

`Download`:

```json
{"id": "12", "titleId": "812", "kind": "episode", "title": "Severance", "subtitle": "S01E02 \u00b7 Half Loop",
 "art": {"poster": "...", "bg": "#16202B", "ink": "#E8EEF5"}, "year": 2022,
 "quality": "medium", "requestedQuality": "original",
 "state": "ready", "progress": 1.0, "sizeBytes": 812000000, "estimatedBytes": 840000000, "durationMs": 3120000,
 "fileUrl": "/api/v1/downloads/12/file?token=...",
 "subtitles": [{"index": 2, "language": "eng", "title": "English", "url": "/api/v1/downloads/12/subtitles/2.vtt?token=..."}],
 "error": null, "createdAt": "...", "readyAt": "...", "expiresAt": "...", "reasons": []}
```

- `state` is `queued`, `preparing` (`progress` 0..1 of the conversion), `ready` or `failed` (`error` says why). `fileUrl` is set only when `ready`; for `original` it is the source's stream URL.
- **Qualities.** `original` is the source file itself and is ready at once, but only when the device's profile can play it as it is (container, codecs, resolution, bitrate); otherwise the request is upgraded to `high` and `requestedQuality` still says `original`. The others make one MP4 with ffmpeg (a hardware encoder when one is configured): H.264, or HEVC when the profile lists it (the same picture in about 70% of the bits, tagged `hvc1`), stereo AAC, text subtitles as `mov_text` tracks (and as WebVTT sidecars), chapters kept, HDR tone-mapped when the profile has no HDR, never upscaled.

| quality | picture | video | audio |
|---|---|---|---|
| `high` | up to 1080p | 8 Mbps | 128 kbps |
| `medium` | up to 720p | 4 Mbps | 128 kbps |
| `low` | up to 480p | 1.5 Mbps | 96 kbps |

  The profile's `maxHeight` and `maxBitrateKbps` lower these further. `estimatedBytes` is `(video + audio) kbps x duration x 1.03` for a conversion and the file size for an original.
- **Queue.** Conversions run in the order asked, at most `download_transcodes` at a time (admin setting, default 1; 0 turns conversions off). They never take a slot from viewers: while live playback is using every transcode slot (`max_transcodes` plus remote workers) running conversions are paused (SIGSTOP) and none start, and they continue when a slot frees. Jobs interrupted by a restart start again.
- **Space.** Finished files live under `<cache_dir>/downloads/` and are limited by `download_cache_gb` (admin setting, default 50). To make room for a new job the server deletes finished downloads nobody has fetched for 7 days, least recently used first (`expiresAt` is last fetch, or when it was ready, plus 7 days). If that is not enough the job fails with "the download cache is full". Originals take no space.
- **Offline progress.** Watching a download offline is remembered on the device and posted later. The server keeps the newer of the report and its own record of that title (`at` against when the stored state last changed), so an old report from a second device never undoes a later watch; a clock running ahead is capped at the server's time. `played` marks it watched (and resets the position).

## Connection test

How good is the path from a device to Tachyon, and from Tachyon to where a title's file really
lives (a disk, WebDAV, a debrid service, an rclone mount). All routes are `GET`, so read-only
accounts can use them; none of them starts a session, touches watch history or holds a transcode
or tuner slot.

- `GET /connection/ping`: `204`, no body. Time a few for the round trip (delay).
- `GET /connection/test?bytes=N`: `N` bytes of random data (default 8 MB, at most 32 MB), never
  cached. Download one and divide: that is the speed from the server to the device. Apps stop
  reading after about 3 seconds and use what arrived, so a slow link is measured, not waited for;
  hanging up ends it at once. A profile may have 3 open at once (`429` after that).
- `GET /connection/verdict?mbps=X&pingMs=Y`: `{ "verdict": { "code", "text", "needMbps" } }`, what
  that device speed means on its own (`fast_4k`, `fast_hd`, `ok_hd`, `slow`, `too_slow`).
- `GET /connection/sample-title`: `{ "titleId", "name" }` of the movie or episode this profile
  played last (both `null` when there is none), for a test started from Settings.
- `GET /titles/{id}/connection-test?clientMbps=X&pingMs=Y`: the server reads up to 4 MB from the
  start of the file an app would play by default, through the same reader playback uses, within
  6 seconds, and stops as soon as the speed is clear (at least three times what the file needs, or
  after 2 seconds plainly under half of it). The sample of a file is reused for 2 minutes, so the
  same test again answers at once. A show tests its next episode. Answer:
  `{ titleId, fileId, sourceKind ("local" | "remote" | "friend"), sourceLabel (words),
  bitrateMbps, sourceMbps, firstByteMs, sampleBytes, sourceTested, clientMbps, pingMs, verdict }`.
  `verdict` is `{ code, text, needMbps }`: `text` is the sentence to show (`fine`, `fine_4k`,
  `client_slow`, `source_slow`, `both_slow`, `source_failed`, `source_fine`, `unknown`). A stream
  needs 1.5 times its bitrate to play without stalling; the bitrate is the file's own, else a guess
  from its picture size. A copy on a friend's server is not read (`sourceTested: false`), so its
  stream slots are not used. Never carries addresses, paths or keys. A profile's new test replaces
  its own running one (never waits for it), and may start 12 a minute (`429` with `Retry-After` of
  at most 10 seconds; answers from the 2 minute reuse do not count). If the app hangs up, the
  server stops reading at once.

## Crash reports

When an app crashes it keeps what happened and sends it the next time it starts, signed in. The server
writes it to its log (`GET /admin/logs?q=app%20crash`); nothing else is stored.

| Route | |
|---|---|
| `POST /clients/crashes` | `{app, error, version?, device?, screen?, at?, details?}`: `app` is which app (`"xbox"`...), `error` one line (the error's type and message), `details` the stack trace and inner errors (cut at 8000 characters). `204`; `400` without an `error`; `429` after 20 reports an hour from one account. |

## Automation

For Home Assistant, Homebridge, Node-RED or any script that wants to know what Tachyon is
playing (to dim the lights, pause the music, start a scene). The admin panel's **Automation** page
makes the token; the routes are read-only.

### Token

An admin makes a token under Admin, Automation (`POST /admin/automation/tokens` with `{"name": "Home Assistant"}`;
`GET /admin/automation/tokens` lists them, `DELETE /admin/automation/tokens/{id}` revokes one at
once). The token looks like `tat_...` and is shown once, when it is made; the server keeps only a
hash of it, the name, when it was made and when it was last used. Send it as
`Authorization: Bearer tat_...` (the header only: an address ends up in logs).

A token opens `/automation/*` and nothing else: every other route, GET or POST, and every admin
route answers `401`. Revoking is immediate and ends open event streams. Wrong tokens are rate
limited (`429`).

### `GET /automation/now-playing`

```json
{
  "playing": true,
  "state": "playing",
  "count": 1,
  "sessions": [{
    "id": "c0ffee",
    "state": "playing",
    "title": "Pilot",
    "displayTitle": "The Office · S01 E01 · Pilot",
    "kind": "episode",
    "titleId": "42",
    "show": "The Office",
    "season": 1,
    "episode": 1,
    "year": 2005,
    "poster": "/api/v1/art/...",
    "user": "alex",
    "profile": "Alex",
    "client": "Tachyon Apple TV",
    "positionMs": 90000,
    "durationMs": 1380000,
    "startedAt": "2026-01-01T20:00:00Z"
  }]
}
```

- Top level: `playing` is true when any session is playing; `state` is `playing`, else `paused`
  if something is paused, else `idle`; `count` is the number of sessions.
- `state` of a session is `playing` or `paused`. `kind` is `movie` or `episode`; `show`, `season`
  and `episode` are null for films. `poster` is a path on this server, or null. `client` is the app
  or browser as it names itself.
- A session is listed until its app says it stopped, or it has not reported for 150 seconds.
- Fields are only ever added, never renamed. No addresses and no stream internals are included.
- Live TV and YouTube plays are not in this feed yet.

### `GET /automation/events`

Server-sent events (`text/event-stream`). The first event is `snapshot` (the same body as
now-playing), then one event per change, each with `event:` set to its name, `id:` a counter, and
`data:` a JSON body `{"event": "play.pause", "at": "...", "session": { ... }}` where `session` has
the shape above:

| event | when |
|---|---|
| `play.start` | a playback session began |
| `play.pause` | the app reported paused |
| `play.resume` | it played again (also when a session that timed out reports again) |
| `play.stop` | the app said stop (`session.reason` is `stopped`), the app went quiet for 150 s (`timeout`), or the same device started the title again (`replaced`); `session.state` is `stopped` |
| `play.progress` | position update, at most one every 15 s per session |

A comment line (`: keep-alive`) is sent every 15 seconds. At most 16 streams are open at once
(`429` after that), and a stream that falls too far behind is closed: reconnect and the snapshot
catches you up.

```sh
curl -N -H "Authorization: Bearer tat_..." https://tachyon.example.com/api/v1/automation/events
```

### Webhook and Home Assistant

Playback events can also go to the notification webhook (Admin, Notifications): tick the
`play.start`, `play.pause`, `play.resume` and `play.stop` types. They are off unless ticked, even
when no type is ticked (which still means "every request and issue event"). Without a template of
your own the body is `{"event", "at", "session"}` as above; a template can use `{{play_title}}`,
`{{play_state}}`, `{{play_user}}`, `{{play_client}}`, `{{play_kind}}`, `{{play_show}}`,
`{{play_season}}`, `{{play_episode}}`, `{{play_positionMs}}`, `{{play_reason}}` and the other
`play_` fields.

Request events go to the Discord channel and the webhook too (Admin, Notifications), for films,
shows, music and books: `request_pending` (asked, waiting), `request_approved` (also sent for a
request approved on the spot), `request_declined`, `request_available` (downloaded and in the
library), `request_failed`, `search_failing`, and two progress steps that are off unless ticked, like playback:
`request_searching` and `request_downloading` (sent to the download client). Each is sent once
per step, not on retries. The Discord card and the template variables name who asked
(`requestedBy_username`); `channel_message` is a sentence for admins that includes the name. The
progress steps never go to the bell or email.

A Home Assistant `rest` sensor (in `configuration.yaml`) and an automation that dims the lights:

```yaml
rest:
  - resource: https://tachyon.example.com/api/v1/automation/now-playing
    scan_interval: 10
    headers:
      Authorization: "Bearer tat_..."
    sensor:
      - name: "Tachyon"
        value_template: "{{ value_json.state }}"
        json_attributes: [sessions, count]
    binary_sensor:
      - name: "Tachyon playing"
        value_template: "{{ value_json.playing }}"

automation:
  - alias: "Dim lights while Tachyon plays"
    trigger:
      - platform: state
        entity_id: binary_sensor.tachyon_playing
    action:
      - choose:
          - conditions: "{{ trigger.to_state.state == 'on' }}"
            sequence:
              - service: light.turn_on
                target: { entity_id: light.living_room }
                data: { brightness_pct: 15 }
        default:
          - service: light.turn_on
            target: { entity_id: light.living_room }
            data: { brightness_pct: 100 }
```

Polling every 10 seconds is fine; for instant reactions use the event stream or the webhook.
