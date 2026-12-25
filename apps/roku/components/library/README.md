# Library, My List (WP6)

Screens (registered by name, no shell file edited):

| route | component | params |
|---|---|---|
| `library` | `LibraryScreen` | `{kind: "movies" \| "shows" \| "anime"}` opens the first library of that kind, or `{libraryId: "3"}` a specific one. Nothing: the first library. |
| `mylist` | `MylistScreen` | none (a top bar tab) |

`LibraryScreen`: chips for Library (only when there are several), Show (all, unwatched, in progress, binge ready, returning;
the last two only for shows), Sort, Categories (pick several; a second chip then switches Match: all / any) and a poster
grid that loads 60 titles at a time as the person nears the end. **Category matching:** the server's own default is
"all of them" (`match=all`) and so is the Android app's; the screen starts there and the Match chip switches to `any`.
`MylistScreen`: the watchlist, newest first, with All, Films and Shows chips, paged the same way.

Both open a title with the `title` route: `{ action: "open", route: "title", params: { id, kind } }` where `id` is the
card's id and `kind` is `movie`, `show`, `episode`... (`titleOpenParams` in `source/library/LibraryLogic.bs`). The title
screen is built by another package and must accept those two params.

Shared parts (usable by the search screen and others): `CardGrid` (a grid made of the design's `TRows`), `ChipBar` (a row of
filter chips), `PickList` (a list to choose from, over the screen), `Fetch.bs` (`libFetch(call, callback, tag)`: one call on
a background thread). Pure logic is in `source/library/` (calls, reading answers, how rows fill) with checks in
`tests/logic/LibraryTests.bs`.

**Not in v1:** cards for things the library doesn't have but could be requested (TMDB results). `isRequestOnly(card)` in
`LibraryLogic.bs` is the hook: when those cards exist, return true for them and open the request page instead of `title`.
Music, photos and books libraries are skipped (`mapLibraries` keeps films, shows and anime).

**Not checked on a device:** everything here compiles, lints and its logic runs under brs, but nothing has been seen on a
Roku: focus moving between the chips and the grid (Up from the first grid row is caught by the screen's `onKeyEvent`),
a `RowList` growing in place as pages arrive, `LabelList` styling in `PickList`.
