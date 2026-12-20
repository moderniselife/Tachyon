# Invite landing page

Static files (GitHub Pages or Cloudflare Pages; no backend). An invite link looks like
`https://<landing domain>/join#s=<server URL>&c=<code>&n=<server name>`. Everything after `#` stays in the
browser. `join/join.js` reads it and shows an "Open in the Tachyon app" button (no automatic redirect: universal links open
the app by themselves, and a redirect into an app that isn't installed shows an error on iPhone), the server's address,
the App Store and Google Play buttons, "Copy invite" and "Continue in the browser" (the server's own `/invite/<code>` page).

Serve the folder as the site root. `.well-known/apple-app-site-association` must be served as
`application/json`: `_headers` does that on Cloudflare Pages (GitHub Pages can't set it, so use Cloudflare
Pages for universal links).

## When the landing domain is settled, change it in these places

- `crates/api/src/admin.rs`: `INVITE_LANDING_URL` (the link the admin screens show).
- Android: `InviteLink.LANDING_HOST` (`data/InviteLink.kt`) and the `host` of the App Link intent filter in `AndroidManifest.xml`.
- Apple: `InviteLink.landingHost` (`TachyonKit/InviteLink.swift`) and the `applinks:` entry in `Signing/Tachyon-iOS.entitlements`.
- Web: `web/src/lib/inviteLink.ts` (`LANDING_URL`, for the admin fallback link).
- Here: nothing in the page itself names the domain; `.well-known/assetlinks.json` holds the Android release key fingerprint (read from the nightly APK).

Test the parser: `node landing/join/join.test.js`.
