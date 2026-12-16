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
| `apps/xbox-native/` | `apps/xbox-native/tools/uwpcheck.sh` (the app's C# against the real UWP references, on Linux too), `dotnet test apps/xbox-native/tests/Tachyon.Core.Tests`. Pull requests from a fork get no CI until they're approved, so this is the only compile before review |
| `docs/site` | `python3 docs/site/build.py --check` |

Then:

- `git diff --staged` and read it: no secrets, tokens, internal addresses, debug prints or
  stray files (`target/`, `node_modules/`, `.env`).
- Does every app that should have the change have it? (`ship-a-feature`)
- Commit message: first line in plain words, then problem, cause, fix, apps, and what you ran.

## Mistakes that have already reached `main`

Each of these passed CI and still broke something. Check for them before every push.

- **A query no test reached.** #12 added a Music Discover query that ordered by
  `md5(d::text …)`, where `d` was the query's own column name. Postgres accepts such a name in
  `ORDER BY` only on its own, never inside an expression, so Music Discover answered every app
  with a server error. Its test skipped that part because no albums existed. For every new or
  changed SQL statement, make sure a test runs it with rows to find, or run it once by hand
  against a database with data. When an integration test skips something ("no ffmpeg",
  "unset"), install what it needs and run it again.
- **Existing data left behind.** #12 fixed how new music folders are named but left already
  indexed albums with the old names "until re-read", and re-reading them then left empty albums
  and artists in every library. When a change alters how data is filed or named, handle what is
  already there in the same pull request: a migration, or code that moves it and removes what
  ends up empty. Never leave a manual step for the person running the server.
- **A migration that clashed.** #9 used a number already taken on `main`, without a
  `migrations.lock` line, and an existing test broke because a column became required. Pick the
  number from `main` just before pushing (`git fetch && git ls-tree --name-only origin/main
  crates/catalog/migrations/ | tail -3`), add the lock line (`db-migration`), and run the
  integration tests of every area whose tables you touched, not only your own.
