---
name: check-before-commit
description: Use before every Tachyon commit. The exact checks CI runs for each part of the repo, so a push doesn't come back red.
---

# Check a change before committing

Run the checks for every part the change touched.

| Touched | Run |
|---------|-----|
| `crates/` | `cargo fmt --all`, then `cargo clippy -p tachyon-api -p tachyon -p tachyon-metadata --all-targets -- -D warnings`, then the unit tests and the integration tests for the area |
| `crates/catalog/migrations` | the `db-migration` skill (the lock line) |
| `web/` | `npx tsc --noEmit -p .`, `npx eslint src`, `npx vitest run` |
| `apps/android/` | `./gradlew :app:compilePlayDebugKotlin :app:compilePlayDebugUnitTestKotlin` (full tests: `testPlayDebugUnitTest`) |
| `apps/apple/` | macOS only: build in Xcode. Otherwise read the Swift twice for type mismatches and missing imports, and check CI's Apple job after pushing |
| `docs/site` | `python3 docs/site/build.py --check` |

Then:

- `git diff --staged` and read it: no secrets, tokens, internal addresses, debug prints or
  stray files (`target/`, `node_modules/`, `.env`).
- Does every app that should have the change have it? (`ship-a-feature`)
- Commit message: first line in plain words, then problem, cause, fix, apps, and what you ran.
