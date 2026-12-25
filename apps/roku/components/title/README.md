# Title page (WP5)

Route `title` (component `TitleScreen`, found by the shell from the route name). Films, shows (seasons and
episodes), single episodes.

## Opening it

`{ action: "open", route: "title", params: { id: "<title id>", kind: "movie" | "show" | "season" | "episode" } }`
`id` is required; `kind` is optional (the page reads the real kind from the server).

## What it opens: the player

Play, Resume, Start over, and a tap on an episode all open the route `player`:

```
{ action: "open", route: "player", params: { id: "<what to play: a film or an episode>", startMs: <optional>, fileId: <optional> } }
```

- `id` the film or episode to play (for a show, the episode that is next, never the show).
- `startMs` (integer, milliseconds) only when the page means a position: `0` for "Start over", the saved position
  for "Resume" of a show's next episode or a film. Left out for an episode picked from the list and for Play:
  then the player sends no `startMs` to `POST /titles/{id}/play` and the server resumes where the person stopped
  (the server's `startMs` "overrides the saved one").
- `fileId` (string) only when the person picked a version that is not the server's default (the page's "Version"
  button). Pass it as the `fileId` of `callPlay`.

## What is on the page

- Top: logo (or the title), year, age rating (this Roku's country, else US, GB), runtime or seasons, TMDB score,
  genres, the story, and a line such as "Resume from 23m" or "Up next: S01E02 Pilot".
- Buttons: Play / Resume (with the episode code for a show), Start over (only when there is a position),
  Mark watched / Watched (a white "chip" when it is on) or Mark all watched / All watched for a show, Add to My List /
  In My List, Version (only a film or episode with several versions: opens a list).
  Marking shows a "Marked as watched" toast; the button keeps showing "Watched".
- **Down from the buttons always goes to the About panel** (a large focusable panel: the full story and facts),
  then seasons and episodes (shows), More like this, Cast. The page scrolls under the top bar to the zone.
- Episodes: picture, number and name, length, two lines of the story, progress line, "Watched". OK plays it; the
  Options (*) key marks it watched or not watched.
- More like this: OK opens that title (`title` route again). Cast: pictures and names (nothing opens: there is no
  person page on Roku yet).

## Server calls

Core's `callTitle` leaves out cast, more like this, the logo and age ratings, so the page asks for the same
`GET /titles/{id}` with kind `raw` (`callTitleFull`) and reads it in `source/title/TitleLogic.bs`
(`titleParseDetail`, built on core's `mapTitleDetail`). `callWatchlist` (PUT/DELETE `/titles/{id}/watchlist`) is
there too; core has no builder for it. Mark watched, children and warm are core's.

## Checks

Pure logic (words, what Play does, versions, where each zone sits, scroll targets, reading the answer) is in
`source/title/TitleLogic.bs` with checks in `tests/logic/TitleTests.bs`. Run `apps/roku/tools/rokucheck.sh`.

## Not checked on a device

Nothing here has been seen on a Roku. Check: Down from the buttons landing on About and the page scrolling to it;
Up and Down leaving the episode list at its ends (it relies on MarkupList and RowList not eating the key at the
edge); the stepped dark edge on the left of the backdrop; the logo being centred in its box instead of left-aligned;
the `TRows` row label position with one row; `roDeviceInfo.GetUserCountryCode()`; the scroll animation.
