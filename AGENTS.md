# AGENTS.md

Instructions for AI coding agents (and people using them) working on Tachyon. Humans start with
[README.md](README.md); this file is the short, practical version for making changes safely.

## What Tachyon is

A media server for very large libraries (aiming at 10 PB) whose files mostly live on remote
sources: debrid services, WebDAV, rclone mounts and local disks. It replaces Plex, Seerr and
Tunarr in one product: library, playback, requests, Live TV and DVR, YouTube, music, photos and
books.

One product, many apps:

| Part | Where | Stack |
|------|-------|-------|
| Server | `crates/` (binary in `crates/server`) | Rust, axum, sqlx/Postgres, ffmpeg |
| Web app and admin panel | `web/` | React, TypeScript, Vite, TanStack Query |
| Xbox and desktop apps | `apps/xbox`, `apps/desktop` | wrap the web app (the Mac app is the native Apple app) |
| iPhone, iPad, Apple TV, Mac, Watch, CarPlay | `apps/apple` | SwiftUI, `TachyonKit` package, XcodeGen |
| Android phone, Android TV, Fire TV | `apps/android` | Kotlin, Jetpack Compose (one app, `play` and `fire` flavours) |
| Roku (native, in progress) | `apps/roku` | BrightScript (BrighterScript), SceneGraph; checks with `apps/roku/tools/rokucheck.sh` |

