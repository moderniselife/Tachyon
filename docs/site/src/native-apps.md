# Native apps

Tachyon has its own apps besides the web app and the Jellyfin clients. They are built from this repository; there are no store listings yet.

| App | Where | Build |
| --- | --- | --- |
| Android, Android TV | `apps/android` | `cd apps/android && ./gradlew assembleDebug` (JDK 17+, Android SDK 35). Phone and tablet use touch, TV uses D-pad focus. Playback is Media3. |
| iPhone, iPad, Apple TV | `apps/apple` | Generate the Xcode project with XcodeGen from `project.yml`, then build in Xcode. |
| Web | `web/` | Served by the server from `web_dir`. Also installable as a PWA. |

Each app asks for the server address (your `public_url` away from home) and a Tachyon sign-in. They use the [client API](api.html), so everything the web app plays, they play.

The Android README lists headless SDK setup and the test commands.
