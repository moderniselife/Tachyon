# Built-in channels

Tachyon can run its own scheduled TV channels from your library, so you do not need Tunarr or Syndicate beside it. Each channel has a number, a name and a logo, and plays one programme after another all day, like a broadcast channel. Everyone who tunes in sees the same programme at the same point.

Only admins see this: **Admin, Channels**. Viewers find the channels in Live TV.

You need ffmpeg on the server to play them (the same one Tachyon uses for transcoding).

## How a channel works

Tachyon plans each channel's schedule ahead and plays it back live:

- It plans three days ahead each morning (04:30). Today's schedule is final. Days still to come are provisional and are planned again if your library changes, until the library has been quiet for an hour. A day that has been finalised never changes.
- Everything on a channel is normalised to one picture size and frame rate (1280x720 at 25 fps by default), so channels switch between programmes without a hiccup. A programme that already matches is copied rather than re-encoded.
- A gap in the schedule, or a file that ends early, plays a "Back soon" slate rather than dead air.

**Replan all** drops the planned days that are still to come and plans them again. Use it after you change a lot of channels at once.

## Make a channel

On **Admin, Channels**, choose **New channel**. Fill in:

- **Number** and **Name**. Numbers must be unique.
- **Group**, optional. Channels with the same group sit together in the guide.
- **Logo address** (an `http(s)` address), or **Upload logo**. **Remove logo** clears it.
- **Kind**:
  - **Template**: daily slots drawing on pools of shows, in the same format as a Syndicate `channels.toml`. You write it as JSON in the **Template** box.
  - **Single show**: one show on a loop. Type its name under **Show**, as it appears in your library.
  - **AI**: programmed from a **Brief** you write (see below).
  - **Manual**: a fixed lineup that repeats. You cannot pick this one for a new channel; Tunarr imports make them.
- **Classification policy**, which decides what may air and when:

  | Policy | What it does |
  | --- | --- |
  | **Subscription** | Anything up to MA 15+ at any time. |
  | **Free to air** | Keeps to broadcast time-zone rules: adult content only late at night. |
  | **Kids** | G and PG only. |
  | **No rules** | Ratings are not checked. |

