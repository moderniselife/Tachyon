#!/bin/sh
# Tachyon installer for Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/moderniselife/Tachyon/main/deploy/install.sh | sudo sh
#   curl -fsSL .../install.sh | sudo sh -s -- --dry-run          # show what it would do
#   curl -fsSL .../install.sh | sudo sh -s -- --uninstall        # remove it, keep your data
#   curl -fsSL .../install.sh | sudo sh -s -- --uninstall --purge
#
# Two ways to install:
#   docker   Docker Compose: Tachyon and Postgres in containers, in /opt/tachyon.
#   binary   The static release binary under systemd, with the web app in /opt/tachyon/web, config
#            in /etc/tachyon and state in /var/lib/tachyon. Needs a Postgres: an existing
#            DATABASE_URL, or one this script starts in Docker.
#
# Running it again upgrades in place and never overwrites your configuration, token key or data.
# See https://github.com/moderniselife/Tachyon/blob/main/docs/site/install.html for the details.

set -eu

REPO="${TACHYON_REPO:-moderniselife/Tachyon}"
DL_BASE="${TACHYON_DOWNLOAD_BASE:-https://github.com/${REPO}/releases/download}"
PAGE_BASE="${TACHYON_RELEASE_PAGE:-https://github.com/${REPO}/releases}"
IMAGE="${TACHYON_IMAGE:-ghcr.io/$(printf '%s' "${REPO}" | tr '[:upper:]' '[:lower:]' | sed 's|/.*||')/tachyon}"

BIN=/usr/local/bin/tachyon
WEB_DIR=/opt/tachyon/web
CONF_DIR=/etc/tachyon
CONF="${CONF_DIR}/tachyon.toml"
STATE_DIR=/var/lib/tachyon
UNIT=/etc/systemd/system/tachyon.service
DROPIN_DIR=/etc/systemd/system/tachyon.service.d
COMPOSE_DIR=/opt/tachyon
PG_DIR=/opt/tachyon/postgres
SVC_USER=tachyon

MODE=""            # docker | binary
VERSION="${TACHYON_VERSION:-}"
DATABASE_URL="${TACHYON_DATABASE_URL:-}"
PORT="${TACHYON_PORT:-8790}"
LISTEN=""
MEDIA_DIR=""
DRY_RUN=0
UNINSTALL=0
PURGE=0
ASSUME_YES=0
NO_START=0
TMP=""

# ---- output ---------------------------------------------------------------------------------

say() { printf '%s\n' "$*"; }
info() { printf '==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Usage: install.sh [options]

  --docker              install with Docker Compose (Tachyon + Postgres containers)
  --binary              install the release binary under systemd
  --version VERSION     install this release (for example v0.1.0); default: the latest
  --database-url URL    use this Postgres (binary install); default: one started in Docker
  --port PORT           port to listen on (default 8790)
  --listen ADDR:PORT    full listen address (default 0.0.0.0:PORT)
  --media-dir DIR       a media folder on this machine to offer to Tachyon (read-only)
  --yes, -y             do not ask questions; take the defaults
  --no-start            install but do not start the service
  --dry-run             print what would be done and change nothing
  --uninstall           remove Tachyon; data, config and the database are kept
  --purge               with --uninstall: also delete config, state, the database and the user
  --help                this text

Environment: TACHYON_VERSION, TACHYON_DATABASE_URL, TACHYON_PORT, TACHYON_REPO.
EOF
}

# ---- doing things (or pretending, with --dry-run) -----------------------------------------

# run CMD ARGS...: run a command, or print it with --dry-run.
run() {
  if [ "${DRY_RUN}" = 1 ]; then
    printf '  + %s\n' "$*"
    return 0
  fi
  "$@"
}

# write_file PATH MODE OWNER: write stdin to PATH, replacing it only when the content changed.
# Returns 0 when the file changed (or would), 1 when it already had this content.
write_file() {
  wf_path="$1"
  wf_mode="$2"
  wf_owner="${3:-root:root}"
  wf_new="$(mktemp)"
  cat >"${wf_new}"
  if [ -f "${wf_path}" ] && cmp -s "${wf_new}" "${wf_path}"; then
    rm -f "${wf_new}"
    return 1
  fi
  if [ "${DRY_RUN}" = 1 ]; then
    printf '  + write %s (mode %s, %s lines)\n' "${wf_path}" "${wf_mode}" "$(wc -l <"${wf_new}" | tr -d ' ')"
    rm -f "${wf_new}"
    return 0
  fi
  mkdir -p "$(dirname "${wf_path}")"
  chmod "${wf_mode}" "${wf_new}"
  if [ "$(id -u)" = 0 ]; then
    chown "${wf_owner}" "${wf_new}" 2>/dev/null || true
  fi
  mv "${wf_new}" "${wf_path}"
  return 0
}

