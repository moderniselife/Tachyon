# Working on Tachyon

@AGENTS.md

The file above (AGENTS.md) is the shared guide for every agent. What follows is specific to
Claude Code.

## Every feature goes to every app

Tachyon is one product across many apps: the web app (also the Xbox and desktop apps), iPhone/iPad,
Apple TV, Android, Android TV and Fire TV (one Android app), plus the server. When a change adds
something a person can do (a button, a link, a setting, a screen, a gesture), it lands in every app
where it makes sense, in the same change: web, Apple (iOS, iPadOS, tvOS) and Android (phone, TV,
Fire TV). Never a feature in one corner of the platform.

- List in the commit or pull request which apps got it.
- If an app genuinely can't have it (no camera on a TV, no browser on Apple TV), say why there.
- A bug fix in one app: check whether the others have the same bug, and fix them too.

## Commits

One commit per change, authored as Joseph Shenton <joe@mojos.email>, no Co-Authored-By or other AI
trailers. The first line says what changed in
plain words; the body says the problem, the cause, the fix and how it was checked. Use the
`ship-a-feature` and `check-before-commit` skills (in `.claude/skills/`) for anything a person will
see.

## Working habits

- Keep a task list for multi-part requests and tick items off; don't drop a request.
- Run the commands in AGENTS.md for every part you touched before committing; Apple compiles only
  on macOS, so lean on CI there and read its result.
- Never print secrets from config, environment or the database into the conversation or a commit.