**SchroDrive** ([moderniselife/SchroDrive](https://github.com/moderniselife/SchroDrive)) is the
companion: it takes requests, finds releases on indexers, adds them to debrid services and mounts
everything as a virtual drive. Tachyon talks to it in three places: as an indexer and download
client for requests (`crates/api/src/fulfil.rs`, kind `schrodrive`), through the files it mounts
(a Tachyon source), and through file events it posts so new files are playable in seconds
(`POST /api/v1/events`). Changes to SchroDrive must be options that default to today's behaviour:
thousands of people run it.

## The rules that matter most

1. **Every feature goes to every app.** Something a person can do (a button, a setting, a screen)
   lands in web, Apple (iOS, iPadOS, tvOS) and Android (phone, TV, Fire TV) in the same change.
   If an app genuinely can't have it, say why in the commit. A bug fixed in one app: check the
   others for the same bug.
2. **This repository is public.** Never commit secrets, tokens, API keys, passwords, internal host
   names or addresses, people's emails, logs or database exports. Errors and logs must not contain
   keys either (use `reqwest::Error::without_url()`; see `crates/api/src/logbuf.rs`).
3. **Commits:** one commit per change. The first line says what changed in plain words; the body
   says the problem, the cause, the fix, which apps got it, and how it was checked.
4. **Write for people.** Text in the apps is plain and specific ("Tachyon is restarting", not
   "Error 503"). Errors say what happened and what to do.
5. **Don't weaken CI or security.** Pull requests that touch `.github/`, `deploy/`, build scripts,
   signing, Gradle/Xcode/project files or lockfiles get a red "review with care" check and need a
   code owner's review. Don't add workflows that run on pull requests with secrets.

6. **Every server, not just the one in the report.** Tachyon runs on fast local disks and on slow,
   rate-limited remote sources, with one viewer or many, on every app. A change to how Tachyon
   behaves says in the commit what it does for each of those. A fix for a rare situation only acts
   when that situation is detected, or is a setting that is off by default; a new default is only
   for something better for everyone. Measure before and after, one behaviour change at a time.
   Changes to playback, sessions, sources and requests (listed in `.github/CODEOWNERS`) get a red
   "review with care" check and the owner's review.

**Apple drawing:** never stack `.shadow` modifiers. It restarted iPhones on rotation; read
[docs/apple-rendering.md](docs/apple-rendering.md) before drawing outlines or heavy effects.

## Commands

Server (from the repo root):

```bash
cargo fmt --all
cargo clippy -p tachyon-api -p tachyon -p tachyon-metadata --all-targets -- -D warnings
# unit tests
cargo test -p tachyon-api --lib
# integration tests need a Postgres the tests can create databases on
TACHYON_TEST_DATABASE_URL=postgres://postgres@localhost:5432/postgres cargo test -p tachyon-api --test people
```

Web (`web/`):

```bash
npm ci
npx tsc --noEmit -p .
npx eslint src
npx vitest run
npm run dev        # against a server, or VITE_MOCK=1 for the built-in mock data
```

Android (`apps/android/`):

```bash
./gradlew :app:compilePlayDebugKotlin            # quick compile check
./gradlew assemblePlayDebug assembleFireDebug testPlayDebugUnitTest
```

Apple (`apps/apple/`, macOS with Xcode only): run `xcodegen`, then build and test in Xcode or
with `xcodebuild`. The `TachyonKit` tests live in `apps/apple/Tests/TachyonKitTests` (target
`TachyonKitTests`). Without a Mac, CI compiles and tests the Apple apps on every push.
`apps/apple/tools/sim.sh` drives the iPhone and Apple TV simulators from a terminal (install, tap,
type, press the Apple TV remote, read what's on screen, screenshots, logs, crash reports): run it
with no arguments for the commands.

Native Xbox (`apps/xbox-native/`): the UWP app only builds on Windows, but its C# can be compiled
against the real UWP references anywhere. Run it before every push that touches `App/`:

```bash
apps/xbox-native/tools/uwpcheck.sh                 # UWP C# errors in seconds (first run sets up ~70 MB)
dotnet test apps/xbox-native/tests/Tachyon.Core.Tests
```

It doesn't check XAML markup or packaging; CI's "Xbox native (UWP build)" job does.

Roku (`apps/roku/`, in progress; needs Node, no Roku): compiles and lints the app, compiles the Rooibos
specs and runs the logic tests with `brs`. Run it before every push that touches `apps/roku`:

```bash
apps/roku/tools/rokucheck.sh
```

It can't run SceneGraph (screen, focus, video): that needs a Roku in Developer Mode
(`tools/package.sh`, then `tools/sideload.sh <roku-ip>`).

Docs site (`docs/site`): `python3 docs/site/build.py --check`.

## How the server is put together

- `crates/api` is the client API (`/api/v1`, documented in `docs/api.md`). One module per area:
  `requests.rs` (films and shows), `music_requests.rs`, `book_requests.rs`, `discover.rs`
  (recommendations), `impressions.rs`, `livetv.rs`, `chanhealth.rs`, `parties.rs` (watch
  together), `charts.rs` (New & Hot), `admin.rs`. Routers are merged in `lib.rs`.
- Auth: handlers take `Authed` (a signed-in profile), `AdminAuthed`, or `DiagAuthed` (admins and
  the look-only diagnostics account). Read-only accounts can't send anything but GET, apart from
  the short list in `admin::read_only_may`.
- `crates/catalog` owns the database. Migrations are `crates/catalog/migrations/NNNN_name.sql`
  and every one is pinned in `crates/catalog/migrations.lock`:
  `echo "NNNN $(sha384sum crates/catalog/migrations/NNNN_name.sql | cut -d' ' -f1)" >> crates/catalog/migrations.lock`.
  Never edit a migration that has shipped; add a new one with the next free number.
- Recommendations (`discover.rs`) combine taste, history, co-watching on the server, time of day
  (the apps send `X-Tachyon-Tz-Offset`) and what the apps showed (impressions). Measure ranking
  changes with `GET /admin/recommendations/eval` before and after.
- Requests: films and shows go through Seerr or Tachyon's own pipeline (`fulfil.rs`: indexer plus
  download client). Music and books need Tachyon's own pipeline (`requests::fulfiller`).

## Apps

- Web: pages in `web/src/pages`, API hooks in `web/src/api`, shared components in
  `web/src/components`. The admin panel is `web/src/admin`. Tests sit next to components
  (`*.test.tsx`) with the API mocked.
- Apple: shared SwiftUI in `apps/apple/Shared`, platform shells in `iOS/` and `tvOS/`, networking
  and models in `Packages/TachyonKit`. Decode new server fields with `decodeIfPresent` so older
  servers keep working.
- Android: screens in `ui/`, models and `ApiClient` in `data/`. One app serves phone, TV and Fire
  TV (`LocalIsTv` switches layouts; everything must be reachable with a D-pad).

## Releases and deploys

- Work happens on branches; `main` is protected. CI (`.github/workflows/ci.yml`) builds and tests
  the server, web, Android, Apple and Xbox.
- A merge to `main` publishes the server as the `server-nightly` prerelease; servers running
  `deploy/auto-update.sh` install it when nobody is watching (players get a restart warning).
- A merge that touches `apps/apple` builds a TestFlight release; "What to Test" is written from
  the commits since the last one, so commit messages are what testers read.
- Android, Windows, macOS and Linux builds are on the nightly release (`apps.yml`).

## Skills

Step-by-step guides for common jobs are in `.agents/skills/` (also visible to Claude Code as
`.claude/skills/`): shipping a feature to every app, adding a migration, adding an API endpoint,
triaging a bug report, and checking a change before committing. Read the matching skill before
starting one of those jobs.
