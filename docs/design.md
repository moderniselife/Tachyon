# Tachyon design system: "Glass over film"

One idea runs through every surface: **the library's artwork is the canvas, and every control
is frosted glass floating above it.** The backdrop of whatever you are looking at (the hero, the
title, the focused card) fills the screen behind the interface, blurred and tinted, so the app
takes its colour from the film. Content is cinematic and full-bleed, like Netflix; the chrome is
precise, quiet and physical, like Apple's Liquid Glass with Stripe's typographic care.

This file is the source of truth for the web app, the admin panel and the native apps. Platform
notes are at the end.

## Principles

1. **Art first.** Pictures run edge to edge. Chrome floats over them and never boxes them in.
2. **Glass is for controls, not content.** Navigation, buttons, menus, sheets and the player are
   glass. Posters, backdrops and text are not.
3. **Depth from material, not shadow.** A glass layer reads as nearer because it blurs and
   brightens what is behind it, and catches light on its top edge. Shadows are soft and rare.
4. **Colour comes from the library.** One accent (the user's choice) marks focus and selection.
   Everything else is neutral ink over the ambient colour of the art.
5. **Motion answers people.** Things move when you act: the nav highlight slides to the section
   you chose, a sheet rises when you open a title, a card lifts when you focus it. Nothing loops
   or animates on its own, and reduced motion turns movement into fades.
6. **Plain words.** Sentence case everywhere, no all-caps labels, no jargon ("indexed",
   "transcode slots") on viewer screens.

## Colour

| Token | Value | Use |
| --- | --- | --- |
| `night` | `#05060A` | The canvas under everything; what shows where there is no art. |
| `ink` | `#F7F8FC` | Primary text and icons. |
| `ink-2` | `rgba(240, 243, 255, 0.68)` | Secondary text, metadata. |
| `ink-3` | `rgba(240, 243, 255, 0.44)` | Tertiary text, placeholders, disabled. |
| `accent` | `#8AA9FF` (user can pick: `#5EE6C8`, `#FFB86B`, `#FF7AB6`) | Focus rings, selection, progress. |
| `live` | `#FF453A` | Live and recording only. |
| `ambient` | the title's `art.bg` | The tint of the ambient backdrop. |

Badges keep their meaning but become glass pills tinted with their colour at 30 % (new episode
violet `#A78BFA`, new series green `#4ADE80`, binge ready blue `#60A5FA`, returning amber
`#FBBF24`, ended slate `#94A3B8`).

## Materials

Three glass weights, all over the ambient backdrop:

| Material | Fill | Blur | Edge | Use |
| --- | --- | --- | --- | --- |
| `glass-thin` | white 6 % → 3 % (top to bottom) | 20 px, saturate 160 % | 1 px white 10 % | chips, pills, small buttons |
| `glass` | white 12 % → 5 % | 30 px, saturate 170 % | 1 px white 14 %, inner top highlight white 28 % | nav, menus, secondary buttons, player capsules |
| `glass-thick` | night 55 % with white 8 % sheen | 40 px, saturate 180 % | 1 px white 12 %, inner top highlight white 22 % | sheets, dialogs, admin panels |

The **inner top highlight** (a 1 px inset light on the upper edge) is what makes glass read as
glass; never drop it. Where the platform cannot blur, use `night` at 82 % instead.

The **primary button** is solid `ink` with `night` text (the one opaque control), so the main
action always reads first.

The **ambient backdrop** is a fixed full-screen layer: the current backdrop image scaled 120 %,
blurred 90 px, saturate 140 %, at 55 % opacity, under a vertical scrim from `night` 20 % at the
top to `night` 92 % at the bottom. It crossfades over 900 ms when the subject changes.

## Type

- **Display:** Instrument Sans, 600-700, tracking -2 % (big titles -3 %). Titles, headings,
  numbers that matter.
- **Text:** Inter, 400-600. Everything else. Tabular figures for times, sizes and counts.

Scale (web, px): 13 · 15 · 17 · 20 · 28 · 40 · 64 · 88. Line height 1.45 for text, 1.05 for
display. TV multiplies by 2. Lines stay under 75 characters.

## Shape and space

- Radius follows size: controls are capsules (999), chips 999, posters 14, landscape cards 16,
  panels 24, sheets 32 (top corners only on phones).
- Spacing steps: 4 · 8 · 12 · 16 · 24 · 32 · 48 · 72. Page gutter 48 desktop, 20 phone, 96 TV.

## Motion

- Spring-like ease `cubic-bezier(0.2, 0.8, 0.2, 1)`.
- 160 ms for hover and press, 280 ms for the nav highlight and menus, 420 ms for sheets.
- Focus and hover lift: scale 1.04 with the rim brightening; on TV, 1.08 with the accent ring.
- Reduced motion: no scaling or sliding, 120 ms fades only.

## Components

- **Navigation (desktop):** a floating glass capsule 16 px from the top: brand on the left,
  sections in the middle with a sliding glass highlight under the current one, search and the
  account on the right. Sections: Home, then the libraries by kind, Live TV; a "More" menu holds
  Collections, Watchlist, Playlists, Requests and Recordings.
- **Navigation (phone):** a floating glass tab bar 12 px above the bottom edge, five items at
  most (Home, Shows, Movies, Live or Music, Search). The header is transparent until the page
  scrolls, then becomes thin glass.
- **Navigation (TV):** the desktop capsule, larger, focus moves along it with the accent ring.
- **Billboard:** the home hero is the full window height minus 30 %, art edge to edge behind
  the nav, title as its logo when one exists, one line of metadata, the primary Play button and
  a glass "More info" button. The first row overlaps its bottom by 64 px.
- **Rows:** a heading in display type with a quiet "See all"; cards scroll sideways with no
  visible scrollbar; on desktop, glass arrow buttons appear on hover at each end.
- **Cards:** posters (2:3), landscape (16:9) for continue watching and episodes, square for
  albums and artists (round for artists). Name below in `ink`, one line of metadata in `ink-2`.
  Progress is a 3 px accent bar inside the bottom edge. Badges are glass pills on the art.
- **Title page:** the backdrop fills the window; the content rises over it in a `glass-thick`
  sheet starting 45 % down (phones: 55 %), with the poster overlapping the sheet's top edge.
- **Player:** chrome is glass capsules that fade after 3 s of stillness: back and title top
  left, tracks top right, transport centred at the bottom with the scrubber in its own capsule.
- **Admin:** a glass rail on the left, panels in `glass-thick` over a calm wash of the accent
  colour (no title art). Stats are a large tabular number over a sentence-case label.

## Platform notes

- **Web:** `backdrop-filter` with the `-webkit-` prefix; tokens live in `web/src/styles/base.css`
  and the materials as `.glass-thin`, `.glass`, `.glass-thick` in `glass.css`.
- **iOS, iPadOS, tvOS 26+:** use the system Liquid Glass (`.glassEffect()`, `GlassEffectContainer`,
  `.buttonStyle(.glass)` and `.glassProminent` for the primary button) and let the system tab
  bar and toolbars be glass. Earlier versions: `.ultraThinMaterial` / `.regularMaterial` /
  `.thickMaterial` for the three weights. Fonts: SF Pro is fine on Apple platforms (it is the
  platform's own); keep the scale and tracking.
- **Android and Android TV:** real blur with `RenderEffect` on Android 12+ (a library such as
  Haze for blurring what is behind a composable); below 12, `night` at 82 %. Instrument Sans
  and Inter bundled as font resources.
