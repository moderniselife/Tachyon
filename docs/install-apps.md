# Installing the apps (sideloading)

The native apps are built by the `Apps (sideload builds)` workflow and attached to
[GitHub Releases](https://github.com/moderniselife/tachyon/releases):

- **nightly** (prerelease): rebuilt on every push to `main`, titled "Nightly apps (<short sha>)".
- **vX.Y.Z**: a normal release for each version tag.

| File | For |
| --- | --- |
| `Tachyon-iOS-unsigned.ipa` | iPhone, iPad (including iPhone Duo) |
| `Tachyon-tvOS-unsigned.ipa` | Apple TV |
| `Tachyon-Android-<version>.apk` | Android phones and tablets |
| `Tachyon-AndroidTV-<version>.apk` | Android TV, Google TV (same app as phones, named for convenience) |
| `Tachyon-FireTV.apk` | Amazon Fire TV sticks, cubes and Fire TV televisions (Fire OS 7 or later) |
| `Tachyon-macOS.zip` | Macs, Apple silicon and Intel (the native Mac version of the app) |
| `Tachyon-Windows-x64.zip` | Windows 10/11 PCs (Intel and AMD) |
| `Tachyon-Windows-arm64.zip` | Windows 11 on Arm PCs (Snapdragon) |
| `Tachyon-Xbox-x64.zip` | Xbox One and Series X/S in Developer Mode (the same package as Windows x64) |
| `Tachyon-Linux-x64.AppImage`, `.deb`, `.tar.gz` | Linux PCs |
| `Tachyon-Linux-arm64.AppImage`, `.deb`, `.tar.gz` | Linux on Arm (Raspberry Pi 4/5, Arm laptops) |

The Apple files are **unsigned**. That is intentional: the sideloading tools below re-sign them
with your own Apple ID.

## iOS and iPadOS

Pick one tool:

- **AltStore** or **SideStore**: install the tool, open the `.ipa` from the Files app or Safari
  download with "Open in AltStore/SideStore", and it signs and installs it.
- **Sideloadly** (macOS or Windows): connect the device, drag `Tachyon-iOS-unsigned.ipa` into
  Sideloadly, enter your Apple ID, press Start.

A free Apple ID gives apps that expire after 7 days (the tool can refresh them); a paid developer
account lasts a year. Enable Developer Mode on the device first (Settings, Privacy and Security).
On first launch, trust the profile under Settings, General, VPN and Device Management.

## Apple TV (tvOS)

- **Sideloadly**: connect the Apple TV (pair it from Sideloadly after enabling remote pairing on
  the Apple TV) and install `Tachyon-tvOS-unsigned.ipa`, or
- **Xcode**: re-sign the IPA with your team, or build `apps/apple` from source
  (`xcodegen generate`, scheme `TachyonTV`) and run it on the Apple TV via Window, Devices.

## Android and Android TV

Allow installs from unknown sources for the app you use to open the file.

- **Phone/tablet**: download the APK from Releases and open it.
- **Android TV with Downloader**: install the Downloader app, enter the APK's release asset URL,
  and install when prompted.
- **adb**: `adb connect <tv-ip>:5555` (for TVs), then `adb install -r Tachyon-AndroidTV-<version>.apk`.

The phone and TV builds are one app that adapts to touch or D-pad.

## Fire TV

The Fire TV app is the full Tachyon TV app (Home, Live TV, search, requests, the player), built
without Google Play services, which Fire OS doesn't have. It works on Fire OS 7 and later: Fire TV
Stick (3rd gen), Stick Lite, Stick 4K and 4K Max, Fire TV Cube (2nd gen on), and Fire TV
televisions. The newest Vega OS devices (Fire TV Stick 4K Select) don't run Android apps.

1. On the Fire TV, install **Downloader** (by AFTVnews) from the Amazon Appstore.
2. Turn on developer options: Settings, My Fire TV, About, then press the device name 7 times.
   Back in My Fire TV, open Developer Options and allow Install Unknown Apps for Downloader.
3. Open Downloader and type your server's address followed by `/firetv`, for example
   `192.168.1.20:8790/firetv`. It downloads the newest `Tachyon-FireTV.apk`; choose Install.
4. Open Tachyon from Your Apps & Channels (hold Home to pin it to the top row).

With adb instead: enable ADB debugging in Developer Options, then
`adb connect <fire-tv-ip>:5555` and `adb install -r Tachyon-FireTV.apk`.

### Signing note

If the repository has the secrets `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`, APKs are signed with that release key. Otherwise
they are signed with the debug key so they always install. A debug-signed APK cannot be updated in
place over a release-signed install (or the other way round); uninstall first, which clears app data.

## Xbox

The release carries `Tachyon-Xbox-x64.zip`: the app package (`.msix`), its `Dependencies` folder
and the test certificate it was signed with. It installs on a console in Developer Mode (an Xbox
Partner Center developer account, one-off fee): open the console's Device Portal, choose
My games and apps > Add, pick the `.msix`, tick "Allow me to select optional packages", add
everything in `Dependencies\x64`, then Start. Step by step: `apps/xbox/README.md`.

## Roku (in progress)

A native Roku app is being built in `apps/roku` (BrightScript and SceneGraph). It is not on the
nightly release yet. To try a build you make yourself: turn on Developer Mode on the Roku, then run
`apps/roku/tools/package.sh` and `ROKU_PASSWORD=<developer password> apps/roku/tools/sideload.sh <roku-ip>`.
Step by step: `apps/roku/README.md`.

## Windows

The same package as the Xbox one; on a PC it opens the normal (mouse and keyboard) layout instead
of the TV one. Pick `Tachyon-Windows-x64.zip` for Intel/AMD PCs or `Tachyon-Windows-arm64.zip` for
Arm PCs, then:

1. Settings > System > For developers (Windows 11) or Update & Security > For developers
   (Windows 10): turn on **Developer Mode**. (The package is signed with a test certificate, not a
   Store one.)
2. Unzip it, right-click `Install.ps1` > **Run with PowerShell**, and accept the prompts: it installs
   the certificate (once) and then the app.
3. Start Tachyon from the Start menu and enter your server address.

Every nightly has a higher version, so installing a newer one replaces the old one in place.

## Mac

`Tachyon-macOS.zip` holds `Tachyon.app`, the native Mac version of the iPhone/iPad app (same SwiftUI code), for
Apple silicon and Intel, macOS 14 or newer. Unzip it and drag it to Applications. It is signed
ad hoc, not notarized, so the first launch needs **right-click > Open > Open** (or System Settings >
Privacy & Security > Open Anyway). If macOS says it "is damaged", run
`xattr -dr com.apple.quarantine /Applications/Tachyon.app` once.

## Linux

For x64 and arm64:

- **AppImage** (any distro): `chmod +x Tachyon-Linux-x64.AppImage` and run it. Some distros need
  `libfuse2` for AppImages.
- **.deb** (Debian, Ubuntu, Mint, Raspberry Pi OS): `sudo apt install ./Tachyon-Linux-x64.deb`,
  then start Tachyon from the app menu.
- **.tar.gz**: unpack anywhere and run `tachyon` inside it.

It asks for your server address the first time (Tachyon > Change server… to switch later) and
plays video in the window itself. The source is `apps/desktop`.
