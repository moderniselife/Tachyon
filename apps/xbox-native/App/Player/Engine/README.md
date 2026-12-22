# Player engine (no UI)

For the player screen (WP8), Live TV, YouTube and Party (WP9/WP14) agents. The engine has no chrome:
it plays, reports and exposes state; screens draw the controls. UWP code here is unverified until CI builds it.

## Pieces

| What | Where |
|------|-------|
| `PlaybackEngine` (MediaPlayer, session, subtitles, skip, queue) | `App/Player/Engine/PlaybackEngine.cs` |
| Device profile from the console's decoders and HDMI modes | `DeviceProfileProvider.cs` (decisions in `Core/Areas/Playback/DeviceProfileBuilder.cs`) |
| Party adapter | `EnginePartyPlayer.cs` + `Core/Areas/Party/PartySession.cs` |
| Models, markers, trickplay, chapters, versions, WebVTT, subtitle timing | `Core/Areas/Playback/*` (namespace `Tachyon.Core.Playback`) |
| Server calls | `ApiClient.Playback.cs`, `ApiClient.Party.cs` (partial `ApiClient`) |

## Using it (UI thread)

```csharp
var engine = new PlaybackEngine(api);            // api: the signed-in ApiClient
engine.PlayerChanged += () => element.SetMediaPlayer(engine.MediaPlayer);   // a new MediaPlayer per title
engine.SessionOpened += s => { /* s.Title, s.Chapters, s.Markers, s.Trickplay, s.Versions, s.Subtitles */ };
engine.StateChanged += st => { /* Opening, Buffering, Playing, Paused, Ended, Failed (FailureMessage) */ };
engine.PositionChanged += (pos, dur) => { };     // 4 times a second
engine.SkipChanged += a => { /* a.Label ("Skip Intro"...), None hides it */ };
engine.SubtitleTextChanged += text => { /* draw it yourself; "" = none */ };
engine.Ended += async () => { if (!await engine.NextAsync()) { /* leave the player */ } };
await engine.OpenAsync(titleId, new OpenOptions { FileId = pickedVersion });
```

- Transport: `Play()`, `Pause()`, `TogglePlayPause()`, `SeekTo(ms)`, `SeekBy(+-ms)`, `SetSpeed(0.5..2)` (`Speeds`).
- Skip button: `CurrentSkip` / `SkipChanged`, `await PerformSkipAsync()` (intro, credits, or next episode).
  `ShouldPromptNext` says when to show the "Up next" countdown card (`PlaybackLogic.CountdownSeconds`).
- Next: `HasNext`, `NextAsync()`; queues: `OpenQueueAsync(new QueueRequest{...})`, `NextAsync/PreviousAsync`, `DetachQueue()`.
- Audio menu: `AudioChoices()` then `await SelectAudioAsync(choice.Index)`. Direct files switch the player's own track
  with no restart; converted (HLS) streams start a new session with `audioIndex` at the same place.
- Subtitle menu: `SubtitleChoices()` (Off, text tracks, picture tracks) then `await SelectSubtitleAsync(choice)`.
  Text subtitles are WebVTT cues drawn by the app: `NudgeSubtitles(+-SubtitleTiming.Step)` (0 resets), `SubtitleTimingLabel`.
  Picture subtitles (PGS) make the server burn them in, which restarts the stream. System subtitles are always off.
- Versions: `Session.Versions` + `VersionLogic.GroupByEdition/Text`, `await SelectVersionAsync(fileId)`.
- Chapters: `Session.Chapters`, `CurrentChapter`, `SeekToChapter(c)`, `ChapterLogic.Ticks/LabelAt`.
- Scrub thumbnails: `TrickplayLogic.Tile(Session.Trickplay, ms)` gives sheet and pixel rectangle;
  fetch `MediaUrls.Absolute(TrickplayLogic.SheetUrl(m, sheet), api.BaseUrl, api.PlaybackToken)` and crop.
- Opening subtitles search: `api.SearchSubtitlesAsync(titleId, "en")`, `api.DownloadSubtitleAsync(...)`, then `OpenAsync` again
  (a new session shows the new track).
- Stop: `await engine.StopAsync()` when leaving (saves the place). Progress goes every 5 s while playing and on pause.

## YouTube and audiobooks

The same engine plays them, so the player screen is one screen for everything: `await engine.OpenYouTubeAsync(videoId, startS)`
(POST /youtube/videos/{id}/play; also a title's trailer) and `await engine.OpenAudiobookAsync(book, startMs)` (the parts in order;
`PositionMs` and `DurationMs` are those of the whole book; `StepChapter(+-1)`). Their `Session` is made up from them (`PlayerSources`
in Core), `IsYouTube` / `IsAudiobook` / `LiveStream` tell the screen which it is, and the engine reports their progress every 15 s,
on pause and when closed, and gives a YouTube stream back (`/youtube/sessions/{id}/stop`) itself.

## Watch party

`PartySession(api, new EnginePartyPlayer(engine), party)`; `RunAsync(token)` polls every 2 s from the UI thread.
Forward `engine.UserCommanded` to `LocalControlAsync` (see the comment in `EnginePartyPlayer.cs`). Create/join with
`api.CreatePartyAsync / GetPartyAsync`; `api.PartyLink(code)` is the link to share.

## When the app dies on Play

The console can end the app with no error to catch (its media pipeline, or the memory limit). `RunMarker` keeps a trail on disk from the
press on Play: each step, with the memory used, is written before it is taken (`RunMarker.Step`). After a crash the next start shows the
last steps on Home and sends them to the server's log (search "app crash"). It also plays more carefully (`PlaySafety`): first
without frosted glass, the display check and the system's media controls, then with 1080p H.264 only. A new version of the app starts at normal again.

## Not done here

loudness leveling beyond the volume factor set per title, cast, picture-in-picture,
downloads/offline playback.

## For whoever owns the base `ApiClient`

Playback calls go through `ApiClient.PlaybackTransport` (default: a static `HttpClient` using `PlaybackToken`
and `PlaybackProfileId`). Set those after sign-in, or assign your own `IPlaybackTransport` that adds your auth
headers. Nothing else of the base class is used apart from `BaseUrl` and `Url(path)`.