have() { command -v "$1" >/dev/null 2>&1; }

# A terminal to ask on, even when the script itself comes from a pipe (curl | sh).
have_tty() { (exec </dev/tty) 2>/dev/null; }

cleanup() {
  if [ -n "${TMP}" ] && [ -d "${TMP}" ]; then
    rm -rf "${TMP}"
  fi
}
trap cleanup EXIT INT TERM

# ask QUESTION DEFAULT(y|n): yes/no. Without a terminal, or with --yes, the default.
ask() {
  ask_q="$1"
  ask_d="$2"
  if [ "${ASSUME_YES}" = 1 ] || ! have_tty; then
    [ "${ask_d}" = y ]
    return
  fi
  if [ "${ask_d}" = y ]; then ask_hint="[Y/n]"; else ask_hint="[y/N]"; fi
  printf '%s %s ' "${ask_q}" "${ask_hint}" >/dev/tty
  ask_a=""
  read -r ask_a </dev/tty || ask_a=""
  case "${ask_a}" in
    [Yy]*) return 0 ;;
    [Nn]*) return 1 ;;
    *) [ "${ask_d}" = y ] ;;
  esac
}

random_hex() {
  # 32 random bytes as hex
  if have openssl; then
    openssl rand -hex 32
  else
    od -An -N32 -tx1 /dev/urandom | tr -d ' \n'
  fi
}

# ---- looking around -------------------------------------------------------------------------

detect_arch() {
  case "$(uname -m)" in
    x86_64 | amd64) TARGET=x86_64-unknown-linux-musl ;;
    aarch64 | arm64) TARGET=aarch64-unknown-linux-musl ;;
    *) die "unsupported CPU $(uname -m); Tachyon ships x86_64 and aarch64 builds" ;;
  esac
}

have_compose() { have docker && docker compose version >/dev/null 2>&1; }

fetch() {
  # fetch URL DEST
  if have curl; then
    curl -fsSL --retry 3 -o "$2" "$1"
  elif have wget; then
    wget -q -O "$2" "$1"
  else
    die "need curl or wget"
  fi
}

latest_version() {
  # The release page redirects to .../tag/<version>; no API quota, no JSON parsing.
  if have curl; then
    lv_url="$(curl -fsSL -o /dev/null -w '%{url_effective}' "${PAGE_BASE}/latest" 2>/dev/null || true)"
    case "${lv_url}" in
      */tag/*) printf '%s\n' "${lv_url##*/tag/}"; return 0 ;;
    esac
  fi
  return 1
}

resolve_version() {
  if [ -z "${VERSION}" ]; then
    if VERSION="$(latest_version)" && [ -n "${VERSION}" ]; then
      :
    elif [ "${DRY_RUN}" = 1 ]; then
      VERSION="latest"
      warn "could not look up the latest release (offline?); showing the plan with a placeholder"
    else
      die "could not find the latest release; pass --version vX.Y.Z"
    fi
  fi
  case "${VERSION}" in
    latest | v*) ;;
    [0-9]*) VERSION="v${VERSION}" ;;
    *) die "bad version ${VERSION}" ;;
  esac
}

installed_version() {
  if [ -x "${BIN}" ]; then
    "${BIN}" --version 2>/dev/null | sed 's/^[^ ]* //' | head -n 1
  fi
}

lan_ip() {
  if have hostname; then
    hostname -I 2>/dev/null | awk '{print $1}'
  fi
}

gpu_kind() {
  # nvidia | vaapi | none
  if have nvidia-smi && nvidia-smi -L >/dev/null 2>&1; then
    echo nvidia
  elif [ -e /dev/nvidiactl ]; then
    echo nvidia
  elif [ -d /dev/dri ] && ls /dev/dri/renderD* >/dev/null 2>&1; then
    echo vaapi
  else
    echo none
  fi
}

check_root() {
  if [ "$(id -u)" != 0 ] && [ "${DRY_RUN}" = 0 ]; then
    die "run as root: curl -fsSL https://raw.githubusercontent.com/${REPO}/main/deploy/install.sh | sudo sh"
  fi
}

