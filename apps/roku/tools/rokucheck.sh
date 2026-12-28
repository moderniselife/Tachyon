#!/bin/bash
# Checks the Roku app without a Roku, in about a minute (first run installs npm packages):
#   1. compiles the app with BrighterScript and lints it with bslint (the Roku analogue of
#      apps/xbox-native/tools/uwpcheck.sh): syntax, unknown functions and components, wrong
#      argument counts, SceneGraph XML mistakes, unused variables, missing returns;
#   2. compiles the Rooibos specs (tests/specs) with the rooibos plugin, so they are known to be valid
#      for running on a device;
#   3. runs the logic tests in tests/logic with brs (a BrightScript interpreter) on this computer.
# It can't run SceneGraph (no screen, focus, video) and it can't run the Rooibos specs: that needs a Roku.
#
#   apps/roku/tools/rokucheck.sh      from anywhere; exit 1 on any error
set -euo pipefail
cd "$(dirname "$0")/.."
if [ ! -d node_modules ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
  npm ci --no-audit --no-fund
fi
rm -rf out/staging out/staging-test out/logic

mkdir -p out
echo "== 1. app: compile and lint"
npx bsc --project bsconfig.json --createPackage false >out/app.log 2>&1 || { cat out/app.log; echo "app: FAILED"; exit 1; }
if grep -q -E " - (error|warning) " out/app.log; then cat out/app.log; echo "app: FAILED (warnings count)"; exit 1; fi
echo "app: ok"

echo "== 2. Rooibos specs: compile"
npx bsc --project bsconfig.test.json --createPackage false >out/specs.log 2>&1 || { cat out/specs.log; echo "specs: FAILED"; exit 1; }
if grep -q -E " - error " out/specs.log; then cat out/specs.log; echo "specs: FAILED"; exit 1; fi
echo "specs: ok"

echo "== 3. logic tests (brs)"
npx bsc --project bsconfig.logic.json >out/logic.log 2>&1 || { cat out/logic.log; echo "logic: FAILED"; exit 1; }
files=$(find out/logic/source -name '*.brs' ! -name bslib.brs | sort)
# shellcheck disable=SC2086
result=$(npx brs --root out/logic $files 2>&1) || true
echo "$result"
if ! echo "$result" | grep -q "^LOGIC TESTS OK$" || echo "$result" | grep -q "^FAIL "; then
  echo "logic: FAILED"; exit 1
fi
echo "logic: ok"
echo "rokucheck: all passed"
