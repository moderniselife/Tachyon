# Built-in TV channels

Tachyon's own channels replace Tunarr and Syndicate. The crate is `crates/channels`
(`tachyon-channels`); the admin routes live in `crates/api/src/channels.rs`. Storage is migration
`1110_channels.sql`. Viewers reach the channels and the guide through Live TV, not through these routes.

## Model

- **Channel** (`vchannels`): number, name, logo, group, `kind` (`syndicate-template`, `single-show`,
  `manual`, `ai`), `template` (jsonb), `classification` (`fta`, `subscription`, `kids`, `none`), `enabled`,
  `active` (set by the planner: false while the library has nothing for it), filler list ids,
  `allow_friend_servers`.
- **Schedule** (`vchannel_days`, `vchannel_schedule`): planned broadcast days and their items. An item is
  `content` (episode or movie `title_id`, `file_id` null = pick at playout) or `gap` (filler / offline).
  Items from a friend's Plex server have a null `title_id` and a `remote` reference.
- **Rotation state** (`vchannel_rotation`): shuffle queues and movie history are global, ordered cursors are
  per channel.
- Filler lists, import runs and an AI audit table (`vchannel_ai_audit`).
- Planner settings are the `channels` row in `settings` (day start 05:00, `run_at` 04:30, days ahead 3,
  overrun/early limits, seed, `timezone` = `local` or an offset like `+10:00`, per-show overrides).

## Template format

Same as Syndicate's `channels.toml`, as JSON: `style`, `fallback`, `align_minutes`, `show`, `block`, `order`,
day keys `daily` / `weekday` / `weekend` / `monday`..`sunday` holding slots
`{at, pool, block, strip, tentpole, marathon, order}`, and `pools` (kinds, exclude_kinds, shows, genres,
max_rating, prefer, movies ...). Each channel carries the pools it uses.

## Planner

`planner::Planner::plan_day(channel, state, date, start)` is a pure port of Syndicate's planner: broadcast day
from 05:00, slots and pools, random-without-replacement vs ordered with per-channel cursors, two-parters
together, 1-4 episode blocks, strips, tentpoles, marathons, classification zones, no dead air (days chain
back to back), picking short shows to fit, alignment gaps. `plan_day(...)-> Vec<Item>` is the one-shot helper.
Hard zones (fta, kids) also bind the later episodes of a block. Show type, mode and rating come from
`classify` using Tachyon metadata (TMDB genres, content ratings, keywords, networks, original language).

## Running

- `channels::run_daily(pool)` never returns: plans 3 days ahead at `run_at` and every 30 minutes rebuilds
  provisional days while the library changed. Today is final; future days are provisional until the library
  has been unchanged for 60 minutes, then they are finalised. Final days never change.
- `channels::programme_at(pool, channel_id, at) -> Option<Airing>` and
  `channels::upcoming(pool, channel_id, from, to) -> Vec<Airing>`. `Airing` has `title_id`, `file_id`,
  `starts_at`, `ends_at`, `offset_ms` and `remote` (a friend-server reference; `title_id` is 0 then).
  `channels::guide(...)` returns named rows (with gaps) for the guide.
- `run_once`, `replan` for the API and tests.

## AI channels

`ai::generate_channel` sends the brief and a compact library summary to the configured LLM (through the
`Llm` trait; the API uses the bring-your-own provider with the organisation-assistant toggle), then
`repair_template` validates it: unknown shows, kinds, ratings and pools dropped, classification enforced
(kids pools are capped at PG), blocks clamped to 1-4, slots normalised, the day starts at 05:00 and gaps over
six hours are filled, a fallback pool is added. If nothing usable is left the channel is refused. The
result feeds the same planner. `ai::suggest_lineup` proposes N channels. Prompts and answers are in
`vchannel_ai_audit`.

## Imports

- **Syndicate**: `import_syndicate::parse_syndicate` turns `channels.toml` into settings, show overrides and
  channels (single-show channels become `single-show`).
- **Tunarr**: `import_tunarr::import_tunarr` reads `/api/channels`, `/api/channels/{id}/programming` (falls
  back to `/lineup` and `/programs`), `/api/media-sources`, `/api/filler-lists`, `/api/custom-shows`. Each
  programme is matched by Plex ratingKey (trusted only for your own server, otherwise checked against the
  title), then tmdb/imdb/tvdb ids, then title and year or show and SxxExx. Channels become `manual` channels
  with a looping lineup. Programmes only on a friend's Plex server are kept as remote references
  (`machineIdentifier`, `ratingKey`, names, duration, rating) and listed separately in the report as
  `friend_server`; they are scheduled only when the channel has `allowFriendServers` on. Everything else that
  does not match is `unmatched`. Tests use a JSON fixture, never the real server.

## Admin routes (`/api/v1/admin/channels`, admin only)

| Route | |
| --- | --- |
| `GET/POST /channels` | list, create (`kind: "ai"` with a `brief` and no `template` drafts one) |
| `GET/PATCH/DELETE /channels/{id}` | |
| `GET /channels/{id}/schedule?from=&days=` | stored days, or an unsaved preview for days not planned |
| `POST /channels/replan`, `POST /channels/{id}/replan` | drop future days and plan again |
| `GET/PUT /channels/settings` | planner settings |
| `POST /channels/import/tunarr` | `{baseUrl, ownServers, allowFriendServers}` |
| `POST /channels/import/syndicate` | body is the TOML text |
| `GET /channels/import/report?run=&source=` | summary, `friendServer`, `unmatched`, `warnings`, `channels` |
| `POST /channels/ai/channel` | `{brief, classification?}` -> draft template + preview day |
| `POST /channels/ai/lineup` | `{count, firstNumber}` -> proposed channels |
| `GET /channels/ai/audit` | prompts and answers |
