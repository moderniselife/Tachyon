#!/bin/bash
# Tests deploy-when-idle.sh against a tiny fake Tachyon, in a temp folder (never a real server):
#   deploy/test-deploy-when-idle.sh
# For each answer of /api/v1/update/watching it checks whether the staged build goes in (deploy.sh
# runs, with or without the 30 s warning) or the script keeps waiting. The clock is DEPLOY_NOW, so
# the 24 hour limit is tested without sleeping.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d); trap 'kill $SRV 2>/dev/null; rm -rf "$T"' EXIT
fails=0

# fake server: answers $CODE with $BODY (files in $T), on a free port
cat > "$T/fake.py" <<'PY'
import http.server, sys
T = sys.argv[1]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        code = int(open(T + "/code").read()); body = open(T + "/body").read().encode()
        self.send_response(code); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass
s = http.server.HTTPServer(("127.0.0.1", 0), H)
open(T + "/port", "w").write(str(s.server_address[1]))
s.serve_forever()
PY
echo 200 > "$T/code"; echo '{}' > "$T/body"
python3 "$T/fake.py" "$T" & SRV=$!
for _ in $(seq 50); do [ -s "$T/port" ] && break; sleep 0.1; done
PORT=$(cat "$T/port")
CLOSED=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])') # nothing listens here

# run NAME EXPECT(warn|nowarn|wait) CODE BODY URLPORT STAGED_AT DEPLOY_AT NOW
run() {
  name=$1 expect=$2 code=$3 body=$4 port=$5 staged=$6 at=$7 now=$8
  W=$T/w; rm -rf "$W"; mkdir -p "$W"
  cp "$HERE/deploy-when-idle.sh" "$W/"; : > "$W/tachyon.new"
  printf '#!/bin/bash\necho "${NO_WARN:-warn}" > ran\n' > "$W/deploy.sh"; chmod +x "$W/deploy.sh" "$W/deploy-when-idle.sh"
  [ -n "$staged" ] && printf '{"commit":"abc","stagedAt":%s,"changes":[],"urgent":false}' "$staged" > "$W/update-staged.json"
  [ -n "$at" ] && echo "$at" > "$W/deploy-at"
  echo "$code" > "$T/code"; echo "$body" > "$T/body"
  TACHYON_URL=http://127.0.0.1:$port DEPLOY_POLL_SECS=0.2 DEPLOY_NOW=$now timeout 3 "$W/deploy-when-idle.sh" >/dev/null 2>&1
  got=wait; [ -f "$W/ran" ] && { [ "$(cat "$W/ran")" = 1 ] && got=nowarn || got=warn; }
  if [ "$got" = "$expect" ]; then echo "ok   $name ($got)"; else echo "FAIL $name: expected $expect, got $got"; fails=$((fails+1)); fi
}

NOW=1800000000
run "Tachyon down (connection refused) installs without a warning" nowarn 200 '{}' "$CLOSED" "$NOW" "" "$NOW"
run "nobody watching installs without a warning"                   nowarn 200 '{"watching":false}' "$PORT" "$NOW" "" "$NOW"
run "somebody watching keeps waiting"                              wait   200 '{"watching":true}' "$PORT" "$NOW" "" "$NOW"
run "404 (older Tachyon) keeps waiting"                            wait   404 '{"error":"not found"}' "$PORT" "$NOW" "" "$NOW"
run "403 (loopback check refused) keeps waiting"                   wait   403 '{"error":"forbidden"}' "$PORT" "$NOW" "" "$NOW"
run "500 keeps waiting"                                            wait   500 'oops' "$PORT" "$NOW" "" "$NOW"
run "an unreadable 200 keeps waiting"                              wait   200 'not json' "$PORT" "$NOW" "" "$NOW"
run "decided time reached installs with the warning"               warn   200 '{"watching":true}' "$PORT" "$NOW" "$NOW" "$NOW"
run "decided time not reached keeps waiting"                       wait   200 '{"watching":true}' "$PORT" "$NOW" "$((NOW+600))" "$NOW"
run "403 with the decided time reached installs with the warning"  warn   403 '{}' "$PORT" "$NOW" "$((NOW-5))" "$NOW"
run "no deploy-at, staged 23 h 59 min ago: waits"                  wait   404 '{}' "$PORT" "$((NOW-86400+60))" "" "$NOW"
run "no deploy-at, staged 24 h ago: installs with the warning"     warn   404 '{}' "$PORT" "$((NOW-86400))" "" "$NOW"
run "no deploy-at, staged 30 h ago, viewers on: installs with the warning" warn 200 '{"watching":true}' "$PORT" "$((NOW-108000))" "" "$NOW"
run "no deploy-at and no update-staged.json: waits"                wait   200 '{"watching":true}' "$PORT" "" "" "$NOW"

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
