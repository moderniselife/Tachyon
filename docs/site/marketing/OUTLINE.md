# Tachyon marketing site: content outline (draft for design approval)

Brand: docs/design.md ("Glass over film"). Sentence case, no emoji, no pricing, no stats beyond README's measured ones.
Nav: Tachyon, Features, Apps, Docs (/docs/), GitHub. CTAs: "Get started" (/docs/install.html), "Download the apps"
(https://github.com/moderniselife/tachyon/releases), "Docs".

Screenshots (img/, mock-mode web UI; titles, channels and blurbs replaced with fictional names, art is flat generated colour,
no posters or photos): web-home.webp, web-title.webp, web-live-guide.webp, web-requests.webp, phone-home.webp.
Caveats: live guide header still shows mock tuner names; mock has no artwork, so the "ambient backdrop" is tinted flat colour.

## 1. Hero
- Headline: "Your whole library, a tap away."
- Sub: "Tachyon is a media server for very large libraries that live on remote storage. Titles start in a fraction of a second, on every screen you own."
- CTAs: Get started / Download the apps. Image: web-title.webp in a glass device frame over a blurred tint of its own colour.
- Claims: sub-second starts (README: 0.11-0.16 s first frame with open index + start chunk cached; mark as "measured on a remote WebDAV library").

## 2. Huge libraries, fast start
- Headline: "Built for petabytes, started in a blink."
- Copy: Files stay on debrid services, WebDAV, rclone mounts or local disks. Tachyon caches the small part a player reads to open a file and streams the rest with parallel read-ahead.
- Proof (README table): rclone/FUSE mount about 20 s typical; Tachyon with open index and start chunk cached 0.11-0.16 s. Footnote: 3,434-file library on WebDAV answering in about 5 s per request.
- Also: "Running daily on a 1.5 PB home library (517k files)" (README status); aims at 10 PB. Pre-release.
- Sources: WebDAV, debrid bridges (SchroDrive), HTTP, local; connection budgets, 429 back-off, failover to an identical copy mid-stream (roadmap, done).

## 3. Glass over film interface
- Headline: "An interface that takes its colour from your library."
- Copy: Artwork fills the screen, controls are frosted glass. Continue watching, billboard home, title pages, version picker, "Previously on" recaps. Images: web-home, phone-home.
- Claims: design.md; recaps are AI, off until configured (roadmap Phase 5).

## 4. Every screen
- Headline: "Web, phone, TV."
- Web (with 10-foot TV mode, installable PWA): done. iPhone, iPad (incl. iPhone Duo), Apple TV (SwiftUI) and Android, Android TV (Compose): built and sideloadable from GitHub Releases; unsigned Apple builds, no store listings yet; "not yet tested on devices" per roadmap, so say "sideload builds today". Xbox: Coming soon (install-apps.md only says a package is attached if produced).
- CTA: Download the apps. Link: /docs/install-apps equivalent is /docs/native-apps.html.

## 5. Live TV and recordings
- Headline: "Live TV, in the same place."
- Copy: HDHomeRun tuners and IPTV (M3U + XMLTV) playlists, a guide grid, live HLS, recordings with series and keyword rules (live-tv.md). Image: web-live-guide.webp.
- Coming soon: built-in scheduled channels (planner, filler, imports from Tunarr/Syndicate) and an AI mode that drafts a channel from a brief. docs/channels.md says the crate and admin routes exist, but it is not in the roadmap or the user docs, so mark "Coming soon".

## 6. Requests and missing episodes
- Headline: "Ask for it. Tachyon finds it."
- Copy: Request a film or series from inside the app; Tachyon tracks missing episodes and seasons ("Missing: 1 season, 2 episodes, Request all" on title pages), searches indexers and sends to a download client (SchroDrive, qBittorrent API), retrying other releases. Approval flow for admins. Image: web-requests.webp.
- Claim check: roadmap Phase 5 "native requests with no Seerr, Radarr or Sonarr", or via Seerr as an alternative mode. Say "replaces Overseerr/Seerr" only as "no Seerr needed".

## 7. Metadata and AI, your way
- Headline: "Metadata that fills itself in. AI you bring."
- Copy: TMDB (people, collections, trailers), fanart.tv, OMDb ratings, AniList, NFO files, Plex import; fix-match, locks, merge versions. Free sources work without keys where noted (NFO/manual need no TMDB key; TMDB needs a free key). AI: Anthropic, OpenAI or any OpenAI-compatible server including local; natural-language search, recaps, subtitle translation and transcription, library organisation. Off until you configure it.

## 8. Works with the apps you already use
- Headline: "Jellyfin clients just connect."
- Copy: Sign in from Swiftfin, Findroid, Jellyfin for Android TV and Jellyfin Web (tested); Infuse and Moonfin expected to work (jellyfin-clients.md). No plugins or SyncPlay. Do not claim "full Jellyfin compatibility" (roadmap: not verified on each real app).

## 9. Everyday things
Short feature grid, each verified:
- Profiles with PINs and rating limits, invites, per-user library access (roadmap Phase 5).
- Remote access: public_url, reachability test, proxy snippets, bitrate cap (remote-access.md, Phase 9).
- Offline downloads on web, Android, iOS/iPadOS (downloads.md).
- Casting: Chromecast (Chrome, Edge) and AirPlay (Safari/iOS); "untested on real devices" in roadmap so keep wording plain (casting.md).
- Trakt scrobbling and sync per profile (trakt.md).
- Music, photos, books and audiobooks (roadmap Phase 8). Subtitles including OpenSubtitles; transcoding with NVENC, QSV, VAAPI, VideoToolbox, remote workers (hardware paths untested on a GPU, so do not headline).

## 10. Get started
- Headline: "Running in a few minutes."
- Copy: one command on a Linux machine with Docker: `curl -fsSL https://raw.githubusercontent.com/moderniselife/Tachyon/main/deploy/install.sh | sudo sh` (README; `--dry-run` available). Open source, AGPL-3.0-or-later; pre-release.
- CTAs: Get started, Download the apps, Docs, GitHub.

## Not to claim
Pricing, user counts, testimonials, logos, "Plex killer" comparisons beyond the README measurement, store availability, Xbox support (Coming soon), signed apps.
