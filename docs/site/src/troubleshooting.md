# Troubleshooting

Start with `docker compose logs -f tachyon` or `journalctl -u tachyon -f`. Add `RUST_LOG=debug` to the environment for more.

## The server will not start

- "token_key is required": set `token_key` when `database_url` is set.
- "connection refused" to Postgres: the database is not up yet or `database_url` is wrong. In Docker use the compose service name as the host.
- Address in use: another program has port 8790. Change `listen`.

## I cannot sign in

- "Too many attempts": wait the `Retry-After` seconds. Restarting the server clears the counters.
- After changing `token_key` everyone must sign in again.
- Behind a proxy every user seems to share one address: set `trusted_proxies` ([Remote access](remote-access.html)).

## Nothing is in my library

- Check the source with **Test** on the Sources page.
- A file appears only when a library's folder matches its path ([Libraries](libraries.html)). A library that takes a whole source claims everything the libraries after it wanted.
- Run a re-sync from the source row. Full re-syncs also run every `reconcile_hours`.

## Playback stutters or will not start

- A degraded source (slow first byte) shows on the dashboard; see `slow_ms`.
- Away from home, `remote_max_bitrate_kbps` may force a transcode.
- Transcoding needs ffmpeg. Hardware encoders need the right device: `/dev/dri` in Docker, the NVIDIA runtime for nvenc. Set `hwaccel`.

## Remote access test fails

See "Test it" in [Remote access](remote-access.html).

## Sources added in the web app are missing

Sources added in the setup wizard or Sources page are saved, and become active after a restart. Use **Restart** on the wizard's last step, or restart the service.

## The update banner never shows

The check runs at most every 12 hours and is off if `update_check = false` or the Settings switch is off. The server must reach api.github.com. The banner shows the command for your install method.

## Still stuck

Open an issue at github.com/moderniselife/Tachyon with the log lines and your `tachyon.toml` with secrets removed.
