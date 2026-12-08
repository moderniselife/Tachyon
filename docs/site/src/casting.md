# Casting

The web app can send video, Live TV and music to a Chromecast, and to AirPlay targets from Safari.

## Chromecast

Works in Chrome and Edge. A cast button appears in the player controls (and in the music player) when a Cast device is on your network. The Google Cast SDK is loaded from Google only in those browsers and only while casting is on.

- Casting starts a separate play session for the device, with a Chromecast profile (H.264, AAC/AC-3/E-AC-3/MP3, HLS, WebVTT subtitles; HEVC and 2160p on devices that look like 4K models). It starts where you were. The page shows "Casting to ..." and the play, seek, volume and stop controls drive the device.
- Progress is saved from the device, so Continue watching works. Disconnecting stops the device's session and carries on in the browser from the same position.
- Open the web app at the server's network address, not `localhost`. The Cast device fetches the stream itself, so it must be able to reach `public_url` or the LAN address.

## AirPlay

In Safari an AirPlay button appears when a target is available. Safari plays Tachyon's HLS natively, so AirPlay works with direct streams and transcodes alike.

## Turn it off

Settings, Casting, "Show cast button". Off means no buttons and no request to Google for the Cast SDK.
