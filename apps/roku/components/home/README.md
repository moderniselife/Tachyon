# Home (WP4)

Route `home`, component `HomeScreen` (extends `TScreen`, registered by name, no shell file edited).
Rules in plain functions: `source/home/HomeLogic.bs`, checked by `tests/logic/HomeTests.bs` (brs).

## What it shows

`GET /home` through `callHome()` (`mapHome`): the billboard (`hero`) with Play and More info, then the rows
in the order the server sends them (Continue watching, For you, recently added, category rows...). Rows with
no cards are already dropped by the model.

- Row look: `style` `landscape`/`square` as sent; `category:*` rows are wide stills (like the Android TV
  Home); everything else posters. Row id/titles are the server's.
- Card: art (poster, or an episode's still / backdrop for wide rows), title, a small line, a progress line
  from `progress` (0..1). Episodes show the show's name and "S02 E05 · 30 min left". A badge
  (`binge-ready`, `new-episode`...) is spelled out in front of the small line.
- Billboard main button: "Resume S02 E05 · 14 min left" / "Play S02 E06" from `hero.next`, "Play" for a
  film, otherwise it opens the page.
- Right at the end of a row stays put (TRows). Up from the first row goes back to the billboard, Up again
  reaches the top bar. Without a billboard Up from the first row reaches the top bar.
- `*` (options) on a card opens the show's page for an episode, the title's page otherwise.
- Loading, empty ("Nothing here yet") and error (plain reason + "Try again") use `TStateView`.
- Coming back (Back from a title or the player): the shell keeps this page, so focus returns to the same card;
  fresh rows are fetched quietly and swapped in only if something changed, keeping focus on the same card.
  If the shell had dropped the page to save memory (more than four pages deep) it is built again from the top.

## Routes this page opens (what the other packages must accept)

| route | params | when |
|---|---|---|
| `title` | `{ id: "<title id>", kind: "movie"\|"show"\|"episode"... }` | OK on a card; More info; `*` (for an episode, `id` is the show and `kind` is `"show"`) |
| `player` | `{ id: "<title or episode id>", startMs: <integer ms> }` | Billboard Play (the next/resume episode, or the film; `startMs` is the resume position, 0 for none); OK on a half-watched episode card in Continue watching (its saved position) |

## Not done / for later

- The "Top 10" chart row, mood tiles and the "weekend" band are separate responses (`/charts`, `home.moods`,
  `home.band`) that the core has no call or model for yet; the plain rows are all drawn.
- `about` labels (row subtitles, card tags) are not drawn.
- Not seen on a Roku: layout numbers (billboard height, where the first row peeks), the RowList's clipping at
  the screen's bottom, the focus jump after a refresh (`jumpToRowItem`), billboard/rows hand-over.
