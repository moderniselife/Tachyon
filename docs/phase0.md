# Phase 0: does a title start in under a second?

Gate: hot titles start in under 1 s; cold titles in one round trip to the source; index sizes measured.

## Setup (8 December 2026)

- Home server, 16 cores, 64 GB RAM. Source: the external WebDAV server holding the whole
  3,434-file Anime library, about 5 s per request.
- First frame = wall time of `ffmpeg -i <input> -map 0:v:0 -frames:v 1 -f null -`, run in a
  container on the host network (46 ms of overhead, included in every figure).
- A fresh random set of episodes for each method, so no run benefits from an earlier one.

## Results

| Method | Runs | First frame |
| --- | --- | --- |
| A: SchroDrive rclone mount (Plex's path) | 12 | 0.18, 0.84, 1.5, 6.6, 16.2, 16.2, 22.5, 23.8, 27.9, 42.8, 44.1, 59.8 s |
| B: Tachyon, never seen before (after the read-priority fix) | 6 | 10.9, 20.0, 21.4, 24.2, 28.2, 47.6 s |
| C: Tachyon, open index cached | 6 | 4.1, 5.1, 5.3, 6.1, 6.4, 7.9 s |
| D: Tachyon, open index + 32 MB start chunk | 4 | 0.11, 0.11, 0.14, 0.16 s |

Building one open index on this source: 27-44 s, 5-10 range requests (each about 5 s).
Index sizes: 33 KB to 8 MB; the large ones carry subtitle fonts as Matroska attachments.

## Findings

1. **The bet holds.** With the open index and a start chunk on local disk, first frame takes
   0.11-0.16 s on the slowest source, against about 20 s typically through the mount.
2. **Index only is one round trip.** 4-8 s here: the first media bytes still come from the
   source. A start chunk covering one round trip of playback closes that gap.
3. **Cold opens can't be fast** on a 5 s source: header, seek index and media are 2-3 round
   trips whatever reads them. The answer is never to be cold: index every file in the
   background, before anyone presses Play.
4. Open-index build cost (5-10 slow requests per file) means the probe workers must run many
   files in parallel within each source's connection budget.

## Next in Phase 0

- Start chunk sized per source: enough media to cover one round trip (a few MB at 1080p),
  for every file, so every title is "hot". Measure total size.
- Probe workers that index a whole library in parallel, fed by SchroDrive file events (NATS).
- Postgres catalog of sources, files and index entries.
