# Core (WP1): API client, sign-in, session, playback profile

Everything the screens call to talk to a Tachyon server. Logic is plain `.bs` in `source/core/`
(tested on a normal computer); only the thin parts that need Roku objects are in `components/core/`.
Nothing here draws anything.

## What the other packages call

**One call to the server** (`ApiTask`, a Task node):

```brightscript
task = CreateObject("roSGNode", "ApiTask")
task.conn = connFromSession(loadSession())   ' {server, token, profileId, tzOffsetMinutes}
task.request = callHome()                    ' any callXxx() below
task.observeField("result", "onResult")
task.control = "RUN"
' onResult: msg.getData() is {ok, status, error, data}
'   ok:   data is the model for that call (below)
'   not:  error.friendly is a sentence to show; error.signedOut is true when the session ended (401):
'         call signOut() and go to sign-in; error.code is for the program ("two_factor_required", ...)
```

One task per call. Calls (`source/core/Api.bs`) and what `data` holds:

| Call | data |
|------|------|
| `callHome()` | `{hero, rows: [{id, title, style, items: [card]}]}` |
| `callTitle(id)` | title detail: `{id, kind, title, year, art, meta, overview, genres, runtimeMs, seasons, next, versions, inWatchlist, watched, ...}` |
| `callChildren(id)` | `[card]` (a show's seasons, a season's episodes) |
| `callSearch(text)` | `[card]` |
| `callNext(id)` | play item (resume or next episode) |
| `callPlay(titleId, profile, audioIdx, subIdx, startMs, fileId)` | play session: `{id, playbackUrl, isHls, startMs, durationMs, tracks, subtitles, markers, next, ...}` |
| `callProgress(sessionId, positionMs, paused)` / `callStop(sessionId, positionMs)` | nothing (send stop whenever playback ends) |
| `callMarkWatched(id, bool)`, `callWarm(id)` | nothing |
| `callSetupNeeded(serverUrl)` | `{needed}` (also proves a Tachyon server answers; no token is sent to it) |
| `callLogin(user, password, code)`, `callSelectProfile(profileId, pin)`, `callMe()` | login: `{token, user, profiles: [{id, name, color, icon, hasPin, isDefault}]}` |

A card is `{id, kind, title, year, art: {poster, backdrop, thumb, bg, ink}, meta, progress, playable,
isEpisode, showId, showTitle, seasonNumber, episodeNumber, code, durationMs, positionMs, watched, overview}`.
Missing values are `invalid`, never absent keys.

**Images:** `cardImageUrl(server, token, card.art, "poster"|"backdrop"|"thumb", width)` gives an address a
`Poster` node can load (adds `?w=` and the token, only for the person's own server). `mediaUrl()` is the
general form (use it for subtitle and HLS addresses from a play session: `playbackUrl`, `subtitles[].url`).

**Signed in from a phone** (`PairTask`, a Task node): set `server`, observe `state`, run; see the comment in
`PairTask.xml`. `state.stage` is `waiting` (show `prettyCode(state.code)` and a QR code of `state.link`),
`approved` (`state.login` goes to `saveLogin(server, login)`), or `failed`. Set `cancel = true` when the
screen goes away. **The QR image itself is not drawn here** (Roku has no QR generator and there is no
BrightScript one in the project yet); until the shell has one, show the code and the server address, the
phone's "Sign in a TV" screen accepts the typed code.

**Plain sign-in:** `callLogin` then `saveLogin(server, login)`; if `needsTwoFactorCode(error)`, ask for the
authenticator code and call `callLogin` again with it. Then if `profileToAutoSelect(login.profiles)` is
`invalid`, show who's watching and `callSelectProfile(id, pin)` (a 403 means a wrong or missing PIN), then
`saveProfile(login, id)`.

**Session** (`source/core/SessionStore.bs`, `roRegistrySection "tachyon"`; the token is never printed):
`loadSession()`, `isSignedIn(session)`, `connFromSession(session)`, `saveServerChoice(url)`,
`saveLogin(server, login)`, `saveProfile(login, profileId)`, `signOut()`, `forgetStoredServer(url)`.

**Server address:** `normalizeServer(text)` -> `"http://192.168.1.5:8790"` or `invalid` (typing is the shell's job);
verify with `callSetupNeeded`. `rememberServer`/`forgetServer` keep the list of five. **Finding servers:**
`DiscoverTask` (UDP probe on port 7391; `found` is `[{id, name, url}]`); it only compiles here, it needs a
real Roku to try.

**Playback profile:** `currentDeviceProfile()` (`source/core/Capabilities.bs`, asks `roDeviceInfo`) gives
the `profile` for `callPlay`: h264 always, hevc/vp9/av1 when the Roku decodes them, aac/mp3 plus ac3/eac3 when
decodable (dts/truehd left to the server), HDR10 when the display supports it, HLS, vtt/srt subtitles.

**Errors:** `friendlyMessage(error)`; the sentences are the same as the other apps'.

Import what you use, for example `import "pkg:/source/core/Api.bs"` (each file imports its own needs).
