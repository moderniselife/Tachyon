# Player controls (WP8)

The player screen is `App/Screens/Player/PlayerPage` (route `player`, parameter `PlayerArgs` or a title id).
The controls here (namespace `Tachyon.XboxNative.Player.Controls`) hold no player logic: a screen feeds them state
and listens to their events, so Live TV and YouTube can reuse them. Pure logic (clock, auto-hide, scrubbing, menu rows,
subtitle search rules, notes and banners) is in `Core/Areas/PlayerUi` and tested in `tests/Tachyon.Core.Tests/PlayerUi`.
UWP code is unverified until CI builds it.

| Control | What it is |
|---------|------------|
| `PlayerChrome` | Scrim, Back + title (top left), `TopChips` (top right), scrub bar with clock, `Transport` row (previous, -10, play, +10, next). `Heading`, `Subheading`, `SetPlaying`, `SetClock`, `ShowScrubber`, `ShowSeekButtons`, `ShowPrevious/ShowNext`; events `BackClicked`, `PlayPauseClicked`, `SeekByClicked`, `PreviousClicked`, `NextClicked`. Builders `PlayerChrome.Chip(label, selected)`, `Round(content, primary)`. Live TV: `ShowScrubber = false; ShowSeekButtons = false`, add channel buttons to `Transport`. |
| `PlayerScrubber` | `SetPosition`, `Chapters`, `Trickplay` + `SheetUrl`; event `SeekRequested(ms)`. Left/Right aim 10 s (30 s after a run), jump when the presses stop; click and drag with the mouse; thumbnail from the trickplay sheets. |
| `PlayerSheet` | A right-hand panel in a `Popup`, so the shell's Back leaves the screen alone and B / Esc / click outside close it. `Show(title, body, width, focusFirst, closed)`, `IsOpen`. |
| `PlayerMenuSheet` | Rows from `MenuRow` (Core) in a sheet: audio, subtitles, version, chapters, speed. `KeepOpen` rows rebuild the list. |
| `FindSubtitlesPanel`, `PartyPanel` | The Find subtitles and Watch together sheets. |
| `SubtitleOverlay`, `PlayerBanner`, `NextUpCard`, `RestartingView`, `PlayerStatusView` | Subtitle line, short message box, Up next card, "Tachyon is restarting", "Can't play this". |

Things the screen does that others will want: it sets `ApiClient.PlaybackToken` and `PlaybackProfileId` from the signed-in session
(the playback calls need them), polls `/server/notice` every 15 s (`PlayerRestartNoticeAsync`), and when the server stops answering waits
for `/health` and reopens at the same place (`PlayerServerUpAsync`).
