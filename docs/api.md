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
| `GET /art/{key}` | image bytes (`?w=` resize) |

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
}
```

## Filters and sort

- `filter`: `all` (default), `unwatched`, `in-progress`, `binge-ready`, `returning`.
- `sort`: `added` (default, newest first), `title`, `year`, `released`.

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
