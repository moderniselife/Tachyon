#!/bin/bash
# Installs the newest server-nightly build (see .github/workflows/server-nightly.yml) by itself:
# run it every few minutes from cron, in the folder with the server, deploy.sh and
# deploy-when-idle.sh:
#   */5 * * * * cd /path/to/tachyon && ./auto-update.sh >> auto-update.log 2>&1
# It downloads a build only when it's newer than the one running (GitHub's compare says so), checks
# both files against server.json's checksums, stages them as tachyon.new and web.pending, and
# starts deploy-when-idle.sh, which swaps them in once nobody is watching anything, or at the time
# Tachyon's poll decided (see crates/api/src/updatepoll.rs; the poll is posted by the server).
#
# It also writes update-staged.json for the server: the commit, when it was first staged, the
# commit titles since the running build, and whether one of those commits has an "Urgent:" line in
# its body (an urgent fix skips the poll and goes in after five minutes). A newer build staged
# while one waits keeps the first one's stagedAt, so nothing waits more than 24 hours.
set -euo pipefail
cd "$(dirname "$0")"
exec 9>.auto-update.lock
flock -n 9 || exit 0

REPO=${TACHYON_REPO:-moderniselife/Tachyon}
BASE="https://github.com/$REPO/releases/download/server-nightly"
log() { echo "$(date -u +%FT%TZ) $*"; }
commit_of() { [ -x "$1" ] && "$1" --version 2>/dev/null | sed -n 's/.*(\([0-9a-f]*\)).*/\1/p' || true; }

meta=$(curl -fsSL -m 30 "$BASE/server.json") || exit 0
want=$(printf '%s' "$meta" | python3 -c 'import json,sys; print(json.load(sys.stdin)["commit"])')
short=${want:0:12}
running=$(commit_of ./tachyon)
pending=$(commit_of ./tachyon.new)
[ "$short" = "$running" ] && exit 0
waiter_running() { ps -eo args | grep -q '^/bin/bash ./deploy-when-idle.sh'; }
# 9>&-: the waiter must not keep the lock, or newer builds are not picked up while it waits
start_waiter() { waiter_running || { setsid nohup ./deploy-when-idle.sh > deploy-when-idle.log 2>&1 9>&- & }; }
if [ "$short" = "$pending" ]; then start_waiter; exit 0; fi

# never go backwards: only a build that's ahead of the running one
compare='{}'
if [ -n "$running" ]; then
  compare=$(curl -fsSL -m 30 "https://api.github.com/repos/$REPO/compare/$running...$want") || exit 0
  status=$(printf '%s' "$compare" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("status",""))') || exit 0
  [ "$status" = "ahead" ] || { log "nightly $short is $status of running $running: skipped"; exit 0; }
fi

tmp=$(mktemp -d .auto-update.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
for f in tachyon-x86_64-linux.xz tachyon-web.tgz; do
  curl -fsSL -m 600 -o "$tmp/$f" "$BASE/$f"
  sum=$(printf '%s' "$meta" | python3 -c "import json,sys; print(json.load(sys.stdin)['sha256']['$f'])")
  echo "$sum  $tmp/$f" | sha256sum -c --quiet - || { log "$f: checksum mismatch (still uploading?), next time"; exit 0; }
done
xz -dc "$tmp/tachyon-x86_64-linux.xz" > "$tmp/tachyon"
chmod +x "$tmp/tachyon"
[ "$(commit_of "$tmp/tachyon")" = "$short" ] || { log "the downloaded binary isn't $short"; exit 1; }
mkdir "$tmp/web" && tar -xzf "$tmp/tachyon-web.tgz" -C "$tmp/web"
[ -f "$tmp/web/index.html" ] || { log "the web bundle has no index.html"; exit 1; }
mv "$tmp/tachyon" tachyon.new
rm -rf web.pending && mv "$tmp/web" web.pending
log "staged $short ($(printf '%s' "$meta" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("subject",""))'))"
# what the server needs to ask Discord about it (commit titles, urgent?); never fails the update
# (the compare answer goes in a file: the script itself comes in on stdin)
printf '%s' "$compare" > "$tmp/compare.json"
python3 - "$want" "$running" "$tmp/compare.json" <<'PY' || log "could not write update-staged.json"
import json, os, re, sys, time
want, running = sys.argv[1], sys.argv[2]
try:
    commits = json.load(open(sys.argv[3])).get("commits", [])
except Exception:
    commits = []
changes, urgent = [], False
for c in commits:
    msg = c.get("commit", {}).get("message", "")
    title, _, body = msg.partition("\n")
    if re.match(r"^Merge (branch|pull request)", title):
        continue
    changes.append(title.strip())
    if re.search(r"^Urgent:", body, re.M):
        urgent = True
staged_at = int(time.time())
try:
    old = json.load(open("update-staged.json"))
    # a newer build replaces the waiting one but keeps when the first one was staged
    if old.get("commit") and not old["commit"].startswith(running or "-") and old.get("stagedAt"):
        staged_at = int(old["stagedAt"])
        urgent = urgent or bool(old.get("urgent"))
except Exception:
    pass
tmp = "update-staged.json.tmp"
json.dump({"commit": want, "stagedAt": staged_at, "changes": changes[-30:], "urgent": urgent}, open(tmp, "w"))
os.replace(tmp, "update-staged.json")
PY
[ -x ./deploy-status.sh ] && ./deploy-status.sh waiting "until nobody has played anything for 3 minutes" || true
start_waiter
