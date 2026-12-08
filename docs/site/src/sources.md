# Sources

A source is where files live. Tachyon never copies your media: it reads byte ranges from the source when someone plays, and keeps only small caches. Stream addresses are `/stream/<source name>/<path>`.

## Kinds

| Kind | Use it for | Keys |
| --- | --- | --- |
| `local` | A folder on this machine: a disk, a NAS share, an rclone or FUSE mount. | `root`, the folder paths are relative to. |
| `http` | A WebDAV or plain HTTP server that answers range requests: a seedbox, a debrid bridge. | `base_url`, optional `user` and `password` (basic auth). |

Both take `name` (unique; lowercase letters, digits, `-`, `_`), `max_connections` (default 16: the most connections open to this source at once, across all streams) and `start_chunk_seconds` (media cached after each file's header, so playback can start while the first request to a slow source is still on its way; set it to cover one round trip). `slow_ms` (default 8000) is the time to first byte above which the source counts as degraded.

## Adding a source

**In the web app:** Admin, Sources (or the first-run setup). Fill in the form and use **Test connection**: a local folder is read, an HTTP address gets a `PROPFIND` (falling back to `HEAD`). Credentials are never shown again. A new source starts serving after a restart.

**In the config file:**

```toml
[[sources]]
name = "seedbox"
kind = "http"
base_url = "https://dav.example.com/media"
user = "me"
password = "..."
max_connections = 8
start_chunk_seconds = 6.0

[[sources]]
name = "nas"
kind = "local"
root = "/mnt/nas/media"
```

A source with the name of one in the file cannot be added in the web app. Sources added in the web app can be removed there; those from the file are edited in the file.

## Health

The server probes every source each minute and records latency (p50 and p95). **Admin, Sources** shows health, connection use and a **Re-sync** button. A source that stays down is marked so, and when another source holds an identical copy (same title and size), playback fails over to it.

## Docker and local folders

Inside a container, a local source's `root` is a path in the container. Mount the folder read-only and use the container path:

```yaml
    volumes:
      - /srv/media:/media:ro
```

then `root = "/media"`. The installer's `--media-dir /srv/media` does exactly this.

## Getting files into the catalog

Tachyon walks every source when it is added, then again every `reconcile_hours` (default 12) to catch what events missed. File events from other machines can be posted to `/api/v1/events` (see `ingest_key` and `path_map` in [Configuration](configuration.html)); SchroDrive can send them as files change.
