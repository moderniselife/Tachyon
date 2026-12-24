# Live TV and DVR

Watch live channels and record them. Without any tuners configured nothing changes.

## Add tuners

In `tachyon.toml`:

```toml
recordings_dir = "/mnt/recordings"

[[tuners]]
name = "Home"
kind = "hdhomerun"
url = "http://192.168.1.124:5005"

[[tuners]]
name = "IPTV"
kind = "m3u"
url = "http://example.com/list.m3u"
xmltv_url = "http://example.com/guide.xml"
```

HDHomeRun-style devices (and their emulators) provide the lineup and guide from the device. M3U lists need an XMLTV guide. Restart after editing. All keys are in [Configuration](configuration.html).

## Add tuners in the admin

You can also add tuners without editing the config file. On **Admin, Live TV**, under **Tuners**, choose **Find tuners on my network**, **Add from a folder**, or add one by hand. Tuners from `tachyon.toml` are marked "config" and can only be turned on or off here; the others can be edited and removed. **Refresh** and **Refresh all** reload channels and guide now.

### HDHomeRun devices

**Find tuners on my network** looks for real HDHomeRun devices. Tachyon broadcasts on the network and lists what answers, with the model, number of tuners and firmware. Choose **Add** on one, and its channels and guide load in the background. Devices you already added say "Already added".

If nothing answers (common when Tachyon runs in Docker or on another network, where broadcasts do not get through), type the device's address, such as `192.168.1.50`, under **Device address** and choose **Look again**. Tachyon then asks that address directly.

On an HDHomeRun tuner:

- **Scan channels** has the device search for channels. Pick **Antenna** or **Cable**, choose **Start scan**, and watch the progress. It takes a few minutes and uses the device's tuners. The channel list refreshes when it finishes.
- **Signal** shows, for each tuner on the device, the channel it is on and its signal strength, signal quality and symbol quality (green from 70%, amber from 40%), plus the bitrate and who is streaming. It refreshes every few seconds.
- **Transcode on the device** is only for models with a built-in transcoder (EXTEND, SCRIBE). Leave it off otherwise.
- **Simultaneous streams** is read from the device when left blank.

### IPTV playlists and folders

An M3U tuner is a playlist (**Playlist URL**) with an optional **Guide (XMLTV) URL**; the number of simultaneous streams defaults to 4.

**Add from a folder** is for sites that publish playlists by region, such as `http://i.mjh.nz/au/`:

1. Enter the **Folder or playlist URL** and choose **Look**. A direct link to a playlist is added as one tuner. A folder lists its sub-folders.
2. Tick the folders you want. Each becomes one tuner named after its folder, with its own TV playlist and guide. Tachyon picks the TV playlist and the compressed guide file where there are several, and ignores re-packagings of the same channels.
3. Tick **Also add radio as a separate tuner** if you want radio too. It is added as "<name> radio".
4. Choose **Add tuner** (or **Add 3 tuners**). Channels and guides load in the background, and a message says how many were added and how many failed.

## Networks

**Live TV** opens on **Networks**. The channels are grouped by network, with a tile for each, a banner for something that is on now, and a shelf of live channels under each network. **See all** opens a network's page, where **Favourite network** keeps it at the front. **Guide** and **Channels** are the other views of the same channels.

Tachyon works out each channel's network from its name, group and tuner, so you do not set anything up:

- **Seven**, **Nine**, **10**, **ABC** and **SBS**, in that order, come first. Their channels are recognised by name ("7mate", "9Gem", "10 Peach", "ABC News", "SBS Viceland", "NITV"), and a regional variant such as "Channel 9 (Newcastle)" joins its parent.
- Playlists from i.mjh.nz name their streams by network, so those channels land in the right network even when their names do not say so. Streams ending in `-fast` become **FAST channels**.
- A tuner that is itself one network's app (a 7plus, 9Now or 10 Play tuner) puts its FAST channels under that network instead of the tuner's name.
- Other channels from i.mjh.nz that match none of this go on one shelf, **More channels**, rather than one shelf per region. Its "World" group is kept apart.
- Channels from other tuners are grouped by their playlist group, or by the tuner's name when they have none. Other networks follow in name order.
- Channels from the built-in tuner (see [Built-in channels](channels.html)) and from Tunarr go under **Your channels**, which comes last.

Each network has the colour of its logo, which Tachyon works out in the background, except the five main ones, which have fixed colours.

Admins can rename or recolour a network, or move a channel to another network, through the admin API. There is no screen for it yet.

- `PATCH /api/v1/admin/livetv/networks/{id}` with `{ "name": "Local news", "colour": "#d80018" }`. The colour is `#rrggbb`. Send `null` for either to go back to the automatic one. Names are at most 60 characters.
- `PATCH /api/v1/admin/livetv/channels/{id}` with `{ "network": "Local news" }` puts one channel in the network of that name, creating it if needed. `{ "network": null }` goes back to the automatic one.
- `GET /api/v1/admin/livetv/networks` lists them with their ids.

## Watch and record

The web app and Jellyfin apps list channels with a guide. Recording needs `recordings_dir`; recordings appear in a Recordings library. Schedule a single programme or a rule (series, any channel). Padding defaults to 60 s before and 180 s after; change `dvr_pad_before_secs` and `dvr_pad_after_secs`. The container is `mkv` or `ts`.

## Channels that stop working

When a channel's own source keeps failing (it says 403 Forbidden or "channel not found", drops the connection, or doesn't answer), Tachyon marks the channel **down** after three failures in a row. Viewers no longer see it in the channel list or the guide, and apps that try to play it say "This channel isn't available right now". Tachyon looks again later: playlist (internet) channels are checked every hour, and every channel comes back for another try after an hour, then two, four and so on up to a day. As soon as one check or play works the channel is back. **Admin, Playback errors** lists the channels that are down and why. A full tuner or a problem on Tachyon's side never marks a channel down.

## Limits

Each tuner has a number of tuners (from the device, or `tuner_count`). A recording and a viewer can share a channel. Without a free tuner a new start is refused with a message.
