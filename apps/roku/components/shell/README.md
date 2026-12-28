# The shell (WP2)

`MainScene` is the frame of the app: the page on top of the stack, the top bar (`TNavBar`), a toast and
the "Leave Tachyon?" question. The rules (stack, Back, which setup screen comes first) are plain
functions in `source/shell/` (`Router.bs`, `Flow.bs`) with checks in `tests/logic/ShellTests.bs`.

## Adding a screen (no shell file to edit)

A screen is a component that extends `TScreen`, **named from its route**: the route `title` is the component
`TitleScreen`, `live-tv` is `LiveTvScreen`, `home` is `HomeScreen` (`routerComponentName`). Put it in your own
folder; the shell makes it with `CreateObject("roSGNode", "TitleScreen")` when the route is opened. A route with
no such component shows "Coming soon" (`ComingSoonScreen`).

```xml
<component name="TitleScreen" extends="TScreen">
  <script type="text/brightscript" uri="TitleScreen.bs" />
  <children> ... </children>
</component>
```

The top bar's tabs are fixed, with these routes and so these component names: `home` HomeScreen (WP4),
`livetv` LivetvScreen (WP7), `newhot` NewhotScreen, `mylist` MylistScreen and `search` SearchScreen (WP6).
Other routes (`title`, `player`, `library`, `settings`...) are free to name: pick the route, name the component.

What `TScreen` gives a screen (fields):

| field | |
|---|---|
| `params` | what the opener passed. **Set after `init()`**: observe it (`m.top.observeField("params", "onParams")`) and load from there |
| `topInset` | pixels the nav bar covers (96 or 0). Start rows below it; art may run under it |
| `showNav` | set `false` in `init()` to hide the bar (the player, setup). May change later |
| `focusId` | id of the child that gets focus when the shell gives the screen focus |
| `request` | write one to ask the shell for something (below). `tscreenAsk({...})` does it |

Requests (`m.top.request = {...}`):

- `{ action: "open", route: "title", params: { id: "..." }, replace: false }` open a page on top. A tab route starts that tab over.
- `{ action: "reset", route: "..." }` forget the stack and show one page.
- `{ action: "back" }` same as Back.
- `{ action: "toast", text: "Added to My List" }` a short message at the bottom.
- `{ action: "signOut" }` forget the account on this Roku (`AppServices.signOut`).
- `{ action: "exit" }` ask "Leave Tachyon?".

Helpers in `TScreen.bs` a screen may call: `tscreenMoveFocus(key, ["idA", "idB"])` (Up/Down through a column of
controls; call it from your `onKeyEvent`), `tscreenAsk(req)`.

**Back.** Back key events go to the focused node first and bubble up through its parents, so a screen that wants to
handle Back itself (close a menu) returns `true` for `"back"` in its own `onKeyEvent`. If nothing handles it the
shell goes up one page; on another tab it goes to Home; on Home it asks whether to leave.
**Up** from a screen reaches the bar when the screen's controls don't use it (a `TRows` at its first row doesn't).

## The core (WP1)

`AppServices` (this folder) is the one thing the shell needs from the core: where the person is (server, sign-in,
profile, in) and the three setup calls. It is a stand-in that answers "not available yet". WP1 keeps its fields and
functions and fills in the body. Screens reach it at `m.global.services`; every call ends by setting `result`
(`{ op, ok, message, data }`) and moving `state`; the shell reacts to `state` and opens the right setup screen or Home.

The setup screens are `ServerScreen`, `SignInScreen`, `ProfilesScreen` (and `BootScreen`) in `screens/`.

## Not checked on a device

Nothing here has been seen on a Roku. In particular check: focus travel between the bar and a screen, the focus
ring and lift at the edges of a row (a RowList clips what leaves its row), `StandardKeyboardDialog` secure mode,
that `CreateObject("roSGNode", "<unknown>")` returns `invalid` (the "Coming soon" fallback relies on it), and
`boundingRect()` on a `Label` that is not yet on screen (the nav and buttons size themselves with it, with an
estimate as the fallback).