check_port() {
  case "${PORT}" in
    '' | *[!0-9]*) die "bad port ${PORT}" ;;
  esac
  if [ "${PORT}" -lt 1 ] || [ "${PORT}" -gt 65535 ]; then
    die "bad port ${PORT}"
  fi
  [ -n "${LISTEN}" ] || LISTEN="0.0.0.0:${PORT}"
  PORT="${LISTEN##*:}"
}

# ---- configuration --------------------------------------------------------------------------

# Strips what could break out of a TOML string; passwords here are generated hex anyway.
toml_escape() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }

# config_file DATABASE_URL TOKEN_KEY CACHE_DIR WEB_DIR HWACCEL
config_text() {
  cat <<EOF
# Tachyon configuration, written by install.sh. Every key is documented in
# https://github.com/${REPO}/blob/main/deploy/tachyon.example.toml and docs/site/configuration.html.
# Add sources and libraries in the web app (Admin) or here. Keep this file private.

listen = "${LISTEN}"
cache_dir = "$3"
web_dir = "$4"
database_url = "$(toml_escape "$1")"
token_key = "$2"
hwaccel = "$5"
ffmpeg_path = "ffmpeg"

# Sources are added in the web app's setup wizard; sources listed here work too:
# [[sources]]
# name = "media"
# kind = "local"
# root = "/mnt/media"
sources = []

# Behind a reverse proxy? List it, so clients' real addresses are used (default: this machine only):
# trusted_proxies = ["127.0.0.1"]
# public_url = "https://tachyon.example.com"
EOF
}

# ---- Docker Compose install -----------------------------------------------------------------

compose_text() {
  # compose_text GPU
  cat <<EOF
# Managed by Tachyon install.sh. Edit freely: a changed copy is never overwritten.
# Settings (tag, passwords) are in .env next to this file.
name: tachyon
services:
  postgres:
    image: postgres:17
    restart: unless-stopped
    environment:
      POSTGRES_USER: tachyon
      POSTGRES_PASSWORD: \${POSTGRES_PASSWORD}
      POSTGRES_DB: tachyon
    volumes:
      - pgdata:/var/lib/postgresql/data
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U tachyon -d tachyon"]
      interval: 5s
      timeout: 3s
      retries: 20
      start_period: 10s

  tachyon:
    image: ${IMAGE}:\${TACHYON_TAG:-latest}
    restart: unless-stopped
    depends_on:
      postgres:
        condition: service_healthy
    ports:
      - "${PORT}:8790"
    environment:
      TACHYON_INSTALL_METHOD: docker
    volumes:
      - ./config:/config:ro
      - tachyon-cache:/cache
EOF
  if [ -n "${MEDIA_DIR}" ]; then
    printf '      - %s:/media:ro\n' "${MEDIA_DIR}"
  else
    printf '      # - /srv/media:/media:ro    # a media folder; add it as a local source with root /media\n'
  fi
  case "$1" in
    vaapi)
      cat <<'EOF'
    devices:
      - /dev/dri:/dev/dri
    group_add:
      - video
      - render
EOF
      ;;
    nvidia)
      cat <<'EOF'
    # NVIDIA: needs the NVIDIA Container Toolkit on the host.
    deploy:
      resources:
        reservations:
          devices:
            - driver: nvidia
              count: all
              capabilities: [gpu, video]
EOF
      ;;
  esac
  cat <<'EOF'

volumes:
  pgdata:
  tachyon-cache:
EOF
}

