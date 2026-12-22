# Tachyon design: "Quiet glass"

The posters carry the colour. Everything Tachyon draws itself is calm, flat and fast: white type
on a near-black ground, hairlines instead of boxes, and frost only on the few things that float.
The library's art bleeds in from the top of each page and fades into a soft glow, so every screen
takes its mood from what you are looking at.

This file is the source of truth for the web app, the admin panel, and every native app
(iOS, iPadOS, tvOS, macOS, watchOS, Android, Android TV, Fire TV, Xbox, Windows, Linux). The
reference canvas is "Tachyon navigation, every platform" (Claude Design).

## Principles

1. **Art first, chrome last.** Pictures run edge to edge; the interface never frames them in boxes.
2. **Frost only where something floats.** The phone tab bar, the search button beside it, the TV
   and web top bar, sheets, menus and the player controls. Nothing that sits on the page is glass.
3. **Hairlines, not cards.** Lists are separated by 0.5 px lines. A tinted surface is only for a
   group you act on as one (a download in progress, a Browse tile).
4. **One white button.** Each screen's main action is a solid white pill. Everything else is a
   10 % white pill or plain text.
5. **Familiar words and places.** Home, Live TV, New & Hot, My Stuff (My List on TV), Search,
   named the way the big streaming apps name them. Sentence case, no all caps, no jargon.
6. **Fast, not flashy.** Motion answers a person (a press, a focus, a sheet opening) in 160 to
   240 ms, ease-out. Nothing loops. Reduced motion turns movement into fades.

## Tokens

### Colour

| Token | Value | Use |
| --- | --- | --- |
| `ground` | `#0B0C10` | Everything sits on this. |
| `ink` | `#F2F3F5` | Titles, primary text, icons, the white button. |
| `ink-2` | `rgba(242,243,245,0.68)` | Metadata, secondary text (about 7.8:1 on ground). |
| `ink-3` | `rgba(242,243,245,0.50)` | Unselected tabs, chevrons, hints, placeholders (about 4.9:1: the dimmest any text may be). |
| `hairline` | `rgba(255,255,255,0.08)` | 0.5 px separators (1 px on TV and Android). |
| `fill` | `rgba(255,255,255,0.05)` | The rare tinted group (Browse tiles, a live download). |
| `fill-2` | `rgba(255,255,255,0.10)` | Secondary buttons, unselected service chips, tracks. |
| `accent` | `#A8B8FF` (user may pick `#7FE3CC`, `#FFC48A`, `#FF9CCB`) | Progress, the notification dot, focus glow. Never large areas. |
| `ready` | `#7BD8A4` | Status dot: ready to watch, in your library. |
| `wait` | `#E9C46A` | Status dot: requested, not out yet. |
| `live` | `#FF5A4E` | Live and recording only. |

### Frost (the only material)

`backdrop-filter: blur(24px) saturate(140%)`, fill `rgba(18,19,25,0.62)`, a 0.5 px border at
`rgba(255,255,255,0.12)`, and on floating bars a shadow of `0 10px 30px rgba(0,0,0,0.35)`. No inner
highlights, no gradients inside glass, no second or third weight. On Apple platforms let the
system draw the glass: the native tab bar, toolbars, sheets and menus get Liquid Glass from iOS,
iPadOS, tvOS and macOS themselves, and Tachyon only adds `.glassEffect()` to its own floating
controls. On Android use the RenderEffect blur where the API allows and the plain fill elsewhere.

### Type

One family: **Geist** (fallback Inter, then the system font), tight tracking, tabular figures for
times and sizes.

| Role | Phone | TV / 10 ft | Weight | Tracking |
| --- | --- | --- | --- | --- |
| Page title | 28 | 56 | 600 | -0.03em |
| Hero title | 32 | 104 | 600–700 | -0.035em / -0.045em |
| Row title (link) | 17 | 30 | 600 | -0.015em |
| Body / list title | 15 | 24 | 500–600 | -0.01em |
| Meta | 12.5 | 20 | 400–500 | 0 |
| Tab bar label | 10.5 | n/a | 500 (600 selected) | 0 |

Web desktop uses the phone sizes ×1.1; the admin panel uses 14 px body, 13 px meta.

### Space, size and shape

