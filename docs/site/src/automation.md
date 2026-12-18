# Home automation

Tachyon can tell Home Assistant, Homebridge or any script what is playing, so a scene can dim the lights when a film starts and bring them back when it stops.

## Set it up (admin)

1. In the admin panel open Automation, give a token a name (for example Home Assistant) and make it.
2. Copy the token now. It is shown once; Tachyon keeps only a hash of it. The page also shows a ready-made Home Assistant sensor and an automation that dims the lights.
3. Paste them into Home Assistant's `configuration.yaml`, with your own light in place of `light.living_room`.

A token can only look at what is playing. It can't browse the library, play anything, change settings or sign in, and you can revoke it at any time from the same page; whatever uses it stops working at once.

## What it sees

- **Now playing:** whether anything is playing, paused or idle, and for each session the title, show, season and episode, who is watching, which app, the position and the length.
- **Live events:** a stream that says when playback starts, pauses, resumes and stops, the moment the app reports it.
- **Webhook:** the same events can be sent to the notification webhook. Tick the playback types under Notifications. They are off until you do.

Live TV and YouTube are not in the feed yet. The details (addresses, event shapes, examples) are in the API notes, `docs/api.md`, under Automation.
