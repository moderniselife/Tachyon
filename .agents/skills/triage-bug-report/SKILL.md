---
name: triage-bug-report
description: Use when handling a Tachyon bug report from a tester (screenshot, message or issue). Gets from symptom to a verified fix in every affected app.
---

# Triage a bug report

1. **Say it back.** Restate the problem in one sentence with the app, platform and what they
   expected. Ask for what's missing (app and build, server version, the title or channel, the time).
2. **Find the version.** The server's `/api/v1/admin/about` (admins and diagnostics) shows the
   running commit and whether a deploy is waiting; testers' builds show in their app's About.
   Check whether the fix already exists on `main` (`git log --oneline -30`).
3. **Look at the server's side.** As an admin or the diagnostics account: `/admin/logs`
   (keys are taken out), `/admin/sessions`, `/admin/activity/history`, the title's or channel's own
   endpoints. Reproduce with the same request the app makes.
4. **Find the cause, not the symptom.** Name the line that's wrong and why. Check the other apps
   for the same mistake (they often share the logic).
5. **Fix with a test** that fails before and passes after (server: unit or integration test;
   web: vitest; Android: unit test of the logic; Apple: TachyonKit test).
6. **Check and commit** (`check-before-commit`). The message names the reported symptom, the
   cause, the fix, the apps, and how it was checked.
7. **Reply** to the reporter in plain words: what was wrong, what changed, and which build or
   update brings it.
