# tachyon-metadata

Artwork store, Plex migration importer and TMDB provider for the Tachyon catalog (Phase 2).

## What it writes

Everything lands in `titles` (columns `tmdb_id`, `tvdb_id`, `imdb_id`, `overview`, `air_date`, `name`
for episodes and seasons) and `titles.metadata` (jsonb):

| key | from | meaning |
| --- | --- | --- |
| `poster` `backdrop` `thumb` `logo` | Plex / TMDB | `/api/v1/art/<key>` URLs into the artwork store |
| `bg` `ink` | poster | colours (ink passes 4.5:1 on bg), used instead of the hashed stand-in |
| `genres` `contentRating` `studio` `network` `rating` `runtimeMs` `status` | Plex / TMDB | shown by the API (`status` drives badges) |
| `cast` | TMDB | top 20: `{name, character, photo}` (photo is a TMDB URL, not stored) |
| `networks` `studios` `releaseDate` `lastAirDate` `tagline` | TMDB | |
| `plexKey` `plexUpdatedAt` | Plex | the Plex item, so re-runs only write what changed |
| `tmdbId` `enrichedAt` `tmdbMatched` | TMDB | `enrichedAt` marks a title as processed (also when nothing matched) |
| `tmdbDuplicateOf` | TMDB | another title owns this tmdb id (see below) |

TMDB fills gaps only (overview, genres, artwork, ratings); it never replaces what Plex or a later manual
edit set, except `status`, `cast`, `networks`, `releaseDate` which it owns. Episode names are replaced by
TMDB's unless the episode came from Plex.

## Artwork store (`art`)

Content-addressed files under `art_dir` (default `<cache_dir>/art`): originals in `orig/`, resized
variants in `var/<width>/`, and `urls/` remembering which key a source URL produced so nothing is
downloaded twice. Variants are rendered on request at 160/320/480/780/1280/1920 px (JPEG q82, PNG when
transparent), at most two at a time, and cached. Served at `GET /api/v1/art/{key}?w=`
(see `docs/api.md`).

## Plex import (`plex`, `plex_import`)

```
tachyon metadata plex-import [--profile NAME] [--dry-run]
```

Pages `/library/sections`, then per section `/library/sections/{key}/all?type=…&includeGuids=1` with
`X-Plex-Container-Start/Size` (200 per page): movies (1), or for shows episodes (4), shows (2) and
seasons (3), in that order.

Matching, per item: (1) **file path**: each Plex `Media/Part/file` goes through the first/longest
matching `[[plex_path_rules]]` entry to a Tachyon `(source, path)` (tried with and without a leading
slash) and is looked up in `files`; (2) for movies and shows, the TMDB id; (3) normalised name + year.
Shows and seasons take the Tachyon title their episodes belong to. Items matching nothing are counted and
skipped (the importer never creates titles).

Writes are set-based, one `UPDATE` per page, and rows already carrying the data are not rewritten.
Images are downloaded with 8 in flight and remembered by source URL. Watch state (`viewCount`,
`viewOffset`, `lastViewedAt`) goes to `--profile` (default: the first profile) and never overwrites a
newer Tachyon `last_played`. A `viewOffset` means in progress, otherwise a `viewCount` means watched.
`--dry-run` matches and counts only.

**tmdb id clashes.** `titles_uq_tmdb` allows one movie (or show) per tmdb id. If Plex (or TMDB) says a
title is tmdb N but another title already has it, the id is not set on the second one, a warning naming
both is logged, and the run counts a `tmdb id conflict`. Merging the two titles is left to the user.

## TMDB (`tmdb`, `enrich`, `worker`)

Needs `tmdb_api_key` (v3 key, or a v4 read token starting `eyJ`). Without it nothing runs.

- Titles with a tmdb id (column, or `metadata.tmdbId`) are fetched directly; others are searched by
  normalised name (+ year, within one year) and the best exact match taken.
- Movies and shows: overview, genres, status, runtime, release/air dates, content rating, rating,
  networks, studios, cast (top 20), imdb/tvdb ids, poster/backdrop/logo (English or neutral language
  preferred, best voted).
- Seasons and episodes: names, overviews, air dates, runtimes, stills, season posters.
- **Absolute numbering.** If season 1 has episodes numbered past the length of TMDB's season 1 (and TMDB
  has more seasons), season 1's episode numbers are read as absolute and spread across TMDB's seasons
  using their episode counts (specials excluded); `absolute_number` is filled in.
- Requests are limited to 20/s across all tasks; `429` (honouring `Retry-After`), `5xx` and network
  errors are retried with back-off (5 attempts). A title that fails is skipped for this process and tried
  again later; a title with no match, or a stale id (404), is marked so it is not retried.

The server runs `worker::run_forever` when `database_url` and `tmdb_api_key` are set: 5 titles per round,
2 s between rounds, newest first, 5 minutes when idle. Progress is `metadataDone` / `metadataTotal` in
`/api/v1/status`.

```
tachyon metadata refresh              # everything not yet enriched
tachyon metadata refresh --title ID   # one movie or show (a season/episode id means its show)
tachyon metadata refresh --all        # everything again
tachyon metadata status
```

## Config

```toml
art_dir = "/var/cache/tachyon/art"       # default <cache_dir>/art
tmdb_api_key = "..."
plex_url = "http://plex.lan:32400"
plex_token = "..."

[[plex_path_rules]]
plex_prefix = "/all/home/joseph/schrodrive/webdav/971188/"
source = "webdav971188"
strip = ""    # optional: removed from the start of the rest of the path
add = ""      # optional: put in front of it
```

## Tests

`cargo test -p tachyon-metadata`. Unit tests cover palette contrast, resizing, Plex and TMDB JSON
(fixtures in `tests/fixtures`), path mapping, name matching and absolute numbering. `tests/integration.rs`
runs the importer and enricher against mock Plex and TMDB servers (axum) and Postgres; it needs
`TACHYON_TEST_DATABASE_URL` (for example `postgres://tachyon:tachyon@localhost:5432/postgres`) and
otherwise prints `SKIP` and passes, like the catalog tests.

## Known gaps

TVDB/AniDB/AniList and fanart.tv, collections and people pages, manual match/locked fields, NFO import.
Cast photos are TMDB URLs, not cached. Plex collections and per-show watch aggregates are not imported.
