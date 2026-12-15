# Working on Tachyon

Tachyon is one product across many apps: the web app (also the Xbox and desktop apps), iPhone/iPad,
Apple TV, Android, Android TV and Fire TV (one Android app), plus the server.

## Every feature goes to every app

When a change adds something a person can do (a button, a link, a setting, a screen, a gesture),
it lands in every app where it makes sense, in the same change: web, Apple (iOS, iPadOS, tvOS)
and Android (phone, TV, Fire TV). Never a feature in one corner of the platform.

- List in the commit or pull request which apps got it.
- If an app genuinely can't have it (no camera on a TV, no browser on Apple TV), say why there.
- A bug fix in one app: check whether the others have the same bug, and fix them too.

## Commits

One commit per change, authored as Joseph Shenton <joe@mojos.email>, no Co-Authored-By trailers.
The first line says what changed in plain words; the body says the problem, the cause, the fix and
how it was checked.
