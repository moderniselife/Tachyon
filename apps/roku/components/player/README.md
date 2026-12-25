# Player (WP3)

Route `player`, component `PlayerScreen` (found by the shell from the route name). Open it with
`{ action: "open", route: "player", params: { id: "<title or episode id>", startMs: 120000, fileId: "<version>" } }`
(`startMs` and `fileId` are optional; without `startMs` the server's saved position is used).

- Plays with `callPlay` and `currentDeviceProfile()`. HLS sessions go to the Video node as `hls`, direct ones as `mkv` or `mp4`.
- Text subtitles (WebVTT from the server) go in the content's `SubtitleTracks`; the subtitle menu switches them with no reload.
  Picture subtitles (PGS and the like) and another audio track need a new play call at the current position (the server picks the
  track and burns the picture in), so the menu stops the session, starts a new one and carries on.
- Progress goes to the server every 10 seconds and on pause/resume; the session is stopped (position saved) on Back, on the end,
  on an error and when another play call replaces it. Leaving waits for the stop (4 seconds at most), then goes back.
- Keys: OK or play pause; Left/Right and rewind/fast-forward jump 10 s (Left/Right while the bar is hidden or peeking), instant
  replay 10 s back, Up/Down open the bar's buttons (Audio, Subtitles, Next episode, Skip), `*` opens Subtitles, Back closes a
  menu, then the buttons, then leaves.
- Skip intro / Skip credits from the session's `markers`; "Up next" card from the credits marker (or the last 20 s), counting
  down 10 s after the end and then playing the next episode (OK plays it at once).
- Logic (`source/player/PlayerLogic.bs`) is tested with brs in `tests/logic/PlayerTests.bs`.

Not checked on a device: the Video node's behaviour (resume position on HLS, `subtitleTrack` with an address, whether the
Roku asks for the key events while the Video node is not focused), and how it looks.
