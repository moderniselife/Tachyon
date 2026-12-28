# Search (WP6)

Route `search` (a top bar tab), component `SearchScreen`. Params: `{q: "words"}` (optional) fills the box and searches.

On the left an on-screen keyboard (Roku's `MiniKeyboard`, which updates as keys are pressed, so results follow the typing
after a 0.7 second pause; the design's `TKeyboardField` opens a dialog and has no live text) and the "Films & shows" chip.
On the right the matches as poster cards (`CardGrid`, from `components/library`). Down past the last row reaches
"Hidden by you (N)": the server returns `hidden` in `GET /search` (matches in categories the person hid); the screen
decodes it when present and shows nothing when absent. OK on it adds a "Hidden by you" section under the results.

Opens a title with the `title` route, params `{id, kind}` (see `components/library/README.md`).

Out of v1: music, audiobook and e-book search, Live TV channel matches, and cards for titles that can only be requested;
`isRequestOnly()` in `source/library/LibraryLogic.bs` is where that hooks in.

Not checked on a device: whether Right at the keyboard's edge reaches the screen (the screen moves focus itself), the
`MiniKeyboard` colours, voice entry.
