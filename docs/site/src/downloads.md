# Offline downloads

Download a film or an episode to a phone or tablet, watch it on a plane with no network, and have your progress sync when you are back online. It works like Plex Downloads.

## Download something

Open a film or an episode in the web app, Android or iOS/iPadOS, choose **Download** and pick a quality. The sizes shown are estimates.

| Quality | Picture | Video bitrate | About an hour |
| --- | --- | --- | --- |
| Original | the file as it is | as it is | the size of the file |
| High | up to 1080p | 8 Mbps | 3.8 GB |
| Medium | up to 720p | 4 Mbps | 1.9 GB |
| Low | up to 480p | 1.5 Mbps | 0.7 GB |

- **Original** needs no work on the server and is ready at once, but only when your device can play the file as it is. When it can't, the server converts it at **High** instead, and the download says so.
- The other qualities are made by the server with ffmpeg into one MP4: H.264 (HEVC on devices that play it, for smaller files), stereo AAC sound, your subtitles and the chapters. HDR is tone-mapped to SDR on screens that can't show it, and the picture is never made bigger than the source.
- The server prepares the file first (the app shows "Preparing" with a percentage), then the app copies it. Close the app or lose the connection and it carries on where it stopped.

## On your devices

- **Web**: **Download** on the title page, then **Save file** once it is ready (the browser saves the MP4). The **Downloads** page in the account menu lists everything you asked for.
- **Android**: the **Downloads** screen (More on phones, the top bar on TV) is the download manager and your offline library. Downloads copy over Wi-Fi only until you turn **Download on Wi-Fi only** off in Settings. With no network the app opens on Downloads, plays the local file with its subtitles, and remembers where you stopped.
- **iPhone and iPad**: the **Downloads** tab does the same, with background downloads (they continue while the app is closed) and the same **Wi-Fi only** setting.

What you watch offline is sent to the server the next time the device is online. If you also watched the same title somewhere else in the meantime, the more recent watch wins.

## Server settings

In **Admin, Playback**:

| Setting | Default | |
| --- | --- | --- |
| Download conversions (`download_transcodes`) | 1 | How many downloads the server converts at once. Conversions never take a transcode slot from someone watching: while viewers use all of them, conversions pause and then continue. `0` allows only original-quality downloads. |
| Download cache (`download_cache_gb`) | 50 | Space for converted files, in `<cache_dir>/downloads`. When a new download needs room, finished ones nobody fetched for 7 days are deleted, least recently used first. If nothing can be deleted the new download fails with a clear message. |

The same page lists everyone's downloads, with how much of the cache is used and a button to delete any of them. Downloads follow library access and rating limits like playback does: a profile can only download what it can watch.