install_docker() {
  if ! have_compose; then
    # A dry run shows the plan anyway; a real run cannot go on.
    [ "${DRY_RUN}" = 1 ] || die "Docker Compose is not available (need 'docker compose'). Install Docker, or use --binary."
    warn "Docker Compose is not available here; a real run would stop at this point (install Docker, or use --binary)"
  fi
  info "Installing with Docker Compose in ${COMPOSE_DIR}"
  gpu="$(gpu_kind)"
  [ "${gpu}" = none ] || info "GPU found (${gpu}): enabling hardware transcoding in the container"
  run mkdir -p "${COMPOSE_DIR}/config"
  run chmod 755 "${COMPOSE_DIR}" "${COMPOSE_DIR}/config"

  # .env: the Postgres password and the image tag; kept when it exists
  env_file="${COMPOSE_DIR}/.env"
  tag="${VERSION#v}"
  [ "${tag}" != latest ] || tag=latest
  if [ -f "${env_file}" ]; then
    pg_pass="$(sed -n 's/^POSTGRES_PASSWORD=//p' "${env_file}" | head -n 1)"
    info "Keeping the existing ${env_file}"
    if [ "${VERSION_GIVEN}" = 1 ] && [ "${tag}" != latest ]; then
      if grep -q '^TACHYON_TAG=' "${env_file}"; then
        run sed -i "s/^TACHYON_TAG=.*/TACHYON_TAG=${tag}/" "${env_file}"
      else
        run sh -c "printf 'TACHYON_TAG=%s\\n' '${tag}' >> '${env_file}'"
      fi
    fi
  else
    pg_pass="$(random_hex | cut -c1-32)"
    printf 'POSTGRES_PASSWORD=%s\nTACHYON_TAG=%s\n' "${pg_pass}" "${tag}" | write_file "${env_file}" 600 root:root || true
  fi
  [ -n "${pg_pass}" ] || pg_pass="CHANGE_ME"

  # config: created once, then yours
  if [ -f "${COMPOSE_DIR}/config/tachyon.toml" ]; then
    info "Keeping the existing ${COMPOSE_DIR}/config/tachyon.toml"
  else
    LISTEN="0.0.0.0:8790"
    config_text "postgres://tachyon:${pg_pass}@postgres:5432/tachyon" "$(random_hex)" /cache/index /app/web "$(case "${gpu}" in nvidia) echo nvenc ;; vaapi) echo vaapi ;; *) echo none ;; esac)" \
      | write_file "${COMPOSE_DIR}/config/tachyon.toml" 644 root:root || true
    info "Wrote ${COMPOSE_DIR}/config/tachyon.toml (the containers read it as their own user, so it is world-readable: keep this machine's accounts trusted)"
  fi

  # compose file: ours unless you changed it
  cfile="${COMPOSE_DIR}/docker-compose.yml"
  if [ -f "${cfile}" ] && ! grep -q '^# Managed by Tachyon install.sh' "${cfile}"; then
    info "Keeping ${cfile} (it is not managed by this installer)"
  else
    compose_text "${gpu}" | write_file "${cfile}" 644 root:root || true
  fi

  if [ "${NO_START}" = 1 ]; then
    info "Not starting (--no-start). Start it with: cd ${COMPOSE_DIR} && docker compose up -d"
    return 0
  fi
  info "Pulling images and starting"
  if [ "${DRY_RUN}" = 1 ]; then
    run docker compose -f "${cfile}" pull
    run docker compose -f "${cfile}" up -d
  else
    (cd "${COMPOSE_DIR}" && docker compose pull && docker compose up -d)
  fi
}

# ---- binary install -------------------------------------------------------------------------

ensure_user() {
  if id "${SVC_USER}" >/dev/null 2>&1; then
    return 0
  fi
  info "Creating the ${SVC_USER} user"
  run useradd --system --home-dir "${STATE_DIR}" --shell /usr/sbin/nologin "${SVC_USER}"
}

# A Postgres in Docker, for people who have none: bound to this machine only.
ensure_docker_postgres() {
  have_compose || die "No Postgres given and Docker Compose is not available. Pass --database-url postgres://USER:PASS@HOST/DB, or install Docker."
  info "Starting Postgres in Docker (${PG_DIR}, listening on 127.0.0.1:5432)"
  run mkdir -p "${PG_DIR}"
  pg_env="${PG_DIR}/.env"
  if [ -f "${pg_env}" ]; then
    PG_PASS="$(sed -n 's/^POSTGRES_PASSWORD=//p' "${pg_env}" | head -n 1)"
  else
    PG_PASS="$(random_hex | cut -c1-32)"
    printf 'POSTGRES_PASSWORD=%s\n' "${PG_PASS}" | write_file "${pg_env}" 600 root:root || true
  fi
  cat <<'EOF' | write_file "${PG_DIR}/docker-compose.yml" 644 root:root || true
# Managed by Tachyon install.sh: Postgres for the systemd install, reachable from this machine only.
name: tachyon-postgres
services:
  postgres:
    image: postgres:17
    restart: unless-stopped
    environment:
      POSTGRES_USER: tachyon
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD}
      POSTGRES_DB: tachyon
    ports:
      - "127.0.0.1:5432:5432"
    volumes:
      - pgdata:/var/lib/postgresql/data
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U tachyon -d tachyon"]
      interval: 5s
      timeout: 3s
      retries: 20
