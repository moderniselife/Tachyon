#!/bin/bash
# Builds the sideload package: apps/roku/out/tachyon-roku.zip (what a Roku in Developer Mode installs).
#   apps/roku/tools/package.sh
set -euo pipefail
cd "$(dirname "$0")/.."
if [ ! -d node_modules ]; then npm ci --no-audit --no-fund; fi
rm -rf out/staging out/tachyon-roku.zip
# bsc writes the package (a zip of the staging folder) to out/ with the name set here
npx bsc --project bsconfig.json --createPackage true --outFile out/tachyon-roku.zip >/dev/null
[ -f out/tachyon-roku.zip ] || { echo "package was not created" >&2; exit 1; }
echo "built $(pwd)/out/tachyon-roku.zip ($(du -h out/tachyon-roku.zip | cut -f1))"
