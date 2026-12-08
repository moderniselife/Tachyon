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
| `POST /titles/{id}/play` | `PlaySession` |
| `POST /sessions/{id}/progress` | `{positionMs, paused}` → 204 |
| `POST /sessions/{id}/stop` | `{positionMs}` → 204 |
| `POST /titles/{id}/watched` / `DELETE` | mark/unmark watched → 204 |
| `GET /search?q=` | `{items: TitleCard[]}` |
| `GET /status` | `ServerStatus` |
| `GET /art/{key}?w=` | image bytes, see below |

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
