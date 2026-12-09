# Copying to local storage

Pull a film, a season or a whole show from a remote source (a friend's WebDAV server, a debrid bridge) onto your own disk. Tachyon then plays the local file, and keeps the remote copy out of the way until the local one is gone.

Only admins see this: the **Copy to local storage** button on a title page, and **Admin, Copies**.

## Set it up

In **Admin, Copies, Local media**:

1. Choose the **destination**: an existing *local* source (a folder on this machine), or type a new folder and Tachyon adds it as a source named `local-media`. A new source starts serving after the next restart; copies wait until then.
2. Pick the folders. Files are laid out the way Plex and Jellyfin expect, so a library scan elsewhere (or a switch to either of them later) finds everything:

   | Kind | Where it goes |
   | --- | --- |
   | Movie | `Movies/Title (Year)/Title (Year).mkv` (an edition becomes `{edition-Director's Cut}`) |
   | Episode | `TV/Show (Year)/Season 01/Show (Year) - S01E02 - Episode name.mkv` |

   You can rename the Movies and TV folders, and give any library a folder of its own (an anime library uses `Anime` unless you say otherwise).
3. Optionally set **Files at a time from one source** (default 1) and a **Bandwidth cap** in MB/s (default none, shared by all copies).

## Copy something

On a movie, an episode, a season or a show, choose **Copy to local storage**. On a show you can copy the season on screen or every episode. Tachyon copies from the best remote version, or from the one you picked in the Version menu. Files that are already local, or already queued, are skipped and the message says so.

**Admin, Copies** lists every copy with its progress, and lets you **Pause**, **Resume**, **Cancel** and **Retry** it. A paused or interrupted copy keeps what it already downloaded and carries on from there.

## How it treats the remote source

Providers limit requests, not bytes, and a friend's WebDAV should never feel you. So a copy is gentle by design:

- **One long request per file.** The whole file is a single download (`Range: bytes=<what you have>-`, read to the end). Only a failure opens another request, after a pause, resuming from the bytes already on disk.
- **One file at a time per source**, unless you raise it in the settings.
- **Background budget.** Copy requests count against the source's `requests_per_minute` and only get the background half of it (see [Sources](sources.html)).
- **Playback comes first.** A copy does not start, and one in flight pauses, while anyone is watching from that source. It also waits after the provider has said "too many requests" (about ten calm minutes).
- **Safe writes.** Data goes into `<name>.mkv.part`, is checked against the size the source reported, and is renamed into place only when complete. A restart puts a running copy back in the queue and it resumes.

## What happens when it is done

The local file is added to the catalog as another version of the same title, with the remote file's release information and tracks, and the remote copy is **hidden**, not deleted:

- Play and the version list use the local copy. The remote one is not offered, not chosen by Play, and not counted as a duplicate in **Admin, Duplicates**.
- Titles with a hidden copy get a **More ways to watch** button next to Play (web, including the TV layout). It lists every version, hidden ones too, with the source, quality, size and a **Copied locally** badge, and plays whichever you pick.
- If the local file is deleted or goes missing (a scan marks it missing, or a play finds it gone), the remote copy is visible and playable again at once, with nothing to undo. If the local file comes back, the remote copy is hidden again.

## Apps and API

Older apps keep working: `versions` lists only visible copies, as before. New optional fields are `moreVersions` on a title (the hidden remote copies, each with `hidden: true` and `reason: "copied-locally"`), and `copiedLocally: true` on the local version. Play a hidden copy by passing its `fileId` to `POST /titles/{id}/play`.

Admin API, under `/api/v1/admin/copy`: `GET /copy`, `PUT /copy/settings`, `GET /copy/jobs`, `POST /copy/jobs` with `{ "titleIds": ["12"], "fileId": "34" }` (`fileId` is optional and only for one movie or episode), `POST /copy/jobs/{id}/{pause|resume|cancel|retry}` and `DELETE /copy/jobs/finished`.
