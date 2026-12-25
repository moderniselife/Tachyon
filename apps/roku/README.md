# Tachyon for Roku (native, in progress)

A native Roku channel (BrightScript, written in BrighterScript, with SceneGraph screens) next to
the other Tachyon apps. This is the scaffold: a project that compiles, lints and tests, and a
screen that says "Tachyon". Each work package below fills in its own folder.

- `source/main.bs` the entry point (opens `MainScene`); `source/core/` pure helpers with no Roku objects
  (testable on a normal computer).
- `components/<area>/` SceneGraph components, one folder per area, one work package per folder.
- `images/` icon and splash, made from `docs/brand/icon-256.png` (placeholders); `fonts/` is empty on
  purpose: the app uses Roku's system font (Geist is a variable font, which Roku doesn't render reliably).
- `tests/specs/` Rooibos specs (run on a device); `tests/logic/` the same kind of checks run on a normal
  computer with `brs`.
- `tools/` `rokucheck.sh`, `package.sh`, `sideload.sh`.
- Nothing is on the nightly release yet and CI has no Roku job: see `CI-NEEDED.md` (a change in
  `.github/` that Joe has to apply, because the beta bot may not touch workflows).

## Work packages

Each package owns one folder and registers itself in the shell, so they can be built in parallel
without touching the same files.

| WP | Owns | What |
|----|------|------|
| WP1 | `components/core/` | API client and models (`/api/v1`), sign-in and profile, server address, tokens |
| WP2 | `components/design/`, `components/shell/` | design tokens (from `docs/design.md`, `apps/android/.../ui/Theme.kt`), focus, cards, buttons, top bar, page stack, back handling |
| WP3 | `components/player/` | playback (Video node, HLS, tracks, subtitles, progress reporting, session stop) |
| WP4 | `components/home/` | Home rows, continue watching |
| WP5 | `components/title/` | title page (films, shows, seasons, episodes) |
| WP6 | `components/library/`, `components/search/` | Shows, Movies, My List, Browse, and search |
| WP7 | `components/livetv/` | channels, guide, live playback |
| WP8 | `components/settings/` | settings, profile switching, about |

Pure logic that a package wants tested on a normal computer goes in `source/core/` (or a new folder
under `source/`) and gets a check in `tests/logic/`.

## Checks

```bash
apps/roku/tools/rokucheck.sh
```

Needs Node 18 or later (it runs `npm ci` the first time). It does three things, in about a minute:

1. compiles the app with BrighterScript and lints it with bslint (`bslint.json`): syntax, unknown
   functions and components, wrong argument counts, SceneGraph XML mistakes, unused variables,
   missing return values. Warnings count as failures;
2. compiles the Rooibos specs in `tests/specs` with the rooibos plugin;
3. runs `tests/logic` with `brs`, a BrightScript interpreter, and fails on any `FAIL` line.

What it can not check: how a screen looks, focus moving with the remote, video playback, memory and
speed on a real Roku, certification rules. The Rooibos specs are only compiled here; running them
needs a device (below). `brs` runs plain BrightScript, not SceneGraph.

## Try it on a Roku

1. On the Roku, enable Developer Mode (Home three times, Up twice, Right, Left, Right, Left, Right),
   and set a developer password. Note the Roku's IP address (Settings, Network, About).
2. `apps/roku/tools/package.sh` builds `apps/roku/out/tachyon-roku.zip`.
3. `ROKU_PASSWORD=<developer password> apps/roku/tools/sideload.sh <roku-ip>` installs it and starts it.
   The address and password are never stored; without `ROKU_PASSWORD` it asks.
4. Debug output: `telnet <roku-ip> 8085`.

Tests on a device (not tried yet, there was no Roku to try it on): build with `npx bsc --project bsconfig.test.json` (the rooibos plugin adds the test
runner) and sideload `out/staging-test` zipped; results print on port 8085.
