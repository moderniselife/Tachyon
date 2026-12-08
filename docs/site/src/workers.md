# Transcode workers

A transcode worker is another machine, usually one with a GPU, that does the ffmpeg work for the server. It is the same `tachyon` binary run as `tachyon worker`. It keeps nothing: no config file, no database, no media. It asks the server for work, reads the file from the server's own `/stream`, and sends the finished segments back. Clients notice nothing: playlists, init segment and segment numbers are exactly what a local ffmpeg would have produced.

Without a `worker_key` in the server config the feature is off.

## Turn it on

On the server, in `tachyon.toml`:

```toml
worker_key = "a long random secret"   # openssl rand -hex 32
prefer_workers = true                 # false: only use workers when max_transcodes is reached
```

Restart the server. Then on the worker machine:

```sh
tachyon worker --server http://tachyon.lan:8790 --key "a long random secret" --hwaccel nvenc --slots 2
```

| Flag | Default | |
| --- | --- | --- |
| `--server` | required | The server's URL **as the worker reaches it** (also `TACHYON_SERVER`). The worker reads media from this URL. |
| `--key` | required | The server's `worker_key` (also `TACHYON_WORKER_KEY`). |
| `--hwaccel` | `none` | `none`, `vaapi`, `qsv` or `nvenc`. |
| `--device` | none | Render node for vaapi/qsv, or the GPU number for nvenc. |
| `--slots` | `2` | Transcodes the worker runs at once. |
| `--ffmpeg` | `ffmpeg` | ffmpeg binary. |
| `--name` | host name | Name shown in **Admin, Playback**. |
| `--work-dir` | system temp folder | Scratch folder for segments in flight; emptied at start and after every job. |

On start the worker runs `ffmpeg -encoders` and `-filters` and tells the server what it found. A worker whose ffmpeg has no H.264 encoder is simply never given H.264 work.

## Docker with a GPU

Use any image whose ffmpeg has NVENC, such as the ffmpeg image Tunarr ships, and put the `tachyon` binary in it. The binary only needs a glibc that matches the image:

```sh
docker run -d --name tachyon-worker --restart unless-stopped \
  --gpus all -e NVIDIA_DRIVER_CAPABILITIES=compute,video,utility \
  -v /usr/local/bin/tachyon:/usr/local/bin/tachyon:ro \
  -e TACHYON_SERVER=http://tachyon.lan:8790 \
  -e TACHYON_WORKER_KEY="a long random secret" \
  --entrypoint tachyon \
  ghcr.io/chrisbenincasa/tunarr:latest \
  worker --hwaccel nvenc --slots 3 --name gpu-box
```

For VAAPI or Quick Sync pass `--device /dev/dri` instead of `--gpus` and use `--hwaccel vaapi` or `qsv`.

## How jobs are scheduled

When a session needs a **video transcode** (remux, direct play and audio-only work stay on the server), the server picks a worker that is alive, has a free slot and an encoder for the job. Hardware encoders win over software ones, then the worker with the most free slots. With none, the transcode runs on the server as before. Workers' slots add to `max_transcodes` when counting how many transcodes may run.

A seek or stop cancels the job and the worker kills its ffmpeg. The server then starts a new job at the new segment.

If a worker stops answering (15 s without a heartbeat) or a job uploads no segment for 15 s (30 s before its first), the server takes the job back and carries on **locally from the next missing segment**, so playback only stutters.

## Security

Workers authenticate with the shared key on every request (compared in constant time). Treat it like a password and use HTTPS if the worker is not on your LAN. The input URL a worker gets carries a signed token that is valid for two hours and opens `/stream` only: it is not an account and cannot call the API.

## Seeing them

**Admin, Playback** lists every worker with its acceleration, encoders, slots in use, last heartbeat and state. The same data is at `GET /api/v1/admin/workers`; see the [Client API](api.html#transcode-workers).

## Settings

| Key | Default | |
| --- | --- | --- |
| `worker_key` | none | Turns workers on. |
| `prefer_workers` | `true` | Send transcodes to a worker whenever one can take them. `false`: only once `max_transcodes` is reached. |
| `worker_dead_secs` | `15` | Silence after which a worker is dead and its jobs are taken back. |
| `worker_stall_secs` | `15` | Time without an uploaded segment after which a job is taken back (doubled before the first segment). |

## Limits

Hardware paths are untested on a GPU here; the tests use software ffmpeg. A worker does not reconnect a job it lost: a job whose worker restarts is rescheduled by the server.
