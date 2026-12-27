#!/bin/bash
# Installs the staged build (tachyon.new, and web.pending when there is one). Started by
# auto-update.sh when it stages a build; run in the folder with the server and deploy.sh.
#
# It installs the build:
#   - as soon as nobody is watching: Tachyon says so through a local-only address (nothing has
#     been played for three minutes, no live TV, no YouTube), as before; or
#   - at the time `deploy-at` says (unix seconds, written by Tachyon once the update poll has
#     decided, or an admin pressed "Install now"), with the usual 30-second warning to anyone who
#     is still playing. Tachyon never writes a time more than 24 hours after the build was staged.
# Without a `deploy-at` (polls off, or an older Tachyon) it waits for a quiet moment, but at most 24
# hours after `stagedAt` in update-staged.json, then installs with the usual warning.
# Only "connection refused" (Tachyon is down) counts as nobody watching; an HTTP error or a timeout
# from the watching check keeps it waiting.
#
# TACHYON_URL: where this machine reaches Tachyon (default http://127.0.0.1:8790).
# DEPLOY_POLL_SECS: how often to look (default 15). DEPLOY_NOW: the clock, unix seconds (tests only).
cd "$(dirname "$0")" || exit 1
URL=${TACHYON_URL:-http://127.0.0.1:8790}
EVERY=${DEPLOY_POLL_SECS:-15}
[ -x ./deploy-status.sh ] && ./deploy-status.sh waiting "until nobody is watching, or the time the poll decided" || true

# Is anyone watching? Only a Tachyon that is down (connection refused) has nobody to interrupt.
# Any other answer is "assume watching" and the wait goes on: an HTTP error (404 from an older
# Tachyon, 403 when the loopback check refuses, as behind a Docker bridge), a timeout, any other
# curl error, or an answer that cannot be read.
# Returns 0 when somebody may be watching, 1 when the build can go in without a warning.
watching() {
  body=$(curl -sS -m 10 -w '\n%{http_code}' "$URL/api/v1/update/watching" 2>/dev/null)
  rc=$?
  [ "$rc" -eq 7 ] && return 1
  [ "$rc" -ne 0 ] && return 0
  code=${body##*$'\n'}
  case "$code" in ''|*[!0-9]*) return 0 ;; esac
  [ "$code" -ge 400 ] && return 0
  printf '%s' "${body%$'\n'*}" |
    python3 -c 'import json,sys
try: w = json.load(sys.stdin).get("watching")
except Exception: sys.exit(2)
sys.exit(0 if w else 1)' 2>/dev/null
  r=$?
  [ "$r" -eq 1 ] && return 1
  return 0
}

# When the waiting build was first staged (unix seconds), from update-staged.json; empty if unknown.
staged_at() {
  python3 -c 'import json; print(int(json.load(open("update-staged.json"))["stagedAt"]))' 2>/dev/null
}

install() { # $1: NO_WARN value (empty = warn viewers first)
  if [ -d web.pending ]; then rm -rf web.old; mv web web.old && mv web.pending web; fi
  if [ -n "$1" ]; then NO_WARN=1 ./deploy.sh; else ./deploy.sh; fi
  rm -f deploy-at update-staged.json
}

while true; do
  [ -f tachyon.new ] || exit 0
  at=$(cat deploy-at 2>/dev/null)
  case "$at" in ''|*[!0-9]*) at= ;; esac
  now=${DEPLOY_NOW:-$(date +%s)}
  if ! watching; then
    install 1
    exit 0
  elif [ -n "$at" ] && [ "$now" -ge "$at" ]; then
    install ""
    exit 0
  elif [ -z "$at" ]; then
    # no decided time (polls off, an older Tachyon): never wait more than 24 hours after staging
    st=$(staged_at)
    if [ -n "$st" ] && [ "$now" -ge $((st + 86400)) ]; then
      install ""
      exit 0
    fi
  fi
  sleep "$EVERY"
done
