# tachyon-catalog

The Postgres catalog: every source, file, title, track, cached index and watch position.
Postgres 17 is the target; the schema and tests also run on 16 (nothing 17-specific is used).

The main rule: **browsing reads titles, never files.** A library page, a show page or a search
touches the `titles` table only, so it costs the same at 5 million files as at 5,000. Files are
read when you press Play (files of one title), when probing, and when ingesting.

```rust
let cat = Catalog::connect("postgres://...").await?;
cat.migrate().await?;                       // sqlx::migrate!, idempotent
let src = cat.upsert_source("webdav", SourceKind::Http, &config).await?;
let file = cat.upsert_file(src, "shows/X/S01E01.mkv", size, etag, mtime, &release).await?;
for f in cat.files_needing_probe(100).await? { /* probe, then */ }
```

All queries use runtime `sqlx::query`/`query_as`, so building needs no database.

## Schema

| Table | One row per | Notes |
| --- | --- | --- |
| `sources` | debrid account / WebDAV server / local folder | unique name, kind `http`/`local`, config jsonb, health, latency p50/p95 |
| `libraries` | library (Movies, Shows, Anime) | `rules` jsonb says which sources/paths feed it |
| `titles` | movie, show, season or episode | `parent_id` links season to show and episode to season; external ids; `library_id` on every row (seasons/episodes inherit it) |
| `files` | copy of a title on a source | unique `(source_id, path)`; hash-partitioned by `source_id` into 8 |
| `streams` | track in a file | PK `(file_id, idx)` |
| `index_entries` | cached open index or start chunk | PK `(file_id, kind)`, `last_used` for eviction |
| `users`, `profiles` | account, household profile | |
| `watch_state` | (profile, title) | hash-partitioned by `profile_id` into 8 |
| `file_events` | ingest log | queue claimed with `FOR UPDATE SKIP LOCKED` |

Migrations are in `migrations/` (`0001` core, `0002` files, `0003` users/watch, `0004` events, `0005` views, `0006` ingest match key).

### Indexes

- Title by external id: partial indexes on `tmdb_id`, `tvdb_id`, `imdb_id`.
- Children of a parent: `(parent_id, season_number, episode_number)`.
- Recently added per library: `(library_id, added_at DESC, id DESC)` for movies and shows.
- Files by title: `files(title_id)`, plus a smaller one for `state = 'available'`.
- Search: `pg_trgm` GIN on `titles.name`, and a GIN on a generated `tsvector` over name + overview
  (`simple` config, no language assumptions).
- Probe queue: `files(added_at, id) WHERE state = 'available' AND probed_at IS NULL`, so
  `files_needing_probe` stays cheap as the probed majority grows.
- Event queue: `file_events(id) WHERE processed_at IS NULL`, so the queue index stays small however long the log grows.

### Title identity (what makes title upserts idempotent)

Movies and shows are unique by `(kind, tmdb_id)` when a TMDB id is known, otherwise by
`(kind, lower(name), year)`. Seasons are unique per `(show, season_number)`, episodes per
`(season, episode_number)`. Limitation: a title first created without a TMDB id and later upserted
with one becomes a second row; the matcher should look up by name first (`find_by_external_id`,
`search`) and then upsert with the id, or merge. Upserts never overwrite a known value with NULL.

### Availability

A title is playable while any of its files is `available`, counting descendants: an episode via
its own files, a season via its episodes, a show via season then episode.

- `Catalog::is_playable(title)`: one title, a recursive walk down; use this for pages.
- view `playable_titles`: every playable title. It scans all available files, so use it for
  reports or filter it by id; do not use it on a hot path.
- view `title_file_counts`: available/total files per title.

`mark_file_missing` flips a file to `missing`; when the title has no other available copy it
stops being playable on the next query, with no title rows touched. Re-scanning a file that
reappears makes it `available` again.

## Why partition `files`, and the key design

`files` is the one table that reaches millions of rows, and partitioning it by `source_id`
(hash, 8 partitions) keeps each partition, its indexes and its VACUUM work to roughly an eighth.
It does **not** make single queries faster by itself, and a single huge source still lands in
one partition: with 5 M files on, say, 4 sources, expect 4 non-empty partitions. The gain is
maintenance (autovacuum and reindex per partition) and that per-source operations
(scan, `mark missing`, drop a source) touch one partition.

Postgres requires a partitioned table's primary key to contain the partition key. The choice:

- `files` PK is `(source_id, id)`, plus `UNIQUE (source_id, path)` (also includes the key, so it is legal).
- `id` is globally unique because it always comes from one sequence (`files_id_seq`), so code can
  talk about a file by its `FileId` alone, without carrying the source.