volumes:
  pgdata:
EOF
  if [ "${DRY_RUN}" = 1 ]; then
    run docker compose -f "${PG_DIR}/docker-compose.yml" up -d --wait
  else
    (cd "${PG_DIR}" && docker compose up -d --wait)
  fi
  DATABASE_URL="postgres://tachyon:${PG_PASS}@127.0.0.1:5432/tachyon"
}

download_release() {
  # download_release -> sets NEW_BINARY_DIR and WEB_TAR in TMP
  TMP="$(mktemp -d)"
  rel="tachyon-${VERSION}-${TARGET}"
  info "Downloading ${rel}.tar.gz"
  fetch "${DL_BASE}/${VERSION}/${rel}.tar.gz" "${TMP}/${rel}.tar.gz"
  fetch "${DL_BASE}/${VERSION}/${rel}.tar.gz.sha256" "${TMP}/${rel}.tar.gz.sha256"
  web="tachyon-web-${VERSION}.tar.gz"
  fetch "${DL_BASE}/${VERSION}/${web}" "${TMP}/${web}"
  fetch "${DL_BASE}/${VERSION}/${web}.sha256" "${TMP}/${web}.sha256"
  info "Verifying checksums"
  (
    cd "${TMP}"
    if have sha256sum; then
      sha256sum -c "${rel}.tar.gz.sha256" && sha256sum -c "${web}.sha256"
    elif have shasum; then
      shasum -a 256 -c "${rel}.tar.gz.sha256" && shasum -a 256 -c "${web}.sha256"
    else
      echo "no sha256sum or shasum to verify the download" >&2
      exit 1
    fi
  ) >/dev/null || die "checksum mismatch: the download is damaged; nothing was installed"
  tar -xzf "${TMP}/${rel}.tar.gz" -C "${TMP}"
  NEW_DIR="${TMP}/${rel}"
  WEB_TAR="${TMP}/${web}"
  [ -x "${NEW_DIR}/tachyon" ] || die "the release archive has no tachyon binary"
}

