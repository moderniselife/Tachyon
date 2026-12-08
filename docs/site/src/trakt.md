# Trakt

Tachyon can tell Trakt what each profile watches (scrobbling) and keep watched history in step with it. Every profile links its own Trakt account.

## Set it up (admin)

1. Create a free API app at trakt.tv/oauth/applications. Set the redirect URI to `urn:ietf:wg:oauth:2.0:oob`; Tachyon links with a code and never redirects.
2. In the admin panel open Trakt, turn it on, and paste the app's client ID and client secret. The secret is saved but never shown again. "Test" checks that Trakt accepts the client ID.

Until this is done, the Trakt section in Settings says Trakt isn't set up.

## Link a profile

Settings, Trakt, "Connect Trakt". Tachyon shows a code and trakt.tv/activate; enter the code there and approve. The page notices and links the profile, then runs a first sync. "Disconnect" revokes the access at Trakt and forgets it.

## What happens

- **Scrobbling.** Playing, pausing and stopping a film or episode (in the web app, the native apps and Jellyfin clients) is sent to Trakt with how far you got; Trakt marks it watched near the end. Turn it off with "Scrobble what I watch". Reports are queued and sent in the background, so playback never waits for Trakt; if Trakt is down or rate limiting they are retried with backoff.
- **Sync.** "Sync now" and every 12 hours: what Trakt has watched is marked watched here for titles in the library (matched by TMDB, IMDb or TVDB id), and what you watched here that Trakt doesn't have is added to your Trakt history. Running it again changes nothing. The result shows under the button: films and episodes imported and sent, and titles on Trakt that aren't in this library.
- **Watchlist.** With "Add my Trakt watchlist to my Tachyon watchlist" on, sync adds the Trakt watchlist titles that are in the library. It only adds; nothing is removed in either place.

## If it stops working

If Trakt refuses the saved login (for example you revoked the app on trakt.tv), Settings shows a message; disconnect and connect again. Titles without TMDB, IMDb or TVDB ids can't be matched and are skipped.
