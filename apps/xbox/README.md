# Tachyon for Xbox (Series X|S, One)

A UWP app (the only app type Xbox runs from the Store) that hosts the Tachyon TV web UI in a WebView2 control and plays video in a native full-screen `MediaPlayerElement`.

- `?tv=1` forces the 10-foot layout and the host also sets `localStorage['tachyon.tv'] = 'on'` before the page loads.
- The server address is asked once (`SetupPage`, kept in `ApplicationData.LocalSettings`). Servers have no network discovery yet, so it is typed in; sign-in is the web UI's own. Menu button: change server / reload. View button: reload.
- Gamepad: pointer mode is off (`RequiresPointerMode = WhenRequested`), the D-pad drives the web UI's spatial navigation, B is turned into an Escape key press (the web UI's Back: closes dialogs, then history). The app draws edge to edge (`UseCoreWindow`), so the web layout supplies the TV safe margins.
- Playback bridge: `web/src/lib/hostBridge.ts`. Messages both ways are `{ "tachyon": "v1", "type": ... }` through `window.chrome.webview`. The web player sends `play` (absolute URL with token, `hls`, `startMs`, subtitles), `stop`, `pause`, `resume`, `seek`. The host sends `progress` (every second), `state`, `ended`, `closed`, `error`. The web app keeps calling `/sessions/{id}/progress` and `/stop` itself, so resume and watch history work unchanged. Live TV uses the same player with `live: true`. Music stays in the web audio element.
- Capabilities: with the host present the web app sends an Xbox client profile (mp4/mkv, h264/hevc/vp9/av1, aac/ac3/eac3/flac/opus/mp3, HDR, 2160p, HLS), so the server direct-plays more. HDR10 / Dolby Vision, and Dolby Atmos / AC-3 / E-AC-3 passthrough, follow the console's video and audio settings (Settings > General > TV & display options, Volume & audio output).

## Build

Windows with Visual Studio 2022 (Universal Windows Platform workload, Windows SDK 10.0.19041):

```powershell
msbuild apps\xbox\Tachyon.Xbox.csproj /t:Restore /p:Configuration=Release /p:Platform=x64
msbuild apps\xbox\Tachyon.Xbox.csproj /p:Configuration=Release /p:Platform=x64 /p:AppxBundle=Never `
  /p:PackageCertificateKeyFile=<your.pfx> /p:PackageCertificatePassword=<password>
```

CI (`xbox` job in `.github/workflows/ci.yml`) does this with a throw-away certificate (`CN=Tachyon`, the manifest Publisher) and uploads the `xbox-app` artifact: the `.msix` with its `Dependencies` folder and `Tachyon-test.cer`.

## Install on your own console (Dev Mode)

1. Register a Microsoft Partner Center developer account (one-off fee, individual is fine). On the console install "Dev Home" (Store > Dev Home... it is the Xbox Dev Mode activation app) and sign in with the same account to switch the console to Dev Mode; it restarts into the Dev Home dashboard.
2. In Dev Home note the console's IP address and open the Device Portal (`https://<console-ip>:11443`); set a username and password on first use and accept the certificate warning.
3. Download `Tachyon-Xbox-x64.zip` from the GitHub release (nightly or a tagged one) and unzip it. In Device Portal: My games and apps > Add, choose the `.msix`, tick "Allow me to select optional packages" and add everything in `Dependencies\x64` (VCLibs, .NET Native runtime, Microsoft.UI.Xaml), then Start. A test-signed package installs on a Dev Mode console without importing the `.cer`.
4. Switch the console back to Retail mode when done; Dev Mode apps only run in Dev Mode (they appear under "Dev Home" > "Dev apps" and "Games and apps").

## Store publishing (later)

- Reserve the app name in Partner Center; replace `Identity Name/Publisher` and `PublisherDisplayName` in `Package.appxmanifest` with the values it gives you and build with the Store association (no test certificate; the Store signs).
- Xbox Series X|S / One as device family, which `Windows.Xbox` already declares. An app that is not a game goes through the "Xbox apps" (non-game) track: age rating, privacy policy URL, Store listing with 1920x1080 screenshots and a 1080x1080 box art, plus certification (Xbox Requirements, e.g. suspend/resume, controller-only navigation, no mouse mode).
- Apps that stream a user's own server are allowed, but certification expects it to be clear that it needs a server: say so in the description and add test server details for the certifiers.
- Not yet done: the dedicated Xbox store assets. For the native app, the "Xbox Store package" workflow builds the `.msixupload` with the values Partner Center gives you.