- 4 px base grid. Page gutter: phone 20, tablet 32, desktop web 48, TV 96 (10 ft safe area).
- Gap between rows: phone 22, TV 44. Gap between a row title and its cards: phone 10, TV 20.
- Corners: posters 8 (phone) / 10–14 (TV); landscape cards 8–14; tiles 14; pills fully round.
- Posters 2:3. Landscape cards 16:9. Touch targets at least 44 px; TV focus targets at least 64 px.

## Accessibility (WCAG 2.2 AA, and the platforms' own rules)

- **Contrast.** Text is at least 4.5:1 on what is behind it; large text (24 px+, or 19 px bold) at
  least 3:1. `ink-3` is the floor. Text over art always sits on a scrim (the hero's gradients). With
  "Increase contrast" / `prefers-contrast: more`, ink-2 and ink-3 brighten and frost turns nearly
  opaque.
- **Focus.** Every control shows focus (2.4.7) with the white edge, at least 2 px and 3:1 against
  what is around it; on TV the focused item also grows. A focused item is never hidden under the
  sticky bar or the tab bar (2.4.11): pages keep scroll padding for both.
- **Targets.** Pointer and touch targets are at least 24 × 24 CSS px (2.5.8), and 44 × 44 pt on
  phones (Apple) / 48 × 48 dp (Android) wherever there is room. Tab bar items are full-height.
- **Labels.** Tab bar items keep their labels: Apple's HIG says to include tab labels, they cost no
  space, and they are what tells a newcomer where things are. Icon-only buttons have an accessible
  name. Decorative numerals and art are hidden from screen readers; the rank is in the label.
- **Motion.** Nothing moves on its own; with reduced motion, transitions become instant fades.
- **TV.** Content and focus stay inside the 5 % safe area (96 px at 1080p; Android TV's 48 dp ×
  27 dp), every control is reachable with the D-pad, and Back always goes up one level then to Home.
- **Text size.** Layouts survive 200 % text (Dynamic Type, font scale): rows wrap, nothing clips.

## Components

**Hero.** Full-bleed art from the very top of the screen (under the status bar and the header),
masked from solid to transparent over its bottom 45 %, so it melts into a blurred copy of the same
art behind the page (`blur(90px)`, 32 % opacity, fading to `ground`). A 70 % ground scrim at the
top keeps the header legible. Over it: meta line (ink-2), title, then Play (white) and My List
(fill-2 with a light blur). Phone: centred. TV and web: left-aligned in the left 40 %.

**Row.** The row title *is* the "See all" link: title plus a small ink-3 chevron. Cards scroll
sideways; the first card aligns with the page gutter.

**Top 10 row.** Netflix-style: a heavy (800) numeral as tall as the poster, transparent with a
grey outline (`-webkit-text-stroke`, white at 45 %), and the poster tucked over the numeral's right
edge (overlap about 18 % of the poster width; 5 % for "10"). In lists (New & Hot) the same numeral
at 56 px sits left of each row.

**Continue watching card.** 16:9 art, a 3 px progress line under it (accent on a 16 % white
track), and one meta line ("S2 E5 · 21 min left").

**Text tabs.** Plain words; the selected one is ink at 600 with a 2 px ink bar 7 px under it, the
rest ink-3 at 500. Used for Home's All / Shows / Movies, New & Hot's Top 10 / Coming soon /
Requested, Downloads' On this device / Requests.

**Service chips.** Small pills: selected is ink on ground text; the rest fill-2 with ink-2 text.

**Select.** Text plus a down chevron in ink-2 ("Australia ⌄", "Categories ⌄", "Switch profile ⌄").

**Buttons.** Primary: white pill, ground text, 600. Secondary: fill-2 pill, ink text. Tertiary:
ink-2 text with an icon ("▶ Trailer"). Heights 32 / 42 (phone), 64 (TV).

**List row.** Thumbnail, title (600), one meta line, optional trailing action, 0.5 px hairline
between rows (none after the last). Status is a 6 px dot before the meta text.

**Phone tab bar.** A frosted capsule floating 16 px from the sides and 24 px from the bottom with
four tabs (Home, Live TV, New & Hot, My Stuff), and a separate frosted circle for Search: five
tabs, iOS's limit. Icons 22 px at 1.9 stroke, with labels (they are what tells a new person where
things are). Selected: ink icon and 600 label; others ink-3. No pill behind the selected tab. A
ground fade under the bar keeps scrolling content from fighting it.

