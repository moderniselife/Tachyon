# Jellyfin API compatibility

Tachyon implements part of the Jellyfin server API so that existing Jellyfin client apps can log in, browse and play. This document lists what to implement, in what order, and the quirks that break clients. The serde types for the P0/P1 bodies are in `crates/jellyfin-api` (package `tachyon-jellyfin-api`).

Priorities:

- **P0**: log in and play a title. Without it the app is unusable.
- **P1**: a good experience (home screen rows, seasons and episodes, search, resume, watched/favorite).
- **P2**: later (Quick Connect UI polish, websocket remote control, trickplay, intros, live TV, music, collections, playlists, SyncPlay).

How this was researched: the OpenAPI spec published by Jellyfin (`openapi.json` from jellyfin-sdk-kotlin, version 12.4.0 in the checkout used), the `Jellyfin.Api` controllers and `AuthorizationContext` in jellyfin/jellyfin, jellyfin-sdk-kotlin, jellyfin-sdk-swift, and the call sites in Swiftfin, Findroid, jellyfin-androidtv and jellyfin-web (all at their December 2026 `master`). Infuse and Moonfin were not read at source level (Infuse is closed; Moonfin's clients are Flutter/React). Their rows below are inferred from Firecore's and Moonfin's published descriptions plus the public API, and are marked "inferred". Verify those two against real captures before trusting them.

## 1. Conventions that every endpoint shares

### JSON

- Property names are **PascalCase** (`ServerName`, `RunTimeTicks`). The server can also answer in camelCase when the request has `Accept: application/json; profile="CamelCase"`; no target app is known to ask for it, so do not implement it first.
- The server writes with `DefaultIgnoreCondition = WhenWritingNull`: absent optional values are **omitted**, never `null`. Do the same. Some clients (Swift `Codable`, Kotlin non-null properties) treat `null` and absent differently.
- Request bodies are read with `NumberHandling.AllowReadingFromString` (numbers may arrive as strings). Property-name matching on input should be case-insensitive, because older clients and some hand-written ones send camelCase.
- Enums are strings (`"DirectPlay"`, `"Episode"`). Collection types are lower case (`movies`, `tvshows`). `MediaStreamProtocol` is lower case (`http`, `hls`).
- Date-times are ISO 8601 UTC. The server prints seven fractional digits (`2026-12-08T10:16:01.1234567Z`); any valid ISO 8601 is accepted by the clients we read.
- Lists in query strings are **comma separated** (`IncludeItemTypes=Movie,Series`, `Fields=Overview,MediaSources`), sometimes pipe separated (`Genres=Action|Comedy`). Query names are case-insensitive (`userId`, `UserId`).
- Paging: `StartIndex` and `Limit`; the result's `TotalRecordCount` is the count before paging.

### IDs

- Item, user, session and device-profile IDs are .NET GUIDs. In JSON they are always **32 lowercase hex characters without dashes** (`c7e4b1a02d9f4e8a8b3a6f5d1c0e9b72`). Emit exactly that.
- In URLs and query strings clients may send the dashed form, upper case, or the no-dash form. Accept all (`Guid::from_str` in the crate does).
- `MediaSourceId` and `PlaySessionId` are strings, not necessarily GUIDs. For a single-file item, real Jellyfin uses the item's id as the `MediaSourceId`. `PlaySessionId` is a GUID in "N" format in real Jellyfin; Tachyon may use any URL-safe string.
- `UserItemData.Key` is an arbitrary string (provider id or the item id in dashed form).
- `ServerId` (and `PublicSystemInfo.Id`) is 32 hex characters and must be stable across restarts: clients key saved logins on it.

### Ticks

- All durations and positions are in **ticks of 100 ns**: 10,000 ticks per millisecond, 10,000,000 per second. A two-hour film is `72000000000`.
- Fields: `RunTimeTicks`, `PositionTicks`, `PlaybackPositionTicks`, `StartTimeTicks`, `StartPositionTicks`, `PlaybackStartTimeTicks`.
- Use `i64`. Helpers: `ms_to_ticks`, `ticks_to_ms` in the crate.

### Images

- `ImageTags` on an item maps an image type to a tag (`{"Primary": "<tag>"}`). Clients only request an image type that appears in `ImageTags` (or `BackdropImageTags` for backdrops) and pass the tag back as `?tag=` so they can cache forever. Change the tag when the image changes.
- Image GETs are **anonymous** in Jellyfin (the controller has no `[Authorize]`). Several clients rely on that (image loaders do not attach headers). Do not require a token for `/Items/{id}/Images/*`.

## 2. Authentication

### Header

```
Authorization: MediaBrowser Client="Swiftfin", Device="Apple TV", DeviceId="0F3A...", Version="1.4.0", Token="<access token>"
```

- Scheme is `MediaBrowser`, matched case-insensitively. Parameters are `key="value"` separated by commas. **Values are percent-encoded** by the clients and URL-decoded by the server (so `Device="Apple%20TV"`; `+` also decodes to a space). A comma inside quotes does not split.
- `Token` is absent before login. `Client`, `Device`, `DeviceId`, `Version` identify the app; the server records them against the token (a "device") and shows them in sessions.
- jellyfin-sdk-kotlin writes the order `Client, Version, DeviceId, Device, Token`; Swiftfin writes `DeviceId, Device, Client, Version, Token` (dictionary order). Order does not matter.
- Parser and builder: `parse_authorization_header`, `AuthHeader::to_header_value` in the crate.

### Where the token can be

Token lookup order in `AuthorizationContext`:

1. `Token` in the `Authorization` header.
2. `X-Emby-Token` header (legacy).
3. `X-MediaBrowser-Token` header (legacy).
4. Query `ApiKey`.
5. Query `api_key` (legacy).

Legacy variants (2, 3, 5, the `Emby` scheme, and the `X-Emby-Authorization` header) only work in real Jellyfin when the server setting `EnableLegacyAuthorization` is on. In the December 2026 source a migration (`20260531160000_DisableLegacyAuthorization`) switches it **off** and the default is `false`. Current clients therefore send the modern forms:

- Swiftfin adds `ApiKey=<token>` to stream URLs (`url(with:queryAPIKey: true)`) and has a comment that `X-Emby-Token` is ignored when legacy auth is disabled.
- jellyfin-web puts `ApiKey` in direct-play URLs (`playbackmanager.js`); jellyfin-sdk-kotlin's `QUERY_ACCESS_TOKEN` is `"ApiKey"`.
- The server also builds `TranscodingUrl` with the token embedded as `ApiKey=...`.

**Tachyon should accept all of them** (Infuse and older app versions are likely to use `X-Emby-Token` / `api_key`; this is the cheap way to stay compatible). Helper: `find_token`.

`ApiKey` in the query is how video players that cannot set headers (AVPlayer, ExoPlayer data sources, Chromecast receivers) authenticate stream requests. The stream endpoints must therefore accept the token in the query.

### Login flows

Password:

```
POST /Users/AuthenticateByName
Authorization: MediaBrowser Client=..., Device=..., DeviceId=..., Version=...        (no Token)
{"Username":"joe","Pw":"hunter2"}
```

Response `AuthenticationResult`: `User` (UserDto), `SessionInfo`, `AccessToken`, `ServerId`. Clients save `AccessToken`, `User.Id`, `ServerId`. A wrong password is **401** with an empty or text body (Swiftfin and the Kotlin SDK map 401 to "invalid credentials"). Do not return 200 with an error body. `Pw` may be empty or absent for a passwordless user.

Quick Connect (optional, P2 for the server but the clients probe it at the login screen, so answer `/QuickConnect/Enabled` from P0):

1. `GET /QuickConnect/Enabled` returns a bare JSON boolean (`true`/`false`). Return `false` until implemented.
2. `POST /QuickConnect/Initiate` (with the `MediaBrowser` header, no token) returns `QuickConnectResult` (`Secret`, `Code`, `Authenticated: false`, ...). The app shows `Code` (six digits).
3. The user opens another logged-in client and calls `POST /QuickConnect/Authorize?code=123456` (token required; Jellyfin Web does this from the user menu).
4. The app polls `GET /QuickConnect/Connect?secret=...` until `Authenticated` is true, then `POST /Users/AuthenticateWithQuickConnect` with `{"Secret":"..."}` and receives an `AuthenticationResult`.

User picker: `GET /Users/Public` (anonymous) returns `UserDto[]` for the login screen of Swiftfin, Findroid and Android TV. Return `[]` to hide the picker; the apps then ask for a username.

Current user: `GET /Users/Me` (token) returns `UserDto`. Findroid and web call it after login or on startup to validate a stored token. A bad token must return **401**, which makes the app go back to the login screen. Return **401 and not 403** for unknown tokens.

### UserDto requirements

`Id` is the only property the Kotlin SDK requires, but `Policy` and `Configuration`, when present, must carry **every** non-nullable key (about 30 booleans/ints in `Policy`, 13 in `Configuration`) or the Kotlin SDK fails to decode the whole login response. `UserPolicy::default()` and `UserConfiguration::default()` in the crate emit them all. Clients read `Policy.IsAdministrator` (shows admin menus), `Policy.EnableMediaPlayback`, `Policy.EnableContentDownloading` and `Configuration.EnableNextEpisodeAutoPlay`, `Configuration.SubtitleMode`, `Configuration.PlayDefaultAudioTrack`.

### Public vs token endpoints

Anonymous in real Jellyfin: `/System/Info/Public`, `/System/Ping`, `/Users/Public`, `/Users/AuthenticateByName`, `/Users/AuthenticateWithQuickConnect`, `/QuickConnect/Enabled`, `/QuickConnect/Initiate`, `/QuickConnect/Connect`, `/Branding/*`, and all image GETs. Everything else needs a token.

## 3. Discovery

### HTTP

`GET /System/Info/Public` (anonymous, **P0**). Every app calls it first, to validate a typed address and to get the server id and name.

```json
{
  "LocalAddress": "http://192.168.1.50:8096",
  "ServerName": "tachyon",
  "Version": "10.11.6",
  "ProductName": "Jellyfin Server",
  "OperatingSystem": "",
  "Id": "5d1f3c1e0b8e4f0a9a7c2b6d4e8f1a30",
  "StartupWizardCompleted": true
}
```

All fields are nullable in the spec. Rules from the clients:

- `ProductName` must equal **`Jellyfin Server`**. jellyfin-sdk-kotlin's `RecommendedServerDiscovery` marks any other product name as a BAD server ("might be a different service"), which affects Findroid and Android TV when the user types an address.
- `Version` is parsed (`major.minor.patch[.build]`). The Kotlin SDK compares it to its own minimum (SDK 1.x: `12.0.0` as `minimumVersion`) and to the API version it was generated from. A lower version only downgrades the score (OK/GOOD, never BAD), so a server reporting an older version still connects; a missing or unparsable version is BAD (`MissingVersion`). Moonfin states Jellyfin 10.8.0+ as its minimum. Report a real-looking version string; see the risks section on which one.
- `Id` is the saved identity of the server. Keep it stable.
- `StartupWizardCompleted` must be `true`, or web redirects to the setup wizard.

Also: `GET /System/Ping` (and POST) returns the server name as a JSON string (`"tachyon"`); used as a health probe. `GET /System/Info` (token) is used by Swiftfin's and Findroid's settings screens (P2).

### UDP

Auto-discovery (Swiftfin, Findroid, Android TV; the Kotlin and Swift SDKs implement it):

- The client broadcasts the ASCII text `who is JellyfinServer?` to **UDP port 7359** (`255.255.255.255` and per-interface broadcast addresses), then listens for ~0.5-5 seconds.
- The server replies unicast to the sender with a UTF-8 JSON object (read buffer is 1024 bytes in the Kotlin SDK):

```json
{"Address":"http://192.168.1.50:8096","Id":"5d1f3c1e0b8e4f0a9a7c2b6d4e8f1a30","Name":"tachyon"}
```

`EndpointAddress` is optional (null on real servers; the client fills it with the sender's IP). The server matches the probe case-insensitively as a substring. `Address` must be reachable from the sender, so pick the local address on the interface that received the probe. Helpers: `is_discovery_request`, `ServerDiscoveryInfo`, `DISCOVERY_PORT`.

Infuse does not use UDP discovery as far as the Firecore docs show (it asks for an address and credentials). Moonfin: unknown.

## 4. Endpoint reference

Legend for the Apps column: **I** Infuse (inferred), **S** Swiftfin, **F** Findroid, **A** Jellyfin Android TV, **W** Jellyfin Web, **M** Moonfin (inferred; the Android/tvOS build is a Flutter client on the public API, Tizen/webOS are a web client). Source-verified rows say "src"; the rest are inferred.

`{id}` is an item GUID; `{userId}` a user GUID. Required request items are marked **(req)**; required response properties are marked **(req)** where a client breaks without them.

### 4.1 Server and branding

| Method | Path | Prio | Apps | Notes |
| --- | --- | --- | --- | --- |
| GET | `/System/Info/Public` | P0 | all | See section 3. Anonymous. |
| GET/POST | `/System/Ping` | P0 | S, W, A | Body is a JSON string. |
| GET | `/Branding/Configuration` | P1 | F, A, W (src) | `{"LoginDisclaimer":null,"CustomCss":null,"SplashscreenEnabled":false}`. Fetched around the login screen; answer it rather than 404. |
| GET | `/Branding/Css`, `/Branding/Css.css` | P2 | W | Return empty CSS. |
| GET | `/System/Info` | P2 | S, F, W | Token. Richer `SystemInfo`. |
| GET | `/web/ConfigurationPages` | P2 | S | Swiftfin lists server plugin pages; return `[]`. |

### 4.2 Auth and users

| Method | Path | Prio | Apps | Notes |
| --- | --- | --- | --- | --- |
| POST | `/Users/AuthenticateByName` | P0 | all | Body `{"Username"(req),"Pw"}`; `MediaBrowser` header **(req)** for device identity. 401 on failure. |
| GET | `/Users/Me` | P0 | F, A, W, S | Token; returns `UserDto`. |
| GET | `/Users/Public` | P1 | S, F, A, W | Anonymous; `[]` allowed. |
| GET | `/Users/{userId}` | P1 | S, W (src: `getUserById`) | `UserDto`. |
| GET | `/QuickConnect/Enabled` | P1 | S, F, A, W | Bare boolean. |
| POST | `/QuickConnect/Initiate` | P2 | S, F, A, W | `QuickConnectResult`. |
| GET | `/QuickConnect/Connect?secret=` **(req)** | P2 | S, F, A, W | Poll. |
| POST | `/QuickConnect/Authorize?code=` **(req)** | P2 | S, W | Token. Returns boolean. |
| POST | `/Users/AuthenticateWithQuickConnect` | P2 | F, A, S, W | `{"Secret":"..."}`. |
| POST | `/Sessions/Capabilities/Full` (and `/Sessions/Capabilities`) | P1 | F, A, W (src: `postCapabilities`) | 204. Body `ClientCapabilitiesDto`: `PlayableMediaTypes`, `SupportedCommands`, `SupportsMediaControl`, `SupportsPersistentIdentifier`, `DeviceProfile`. Safe to accept and ignore, but answer it with 204 rather than 404. |
| POST | `/Sessions/Logout` | P2 | W, S | 204; revoke the token. |
| GET | `/DisplayPreferences/{id}?userId=&client=` | P1 | A, W (src) | Android TV calls `getDisplayPreferences` for home layout; return `{"Id":"...","CustomPrefs":{}}` (default object), and accept the POST. |

`UserDto` minimal example (real servers send all of this; `Id` is the only strictly required key, see section 2):

```json
{"Name":"joe","ServerId":"5d1f...","Id":"9a1b...","HasPassword":true,"HasConfiguredPassword":true,
 "Configuration":{ "...13 keys..." },"Policy":{ "...all keys, see fixtures/authentication_result.json..." }}
```

### 4.3 User views and browsing

The current OpenAPI (and every client read at source level) uses the **new routes** with `userId` as a query parameter. Older apps (and probably older Infuse builds) use the legacy routes with `userId` in the path. Jellyfin still serves both. Implement both and route them to the same handler.

| New route | Legacy route | Prio | Notes |
| --- | --- | --- | --- |
| `GET /UserViews?userId=` | `GET /Users/{userId}/Views` | P0 | Library roots. `BaseItemDtoQueryResult` of `CollectionFolder` items with `CollectionType` (`movies`, `tvshows`, ...) and `ImageTags.Primary`. |
| `GET /Items` | `GET /Users/{userId}/Items` | P0 | The workhorse query, see below. |
| `GET /Items/{id}?userId=` | `GET /Users/{userId}/Items/{id}` | P0 | One `BaseItemDto` with `MediaSources` etc. `userId` in query is optional on the new route (derived from the token). |
| `GET /UserItems/Resume` | `GET /Users/{userId}/Items/Resume` | P1 | "Continue watching". |
| `GET /Items/Latest` | `GET /Users/{userId}/Items/Latest` | P1 | Returns a **bare JSON array** of `BaseItemDto`, not a query result. |
| `GET /Shows/NextUp` | same | P1 | `BaseItemDtoQueryResult`. |
| `GET /Shows/{seriesId}/Seasons` | same | P0 | Query result of `Season` items. |
| `GET /Shows/{seriesId}/Episodes` | same | P0 | Query result of `Episode` items. |
| `GET /Search/Hints?searchTerm=` **(req)** | same | P1 | `SearchHintResult`. |
| `GET /Items/{id}/Similar` | same | P2 | |
| `GET /Items/Suggestions` | `GET /Users/{userId}/Suggestions` | P2 | |
| `GET /Items/{id}/Intros`, `/LocalTrailers`, `/SpecialFeatures`, `/ThemeMedia` | `/Users/{userId}/Items/{id}/...` | P1/P2 | Android TV and Swiftfin call them from the detail screen (src); return `[]` or an empty query result (`Intros` returns a `BaseItemDtoQueryResult`; `LocalTrailers` and `SpecialFeatures` return a bare array; `ThemeMedia` returns an `AllThemeMediaResult`). |
| `GET /Genres`, `/Studios`, `/Persons`, `/Artists` | same | P2 | Filter pickers. |

`GET /Items` query parameters that matter:

| Param | Used by | Notes |
| --- | --- | --- |
| `userId` | all | Which user's `UserData` to attach. |
| `parentId` | all | A library view or folder id. Without `recursive=true` it lists direct children only. |
| `recursive` | all | `true` for "all movies in this library". |
| `includeItemTypes`, `excludeItemTypes` | all | Comma list of `BaseItemKind` (`Movie,Series,Episode,BoxSet`). |
| `sortBy`, `sortOrder` | all | `SortName`, `DateCreated`, `PremiereDate`, `CommunityRating`, `Random`, `DatePlayed`, `IndexNumber`... ; `Ascending`/`Descending`. Both are comma lists (parallel). |
| `startIndex`, `limit`, `enableTotalRecordCount` | all | `enableTotalRecordCount=false` lets the server skip the count. |
| `fields` | all | Comma list of `ItemFields`. Controls which of the heavy properties are returned: `Overview`, `Genres`, `MediaSources`, `MediaStreams`, `Chapters`, `Trickplay`, `People`, `Path`, `DateCreated`, `ProviderIds`, `PrimaryImageAspectRatio`, `ChildCount`, `Taglines`, `Studios`, `RemoteTrailers`, `MediaSourceCount`, `CanDelete`. Observed in the clients: Findroid asks for `Chapters, Trickplay, MediaSources, Overview`; Android TV asks for `PrimaryImageAspectRatio, Overview, Genres, DateCreated, ChildCount, CanDelete, MediaSources, MediaStreams, Taglines, Path, ItemCounts, ...`. |
| `enableImages`, `enableImageTypes`, `imageTypeLimit` | all | Image fields to include in `ImageTags`. |
| `enableUserData` | all | Include `UserData`. |
| `filters` | S, W, A | `IsPlayed`, `IsUnplayed`, `IsFavorite`, `IsResumable`, `Likes`. |
| `isPlayed`, `isFavorite` | S, A | |
| `searchTerm` | S, F, W | Alternative to `/Search/Hints`. |
| `ids` | F, S | Fetch several items by id. |
| `genres`, `years`, `officialRatings`, `tags`, `studioIds`, `personIds` | W, S, A | Filter pickers (P2). |
| `nameStartsWith`, `nameStartsWithOrGreater`, `nameLessThan` | A, W | Alphabet jump bar. |
| `collapseBoxSetItems` | W | |
| `mediaTypes` | A | `Video`, `Audio`. |
| `seriesStatus`, `isMissing`, `hasTmdbId`... | W | Admin-ish filters. |
| `adjacentTo` | A | Item id; returns neighbours (used on the episode list). |

Unknown query parameters must be ignored, not rejected.

`BaseItemDtoQueryResult`:

```json
{"Items":[ {BaseItemDto}, ... ],"TotalRecordCount":120,"StartIndex":0}
```

All three keys are required by the Kotlin SDK. `StartIndex` echoes the request (0 if none).

`BaseItemDto`: `Id` and `Type` are the only strictly required keys (Kotlin SDK). What the apps actually read:

- Identity and display: `Name`, `SortName`, `OriginalTitle`, `Overview`, `ProductionYear`, `PremiereDate`, `OfficialRating`, `CommunityRating`, `Genres`, `Taglines`, `Studios`, `People` (`Id`, `Name`, `Role`, `Type`, `PrimaryImageTag`), `ProviderIds`.
- Type-specific: `Type` is one of `Movie`, `Series`, `Season`, `Episode`, `BoxSet`, `CollectionFolder`, `Folder`, `UserView`, `Person`, `Playlist`, `MusicAlbum`, `Audio`. Episodes need `SeriesId`, `SeriesName`, `SeasonId`, `SeasonName`, `IndexNumber` (episode), `ParentIndexNumber` (season). Seasons need `IndexNumber` and `SeriesId`/`SeriesName`. Series need `ChildCount`/`RecursiveItemCount` for badges and `Status`.
- Flags: `IsFolder` (true for libraries, series, seasons, box sets) decides whether the app opens a list or a detail page. `MediaType` is `Video` for playable items. `CollectionType` on libraries decides the row layout and which library types are shown; always set it on `CollectionFolder` items.
- Time and state: `RunTimeTicks`, `UserData` (see below), `DateCreated`.
- Images: `ImageTags` (`Primary`, `Thumb`, `Logo`, `Banner`), `BackdropImageTags`, `PrimaryImageAspectRatio`, `ImageBlurHashes`, plus for episodes `ParentBackdropItemId` + `ParentBackdropImageTags`, `SeriesPrimaryImageTag`, `ParentLogoItemId`, `ParentThumbItemId` (fall back to the series' artwork). Swiftfin builds placeholders from `ImageBlurHashes` (optional).
- Playback: `MediaSources`, `MediaStreams` (when `fields` asks), `Chapters`, `Container`, `Width`, `Height`, `HasSubtitles`, `LocationType` (`FileSystem` or `Virtual`; `Virtual` marks "missing" episodes), `Path` (Swiftfin and Infuse may display or match on it).
- `Etag`: cache validator.
- `CanDelete: false`, `CanDownload` (true shows a download button in Findroid/Android TV).
- `ServerId`: set it; some clients compare it with the saved server.

`UserItemDataDto` (the `UserData` object, **all of** `PlaybackPositionTicks`, `PlayCount`, `IsFavorite`, `Played`, `Key`, `ItemId` required by Kotlin SDK):

```json
{"PlaybackPositionTicks":1800000000,"PlayCount":1,"IsFavorite":true,"Played":false,
 "PlayedPercentage":30.17,"Key":"10378","LastPlayedDate":"2026-12-01T21:05:09.0000000Z","ItemId":"c7e4..."}
```

For a series, `UserData.UnplayedItemCount` drives the badge; `Played` is true when all episodes are played.

Resume (`/UserItems/Resume`): items with `PlaybackPositionTicks > 0` and not played, most recently played first. Query: `limit`, `mediaTypes=Video`, `includeItemTypes=Movie,Episode`, `parentId`, `fields`, `enableUserData`. Returns episodes themselves (not series).

Next up (`/Shows/NextUp`): for each series the user is watching, the first unwatched episode after the last watched. Query: `seriesId`, `parentId`, `limit`, `enableResumable`, `enableRewatching`, `nextUpDateCutoff`. Android TV and Swiftfin combine resume + next up on the home screen.

Latest (`/Items/Latest`): newest added items of a library (`parentId`), `limit`, `groupItems` (collapse episodes into their series when true; default true). Bare array.

Seasons: `GET /Shows/{id}/Seasons?userId=&fields=` returns `Season` items. Episodes: `GET /Shows/{id}/Episodes?userId=&seasonId=&fields=&startItemId=&limit=` returns `Episode` items in order; Swiftfin/Android TV pass `seasonId`; the endpoint also accepts `season=` (a season number); handle both.

Search: `GET /Search/Hints?searchTerm=&limit=&includeItemTypes=` returns

```json
{"SearchHints":[{"ItemId":"...","Id":"...","Name":"Big Buck Bunny","Type":"Movie","ProductionYear":2008,"PrimaryImageTag":"...","MatchedTerm":"bunny","IsFolder":false,"RunTimeTicks":5964480000,"MediaType":"Video"}],"TotalRecordCount":1}
```

Swiftfin and Findroid mostly use `GET /Items?searchTerm=...&recursive=true` instead of hints. Support both.

### 4.4 Images

| Method | Path | Prio | Apps | Notes |
| --- | --- | --- | --- | --- |
| GET, HEAD | `/Items/{id}/Images/{type}` | P0 | all | `type`: `Primary`, `Backdrop`, `Thumb`, `Logo`, `Banner`, `Art`, `Disc`. Query: `maxWidth`, `maxHeight`, `width`, `height`, `quality` (1-100), `fillWidth`, `fillHeight`, `tag`, `format` (`jpg`, `png`, `webp`), `percentPlayed`, `unplayedCount`, `blur`, `backgroundColor`. Anonymous. 404 if absent. |
| GET, HEAD | `/Items/{id}/Images/{type}/{index}` | P0 | all | Same with an index (backdrop 0, 1, ...). |
| GET | `/Items/{id}/Images/{type}/{index}/{tag}/{format}/{maxWidth}/{maxHeight}/{percentPlayed}/{unplayedCount}` | P2 | W (legacy URL form) | Same image, parameters in path. |
| GET | `/Users/{userId}/Images/{type}` / `/UserImage?userId=` | P1 | S, A, W (src: `getUserImageUrl`) | Avatar; 404 is fine (clients show initials). |
| GET | `/Persons/{name}/Images/{type}`, `/Artists/{name}/...`, `/Genres/{name}/...`, `/Studios/{name}/...` | P2 | | |
| GET | `/Items/{id}/Images` | P2 | S | Image info list (admin screens). |

Responses must have a correct `Content-Type` (`image/jpeg`, `image/webp`...). `Cache-Control: public, max-age=...` with an `ETag` is expected when `tag` is given. Clients request many sizes at once; resizing on the fly needs a cache.

### 4.5 Playback

#### Playback info (P0)

`POST /Items/{id}/PlaybackInfo` (Swiftfin, Android TV, Findroid, web: all use POST with a body, src). `GET` exists for old clients (query only, no device profile).

Query (all optional; the same values may be in the body, body wins in real Jellyfin when both are present): `userId`, `maxStreamingBitrate`, `startTimeTicks`, `audioStreamIndex`, `subtitleStreamIndex`, `maxAudioChannels`, `mediaSourceId`, `liveStreamId`, `autoOpenLiveStream`, `enableDirectPlay`, `enableDirectStream`, `enableTranscoding`, `allowVideoStreamCopy`, `allowAudioStreamCopy`.

Request body (`PlaybackInfoDto`, all optional; shortened):

```json
{
  "UserId": "9a1b2c3d4e5f60718293a4b5c6d7e8f9",
  "MaxStreamingBitrate": 120000000,
  "StartTimeTicks": 1800000000,
  "AudioStreamIndex": 1,
  "MediaSourceId": "c7e4b1a02d9f4e8a8b3a6f5d1c0e9b72",
  "DeviceProfile": {
    "Name": "Jellyfin Android TV",
    "MaxStreamingBitrate": 120000000,
    "DirectPlayProfiles": [{"Container":"mkv,mp4,m4v","AudioCodec":"aac,ac3,eac3,opus","VideoCodec":"h264,hevc,vp9,av1","Type":"Video"}],
    "TranscodingProfiles": [{"Container":"ts","Type":"Video","VideoCodec":"h264","AudioCodec":"aac,mp3","Protocol":"hls","Context":"Streaming","MinSegments":1,"...":"..."}],
    "CodecProfiles": [{"Type":"Video","Codec":"hevc","Conditions":[{"Condition":"LessThanEqual","Property":"VideoBitDepth","Value":"10","IsRequired":false}],"ApplyConditions":[]}],
    "SubtitleProfiles": [{"Format":"srt","Method":"External"},{"Format":"pgs","Method":"Embed"}]
  },
  "EnableDirectPlay": true, "EnableDirectStream": true,
  "AllowVideoStreamCopy": true, "AllowAudioStreamCopy": true, "AutoOpenLiveStream": true
}
```

Response (`PlaybackInfoResponse`):

```json
{
  "MediaSources": [ {MediaSourceInfo} ],        // (req) at least one, or the player errors
  "PlaySessionId": "2f8c9a7e11d94b0f",          // clients echo it back in reports and URLs
  "ErrorCode": "NoCompatibleStream"             // only on failure: NotAllowed | NoCompatibleStream | RateLimitExceeded
}
```

`MediaSourceInfo` required by the Kotlin SDK: `Protocol` (`File` or `Http`), `Type` (`Default`), `IsRemote`, `ReadAtNativeFramerate`, `IgnoreDts`, `IgnoreIndex`, `GenPtsInput`, `SupportsTranscoding`, `SupportsDirectStream`, `SupportsDirectPlay`, `IsInfiniteStream`, `RequiresOpening`, `RequiresClosing`, `RequiresLooping`, `SupportsProbing`, `TranscodingSubProtocol` (`http`), `HasSegments`. Send them all, every time; the crate's `MediaSourceInfo` always serializes them.

Fields the apps rely on:

- `Id`: sent back as `mediaSourceId` in stream URLs and progress reports.
- `Container` (`mkv`): Android TV and Findroid use it to build the stream URL; web uses it in the path (`stream.mkv`).
- `Path`: informational for local files. For HTTP sources the web client plays `Path` directly when it decides on direct play; **do not leak real source URLs or tokens here**. Use a Tachyon URL or omit the field.
- `Size`, `Bitrate`, `RunTimeTicks`, `ETag`.
- `MediaStreams` (see below), `DefaultAudioStreamIndex`, `DefaultSubtitleStreamIndex`.
- `SupportsDirectPlay` / `SupportsDirectStream` / `SupportsTranscoding` plus `TranscodingUrl` (relative URL, includes the token as `ApiKey`), `TranscodingContainer`, `TranscodingSubProtocol` (`hls`): when `SupportsDirectPlay` is false the client uses `TranscodingUrl` verbatim (Swiftfin: `transcodingURL` first, then static stream URL; Android TV: static stream if direct play, else `transcodingUrl`).
- `RequiredHttpHeaders`: map; Swiftfin and web ignore it for server-relative URLs.

Decision flow of the clients (src: Swiftfin `MediaPlayerItemResolver`, Android TV `PlaybackManager`, web `playbackmanager.js`): `TranscodingUrl` present and `SupportsDirectPlay` false: use it. Otherwise `GET /Videos/{id}/stream?static=true&mediaSourceId=...&tag=...&PlaySessionId=...&ApiKey=...`. So the minimum viable server **always sets `SupportsDirectPlay: true`, `SupportsDirectStream: true`, `SupportsTranscoding: false` and never emits `TranscodingUrl`**; players then request the static file. If a player cannot decode the file, it fails; Tachyon has no transcoder at P0.

`MediaStream` required by Kotlin SDK: `Index`, `Type` (`Video|Audio|Subtitle|EmbeddedImage|Data|Lyric`), `IsInterlaced`, `IsDefault`, `IsForced`, `IsHearingImpaired`, `IsOriginal`, `IsExternal`, `IsTextSubtitleStream`, `SupportsExternalStream`. The server additionally always sends `VideoRange`, `VideoRangeType`, `AudioSpatialFormat` (values `Unknown`/`SDR`/`HDR`/`HDR10`/`HLG`/`DOVI...`/`None`/`DolbyAtmos`/`DTSX`); Swift's generated decoder treats unknown enum raw values as a failure, so emit exactly those strings. Properties used by the UIs: `Codec`, `Language` (ISO 639-2 `eng`), `DisplayTitle` (shown in track pickers), `Title`, `Profile`, `Level`, `Width`, `Height`, `BitRate`, `BitDepth`, `Channels`, `ChannelLayout`, `SampleRate`, `AverageFrameRate`, `RealFrameRate`, `VideoRangeType`, `PixelFormat`, `ColorSpace`, `IsDefault`, `IsForced`. For subtitles: `DeliveryMethod` (`External`, `Embed`, `Hls`, `Encode`, `Drop`) and `DeliveryUrl` (relative path such as `/Videos/{id}/{sourceId}/Subtitles/{index}/0/Stream.vtt`) when `External`. `Index` values are the identifiers clients send back as `AudioStreamIndex` / `SubtitleStreamIndex`; keep them stable and unique within a source.

#### Direct stream (P0)

```
GET /Videos/{id}/stream?static=true&mediaSourceId=...&tag=...&playSessionId=...&deviceId=...&ApiKey=<token>
GET /Videos/{id}/stream.{container}?Static=true&...        (web uses this form: stream.mkv)
GET /Audio/{id}/stream?static=true&...                     (music, P2)
GET /Items/{id}/Download                                   (Findroid downloads, P2)
```

Behaviour needed:

- `static=true` means "send the original file untouched": no transcoding, honour **`Range`** requests (206 with `Content-Range`, `Accept-Ranges: bytes`) and HEAD. Players seek with ranges and AVPlayer/ExoPlayer probe with `Range: bytes=0-1`.
- `Content-Type` from the container (`video/x-matroska`, `video/mp4`). `Content-Length` must be exact for 200 and 206.
- Query `ApiKey` (or `api_key`) is the credential. Unknown query parameters (the SDK sends many) are ignored.
- Only `mediaSourceId` selects between versions; with one source it equals the item id.
- This is where Tachyon's fast-start streaming (open index + start chunk + read-ahead) plugs in. Route it to the existing `/stream/{source}/{path}` machinery.

#### HLS (P1, only if Tachyon ever serves transcoded or remuxed HLS)

```
GET /Videos/{id}/master.m3u8?MediaSourceId=...&PlaySessionId=...&VideoCodec=h264&AudioCodec=aac&TranscodingMaxAudioChannels=6&SegmentContainer=ts&MinSegments=1&ApiKey=...
GET /Videos/{id}/main.m3u8?...
GET /Videos/{id}/hls1/{playlistId}/{segmentId}.{container}?runtimeTicks=...&actualSegmentLengthTicks=...
```

`MediaSourceId` is required on master. These URLs only appear when Tachyon returns them in `TranscodingUrl`, so Tachyon controls the shape; clients only need valid HLS. Note the spec's OpenAPI document does not list the HLS routes (they are hidden from the generated spec), they are in `DynamicHlsController`. A direct-play-only P0 never reaches them. Web uses HLS for anything the browser cannot play; Infuse does its own decoding and does not need server transcoding.

#### Progress reporting (P0 for start/stopped, P1 for progress)

All three are `POST` with a JSON body, token required, return **204 No Content**:

| Path | Body | Sent when |
| --- | --- | --- |
| `/Sessions/Playing` | `PlaybackStartInfo` | playback begins |
| `/Sessions/Playing/Progress` | `PlaybackProgressInfo` (same shape) | every ~10 s, on pause, resume, seek, track change |
| `/Sessions/Playing/Stopped` | `PlaybackStopInfo` | playback ends, error or user exit |
| `/Sessions/Playing/Ping?playSessionId=` | none | keep-alive while transcoding (web) |

```json
// start/progress
{"ItemId":"c7e4...","MediaSourceId":"c7e4...","PositionTicks":123456789012,"IsPaused":false,"IsMuted":false,
 "CanSeek":true,"PlayMethod":"DirectPlay","PlaySessionId":"2f8c9a7e11d94b0f","AudioStreamIndex":1,"SubtitleStreamIndex":2,
 "VolumeLevel":80,"RepeatMode":"RepeatNone","PlaybackOrder":"Default"}
// stopped
{"ItemId":"c7e4...","MediaSourceId":"c7e4...","PositionTicks":5900000000,"PlaySessionId":"2f8c9a7e11d94b0f","Failed":false}
```

Only `ItemId` is truly needed; the Kotlin SDK always sends `ItemId`, `CanSeek`, `IsPaused`, `IsMuted`, `PlayMethod`, `RepeatMode`, `PlaybackOrder` (start/progress) and `ItemId`, `Failed` (stopped). Other clients omit some, so default them. Accept and ignore unknown properties (`Item` may contain a whole `BaseItemDto`; the crate parses it).

Server-side effects (from `PlaystateController`): update `UserData.PlaybackPositionTicks` from progress/stop; on stop, if the position is beyond the "played" threshold, set `Played = true`, increment `PlayCount`, clear the resume position; else store the resume position. Jellyfin's defaults (`ServerConfiguration`): `MinResumePct = 5` (before 5 percent of runtime: no resume point), `MaxResumePct = 90` (after 90 percent: counts as played), `MinResumeDurationSeconds = 300` (items shorter than 5 minutes never get a resume point). Update `LastPlayedDate`. Swiftfin and Android TV rely on the next `/UserItems/Resume` and `/Shows/NextUp` reflecting this immediately after stop.

Legacy paths that older clients may still call: `POST /Users/{userId}/PlayingItems/{itemId}` (start), `/Users/{userId}/PlayingItems/{itemId}/Progress`, `DELETE /Users/{userId}/PlayingItems/{itemId}` (stop; position in query `positionTicks`), with query parameters instead of a body (`mediaSourceId`, `positionTicks`, `playMethod`, `playSessionId`, `isPaused`, ...). P2.

#### Played and favorite state (P1)

| Method | New route | Legacy route | Returns |
| --- | --- | --- | --- |
| POST | `/UserPlayedItems/{id}?userId=&datePlayed=` | `/Users/{userId}/PlayedItems/{id}` | `UserItemDataDto` |
| DELETE | `/UserPlayedItems/{id}?userId=` | `/Users/{userId}/PlayedItems/{id}` | `UserItemDataDto` |
| POST | `/UserFavoriteItems/{id}?userId=` | `/Users/{userId}/FavoriteItems/{id}` | `UserItemDataDto` |
| DELETE | `/UserFavoriteItems/{id}?userId=` | `/Users/{userId}/FavoriteItems/{id}` | `UserItemDataDto` |
| POST | `/UserItems/{id}/UserData?userId=` | `/Users/{userId}/Items/{id}/UserData` | `UserItemDataDto` (Findroid `updateItemUserData`: body is an `UpdateUserItemDataDto` with `PlaybackPositionTicks`, `Played`, `IsFavorite`, `Rating`...) |

Marking a series or season played/unplayed applies to all its episodes. All return the full resulting `UserItemDataDto` (clients update the UI from it; a 204 breaks Findroid's decode).

### 4.6 Other endpoints seen in the clients (P2, but do not 404 noisily)

| Path | Apps | Suggested response |
| --- | --- | --- |
| `GET /socket` (WebSocket; messages `KeepAlive`, `ForceKeepAlive`, `Sessions`, `UserDataChanged`, `LibraryChanged`, `Play`, `Playstate`, `GeneralCommand`) | A, W, S | Accept the upgrade and send `{"MessageType":"ForceKeepAlive","Data":60}`, or refuse. Not verified how each client behaves when it is refused; test it. Needed only for live library refresh and remote control. |
| `GET /MediaSegments/{id}` | F, A, S | `{"Items":[],"TotalRecordCount":0,"StartIndex":0}` (skip intro/credits). |
| `GET /Videos/{id}/Trickplay/{width}/tiles.m3u8`, `/{index}.jpg` | S, F, A, W | 404 when `Trickplay` is not in the item. Only advertised when `Fields=Trickplay` returns data. |
| `GET /Playback/BitrateTest?size=` | S (src: `getBitrateTestBytes`) | `size` random bytes. Swiftfin's "Auto" bitrate setting measures with it; if it 404s the auto-bitrate path throws and playback may fail to start. **Implement it.** |
| `GET /Library/MediaFolders`, `/Library/VirtualFolders` | W, S | Admin; `{"Items":[],...}` / `[]`. |
| `GET /Sessions`, `GET /Devices` | S, W | Admin screens. |
| `GET /Items/Filters`, `/Items/Filters2` | S, W | Filter pickers. |
| `GET /Localization/*`, `/Environment/*`, `/System/Configuration` | W | Dashboard only. |
| `GET /LiveTv/*` | S, A, W | Disable by `Policy.EnableLiveTvAccess=false`. |
| `POST /Items/{id}/Refresh`, `/Items/{id}`, `DELETE /Items/{id}` | S, W | Admin editing, out of scope. |

## 5. Per-app matrix

`P0`/`P1` shows the lowest priority tier of endpoints the app needs. "src" = verified in the app's source; "inferred" = from public docs and the API only.

| Capability | Infuse (inferred) | Swiftfin (src) | Findroid (src) | Android TV (src) | Web (src) | Moonfin (inferred) |
| --- | --- | --- | --- | --- | --- | --- |
| `/System/Info/Public` | yes | yes | yes | yes | yes | yes |
| UDP 7359 discovery | no evidence | yes | yes | yes | no | unknown |
| `/Users/AuthenticateByName` | yes (direct login only) | yes | yes | yes | yes | yes |
| Quick Connect | unknown | yes | yes | yes | yes | likely |
| `/Users/Public` picker | unknown | yes | yes | yes | yes | likely |
| `Authorization: MediaBrowser` header | yes | yes | yes | yes | yes | yes |
| `X-Emby-Token` / `api_key` | likely | no (uses `ApiKey`) | no | no | no | likely |
| `ApiKey` query on stream URLs | likely | yes | yes | yes | yes | likely |
| Library views | `/Users/{id}/Views` or `/UserViews` (unverified) | `/UserViews` | `/UserViews` | `/UserViews` | `/UserViews` | yes |
| `/Items` browsing | yes (Direct mode "no local library" and Library mode scans every 15 min) | yes | yes | yes | yes | yes |
| Seasons / Episodes | yes | yes | yes | yes | yes | yes |
| Resume / Next up | yes ("On Deck") | yes | yes | yes | yes | yes |
| Latest | yes | yes | yes | yes | yes | yes |
| Search | yes | yes (`/Items?searchTerm`) | yes | yes | yes | yes |
| PlaybackInfo POST + device profile | no evidence (plays files itself) | yes | yes | yes | yes | yes |
| Static stream (`static=true`) | yes (primary path) | yes | yes | yes | yes (`stream.{container}`) | yes |
| HLS master.m3u8 | not needed | only if server returns TranscodingUrl | same | same | yes (fallback) | same |
| Playback start/progress/stopped | yes (watched sync) | yes | yes | yes | yes | yes |
| Played / favorite | yes | yes | yes | yes | yes | yes |
| Trickplay | no | yes | yes | yes | yes | yes |
| Media segments | unknown | yes | yes | yes | yes | yes |
| WebSocket `/socket` | no | yes (`ServerSocketManager`, admin dashboard and session events) | no evidence | yes (`SocketHandler`) | yes | likely |
| Needs a server plugin | InfuseSync recommended for Library mode (inferred, not required) | no | no | no | no | "Moonbase" plugin recommended, required for Seerr; not required to log in/play |

## 6. Suggested implementation order

1. **P0 log in and play**: `/System/Info/Public`, `/System/Ping`, `/Users/AuthenticateByName`, `/Users/Me`, `/Users/Public`, token extraction (all five locations), `/QuickConnect/Enabled` (false), `/UserViews` and `/Users/{id}/Views`, `/Items` and `/Users/{id}/Items`, `/Items/{id}` and `/Users/{id}/Items/{id}`, `/Shows/{id}/Seasons`, `/Shows/{id}/Episodes`, `/Items/{id}/Images/*`, `POST /Items/{id}/PlaybackInfo`, `/Videos/{id}/stream` (+`.{container}`) with Range, `/Sessions/Playing`, `/Sessions/Playing/Progress`, `/Sessions/Playing/Stopped`, `/Sessions/Capabilities/Full`, `/Playback/BitrateTest`, UDP discovery.
2. **P1**: `/UserItems/Resume`, `/Items/Latest`, `/Shows/NextUp`, `/Search/Hints`, played/favorite routes, `DisplayPreferences`, `Branding/Configuration`, empty stubs for intros/trailers/special features/media segments.
3. **P2**: Quick Connect flow, WebSocket, trickplay, subtitle delivery URLs, HLS, music, collections, playlists, live TV.

## 7. Open risks

Ordered by how likely they are to hurt.

1. **Server version string.** `Version` is parsed by every Kotlin-SDK app. In the checked jellyfin-sdk-kotlin, a server below the SDK's minimum (`12.0.0`) or below the API version it was generated from (`12.4.0`) is only scored OUTDATED/UNSUPPORTED (a warning, still usable); a missing or unparsable version is BAD. The server source we read is Jellyfin 12.x, but Moonfin states a 10.8.0+ minimum and Infuse's expectations are unknown. So which `Version` to advertise is a decision we cannot make from source alone: too old may trigger "outdated server" warnings in new apps, too new may make some clients call routes Tachyon lacks. Test against each app; start with a `12.x` string and fall back to `10.11.x` if Infuse or Moonfin object.
2. **`ProductName` must be `Jellyfin Server`.** Otherwise Findroid and Android TV mark the server BAD at connect time (see section 3). Tachyon's own product name can only appear in `ServerName`.
3. **Strict decoders.** The Kotlin SDK throws on any missing non-null key in `UserPolicy`, `UserConfiguration`, `MediaSourceInfo`, `MediaStream`, `UserItemDataDto`, `BaseItemDtoQueryResult`, `SessionInfoDto`. One missing boolean in the login response breaks login for Findroid and Android TV. The crate emits them all; add a contract test per endpoint that diffs the response against the OpenAPI schema's required list. The Swift SDK is more lenient on missing keys but strict on unknown enum values (`BaseItemKind`, `MediaStreamType`, `VideoRangeType`, `CollectionType` ...). Only emit values that exist in the spec's enums.
4. **Legacy vs new routes.** Current clients use `/UserViews`, `/UserItems/Resume`, `/UserPlayedItems/{id}`, `/Items?userId=`; older apps and possibly Infuse use `/Users/{userId}/Views`, `/Users/{userId}/Items`, `/Users/{userId}/PlayedItems/{id}`. Real Jellyfin serves both. If only one set is implemented, an app silently shows empty libraries. We could not check Infuse's actual routes. Capture Infuse traffic early.
5. **Auth variants.** Real servers now drop `X-Emby-Token`, `api_key` and the `Emby` scheme unless an option is set, but Infuse and older/other clients may still send them. Accept everything; do not copy Jellyfin's lockout. Tokens in query strings end up in access logs: redact `ApiKey`/`api_key` in Tachyon's logs.
6. **Direct play only.** With no transcoder, any file the client cannot decode (HEVC on an old browser, PGS subtitles in the web player, TrueHD audio on a phone) fails. Apps that rely on server transcoding (Jellyfin Web, Findroid's fallback) will be worse than Infuse/Swiftfin with their own decoders. The `DeviceProfile` must still be parsed so `SupportsDirectPlay` can be decided honestly (and `NoCompatibleStream` returned when it should be).
7. **Range streaming performance.** Players issue many overlapping range requests (AVPlayer, ExoPlayer, libVLC in Infuse). The JSON API in front of the stream path must not add latency; the `Content-Length`/`Content-Range` accounting must be exact for remote sources, or AVPlayer aborts.
8. **Metadata completeness.** Clients expect artwork (`ImageTags`) and `Overview`, `People`, `ProviderIds`. Without them lists render, but Android TV rows and Swiftfin posters look empty. Where this metadata comes from (filename parsing, TMDB, NFO) is outside this doc.
9. **Infuse and Moonfin are black boxes.** Their endpoint lists in this document are inferred. Infuse Library mode scans the server periodically ("every 15 minutes while the app is open") with large paged `/Items` calls and `Fields=...` sets we have not seen; it also supports a server plugin (InfuseSync) whose routes (`/InfuseSync/*`) are not covered. Moonfin's optional "Moonbase" plugin adds its own routes (settings sync, Seerr). Expect 404s on those; make sure a 404 on unknown paths is a clean 404 with no HTML (a catch-all 200 HTML page would be parsed as JSON by every SDK and fail with a confusing decode error; a 404 is handled).
10. **WebSocket.** Android TV and web open `/socket` after login. A missing endpoint is tolerated by the clients we read (they log and retry), but tight reconnect loops are possible; refuse with a stable status rather than hanging.
11. **Case and format leniency.** Query parameter names are case-insensitive in real Jellyfin, IDs come dashed or undashed, `Fields`/`IncludeItemTypes` are comma lists, repeated params are also valid (`ids=a&ids=b`). Several client bugs were fixed in Jellyfin by being lenient; copy that.
12. **Date formats.** `DateCreated`/`PremiereDate` are UTC. jellyfin-sdk-swift's `JellyfinDateCoding` accepts only ISO 8601 with or without fractional seconds (zone-less is read as UTC) and throws on anything else, which fails the whole response. Always emit `YYYY-MM-DDTHH:MM:SS.fffffffZ` (`format_datetime_utc`).

## 8. Implemented

Crate `crates/jellyfin-server` (package `tachyon-jellyfin-server`), mounted at the server root by `crates/server` and tested against Postgres (`crates/jellyfin-server/tests/jellyfin.rs`) plus unit and golden-shape tests. **None of this has been run against a real Jellyfin app yet**; the matrix below says what is implemented, not what is verified.

### Decisions

- **Version**: `12.4.0` (`DEFAULT_VERSION`), the "start with 12.x" advice of risk 1. `JfState::with_version` overrides it; fall back to `10.11.x` if Infuse or Moonfin object. `ProductName` is `Jellyfin Server`, `ServerName` comes from the `server_name` config key (default `tachyon`).
- **Server id**: 32 hex characters, SHA-256 of `token_key` with a fixed label. Stable while `token_key` is; rotating the key makes clients see a new server.
- **Ids** (`ids.rs`): GUID = `"tchy"` (32 bit) | kind (16 bit) | 0 (16 bit) | row id (64 bit). Kinds: title (movie, show, season, episode), library, profile, file, name (people, studios: hash of the name). Nothing is stored; ids are computed and parsed back, so they survive restarts. Foreign GUIDs are 404.
- **Users**: a Jellyfin user is a Tachyon **profile** (`UserDto.Id` is the profile GUID, `Name` the profile name). `AuthenticateByName` takes the Tachyon account name and password and logs in as the account's first profile; `account/profile` as the username logs in as another profile. `GET /Users/{id}` works for any profile of the caller's account, and a `userId` naming one of them switches the acting profile (watch state and favorites are per profile). `Users/Public` returns `[]` (no picker; avoids leaking account names to anonymous callers). `IsAdministrator` is the account's `admin` permission.
- **Tokens**: the Tachyon token (`tachyon_api::auth::Tokens`), so one login works for `/api/v1` and Jellyfin. Accepted in the `Authorization: MediaBrowser Token=` header, `X-Emby-Authorization`, `X-Emby-Token`, `X-MediaBrowser-Token`, `ApiKey`/`api_key` (any case) and `Authorization: Bearer`. Bad or missing tokens are 401. Tokens are stateless, so `Sessions/Logout` is a 204 no-op (a token lives until it expires); the `ApiKey` query is not redacted by this crate (redact in the reverse proxy or log layer).
- **No transcoder** exists in the codebase, so PlaybackInfo always reports `SupportsDirectPlay: true`, `SupportsDirectStream: true`, `SupportsTranscoding: false` and never a `TranscodingUrl`; the `DeviceProfile` is accepted but not used to decide (doc section 4.5 minimum). The user policy says transcoding and remuxing are off.
- **Streams**: `Videos/{id}/stream[.ext]`, `Audio/{id}/stream`, `Items/{id}/Download` call Tachyon's own `/stream/{source}/{path}` handler in process (the server passes it in as `JfState::stream`), so Range, `206`, `Content-Length` and HEAD are exactly Tachyon's, and no redirect is needed. Without an in-process service the response is a 307 to the token'd `/stream` URL. `Range`, `If-Range`, `If-None-Match` and `If-Modified-Since` are forwarded.
- **Media sources**: one per available file, biggest first. The first has `Id` = the item GUID (as real Jellyfin does), the others a file GUID; `mediaSourceId` selects between them. `Path` is never sent in `MediaSources`.
- **Images** (`Images/{Primary,Backdrop,Thumb,Logo}[/0]`, anonymous): served from the art store with `maxWidth`/`fillWidth`/`width` mapped to its widths, `ETag`/304 and immutable caching (the tag is the content-addressed art key). Seasons fall back to the show poster, episodes without a still to the show backdrop. Items without art (and library views) get a generated solid-colour PNG (the colour picked from the artwork, else the hashed palette of `crates/api/src/art.rs`); `ImageTags` only advertises art that exists (libraries always advertise a Primary tile).
- **Watch state**: reports write `watch_state` like Tachyon's own endpoints (watched at 92%, or within 3 minutes of the end of anything over 30 minutes; the resume point is cleared when played). Stopping before 5% of the runtime, or in anything under 5 minutes, leaves no resume point (Jellyfin's `MinResumePct`/`MinResumeDurationSeconds`). Failed stops are ignored. Favorites are in the new `user_favorites` table (migration `0200_favorites.sql`).
- **Libraries**: `CollectionFolder` views with `CollectionType` `movies` (movies) or `tvshows` (shows, anime); a `mixed` library has no `CollectionType`.
- **Case**: Jellyfin paths are lower-cased before routing (`case_insensitive`, applied by `crates/server` around the whole router, only for the first path segments in `is_jellyfin_path` so the web app's own routes are untouched); routes are registered lower case. Query names, list separators (`,` and `|`), repeated parameters and camelCase bodies are all accepted. Unmatched Jellyfin paths are a JSON 404, never the web app's HTML.
- **Server config** (`tachyon.toml`): `server_name`, `jellyfin_discovery` (default true: UDP 7359, replying with the address of the interface that received the probe), `jellyfin_public_url` (announce this URL instead, behind a proxy).

### Endpoints

All P0 and P1 endpoints, current and legacy routes sharing a handler:

- Server: `System/Info/Public`, `System/Info`, `System/Ping` (GET/POST), `Branding/Configuration`, `Branding/Css(.css)`, `Playback/BitrateTest`, `socket` (WebSocket: accepts with a token, sends `ForceKeepAlive` then `KeepAlive` every 30 s; no events are pushed), UDP 7359 discovery.
- Users: `Users/AuthenticateByName`, `Users/Me`, `Users/Public`, `Users`, `Users/{id}`, `QuickConnect/Enabled` (`false`; `Initiate`, `Connect`, `Authorize` and `AuthenticateWithQuickConnect` answer 401 like a server with it off), `DisplayPreferences/{id}` (GET/POST, kept in memory per profile/client), `Sessions/Capabilities(/Full)`, `Sessions/Logout`, `Sessions/Playing/Ping`, `Sessions`.
- Browse: `UserViews` and `Users/{id}/Views`, `Library/MediaFolders`, `Items` and `Users/{id}/Items` (`ParentId`, `Recursive`, `IncludeItemTypes`/`ExcludeItemTypes`, `SortBy`/`SortOrder` (`SortName`, `DateCreated`, `PremiereDate`, `ProductionYear`, `CommunityRating`, `Random`, `DatePlayed`, `PlayCount`, `IndexNumber`, `ParentIndexNumber`, `SeriesSortName`), `StartIndex`, `Limit`, `EnableTotalRecordCount`, `Fields`, `Filters` (`IsPlayed`, `IsUnplayed`, `IsFavorite`, `IsResumable`, `IsFolder`, `IsNotFolder`), `IsPlayed`, `IsFavorite`, `SearchTerm`, `Ids`, `Genres`, `Years`, `NameStartsWith`, `NameStartsWithOrGreater`, `NameLessThan`, `MediaTypes`, `IndexNumber`, `ParentIndexNumber`), `Items/{id}` and `Users/{id}/Items/{id}`, `Items/Latest` (bare array, `GroupItems`), `UserItems/Resume` and `Users/{id}/Items/Resume`, `Shows/NextUp` (`SeriesId`, `ParentId`, `Limit`, `StartIndex`), `Shows/{id}/Seasons`, `Shows/{id}/Episodes` (`SeasonId`, `Season`, `StartItemId`, `Limit`), `Search/Hints`.
- Images: `Items/{id}/Images/{type}[/{index}]` (GET/HEAD, anonymous), the legacy all-in-the-path URL, `Users/{id}/Images/*`, `UserImage` and `Videos/{id}/Trickplay/*` (404).
- Playback: `Items/{id}/PlaybackInfo` (GET/POST), `Videos/{id}/stream[.ext]`, `Audio/{id}/stream`, `Items/{id}/Download`, `Sessions/Playing`, `Sessions/Playing/Progress`, `Sessions/Playing/Stopped`, and the legacy `Users/{id}/PlayingItems/{itemId}[/Progress]`.
- User data: `UserPlayedItems/{id}` and `Users/{id}/PlayedItems/{id}` (POST/DELETE; shows and seasons apply to every episode), `UserFavoriteItems/{id}` and `Users/{id}/FavoriteItems/{id}`, `UserItems/{id}/UserData` and `Users/{id}/Items/{id}/UserData`; all return the full `UserItemDataDto`.
- Stubs (empty answers, so clients do not error): `MediaSegments/{id}`, `Items/{id}/Intros|LocalTrailers|SpecialFeatures|ThemeMedia|Similar|Images`, `Items/Suggestions`, `Items/Filters(2)`, `Genres`, `Studios`, `Persons`, `Artists`, `MusicGenres`, `Playlists`, `Devices`, `Plugins`, `web/ConfigurationPages`, `Library/VirtualFolders`, `Localization/*`.

### Compatibility matrix status

Implemented from the server side for every row of section 5 except where noted; **untested on real apps**.

| App | Status | Notes |
| --- | --- | --- |
| Jellyfin Web | implemented, untested | Direct play only: files a browser cannot decode will fail (no HLS). `stream.{container}` and `Images` legacy URLs are served. |
| Swiftfin | implemented, untested | Uses `ApiKey` on stream URLs, `Playback/BitrateTest`, `Users/Public` (empty, so it asks for a username), UDP discovery. |
| Findroid | implemented, untested | `UserItems/{id}/UserData`, `Chapters` (empty) and `Trickplay` (absent) are answered; downloads use `Items/{id}/Download`. |
| Jellyfin for Android TV | implemented, untested | `DisplayPreferences`, `Items/Latest`, `Shows/NextUp`, `Users/Public` and `/socket` are answered; `adjacentTo` is not implemented. |
| Infuse | implemented, untested (inferred) | Legacy `/Users/{id}/...` routes and `X-Emby-Token`/`api_key` are accepted. InfuseSync routes are 404. |
| Moonfin | implemented, untested (inferred) | The Moonbase plugin routes are 404. |

### Known gaps

- No transcoding or HLS: `master.m3u8`, `main.m3u8` and segment routes are 404, and `SupportsDirectPlay` is not derived from the device profile.
- Quick Connect, remote control and library-change events over `/socket`, SyncPlay, trickplay, media segments, subtitle delivery URLs (`DeliveryUrl`), chapters, collections, playlists, music, live TV, genres/studios/persons browsing: not implemented (stubs above).
- `Items` filters not implemented: `adjacentTo`, `collapseBoxSetItems`, `personIds`, `studioIds`, `officialRatings`, `tags`, `hasXxx`, `isMissing` (returns nothing).
- `Latest` orders shows by their own `added_at`, not by the newest episode; `Items?SearchTerm` only finds movies and shows (the catalog search), not episodes.
- Display preferences are not persisted across restarts; tokens cannot be revoked individually.
- Sessions are not tracked: `Sessions` is empty and playback reports do not appear in any "now playing" list.

## 9. Sources

- Jellyfin OpenAPI (stable): https://api.jellyfin.org/ (the JSON used was `openapi.json` in https://github.com/jellyfin/jellyfin-sdk-kotlin, API version 12.4.0)
- Jellyfin server, `Jellyfin.Api/Controllers` (`UserController`, `UserViewsController`, `ItemsController`, `UserLibraryController`, `TvShowsController`, `MediaInfoController`, `PlaystateController`, `SessionController`, `ImageController`, `VideosController`, `DynamicHlsController`, `QuickConnectController`, `SystemController`): https://github.com/jellyfin/jellyfin/tree/master/Jellyfin.Api/Controllers
- Auth parsing: https://github.com/jellyfin/jellyfin/blob/master/Jellyfin.Server.Implementations/Security/AuthorizationContext.cs
- Legacy auth migration: https://github.com/jellyfin/jellyfin/blob/master/Jellyfin.Server/Migrations/Routines/20260531160000_DisableLegacyAuthorization.cs
- UDP discovery: https://github.com/jellyfin/jellyfin/blob/master/src/Jellyfin.Networking/AutoDiscoveryHost.cs
- JSON defaults (PascalCase, ignore null, GUID "N" format): https://github.com/jellyfin/jellyfin/tree/master/src/Jellyfin.Extensions/Json
- jellyfin-sdk-kotlin (models, `AuthorizationHeaderBuilder`, `LocalServerDiscovery`, `RecommendedServerDiscovery`): https://github.com/jellyfin/jellyfin-sdk-kotlin
- jellyfin-sdk-swift (`ServerDiscovery`, `PassthroughAPIClientDelegate`, `Paths/*`): https://github.com/jellyfin/jellyfin-sdk-swift
- Swiftfin: https://github.com/jellyfin/Swiftfin (`MediaPlayerItemResolver.swift`, `RemotePlaybackURL.swift`)
- Findroid: https://github.com/jarnedemeulemeester/findroid (`JellyfinRepositoryImpl.kt`)
- Jellyfin Android TV: https://github.com/jellyfin/jellyfin-androidtv (`PlaybackManager.kt`)
- Jellyfin Web: https://github.com/jellyfin/jellyfin-web (`src/components/playback/playbackmanager.js`)
- Infuse (Firecore) Jellyfin support: https://support.firecore.com/hc/articles/360006462093 and https://community.firecore.com/t/new-direct-mode-for-emby-jellyfin-and-plex/42922
- Moonfin clients: https://github.com/Moonfin-Client
