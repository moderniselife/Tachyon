# Signing in without typing a server address

Status: agreed plan. Stage 1 is being built; stages 2 and 3 come after it. This replaces the
earlier "global accounts" proposal, which needed a hosted account directory.

## The problem

Every app starts by asking for a server address. People mistype it, TVs have no keyboard, and
inviting a friend means sending them a URL. We want sign-in to be as easy as Plex's, without a
central service that holds accounts, passwords or a list of who uses which server.

## The approach

There is no account directory. Each server keeps its own users, as now. New devices find their
server in one of four ways, tried in this order:

1. **On the home network:** the app finds the server by itself.
2. **From an invite link** sent by the server's admin.
3. **From another device that is already signed in:** a TV shows a QR code and a phone approves it.
4. **By email:** type your email, tap the link that arrives, and you're in.

"Use a server address" stays on every sign-in screen for good, and everything that works today
keeps working.

The only shared piece is a small relay on Cloudflare (stage 3). It stores no readable emails and no
readable server addresses (see "The relay").

## What every app gets

Web, Apple (iPhone, iPad, Apple TV, Mac) and Android (phone, Android TV, Fire TV), plus the
native Xbox app. Watch and CarPlay keep using the iPhone's server.

### A list of servers, and switching between them

- The app keeps a list of servers. Each has its own sign-in, so switching needs no new login.
- "Switch server" sits in the profile menu, next to choosing who's watching. On TVs it's a row
  there that the remote can reach.
- Servers found on the network, from invite links and from email sign-in are all added to the list.
- Removing a server signs out of that server only.

## Stage 1: network discovery, invite links in the apps, server switching

### Finding the server on the home network

- **Server:** advertise `_tachyon._tcp` over mDNS/DNS-SD with TXT records `id` (server id),
  `name` (server name) and `v` (API version). Add a setting to turn it off; it's on by default.
- **Fallback for networks that block mDNS:** the server answers a UDP broadcast probe (the same
  idea as the existing Jellyfin discovery on 7359, on a Tachyon port of its own) with the same
  three fields and its port.
- **Apps:** on the first screen, show the servers found, by name. Tapping one goes to that
  server's normal sign-in. Android's "Find on network" today only tries a few host names; replace
  it with real discovery. Apple needs `NSLocalNetworkUsageDescription` and `NSBonjourServices`.
  The browser can't do mDNS, so the web app is already served by the server and needs nothing.

### Invite links that open the app

Today invites exist (`/admin/invites`, `POST /auth/invite/{code}`), but the link is the server's
own `/invite/{code}` page, so it only works in a browser and only if the server is reachable by
that URL.

- **Link format:** `https://<landing domain>/join#s=<server URL>&c=<code>&n=<server name>`.
  Everything after `#` stays in the browser and is never sent to the landing page's host.
- **Landing page:** a static page (GitHub Pages or Cloudflare Pages, no backend). It reads the
  part after `#` and:
  - opens the app with `tachyon://join?...` if it's installed (the link also works as a Universal
    Link and an Android App Link);
  - otherwise shows the App Store and Play Store buttons, a "Copy invite" button, and "Continue in
    the browser", which goes to the server's own `/invite/{code}` page.
- **Apps:** a join link opens a "Join <server name>" screen: pick a username and password, then
  call `POST /auth/invite/{code}`. The server is added to the list and opened.
- **After installing:** on first launch, if the clipboard holds a Tachyon invite, offer "Use the
  invite you copied?". Read the clipboard only after the person taps that offer, so iOS shows its
  paste prompt only then.
- **Admin:** the invite screen shows the new link and a QR code of it. If `public_url` is empty,
  say plainly that friends outside the home network won't be able to reach the server.

## Stage 2: a phone signs in the TV

- The TV's sign-in screen shows a QR code and a short code. The QR holds the TV's local address
  and a one-time pairing secret.
