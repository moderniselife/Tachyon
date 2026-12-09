# Tachyon for Android (phone, tablet, Android TV)

One Kotlin + Jetpack Compose app module that runs on phones/tablets (touch, bottom navigation) and
Android TV (leanback launcher, D-pad focus with the design's 4 px ground + 7 px accent focus ring,
top navigation). Playback uses Media3 / ExoPlayer with custom controls. It talks to the Tachyon
client API v1 described in `docs/api.md`.

- minSdk 26, target/compile SDK 35, Kotlin 2.0, Compose BOM 2024.12, Media3 1.5.
- Networking: OkHttp + kotlinx.serialization. Images: Coil 3. Settings/token: DataStore. DI: a
  small hand-written `AppContainer`.
- Fonts (Instrument Sans, Inter; SIL OFL, licences in `app/licenses-fonts/`) are bundled as variable TTFs in
  `app/src/main/res/font`.

## Build

Requirements: JDK 17+ (21 works) and the Android SDK (platform 35, build-tools 35.0.0).

```sh
# once: point Gradle at the SDK
echo "sdk.dir=$HOME/Android/Sdk" > apps/android/local.properties   # or set ANDROID_HOME

cd apps/android
./gradlew assembleDebug          # app/build/outputs/apk/debug/app-debug.apk
./gradlew assembleRelease        # app/build/outputs/apk/release/app-release-unsigned.apk (sign it yourself)
./gradlew testDebugUnitTest      # JUnit: API models vs JSON fixtures, API client (MockWebServer), logic
./gradlew lintDebug
```

Headless SDK install (Linux):

```sh
mkdir -p $HOME/android-sdk/cmdline-tools
# download commandlinetools-linux-*_latest.zip from dl.google.com/android/repository, unzip to cmdline-tools/latest
yes | sdkmanager --licenses
sdkmanager "platform-tools" "platforms;android-35" "build-tools;35.0.0"
```

`gradle.properties` caps the Gradle JVM at 2 GB and 2 workers for small machines.

## Install

Phone / tablet:

```sh
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

Android TV / Google TV (sideload over the network):

1. On the TV: Settings > System > About, tap "Build" seven times; then Developer options > enable
   USB/Network debugging and note the TV's IP address.
2. `adb connect <tv-ip>:5555` (accept the prompt on the TV)
3. `adb -s <tv-ip>:5555 install -r app/build/outputs/apk/debug/app-debug.apk`
4. Launch "Tachyon" from the apps row (it declares the leanback launcher intent and a TV banner).

Alternatively copy the APK to a USB stick or use "Send files to TV" and open it with a file manager.

## First run

1. Enter the server address (`192.168.1.20`, `http://tachyon.local:8790`). A bare host gets
   `http://` and port `8790`. "Find on network" probes a few well-known host names (placeholder
   for real mDNS discovery).
2. If the server has no users yet you get "Create your account" (`POST /auth/setup`), otherwise sign in.
3. Pick a profile (shown when the account has several). The profile id is sent as `X-Tachyon-Profile`.

The cleartext HTTP exemption is deliberate: servers are usually on a LAN without TLS. Use an https
address if you front it with a reverse proxy.

## Playback

`POST /titles/{id}/play` is sent a capability profile built from `MediaCodecList` and the display
(containers mkv/mp4/webm/ts, video/audio codecs, max height, HDR types, subtitle formats, hls). The
session `url` is played directly (HTTP Range) unless the server returns `hlsUrl`, in which case HLS is
used. `method` and external `subtitles` are honoured when present. Progress is posted every 10 s,
on pause, and on stop; resume starts at `startMs`. Audio and subtitle tracks come from ExoPlayer's
track groups. When an episode has `next`, a countdown card appears near the end.

## Layout

```
app/src/main/kotlin/dev/tachyon/android/
  data/   Models.kt ApiClient.kt Capabilities.kt SettingsStore.kt Logic.kt
  util/   Urls.kt Format.kt
  ui/     Theme.kt Components.kt Root.kt (nav + shell) Home/Library/Title/Settings/Auth/Player screens, Vms.kt
app/src/test/                JUnit tests and fixtures/ (JSON shaped like docs/api.md)
```
