# Install

Tachyon needs Postgres 16 or newer for its catalog, and ffmpeg for transcoding (the Docker image includes it). Both install paths below set Postgres up for you.

## One command (Linux)

```
curl -fsSL https://raw.githubusercontent.com/moderniselife/Tachyon/main/deploy/install.sh | sudo sh
```

The installer asks one question when it finds Docker: containers (recommended) or the plain binary under systemd. Without a terminal it takes the default. To see what it would do first:

```
curl -fsSL https://raw.githubusercontent.com/moderniselife/Tachyon/main/deploy/install.sh | sudo sh -s -- --dry-run
```

### The two ways it installs

| | Docker Compose (`--docker`) | Binary (`--binary`) |
| --- | --- | --- |
| What runs | Tachyon and Postgres 17 containers | The static musl release binary under systemd |
| Where | `/opt/tachyon` (compose file, `.env`, `config/tachyon.toml`) | `/usr/local/bin/tachyon`, web app in `/opt/tachyon/web`, config in `/etc/tachyon/tachyon.toml`, state in `/var/lib/tachyon` |
| User | The container's own | A `tachyon` system user |
| Postgres | A container in the same compose project | Your `DATABASE_URL`, or a Postgres container bound to `127.0.0.1:5432` that the installer starts |
| Upgrade | `docker compose pull && docker compose up -d`, or run the installer again | Run the installer again |

The binary install downloads `tachyon-<version>-<target>.tar.gz` and `tachyon-web-<version>.tar.gz` from the [GitHub release](https://github.com/moderniselife/Tachyon/releases), checks their SHA-256 sums and refuses to install if they do not match. It supports x86_64 and aarch64.

### Options

| Option | What it does |
| --- | --- |
| `--docker`, `--binary` | Choose the way, instead of being asked. |
| `--version v0.1.0` | Install this release instead of the latest. |
| `--database-url postgres://user:pass@host/db` | Use your own Postgres (binary install). |
| `--port 8790`, `--listen 127.0.0.1:8790` | Port, or the full listen address. Use a loopback address when a reverse proxy is in front. |
| `--media-dir /srv/media` | A media folder on this machine. In Docker it is mounted read-only at `/media`; add a local source with root `/media`. |
| `--yes` | Never ask; take the defaults. |
| `--no-start` | Install, but do not start the service. |
| `--dry-run` | Print every step and change nothing. |
| `--uninstall`, `--purge` | Remove Tachyon. Data, config and the database are kept unless `--purge` is also given. |

### What it will not do

- It never overwrites your configuration. `tachyon.toml` (with the token key it generated) is written once; later runs leave it alone. The compose file is rewritten only while it still carries the installer's marker line.
- It never deletes data without `--purge`.
- Running it again is the upgrade: it compares the installed version with the target and does nothing when they match.
- If it finds a GPU, it turns on hardware transcoding: NVIDIA (`nvenc`; in Docker this needs the NVIDIA Container Toolkit) or VAAPI (`/dev/dri` is passed to the container, or the `tachyon` user joins the `video` and `render` groups).

## Docker Compose by hand

Works on any OS with Docker and the Compose plugin.

```
git clone https://github.com/moderniselife/Tachyon.git
cd Tachyon/deploy
mkdir -p config && cp tachyon.example.toml config/tachyon.toml
cp .env.example .env
# edit config/tachyon.toml: token_key and the database password
# set POSTGRES_PASSWORD in .env to the same password
docker compose up -d --build
```

The image is also published as `ghcr.io/moderniselife/tachyon`. Use `sources = []` in the config if you want to add sources in the web app instead.

## The first run

Open `http://<this machine>:8790`. While the server has no users the app shows a short setup:

1. **Admin account**: the account that manages everything.
2. **Add a source**: a folder on the machine or a WebDAV/HTTP server, with a **Test connection** button. In Docker, give the folder's path inside the container.
3. **Libraries**: tick movies, shows, anime, music, photos or books, pick the source and, if you like, the folder inside it.
4. **Metadata**: an optional TMDB key for posters and descriptions.
5. **Done**: sources and the key start working after a restart, which the last step offers when the server runs under systemd or Docker.

You can skip any step and do it later in the admin panel. Sources added in the wizard are stored in the database and added to the ones in `tachyon.toml` each time the server starts.

## Upgrading

The admin dashboard shows a banner when a newer release exists, with the command for how you installed. Tachyon checks GitHub at most every 12 hours; turn it off with `update_check = false` in the config or in **Settings**. Nothing replaces itself: you run the command. Back up the database (`pg_dump`) before major upgrades; migrations run on start.

## Uninstalling

```
curl -fsSL https://raw.githubusercontent.com/moderniselife/Tachyon/main/deploy/install.sh | sudo sh -s -- --uninstall
```

removes the service, binary and web app (or stops the containers) and keeps `/etc/tachyon`, `/var/lib/tachyon`, `/opt/tachyon` and the database. Add `--purge` to delete those as well.
