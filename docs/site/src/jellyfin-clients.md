# Jellyfin clients

Tachyon speaks enough of the Jellyfin API for existing Jellyfin apps to sign in, browse and play. You do not need a Jellyfin server.

## Connect an app

1. In the app choose **Add server**.
2. Type the address: `http://<server>:8790` on your network or your `public_url` away from home. Apps on the same network may find the server by themselves (UDP discovery on port 7359; turn it off with `jellyfin_discovery = false`).
3. Sign in with a Tachyon user name and password.

The server name apps show is `server_name`. Behind a reverse proxy set `jellyfin_public_url` so discovery announces the right address.

## What works

Sign-in, Quick Connect, libraries, movies, shows, seasons, episodes, search, resume, watched and favourite marks, continue watching, next up, subtitles, trickplay, intro and credits markers, music, live TV and recordings, and transcoding decisions by device profile. Library access follows the Tachyon user's libraries and the profile's rating limit.

Details and the status of each endpoint are in [Jellyfin API notes](jellyfin-api.html).

## Apps we test against

Swiftfin, Findroid, Jellyfin for Android TV and Jellyfin Web. Infuse and Moonfin are expected to work but are less tested. Report anything that does not.

## Limits

- No plugins, no SyncPlay, and no server-side admin from the Jellyfin dashboard. Use the Tachyon web admin.
- The remote bitrate cap is applied by the Tachyon API and web app; Jellyfin apps decide their own bitrate.
- The Jellyfin sign-in is rate limited exactly like the Tachyon one.
