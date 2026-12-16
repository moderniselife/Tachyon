#!/bin/bash
# Drive the iPhone and Apple TV simulators on a Mac from a terminal or a script: build and install
# Tachyon, tap, swipe, type, press the Apple TV remote, read what's on screen, take screenshots,
# and read the app's logs and crash reports. Runs on macOS with Xcode. Taps, typing, the remote and
# the on-screen elements use WebDriverAgent (github.com/appium/WebDriverAgent), fetched on first use.
#
#   sim.sh boot iphone|tv           start the simulator (first use creates it)
#   sim.sh install iphone|tv        build this checkout for it and install (a few minutes the first time)
#   sim.sh launch DEV | quit DEV    open / close Tachyon
#   sim.sh shot DEV > FILE.png      screenshot (in pixels; taps are in points: iPhone 3x, Apple TV 1x)
#   sim.sh ui DEV                   what's on screen: each element's type, label and frame {x,y,w,h}
#                                   in points, and which one is focused. Tap the middle of a frame.
#   sim.sh tap DEV X Y              tap at points X,Y (iPhone)
#   sim.sh swipe DEV X1 Y1 X2 Y2    drag (iPhone)
#   sim.sh text DEV words...        type into the focused field
#   sim.sh key DEV KEY...           Apple TV remote: up down left right select menu home playpause;
#                                   iPhone: home
#   sim.sh logs DEV [MINUTES]       the app's log lines from the last few minutes (default 5)
#   sim.sh crashes [N]              the newest crash report (or the list of the last N with N)
#   sim.sh shutdown DEV|all
set -uo pipefail
STATE=$HOME/sim; mkdir -p "$STATE"
HERE=$(cd "$(dirname "$0")" && pwd); APPLE=$(dirname "$HERE")
export PATH=$PATH:$HOME/tools/xcodegen/bin
cmd=${1:-}; dev=${2:-}