**TV and web top bar.** Wordmark left, profile picture right, and between them one frosted
capsule: Search icon, Home, Shows, Movies, Live TV, New & Hot, My List, Browse ⌄. The selected item
is a white pill with ground text; the rest are ink-2 text. On the web it sticks to the top.

**TV focus.** A 3 px white outline 5 px outside the focused card or button, plus a soft shadow; the
card scales to 1.04. Never a coloured ring. Xbox shows the outline at once and nothing scales, fades or glides (pages and rows
jump too): with animation on every press the console app felt laggy.

**Progress.** 3 px (phone) / 4 px (TV) bar: accent on a 16 % white track.

**Sheets and menus.** Frost, 20 px corners (28 on TV), content in the same list style.

## Navigation (every platform)

| Platform | Places |
| --- | --- |
| iPhone, Android phone | Home · Live TV · New & Hot · My Stuff · Search |
| iPad, Android tablet, desktop apps | A sidebar led by the same five, then Browse |
| Apple TV, Android TV, Fire TV, Xbox, web | Search · Home · Shows · Movies · Live TV · New & Hot · My List · Browse ⌄ · profile |

- **Home:** text tabs All / Shows / Movies, Categories ⌄; hero; Top 10 in your country; Continue
  watching; then the library's rows.
- **New & Hot:** text tabs Top 10 / Coming soon / Requested. Country select (Australia, New
  Zealand, United States, United Kingdom), Shows · Films, service chips. Each title: in the
  library → Play; not → Request and Trailer; requested → its progress. Below the Top 10, rows that
  fill the page: "Because X is #1 on Disney+: like it, and already here", Top 10 films, Coming soon.
- **My Stuff:** profile (Switch profile ⌄, settings gear), My List, Downloads & Requests (opens the
  Downloads page), Browse tiles (Collections, Anime, Music, Audiobooks, YouTube, Playlists).
- **Downloads page:** text tabs On this device / Requests. A storage bar (Tachyon, other apps,
  free), the download in progress with pause, the newest download as a large 16:9 card with Play,
  then each show as a row with episode count and size.
- **Browse ⌄** (TV and web): Anime, Collections, Music, Audiobooks, YouTube, Photos, Playlists,
  Downloads, and any other libraries.

## The admin panel

Same tokens, denser: 14 px body, 13 px meta, page title 24 px (28 on phones). No glass except menus
and dialogs. Status is a small dot and a word.

- **Finding things.** Every page is in the sidebar, in groups that fold (`web/src/admin/nav.tsx`);
  a new page goes there, with its own icon and the other words people would look for. The selected
  item is ink with a 2 px accent bar at its left. A count beside a page means something is waiting;
  a red dot means something is broken; a folded group shows both. Find (⌘K or Ctrl K) lists every
  page and jumps to any server setting.
- **Pages.** Sections sit flat on the ground under a 16 px heading, with hairlines between rows and
  no boxes. What needs doing comes first, settings last. The dashboard opens with "Needs you":
  what is broken or waiting, each with the button that deals with it.
- **Forms.** A setting's name and explanation on the left, its control on the right. Fields are fill
  with a hairline border and 10 px corners; save is the white pill.
- **Editing one thing** (a user, a source, a library) opens a panel down the right side
  (`<Modal side>`). Confirmations stay small dialogs.
- **Phones and tablets (900 px and under).** The sidebar becomes a top bar with Find and a
  full-screen menu of every page. Below 720 px controls go under their names, targets are 44 px,
  fields use 16 px text so iOS doesn't zoom, side panels fill the screen and dialogs rise from the
  bottom.
- **Tables** (`DataTable`, or `TableWrap` round a hand-written one) turn into lists whenever they
  have too little room for their columns, on any screen.

## Platform mapping

- **Web:** CSS custom properties in `web/src/styles/base.css` (`--ground`, `--ink`, `--ink-2`,
  `--ink-3`, `--hairline`, `--fill`, `--fill-2`, `--accent`, `--ready`, `--wait`, `--live`) and a
  single `.frost` class in `glass.css`.
- **Apple:** `Palette` and `Metrics` in `apps/apple/Shared/Theme.swift`. Bars, sheets and menus
  are the system's own (Liquid Glass); `Glass.swift` only for Tachyon's floating controls.
- **Android:** `TColors` and spacing in `ui/Theme.kt`; `Modifier.frost()`.