- **Filler lists**, which play in gaps between programmes. Tunarr imports bring theirs across.
- **Allow friends' servers**: programmes that only a friend's Plex server has may air on this channel. Without it they are skipped. See [Friends' Plex servers](plex-friends.html).
- **Enabled**: turn it off to take the channel off the guide without deleting it.

Save it. The **Channels** list shows each channel's **Now playing** and until when. A channel with nothing in your library to play says "Nothing to play yet"; one with only gaps or missing programmes says "Empty, add content".

**Edit** opens a channel again, with its **Schedule**: pick a day with **Previous**, **Next**, **Today** or the date box. Days show **Final** or **Provisional**, and a preview if nothing has been saved for that day yet.

**Delete** removes the channel and its planned schedule. Your library is not touched.

## Create a channel with AI

Choose **Create with AI**, then:

1. Describe the channel under **What should the channel be?** For example: classic sitcoms in the evening, cartoons for kids at breakfast.
2. Pick a **Classification policy**.
3. Choose **Draft channel**. Tachyon sends your brief and a short summary of your library to the AI provider set up in [AI features](ai.html), and shows you the draft: a **Name**, a **Channel number**, any notes, a preview of one planned day and the **Template** it wrote.
4. **Draft again** if you want another go, or **Save channel**.

Nothing is saved until you save it. Tachyon checks what the model wrote before showing it: shows, ratings and pools that are not in your library are dropped, the classification policy is enforced (kids channels are capped at PG), blocks are kept to one to four episodes, and a fallback pool is added. If nothing usable is left, the draft is refused.

**Suggest a lineup** asks the model for a set of channels for your library. Choose **How many channels**, then **Suggest channels**, and **Add channel** on the ones you like. Prompts and answers are kept for review.

## Import from Tunarr

Choose **Import from Tunarr**. Fill in:

- **Tunarr address**, for example `http://192.168.1.124:8010`. Leave it blank to use that default.
- **Your Plex servers**, optional. Names or IDs of Tunarr's media sources that are yours, separated by commas. Others count as friends' servers unless most of their programmes match your library.
- **Let imported channels play programmes from friends' servers**.

Choose **Run import**. Tachyon reads each channel's lineup from Tunarr and recreates it as a **Manual** channel that repeats the lineup on Tunarr's clock, so the channel is about where it was. Channels you made by hand are left alone. Import again and Tachyon updates the ones it made earlier (**Import again**).

Each programme is matched to a title in your library, in this order:

1. The Plex rating key, trusted only for your own Plex server and checked against the title.
2. TMDB, IMDb or TVDB ids.
3. Title and year, or show name and season and episode number.

What you see afterwards:

- **Matched** programmes play from your library.
- **On a friend's server** programmes exist only on a friend's Plex server. Tachyon keeps them as references and lists them separately. They are scheduled only on channels with **Allow friends' servers** on.
- **Not found** programmes are in neither place. They air as gaps until the title is in your library.
- Flex gaps in the Tunarr lineup stay as gaps.
- A channel with nothing playable shows "Empty, add content", so you can see which ones need work.
- Tunarr's filler lists come across, and each channel's logo is copied into Tachyon, so it does not depend on Tunarr staying up. If a logo cannot be copied it is left off rather than pointing at Tunarr.

The report shows counts and the three lists, grouped by channel. The last import stays on the Channels page under **Last Tunarr import**, with the percentage matched.

## Import Syndicate settings

Choose **Import Syndicate config**, then **Choose channels.toml** or paste its contents into the box, and choose **Import**. Channels, planner settings and per-show overrides come across. Syndicate channels that play one show become **Single show** channels. Anything Tachyon cannot read is listed as a warning and skipped, and the rest still imports. Channels you made by hand are never overwritten.

## The slate while a programme opens

Opening a file from a slow source takes a moment. So that a viewer sees a picture straight away rather than a failed tune, the channel plays a slate:

- **Starting**: the channel name, what is coming (the show and episode) and "Starting...". It appears if the programme is not ready within about a second.
- **Not available**: "This programme isn't available right now" fills the programme's slot if it could not be opened within 45 seconds.
- **Back soon**: for gaps in the schedule.

As soon as the programme is ready the slate gives way to it. A viewer who joins halfway through a programme starts at the right point.

## See them in Live TV

Tachyon adds a tuner called **Tachyon channels** to Live TV. Its channels show in the guide, can be favourited and recorded like any other channel, and group under **Your channels** on the Networks view (see [Live TV and DVR](live-tv.html)). On **Admin, Live TV** that tuner is built in: you cannot edit or remove it. Turn an individual channel off on **Admin, Channels**.

## Use them with Plex DVR and other HDHomeRun clients

Tachyon can present the built-in channels as an HDHomeRun tuner, so Plex DVR, Jellyfin or any other HDHomeRun client can use them. This is off by default. In `tachyon.toml`:

```toml
channels_hdhr_enabled = true
# channels_hdhr_key = "a-long-secret-of-at-least-16-characters"
```

Restart after changing it. Without a `channels_hdhr_key`, Tachyon makes a random one the first time and saves it as the `channels_hdhr_key` setting; the log says so.

Point the client at `http://<your server>:8790/hdhr/<key>`. The key is the only secret in that address, because Plex cannot send a password, so treat the address like a password. The client sees a device named "Tachyon channels" with four tuners, a lineup of your enabled channels by number, a guide (XMLTV) and an MPEG-TS stream per channel.

The picture size and frame rate of every channel can also be changed with `channels_width`, `channels_height` and `channels_fps`, and `channels_copy = false` re-encodes every programme instead of copying ones that already match.