die() { echo "$*" >&2; exit 1; }
kind() { case "$dev" in iphone|tv) ;; *) die "say iphone or tv" ;; esac; }
port() { [ "$dev" = tv ] && echo 8101 || echo 8100; }
udid() {  # the simulator for $dev, created on first use
  local f=$STATE/$dev.udid u
  if [ -s "$f" ] && xcrun simctl list devices -j | grep -q "\"$(cat "$f")\""; then cat "$f"; return; fi
  u=$(xcrun simctl list devices available -j | /usr/bin/python3 -c "
import json, sys
want = ('tvOS', 'Apple TV') if '$dev' == 'tv' else ('iOS', 'iPhone')
ids = [d['udid'] for rt, ds in sorted(json.load(sys.stdin)['devices'].items()) if want[0] in rt
       for d in ds if want[1] in d['name']]
print(ids[-1] if ids else '')")
  [ -n "$u" ] || die "no $dev simulator available: install the runtime in Xcode > Settings > Components"
  echo "$u" > "$f"; echo "$u"
}
booted() { xcrun simctl list devices -j | grep -A3 "\"$1\"" | grep -q '"Booted"'; }
boot() { local u; u=$(udid); booted "$u" || xcrun simctl boot "$u" >/dev/null 2>&1; xcrun simctl bootstatus "$u" -b >/dev/null 2>&1; echo "$u"; }
bundle() { [ -s "$STATE/$dev.bundle" ] || die "install it first: sim.sh install $dev"; cat "$STATE/$dev.bundle"; }

# WebDriverAgent: one runner per simulator, started on demand, answering on 127.0.0.1:port
wda_url() { echo "http://127.0.0.1:$(port)"; }
wda_up() { curl -fs -m 3 "$(wda_url)/status" >/dev/null 2>&1; }
wda_start() {
  wda_up && return
  local u scheme dd log; u=$(boot); dd=$STATE/wda-$dev; log=$STATE/wda-$dev.log
  scheme=WebDriverAgentRunner; [ "$dev" = tv ] && scheme=WebDriverAgentRunner_tvOS
  if [ ! -d "$HOME/tools/WebDriverAgent" ]; then
    git clone -q --depth 1 https://github.com/appium/WebDriverAgent "$HOME/tools/WebDriverAgent" || die "couldn't fetch WebDriverAgent"
  fi
  if [ ! -d "$dd/Build/Products" ]; then
    echo "building WebDriverAgent for $dev (first time only)..." >&2
    xcodebuild build-for-testing -project "$HOME/tools/WebDriverAgent/WebDriverAgent.xcodeproj" -scheme "$scheme" \
      -destination "id=$u" -derivedDataPath "$dd" CODE_SIGNING_ALLOWED=NO > "$log" 2>&1 \
      || { grep -E "error:" "$log" | head -20 >&2; die "WebDriverAgent didn't build (log: $log)"; }
  fi
  TEST_RUNNER_USE_PORT=$(port) nohup xcodebuild test-without-building -project "$HOME/tools/WebDriverAgent/WebDriverAgent.xcodeproj" \
    -scheme "$scheme" -destination "id=$u" -derivedDataPath "$dd" CODE_SIGNING_ALLOWED=NO >> "$log" 2>&1 &
  for _ in $(seq 1 90); do wda_up && return; sleep 2; done
  die "WebDriverAgent didn't start (log: $log)"
}
session() {  # a WebDriverAgent session, reused while it answers
  local f=$STATE/$dev.session s
  wda_start
  if [ -s "$f" ] && curl -fs -m 5 "$(wda_url)/session/$(cat "$f")" >/dev/null 2>&1; then cat "$f"; return; fi
  s=$(curl -fs -m 60 -X POST "$(wda_url)/session" -H 'Content-Type: application/json' \
        -d '{"capabilities":{"alwaysMatch":{"shouldWaitForQuiescence":false}}}' \
      | /usr/bin/python3 -c 'import json,sys; j=json.load(sys.stdin); print(j.get("sessionId") or j["value"]["sessionId"])') \
    || die "couldn't open a WebDriverAgent session"
  echo "$s" > "$f"; echo "$s"
}
post() {  # path json: POST to the session, report errors
  local s out; s=$(session)
  out=$(curl -s -m 60 -X POST "$(wda_url)/session/$s$1" -H 'Content-Type: application/json' -d "$2")
  echo "$out" | grep -q '"error"' && { echo "$out" | head -c 400 >&2; echo >&2; return 1; }
  return 0
}

case "$cmd" in
  boot) kind; boot ;;
  install)
    kind; u=$(boot); scheme=Tachyon; plat=iphonesimulator
    [ "$dev" = tv ] && { scheme=TachyonTV; plat=appletvsimulator; }
    cd "$APPLE" && xcodegen -q >/dev/null || die "xcodegen failed"
    log=$STATE/install-$dev.log
    xcodebuild build -scheme "$scheme" -destination "id=$u" -derivedDataPath "$STATE/dd-$dev" CODE_SIGNING_ALLOWED=NO > "$log" 2>&1 \
      || { grep -E "error:" "$log" | sort -u | head -30 >&2; die "build failed (log: $log)"; }
    app=$(ls -d "$STATE/dd-$dev"/Build/Products/Debug-$plat/*.app | grep -v -i -E "tests|topshelf" | head -1)
    [ -n "$app" ] || die "no .app built"
    xcrun simctl install "$u" "$app" || die "install failed"
    /usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$app/Info.plist" > "$STATE/$dev.bundle"
    /usr/libexec/PlistBuddy -c 'Print CFBundleExecutable' "$app/Info.plist" > "$STATE/$dev.exe"
    echo "installed $(cat "$STATE/$dev.bundle") on $dev" ;;
  launch) kind; u=$(boot); xcrun simctl launch --terminate-running-process "$u" "$(bundle)" ;;
  quit) kind; xcrun simctl terminate "$(udid)" "$(bundle)" 2>/dev/null || true ;;
  shot)
    kind; u=$(boot); f=$(mktemp -t simshot).png
    xcrun simctl io "$u" screenshot --type=png "$f" >/dev/null 2>&1 || die "screenshot failed"
    cat "$f"; rm -f "$f" ;;
  ui)
    kind; s=$(session)
    curl -fs -m 60 "$(wda_url)/session/$s/source?format=description" \
      | /usr/bin/python3 -c 'import json,sys; print(json.load(sys.stdin)["value"])' \
      | grep -v -E "^\s*$" | head -400 ;;
  tap) kind; post /wda/tap "{\"x\":${3:?X},\"y\":${4:?Y}}" || post /wda/tap/0 "{\"x\":$3,\"y\":$4}" ;;
  swipe) kind; post /wda/dragfromtoforduration "{\"fromX\":${3:?},\"fromY\":${4:?},\"toX\":${5:?},\"toY\":${6:?},\"duration\":0.3}" ;;
  text) kind; shift 2; t=$(/usr/bin/python3 -c 'import json,sys; print(json.dumps(" ".join(sys.argv[1:])))' "$@"); post /wda/keys "{\"value\":[$t]}" ;;
  key)
    kind; shift 2
    for k in "$@"; do
      case "$k" in up|down|left|right|select|menu|home|playpause) ;; *) die "unknown key: $k" ;; esac
      post /wda/pressButton "{\"name\":\"$k\"}" || exit 1; sleep 0.3
    done ;;
  logs)
    kind; exe=$(cat "$STATE/$dev.exe" 2>/dev/null) || die "install it first: sim.sh install $dev"
    # the app's own lines: not WebDriverAgent's (com.apple.dt.xctest) or the system's preference reads
    xcrun simctl spawn "$(udid)" log show --last "${3:-5}m" --style compact \
      --predicate "process == \"$exe\" AND NOT subsystem BEGINSWITH \"com.apple.dt\" AND NOT eventMessage BEGINSWITH \"Loading Preferences\"" 2>/dev/null \
      | tail -n 400 | sed -E 's/^(.{23} +E[a-z]* )/!! \1/' ;;
  crashes)
    d=$HOME/Library/Logs/DiagnosticReports
    files=$(ls -t "$d"/*.ips "$d"/*.crash 2>/dev/null | grep -i -E "tachyon" || true)
    [ -n "$files" ] || { echo "no crash reports"; exit 0; }
    if [ -n "${2:-}" ]; then echo "$files" | head -n "$2"
    else f=$(echo "$files" | head -1); echo "== $f"; head -c 60000 "$f"; fi ;;
  shutdown)
    for d in $( [ "$dev" = all ] && echo iphone tv || echo "$dev" ); do
      [ -s "$STATE/$d.udid" ] && xcrun simctl shutdown "$(cat "$STATE/$d.udid")" 2>/dev/null
      rm -f "$STATE/$d.session"
    done; pkill -f "WebDriverAgentRunner" 2>/dev/null; true ;;
  *) sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