- Lookup by `id` alone uses a local index `files(id)` on each partition: 8 index probes, still sub-millisecond.
- `streams` and `index_entries` refer to `file_id` **without a foreign key**: a FK would have to
  reference the unique `(source_id, id)` and carry `source_id` into every child row (4 extra bytes
  on ~5 child rows per file, and every child query needing the source). Instead
  `Catalog::delete_file` removes children and the file in one transaction. Orphans are possible only
  if someone deletes from `files` by hand.
- `files.title_id` is a real FK to `titles` (`ON DELETE SET NULL`); a partitioned table may reference a plain table.
- Sequence ids are not gap-free: `upsert_file` burns a value when the row already exists. A `bigint` makes that irrelevant.

The alternative considered was a `files_by_id (id -> source_id)` lookup table. It costs an extra
write per file and a second place to go wrong, for a lookup that is already cheap.

`watch_state` is hash-partitioned by `profile_id` (PK `(profile_id, title_id)`), so one household's
state is in one partition; it is small today and the partitioning costs nothing.

### Re-scans do not write

`upsert_file` only updates a row when size, etag, mtime or release changed, or when the file was
not `available`. A source re-scan of unchanged files therefore creates no dead tuples and no WAL
beyond the lookup. A change also clears `probed_at`, which puts the file back in the probe queue.

### Ingest events

`next_unprocessed_events(limit)` selects candidates with `FOR UPDATE SKIP LOCKED` and stamps
`claimed_at` in the same statement, so two workers never get the same event and neither blocks the
other. The claim is a lease (default 5 minutes, `Catalog::with_event_lease`): if a worker dies
without calling `mark_event_processed`, the event is handed out again. Delivery is therefore
at-least-once, and handlers must be idempotent (`upsert_file` is). Events are ordered by id when
claimed but two workers can finish out of order; the handler for one path should re-read the source
instead of trusting event order.

### Batch API for the ingester

`upsert_files_batch` (one transaction, diff-then-write: unchanged rows are read, never written; a
changed size/etag/mtime clears `probed_at` and deletes the file's cached index entries),
`mark_files_missing_batch`, `resolve_top_level_batch` / `find_top_level_by_match_key` (movies and
shows by normalised name and year; `titles.match_key`), `upsert_seasons_batch`,
`upsert_episodes_batch`, `assign_library`, `libraries`, `source_by_name`, `available_paths`.
See `crates/ingest`.

## Sizes at 5 million files

Measured on Postgres 16 with synthetic rows shaped like real ones (1 M files with ~110-byte
paths and a 5-key release json, 4 streams per file, 1 index entry per file, 100 k titles with
~170-byte overviews), including all indexes:

| Table | Per row | 1 M files | 5 M files |
| --- | --- | --- | --- |
| `files` | ~620 B (heap 330 + indexes 290) | 624 MB | ~3.1 GB |
| `streams` (4 per file) | ~140 B | 551 MB | ~2.8 GB |
| `index_entries` (1 per file; double with start chunks) | ~160 B | 161 MB | ~0.8 GB (1.6 GB) |
| `titles` | ~710 B (incl. 2 GIN indexes) | 71 MB per 100 k | ~0.4-0.7 GB for 0.5-1 M titles |
| `watch_state` | ~100 B | | tens of MB for a household |
| `file_events` | ~150 B | | bounded by pruning processed rows |

Expect **about 8 GB** for the whole catalog at 5 M files, which fits in memory on the home server.
Title counts depend on the mix. A movie is one title per file copy set, a series is one episode
row per episode plus a season row per season and one show row, so 5 M files is at most about
5 M title rows and in practice far fewer, because libraries hold several copies of many titles.
The `titles` figure assumes 0.5-1 M rows; at 5 M rows it would be about 3.5 GB, mostly its two GIN indexes.

Query timings on the 100 k title / 1 M file sample (one laptop-class core, cold plan):
trigram search `%number 9999%` 2.7 ms; files of a title across all partitions 0.2 ms.

## Tests

`cargo test -p tachyon-catalog` runs migrations and all scenarios against a real Postgres when
`TACHYON_TEST_DATABASE_URL` is set, for example

```
docker run -d --rm --name tachyon-pg-test -e POSTGRES_PASSWORD=t -p 55432:5432 postgres:17
TACHYON_TEST_DATABASE_URL=postgres://postgres:t@localhost:55432/postgres cargo test -p tachyon-catalog
docker stop tachyon-pg-test
```

Each test creates and drops its own database, so the role needs `CREATEDB`. With the variable
unset or the server unreachable the tests print `SKIP: ...` and pass.
