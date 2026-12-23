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

## The automatic cache

Copies you make by hand are **kept**: nothing cleans them up. **Admin, Copies, Automatic local cache** can also fill the same destination by itself with **cached** copies, and clean them up again. It is off until you turn it on, and it never invents a folder: it uses the destination you picked under Local media.

What it copies, best first, from what Tachyon already knows: what someone is playing right now and the rest of that season, the next few unwatched episodes of every show someone is watching, new episodes of shows people follow, movies and shows on watchlists (higher on more than one profile) and each profile's top picks from Discover. Files that are already local are skipped, and slow or rate-limited sources go first, as a local copy helps them most. Every copy on the **On local disk** list says why it is there ("Next up for Joe", "On 3 watchlists", "Kept by Joe"), and **Keep** or **Don't keep** switches a copy between the two kinds.

Space: you set **how much the cache may use** (for example 10 TB) and **how much to always keep free** on the disk (a size and a share of the disk, whichever is bigger). Kept copies count against the disk, not against the cache's limit. When the disk is down to the free space to keep, caching pauses and the page says so.

Clean-up runs all the time. A cached copy goes when its reason is gone: someone has finished the episode (after an hour), a show nobody has touched for the number of days you set (30 by default), or a title left the watchlists and recommendations (after a few days). When space is needed, the lowest score goes first, the longest unplayed first among equals, and something clearly more likely to be watched soon can take the room of a weaker copy. Nothing that is being played, and no kept copy, is ever removed. After a removal the remote copy plays again, as when a local file goes missing. **Coming next** and **Cleaned up recently** show what is queued and what was removed and why.

Cached copies use the same gentle pacing as the rest: a request budget per source, a share of the bandwidth, a pause while someone watches from that source, and back-off after errors. Copies you ask for go before the cache's, and "next up" goes before recommendations.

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

Admin API, under `/api/v1/admin/copy`: `GET /copy`, `PUT /copy/settings`, `GET /copy/jobs`, `POST /copy/jobs` with `{ "titleIds": ["12"], "fileId": "34" }` (`fileId` is optional and only for one movie or episode), `POST /copy/jobs/{id}/{pause|resume|cancel|retry}` and `DELETE /copy/jobs/finished`. The cache adds `GET /copy/files?kind=kept|cached` (each copy with its `reason`), `PUT /copy/files/{fileId}/keep` with `{ "kept": true|false }`, an `autoCache` object in the settings (`enabled`, `limitGb`, `keepFreeGb`, `keepFreePercent`, `staleDays`) and in `GET /copy` (its status), and `cleanedUp` in `GET /copy`.
