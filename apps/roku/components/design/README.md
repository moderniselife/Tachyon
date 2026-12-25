# Design (WP2)

The Tachyon "Quiet glass" look for Roku, at the 1080p `fhd` canvas, system font. Tokens (colours, spacing, type
sizes, focus numbers) are in `source/shell/Theme.bs` (`tTheme()`); the arithmetic for focus and rows is in
`source/shell/FocusMath.bs`; both are tested with brs. Roku has no rounded rectangles: pills, cards and rings are
white nine-patch pictures in `images/ui/` (made by `tools/make-ui-images.py`) tinted with `blendColor`.

| component | what |
|---|---|
| `TButton` | pill button. `kind`: `primary` (the one white button), `secondary`, `text`, `chip`, `chipOn`. `buttonSelected` fires on OK |
| `TRows` | a `RowList` set up for cards: rows scroll sideways, Right at the end stays put. `setKinds(["poster","landscape","square"])`, fill `content` with row nodes holding card nodes (`title`, `shortDescriptionLine1`, `hdPosterUrl`, `playStart`/`length` for the progress line) |
| `TCardItem` | the card `TRows` draws: art (poster 2:3, landscape 16:9, square), rounded corners, caption, progress line, focus ring and lift |
| `TStateView` | loading, empty and error in plain words, with an optional button (`actionSelected`) |
| `TDialog` | a centred question with up to three buttons; `open()`; `buttonSelected` is the index, -1 for Back |
| `TToast` | a short message at the bottom; set `message` |
| `TKeyboardField` | a text box for the remote; OK opens Roku's own keyboard; `text`, `entered`, `secure` |

`UiNodes.bs`: `tFont(style)`, `tStyleLabel(label, "body", "ink2")`, `tTextWidth(label)`.
