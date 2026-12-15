---
name: ship-a-feature
description: Use when adding or changing anything a person can see or do in Tachyon (a screen, button, setting, list, gesture). Walks the change through server, web, Apple and Android so no app is left behind.
---

# Ship a feature to every Tachyon app

A feature is done when every app that can have it has it. Plan all of them before writing code.

## 1. Decide the shape

- Write one sentence: what can a person now do, and where in the app do they find it?
- List the apps: web (also Xbox and desktop), Apple (iPhone, iPad, Apple TV; Mac shares the iOS
  code), Android (phone, TV, Fire TV). Mark any that genuinely can't have it, with the reason
  (for example: no keyboard on Apple TV for free text, no camera on a TV).
- Decide the API first: the endpoint, its JSON (camelCase), and what older servers send (apps must
  cope with a missing field).

## 2. Server (`crates/api`)

- Follow the `api-endpoint` skill. Add a migration with the `db-migration` skill if data is stored.
- Unit-test the logic as pure functions; add an integration test for the endpoint.

## 3. Web (`web/src`)

- API types and TanStack Query hooks in `web/src/api/<area>.ts`.
- UI in `web/src/pages` or `web/src/components`; reuse existing classes (`btn`, `chip`,
  `req-*`, `section-title`) before adding CSS. Every control is a real `<button>`/`<a>` with a
  visible focus style (TV remotes drive the Xbox app).
- A `*.test.tsx` next to the component with the API mocked (`vi.mock('../api/client')`).

## 4. Android (`apps/android/app/src/main/kotlin/dev/tachyon/android`)

- `@Serializable` models with defaults in `data/`, calls in `data/ApiClient.kt`.
- Compose UI in `ui/`. Use `TButton`, `Chip`, `tvClickable`, and check it works with a D-pad
  (`LocalIsTv`). State in a `ViewModel` with `Load<T>` for loading and errors.
- Logic you can test without Android goes in an `object ...Logic`, tested in `src/test`.

## 5. Apple (`apps/apple`)

- Models and client calls in `Packages/TachyonKit/Sources/TachyonKit`. Decode new fields with
  `decodeIfPresent` and a default.
- SwiftUI in `Shared/` (both iOS and tvOS build it). Buttons use `PrimaryButtonStyle`,
  `SecondaryButtonStyle` or `FocusRingStyle`; check `#if os(tvOS)` where focus differs.
- Tests in `Tests/TachyonKitTests`.

## 6. Finish

- Run `check-before-commit`.
- Commit message: what changed (first line), then problem, cause, fix, **which apps got it**, and
  how it was checked. TestFlight testers read these.
