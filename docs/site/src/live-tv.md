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

## Watch and record

The web app and Jellyfin apps list channels with a guide. Recording needs `recordings_dir`; recordings appear in a Recordings library. Schedule a single programme or a rule (series, any channel). Padding defaults to 60 s before and 180 s after; change `dvr_pad_before_secs` and `dvr_pad_after_secs`. The container is `mkv` or `ts`.

## Limits

Each tuner has a number of tuners (from the device, or `tuner_count`). A recording and a viewer can share a channel. Without a free tuner a new start is refused with a message.
