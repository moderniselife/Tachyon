# Tachyon

Tachyon is a media server for very large libraries (aiming at 10 PB and millions of files) whose files mostly live on remote sources: debrid services, WebDAV servers, rclone mounts and plain local disks. It keeps a catalog in Postgres, caches the parts of each file a player reads to open it, and streams the rest with read-ahead, so any title starts quickly however far away its file is.

It serves a web app, its own client API and a Jellyfin-compatible API, so Infuse, Swiftfin, Findroid and Jellyfin's Android TV app work as clients.

**Status:** pre-release. The [roadmap](roadmap.html) lists what is done and what is queued.

## Start here

1. [Install it](install.html): one command on Linux, or Docker Compose anywhere.
2. Open it in a browser. The first visit walks you through creating the admin account, adding a [source](sources.html), creating [libraries](libraries.html) and, optionally, a TMDB key for artwork.
3. Add the people you share with: **Admin, Users and Invites** creates invite links. To let them in from outside your home, read [Remote access](remote-access.html).
4. Pick a client: the web app, a [Jellyfin client](jellyfin-clients.html) or a [native app](native-apps.html).

## How it starts a title fast

A player opening a video reads several scattered parts of the file before the first frame: the header, the seek index (often at the end), then the first media. On a source that takes 2-9 s per request, those reads are most of the wait. Tachyon keeps each file's **open index** (the parts a player reads to open it, usually 30 KB to 8 MB) on local disk, plus a **start chunk** of media, and streams the rest from the source with parallel read-ahead. Both are made ahead of time for the next episode of anything being watched, and the moment a title page opens, so the file is usually ready by the time Play is pressed. A file nobody has opened before still needs a round trip or two to the source first.

| How the file was read | First frame |
| --- | --- |
| rclone/FUSE mount | 0.2-60 s, typically about 20 s |
| Tachyon, file opened for the first time | 5-20 s, typically about 8 s |
| Tachyon, open index cached | 4.1-7.9 s |
| Tachyon, open index + start chunk cached (made ready) | **0.11-0.16 s** |

On a WebDAV server answering in about 5 s per request. First-time opens were measured in December 2026 on a 517,000-file library; the cached rows on a 3,434-file anime library ([details](phase0.html)).

## What is in the box

- Range streaming from HTTP and local sources, with per-source connection budgets, health checks and failover to an identical copy.
- A Postgres catalog, a release-name parser, TMDB metadata, and merging of duplicate copies into versions.
- Direct play, remux and transcode (ffmpeg, with NVENC, VAAPI or QSV) chosen per client.
- Movies, shows, anime, music, photos and books; [Live TV and DVR](live-tv.html); [AI features](ai.html) with your own LLM.
- An admin panel with a dashboard, now playing, play history, sources, users, tasks and logs.
- Updates are announced in the admin panel; you decide when to upgrade.
