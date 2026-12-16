# Tachyon for Xbox (native, in progress)

A native UWP app (C#, XAML) for Xbox, next to the web wrapper in `apps/xbox` (which keeps shipping
as `Tachyon-Xbox-x64.zip`). This is the empty shell: a start page that says "Native preview", a
router, and one place per area (`App/Shell/RouteTable.cs`) where each screen registers itself.

- `App/` the screens (UWP); `Core/` the API client and models (netstandard2.0, no UI);
  `tests/Tachyon.Core.Tests` unit tests for Core (`dotnet test tests/Tachyon.Core.Tests`).
- The UWP app builds only on Windows (CI: `xbox-native`); Core tests run anywhere (`xbox-native-core`).
  `tools/uwpcheck.sh` compiles the app's C# against the real UWP references on Linux or macOS in a
  few seconds (UWP has sealed `Border`, no `VirtualKey.Play`, controls split across namespaces), so
  run it before every push. It doesn't check XAML markup; CI does.
- Same package publisher (`CN=Tachyon`) as the wrapper, so the same signing certificate works.
- Nightly asset: `Tachyon-Xbox-Native-x64.zip` (Developer Mode, run `Install.ps1`).

## Design system and shell

- `App/Design/` Theme.xaml (tokens and styles, from `apps/android/.../ui/Theme.kt` and `docs/design.md`), focus lift,
  frost (Win2D blur, plain translucent fill where it can't run), cards, buttons, chips, progress, avatar, dialogs,
  spinner, error view and icons. One unit is one pixel at 1080p. Geist is in `Assets/Fonts` with its licence.
- `App/Shell/` the window's frame: top bar, page frame, mini-player slot, Browse, back handling (B, Esc, mouse back, Alt+Left).
  Open screens with `ShellPage.Current.Go(route, parameter)`; the bar's places use `GoTop`.
- The logic that can be tested (contrast, calm scrolling, colours, which places the bar shows) is in `Core/Design`.
- Debug builds have a design gallery (Browse, last row) with every control, to compare with Android TV.

## Live TV

- `App/Screens/LiveTv/` the Live route (`RegisterLive`): channel list (search, networks, now and next, favourites) and the
  guide grid (six hours, fixed channel names, the window follows the focus). A channel plays through the player route with
  `PlayerArgs.ChannelId`; the player hides the scrub bar and seek buttons for it and gives the tuner back when it is left.
- `Core/Areas/LiveTv/` the models, `ApiClient` calls (`/livetv/...`), the guide's time maths and the two view models.
  A live session is stopped on `/livetv/sessions/{id}/stop` and never sends progress (`ApiClient.Playback.cs` checks).