- A signed-in phone scans it (in the app, or with the camera through a universal link), shows
  "Sign in the TV in the living room as <profile>?", and on yes sends the TV, over the home
  network, the server address and a new session made for the TV (not the phone's own token).
- The server issues that session (`POST /auth/pair`), so it shows up under the person's devices
  and can be signed out from there.
- If the phone and TV can't reach each other (different networks), the TV falls back to the relay
  in stage 3.

### As built

The server relays the answer, for every case: the TV (which already knows its server) asks it for a
six-character code (`POST /auth/pair/start`) and shows it with a QR code (`tachyon://pair?s=<server>&c=<code>`);
the phone approves it (`POST /auth/pair`) and the TV collects the new session by asking
(`GET /auth/pair/{code}?secret=...`), once. The phone and the TV never talk to each other directly, so it
works on the home network and away from it, and no TV needs to listen for connections. The direct
home-network path described above was not built: the server is already reachable from both, and a
direct link would add a listener on every TV and a second way to do the same thing. TVs: Apple TV, Android
TV, Fire TV, native Xbox and the web app (so the web-wrapped Xbox and desktop apps). Phones: iPhone, iPad,
Android phone and the web app (scanning with the camera where the browser can read QR codes, typing the
code everywhere). The Mac app can type the code.

## Stage 3: email sign-in and the relay

### What the person sees

1. On any new device, they type their email.
2. An email arrives: "Sign in to Tachyon". They tap the link.
3. They're signed in to their server and profile. If the email belongs to more than one server,
   they're signed in to each, and pick which to open first.

On a TV, the screen shows a QR code. They scan it with the phone's camera, type their email on the
page that opens, and tap the link in the email. The TV signs itself in.

### Emails on the server

- A user adds an email in Settings, or an admin adds one. The server confirms it with a link
  before using it.
- Passwords become optional: someone can sign in by email only.
- If someone loses access to their email, an admin changes or removes it.

#### As built: the server

An address is added in Settings (every app that has settings; the web app and admin panel for now) or by an admin, and counts only after its link is opened. Passwords are optional (an account made with an email and no password signs in by email only). `email_signin_enabled` (off by default) turns sign-in links on. Links hold a random token (only its hash is stored), work once, expire after 15 minutes, only the newest works, and the server's answer to "email me a link" is the same for every address. Sending goes through a `Mailer` trait; the stand-in sends nothing until Joe picks and sets up a sender. See docs/api.md, "Email sign-in".

#### As built: the apps

Every app's sign-in screen has "Email me a sign-in link" when the server says it is on (`GET /auth/email`): web (and so the Xbox and desktop wrappers), iPhone, iPad, Mac, Apple TV, Android phone, Android TV, Fire TV, native Xbox. Type the email, get the link. Opening it on a phone shows the server's page with a button: sign in in the browser, or "Open the Tachyon app instead" (`tachyon://signin?s=<server>&t=<token>`, which the Android and Apple apps use). **On a TV** the app sends the code it is showing for "Sign in with your phone" along with the email (`pairCode`): opening the link on a phone signs the phone's browser in and approves that TV, so the TV signs itself in without a password typed on a remote. The relay's own TV page (`/tv#c=CODE`) is built (`relay/`), but the TV apps do not show a QR code for it yet, because nothing registers servers with the relay yet (see below).

### The relay

A Cloudflare Worker with Workers KV, in its own repo, deployed from GitHub.

- **Stored per email:** `HMAC(pepper, normalised email)` as the key, and the server's address and
  id encrypted with a key derived from the email itself. Without the email, the data can't be read.
  A breach or a legal request turns up nothing readable.
- **Registering:** a server that has turned this on registers its users' confirmed emails, signed
  with the server's own key, and removes them when they're removed. Turning it off removes them all.
- **Signing in:** the device sends the email to the relay. The relay finds the entry and passes
  a sign-in request to that server. **The server** makes a single-use link that expires in
  15 minutes and asks the relay to send it. The reply to the device is always the same ("If that
  email has an account, a link is on its way"), so nobody can find out which emails are registered.
- **Sending email:** Cloudflare Email Service, from a subdomain of mojolayers.com. Sending to
  arbitrary addresses needs the Workers Paid plan.
- **Limits:** rate limits per email and per IP address, so it can't be used to flood inboxes.
- **If the relay is lost or down:** nothing on the servers depends on it. Network discovery, invite
  links, QR pairing on the same network and "Use a server address" all still work, and servers
  re-register their users when it comes back.

#### As built: the relay (`relay/`)

A Cloudflare Worker with one Workers KV namespace (`tachyon-relay`), in this repository's `relay/` folder; deployed by hand with `wrangler deploy` (there is no deploy workflow and no GitHub secret). Differences from the sketch above, on purpose:

- **The relay sends the sign-in mail, and only that.** It finds the servers behind an email and passes the request on (`POST <server>/api/v1/auth/email/link`); the server makes its own single-use link and hands it back (`POST /v1/deliver {email, server, name, link}`, signed with its key). The relay mails it, from signin@tachyon.mojolayers.com with a fixed template, only to that email, only when that server is registered for that email, and only if the link starts with the server's registered address. It is not in the answer to the ask (anyone can make an ask). The relay does not keep the link. Sending is limited to 6 an hour per email across all servers and 120 an hour per server. A server so needs no mail setup of its own; one with no relay still uses `Mailer`.
- **Stored per email:** key `HMAC-SHA256(pepper, normalised email)`; value, a list of `{id, iv, ct}` with `ct` = the server's address sealed with AES-256-GCM under a key derived from `HMAC(pepper, "seal:" + email)`. The key is derived from the email and the pepper, so a copy of the store reads as nothing without both. `EMAIL_PEPPER` is a Worker secret of at least 32 characters; if it is missing every route but the home page answers 503 (the relay fails closed).
- **Registering:** a server posts `{email, server}` to `/v1/register` (and `/v1/unregister`), signed with its own Ed25519 key (`X-Relay-Key`, `X-Relay-Time`, `X-Relay-Sig` over `time.body`, five minutes of slack). The first key a server address registers with is the one it keeps. Server addresses must be `https` names (no IPs, no local names, no ports): they are fetched from the internet.
- **Confirming:** the first time a server registers an email, the relay emails that address ("<server name> wants to let you sign in with this email": Confirm / This wasn't me; the buttons open `/confirm#t=<token>`, a page that acts only when a button is pressed). Until confirmed, the entry is kept but nothing is forwarded or mailed for it. "This wasn't me" deletes it and blocks that server from that email for 30 days (the server is told nothing different). Registering a confirmed email again sends nothing; an unconfirmed one is asked again no sooner than every 20 hours (links last 7 days). Confirmation mails are limited to 3 an hour per email and 30 an hour per server.
- **Signing in:** `POST /v1/signin {email, pairCode?}` always answers the same, known email or not, limited or not. Limits: 5 an hour per email, 20 per address (best effort: KV is not atomic).
- **The TV page:** `GET /tv#c=<code>` is a page where the person types an email; the TV's code is in the part of the address after `#`, which no server sees.

#### As built: the server's side of the relay (`crates/api/src/relay.rs`)

- **Setting `email_relay_url`** (admin, empty = off): the relay's address (`https`, or `http` on the same machine for tests). Needs `public_url` to be a plain `https://name` (no port), because that is what the relay will call.
- **Key:** an Ed25519 key made the first time it is needed, kept in the `relay_key` table (migration 1660), never in a setting, never returned by a route or written to a log. Each call signs `<time ms>.<body>` as `relay/src/index.ts` verifies it. `relay/test/vector.json` pins one signature that both the Rust test and the relay's own tests check.
- **When:** an email is registered as soon as it is confirmed; the one it replaces, or one that is removed (by the person or an admin), is unregistered (the removal is kept in `relay_removals` until the relay has been told, so a relay that was down still hears of it). Every day, and a minute after the server starts, every confirmed email is registered again (this is also how emails confirmed before the relay was set reach it), and if the setting is cleared or changed, everything is taken off the old relay.
- **The relay's ask:** the relay calls `POST /auth/email/link` like an app does, with `X-Tachyon-Relay: 1`; those asks are limited per email here instead of per address (they all come from the relay's one address). The server makes its link and has the relay send it (`relay::deliver`).
- **`GET /auth/email`** also says `relayUrl` once this server is registered with a relay, so a TV can show the relay's page as a second QR code (`<relayUrl>/tv#c=<the TV's code>`). Apple TV, Android TV and Fire TV, the Xbox app (native and web) do.
- **One email on several servers:** each server makes its own link (the relay mails each), so there is one email per server. Opening each adds that server to the device's list of servers (stage 1) and keeps the others signed in. A single tap cannot sign in to all of them: that would need the relay to hold something that signs in, which it deliberately never does.

### What the relay never has

Passwords, profiles, watch history, readable emails or server addresses, or any list of servers.
A server owner can leave email sign-in off and use only invites and the home network.

## Security notes

- Invite codes, pairing secrets and email links are single-use and expire.
- An invite link can be limited to some libraries (as today), and later to a role (no admin, kids
  profile only).
- The relay can't sign anyone in. It only passes the request on; the server decides and makes the
  link.
- The landing page and the relay never see a server address in readable form.

## Decided

- No account directory. Servers keep their own users.
- Cloudflare for the relay and for sending email; landing page on a subdomain of mojolayers.com.
- If the relay is down, apps already signed in carry on as normal.
- No Sign in with Apple or Google for now.
- Apps can switch between servers.

## Still to settle

- The exact subdomain names for the landing page and the email sender.
- Whether the Workers Paid plan is already on the Cloudflare account that sends the email.