install_binary() {
  if ! have systemctl; then
    # A dry run shows the plan anyway; a real run cannot go on.
    [ "${DRY_RUN}" = 1 ] || die "systemd is required for the binary install (use --docker otherwise)."
    warn "systemd is not available here; a real run would stop at this point (use --docker otherwise)"
  fi
  info "Installing the release binary under systemd"
  ensure_user
  gpu="$(gpu_kind)"
  [ "${gpu}" = none ] || info "GPU found (${gpu}): enabling hardware transcoding"

  restart_needed=0
  cur="$(installed_version || true)"
  if [ "${DRY_RUN}" = 1 ]; then
    info "Would download tachyon-${VERSION}-${TARGET}.tar.gz and tachyon-web-${VERSION}.tar.gz from ${DL_BASE}/${VERSION}/ and verify their checksums"
    run install -m 0755 tachyon "${BIN}"
    run mkdir -p "${WEB_DIR}"
    printf '  + replace %s with the web app bundle\n' "${WEB_DIR}"
  elif [ "${cur}" = "${VERSION#v}" ] && [ -d "${WEB_DIR}" ]; then
    info "Tachyon ${cur} is already installed"
    TMP="$(mktemp -d)"
    NEW_DIR=""
  else
    download_release
    install -m 0755 "${NEW_DIR}/tachyon" "${BIN}.new"
    mv "${BIN}.new" "${BIN}"
    rm -rf "${WEB_DIR}.new"
    mkdir -p "${WEB_DIR}.new"
    tar -xzf "${WEB_TAR}" -C "${WEB_DIR}.new"
    rm -rf "${WEB_DIR}.old"
    [ ! -d "${WEB_DIR}" ] || mv "${WEB_DIR}" "${WEB_DIR}.old"
    mv "${WEB_DIR}.new" "${WEB_DIR}"
    rm -rf "${WEB_DIR}.old"
    restart_needed=1
  fi

  # database
  if [ -z "${DATABASE_URL}" ] && [ -f "${CONF}" ]; then
    :  # an existing config keeps its database
  elif [ -z "${DATABASE_URL}" ]; then
    ensure_docker_postgres
  fi

  # config: created once, then yours
  run mkdir -p "${CONF_DIR}" "${STATE_DIR}"
  if [ -f "${CONF}" ]; then
    info "Keeping the existing ${CONF}"
  else
    config_text "${DATABASE_URL}" "$(random_hex)" "${STATE_DIR}/index" "${WEB_DIR}" "$(case "${gpu}" in nvidia) echo nvenc ;; vaapi) echo vaapi ;; *) echo none ;; esac)" \
      | write_file "${CONF}" 640 "root:${SVC_USER}" || true
    info "Wrote ${CONF}"
  fi
  run chown -R "${SVC_USER}:${SVC_USER}" "${STATE_DIR}"
  run chgrp "${SVC_USER}" "${CONF_DIR}" "${CONF}"
  run chmod 750 "${CONF_DIR}"

  # the unit: the release's own, plus a drop-in that says how it was installed
  if [ "${DRY_RUN}" = 1 ]; then
    run install -m 0644 tachyon.service "${UNIT}"
  elif [ -n "${NEW_DIR:-}" ] && [ -f "${NEW_DIR}/tachyon.service" ]; then
    if write_file "${UNIT}" 644 root:root <"${NEW_DIR}/tachyon.service"; then restart_needed=1; fi
  elif [ ! -f "${UNIT}" ]; then
    die "${UNIT} is missing and this run did not download the release; remove ${BIN} and run again"
  fi
  groups_line=""
  for g in video render; do
    if getent group "${g}" >/dev/null 2>&1; then groups_line="${groups_line} ${g}"; fi
  done
  dropin="$(
    printf '# Written by Tachyon install.sh\n[Service]\nEnvironment=TACHYON_INSTALL_METHOD=script\n'
    if [ "${gpu}" != none ] && [ -n "${groups_line}" ]; then
      printf 'SupplementaryGroups=%s\n' "${groups_line# }"
    fi
    case "${MEDIA_DIR}" in
      /home/* | /root/*) printf 'ProtectHome=read-only\n' ;;
    esac
  )"
  if printf '%s\n' "${dropin}" | write_file "${DROPIN_DIR}/install.conf" 644 root:root; then restart_needed=1; fi

  run systemctl daemon-reload
  if [ "${NO_START}" = 1 ]; then
    run systemctl enable tachyon
    info "Not starting (--no-start). Start it with: systemctl start tachyon"
  elif [ "${restart_needed}" = 1 ] || [ "${DRY_RUN}" = 1 ]; then
    run systemctl enable tachyon
    run systemctl restart tachyon
  else
    run systemctl enable --now tachyon
  fi
}

# ---- uninstall ------------------------------------------------------------------------------

uninstall() {
  info "Removing Tachyon (data is kept unless --purge)"
  if have systemctl && { [ -f "${UNIT}" ] || systemctl list-unit-files tachyon.service >/dev/null 2>&1; }; then
    run systemctl disable --now tachyon || true
  fi
  run rm -f "${UNIT}" "${DROPIN_DIR}/install.conf"
  run rmdir "${DROPIN_DIR}" 2>/dev/null || true
  run rm -f "${BIN}"
  run rm -rf "${WEB_DIR}" "${WEB_DIR}.new" "${WEB_DIR}.old"
  if have systemctl; then run systemctl daemon-reload || true; fi

  if [ -f "${COMPOSE_DIR}/docker-compose.yml" ] && have_compose; then
    if [ "${PURGE}" = 1 ]; then
      if [ "${DRY_RUN}" = 1 ]; then run docker compose -f "${COMPOSE_DIR}/docker-compose.yml" down -v; else (cd "${COMPOSE_DIR}" && docker compose down -v); fi
    else
      if [ "${DRY_RUN}" = 1 ]; then run docker compose -f "${COMPOSE_DIR}/docker-compose.yml" down; else (cd "${COMPOSE_DIR}" && docker compose down); fi
    fi
  fi
  if [ -f "${PG_DIR}/docker-compose.yml" ] && have_compose; then
    if [ "${PURGE}" = 1 ]; then
      if [ "${DRY_RUN}" = 1 ]; then run docker compose -f "${PG_DIR}/docker-compose.yml" down -v; else (cd "${PG_DIR}" && docker compose down -v); fi
    else
      if [ "${DRY_RUN}" = 1 ]; then run docker compose -f "${PG_DIR}/docker-compose.yml" stop; else (cd "${PG_DIR}" && docker compose stop); fi
    fi
  fi

  if [ "${PURGE}" = 1 ]; then
    info "Purging configuration, state and the service user"
    run rm -rf "${CONF_DIR}" "${STATE_DIR}" "${COMPOSE_DIR}"
    if id "${SVC_USER}" >/dev/null 2>&1; then run userdel "${SVC_USER}" || true; fi
    say "Everything is gone."
  else
    say "Kept: ${CONF_DIR} (config and token key), ${STATE_DIR} (index cache), ${COMPOSE_DIR} (compose files and .env),"
    say "and the Docker volumes (the database). Run again with --uninstall --purge to delete those too."
  fi
}

# ---- main -----------------------------------------------------------------------------------

while [ $# -gt 0 ]; do
  case "$1" in
    --docker) MODE=docker ;;
    --binary) MODE=binary ;;
    --version) [ $# -ge 2 ] || die "--version needs a value"; VERSION="$2"; VERSION_GIVEN=1; shift ;;
    --version=*) VERSION="${1#*=}"; VERSION_GIVEN=1 ;;
    --database-url) [ $# -ge 2 ] || die "--database-url needs a value"; DATABASE_URL="$2"; shift ;;
    --database-url=*) DATABASE_URL="${1#*=}" ;;
    --port) [ $# -ge 2 ] || die "--port needs a value"; PORT="$2"; shift ;;
    --port=*) PORT="${1#*=}" ;;
    --listen) [ $# -ge 2 ] || die "--listen needs a value"; LISTEN="$2"; shift ;;
    --listen=*) LISTEN="${1#*=}" ;;
    --media-dir) [ $# -ge 2 ] || die "--media-dir needs a value"; MEDIA_DIR="$2"; shift ;;
    --media-dir=*) MEDIA_DIR="${1#*=}" ;;
    --yes | -y) ASSUME_YES=1 ;;
    --no-start) NO_START=1 ;;
    --dry-run) DRY_RUN=1 ;;
    --uninstall) UNINSTALL=1 ;;
    --purge) PURGE=1 ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; die "unknown option $1" ;;
  esac
  shift
done
VERSION_GIVEN="${VERSION_GIVEN:-0}"

[ "$(uname -s)" = Linux ] || die "this installer is for Linux. On macOS or Windows use Docker Compose (docs/site/install.html)."
[ "${PURGE}" = 0 ] || [ "${UNINSTALL}" = 1 ] || die "--purge only goes with --uninstall"
check_root
check_port

if [ "${DRY_RUN}" = 1 ]; then
  info "Dry run: nothing will be changed"
fi

if [ "${UNINSTALL}" = 1 ]; then
  uninstall
  exit 0
fi

if [ -n "${MEDIA_DIR}" ]; then
  case "${MEDIA_DIR}" in
    /*) ;;
    *) die "--media-dir must be an absolute path" ;;
  esac
  [ -d "${MEDIA_DIR}" ] || [ "${DRY_RUN}" = 1 ] || die "${MEDIA_DIR} is not a folder"
fi

detect_arch
resolve_version

if [ -z "${MODE}" ]; then
  if [ -n "${DATABASE_URL}" ]; then
    MODE=binary
  elif have_compose; then
    if ask "Docker Compose found. Install Tachyon and Postgres as containers (recommended)?" y; then MODE=docker; else MODE=binary; fi
  else
    MODE=binary
  fi
fi
info "Mode: ${MODE}   version: ${VERSION}   listen: ${LISTEN}"

case "${MODE}" in
  docker) install_docker ;;
  binary) install_binary ;;
esac

ip="$(lan_ip)"
say ""
say "Tachyon is installed."
say "  Open:       http://${ip:-localhost}:${PORT}   (the first visit walks you through creating the admin account)"
if [ "${MODE}" = docker ]; then
  say "  Config:     ${COMPOSE_DIR}/config/tachyon.toml   (restart after editing: cd ${COMPOSE_DIR} && docker compose restart tachyon)"
  say "  Logs:       cd ${COMPOSE_DIR} && docker compose logs -f tachyon"
  say "  Upgrade:    run this installer again, or: cd ${COMPOSE_DIR} && docker compose pull && docker compose up -d"
else
  say "  Config:     ${CONF}   (restart after editing: systemctl restart tachyon)"
  say "  Logs:       journalctl -u tachyon -f"
  say "  Upgrade:    run this installer again"
fi
say "  Remove:     run this installer with --uninstall (add --purge to delete data too)"
