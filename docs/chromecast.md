# Tachyon on Chromecast

Two kinds of Chromecast, two ways in:

- **Chromecast with Google TV, Google TV Streamer, Android TV sets:** install the Android TV app
  (the `Tachyon-AndroidTV` APK from the release page, or Downloader on Fire TV). It runs on its own,
  with the remote, like on any Android TV.
- **Cast-only Chromecasts** (the dongles without a remote) and any Chromecast you cast to from a
  phone or Chrome: Tachyon's own receiver page, `web/public/cast/receiver.html`, served by your
  server at `https://<your server>/cast/receiver.html`.

Until a receiver is registered, the apps cast to Google's Default Media Receiver, which works
but looks like Google's.

## Turning on Tachyon's receiver

1. Sign in to the [Google Cast SDK Developer Console](https://cast.google.com/publish) with the
   Google account that should own it. Google charges a one-off US$5 registration fee.
2. **Add new application → Custom Receiver.** Name: Tachyon. Receiver application URL:
   `https://<your server>/cast/receiver.html`. It must be HTTPS and reachable from the internet
   (the Chromecast loads it itself).
3. Copy the 8-character **App ID** it gives you.
4. In Tachyon, **Admin → Settings → Playback → Chromecast receiver app ID**: paste it and save.
5. Until the app is published in the console, only Chromecasts registered there as test devices
   (by serial number, **Add new device**) can load it; registration takes about 15 minutes and
   the Chromecast must be restarted once. Publish it when you're happy and every Chromecast can.

The web app picks the new receiver up the next time a page loads; the Android app on its next
start.

## What the receiver does

- Plays Tachyon's fragmented-MP4 HLS (it says so to the Cast framework, which would otherwise
  assume MPEG-TS) and the WebVTT subtitles the sender lists, styled like Tachyon's.
- Waits up to 30 s for a first segment (a remux of a large file on a slow source can take a while).
- Shows the Tachyon wordmark while idle and leaves the TV after 10 minutes of nothing playing.
- Gets its own, wider content security policy from the server (`CAST_CSP` in
  `crates/server/src/api.rs`), since the Cast framework loads its player from gstatic.
