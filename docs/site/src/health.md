# Health checks

Tachyon checks that playback works the way a viewer would meet it, so you hear about a slow source or a broken tuner before anyone complains. The results are on **Admin, Health**.

## What it checks

Every 15 minutes Tachyon signs in as its own hidden account and uses the server's own API, the same routes a client uses. A run does these checks:

- **Movie start** and **Movie seek to 40%**: it picks a random movie, starts it, and times how long the first data takes, then jumps to 40% of the way in and times that.
- **Episode start** and **Episode seek to 40%**: the same for a random episode.
- **Direct play: tail read**: reads the end of a file that plays directly, the way players do for files whose index is at the end, then carries on from the start. It is skipped when the run found no direct-playable file.
- **Live TV** for each tuner that has channels: it tunes one channel (a different one each run) and times the first segment. A tuner whose streams are all in use by viewers is skipped.
- **Search**, **Home page** and **Admin dashboard**: times each page's data.

For the built-in channels (see [Built-in channels](channels.html)) the first picture is the "Starting" slate, which appears at once. So Tachyon also waits for the programme itself to start, and reports how long that took: for example, "the programme itself after 4 s". If the programme still has not started after two minutes, the check fails.

Titles are rotated, favouring ones that were played lately or added in the last month, and skipping those the last few runs used. The checks do not appear in Activity or in anyone's watch history.

## What counts as slow or failed

Each check is timed:

- Up to 6 seconds is **Fine**.
- Over 6 seconds is **Slow**.
- **Failed** means it did not play: an error, or no answer at all (no answer within 30 seconds). A slow start is only ever Slow, however long it took.
- **Skipped** is not counted against the run, and says why.

A run is fine when no check failed.

## Going easy on providers

The checks never hammer a source:

- A run makes at most 12 requests to sources.
- A file on a source that has recently told Tachyon "too many requests" is skipped, with the note "provider pushing back".
- A slow provider is named next to the result, with how long it takes to start sending, so a red row is read correctly.

## The Health page

**Admin, Health** shows:

- A headline for the last run, how long ago it was and how long it took, with how often checks run and where slow and failed start.
- **Checks**: each one's latest result, a small chart of its time over the period, its success rate, its slowest typical time (p95) and its last failure with the error. Pick **Last day**, **Last 7 days** or **Last 30 days**.
- **Sources at the last check**: each source's health, latency (p50 and p95), requests in the last minute, free connections, and whether the provider pushed back lately.
- **This server**: disk pressure and free disk space.

**Run now** starts a check straight away.

## Playback errors

**Admin, Playback errors** lists everything that failed to play in the last day, 7 or 30 days: what viewers ran into when they started a title or a channel, and what the health check found. The same error on different titles or channels is one row, with how many times it happened, where, and when it was last seen. Each row says whose fault it looks like:

- **Tachyon bug**: Tachyon itself got something wrong (a filter that would not start, a channel with nothing scheduled, a title that is gone from the library). These come first.
- **Source problem**: the channel or provider refused, dropped the connection, did not answer or sent nothing playable (403 Forbidden, "channel not found", input/output errors, timeouts).

Anything Tachyon cannot recognise is shown as a bug, so a new kind of failure stands out. The page also lists the channels that are down (see [Live TV](live-tv.html)).

## Settings

At the bottom of the page, under **Health checks**:

- **Health checks** turns the whole thing on or off (on by default).
- **Health check every (minutes)** sets the gap between runs, from 1 to 1440. The default is 15. Each run reads a few hundred kilobytes from your sources, so keep it modest.

Runs are kept for 30 days. The check also shows in **Admin, Scheduled Tasks** as "Health canary".
