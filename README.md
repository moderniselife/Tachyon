# Tachyon

A media server built for very large libraries (10 PB, millions of files) that live mostly on
remote sources: debrid services, WebDAV servers, rclone mounts, plain local disks. Any title
should start in under a second, however far away its file is.

**Status:** Phase 0, the prototype that tests the core bet. See the
[design doc](https://claude.ai/artifact/HybguWPHTLKzi24fwcJdg9) and [docs/phase0.md](docs/phase0.md).

## How it starts a title fast

A player opening a video reads several scattered parts of the file before the first frame: the
header, the seek index (often at the end), then the first media. On a source that takes 2-9 s
per request, those reads are most of the wait. Tachyon keeps each file's **open index** (just
the parts a player reads to open it, usually 30 KB to 8 MB) on local disk, plus a **start
chunk** of media for titles likely to be played next, and streams the rest from the source
with parallel read-ahead.

Measured on a 3,434-file anime library on a WebDAV server answering in about 5 s per request:

| How the file was read | First frame |
| --- | --- |
| rclone/FUSE mount (how Plex reads it today) | 0.2-60 s, typically about 20 s |
| Tachyon, open index cached | 4.1-7.9 s |
| Tachyon, open index + start chunk cached | **0.11-0.16 s** |

## Layout

```
crates/
  source-client/   range reads from HTTP/WebDAV and local folders, connection budgets, retries
  container/       open-index extraction for Matroska and MP4
  index-cache/     open-index entries on disk
  server/          the `tachyon` binary: stream server with read-ahead, index builder
deploy/            example configuration
bench/             first-frame benchmark
```

## Running

```
cargo build --release
cp deploy/tachyon.example.toml tachyon.toml   # edit sources
./target/release/tachyon serve
./target/release/tachyon index --source webdav --path "shows/Example/S01E01.mkv" --start-chunk-mb 32
curl -H 'Range: bytes=0-' http://127.0.0.1:8790/stream/webdav/shows/Example/S01E01.mkv
```

Any player that takes a URL plays `http://host:8790/stream/<source>/<path>`.

## License

AGPL-3.0-or-later.
