#!/bin/bash
# Installs the package on a Roku in Developer Mode and starts it.
#   ROKU_PASSWORD=<dev password> apps/roku/tools/sideload.sh <roku-ip> [zip]
# The address is an argument and the developer password comes from the environment (or a prompt):
# neither is stored anywhere. Enable Developer Mode on the Roku first (Home x3, Up x2, Right, Left,
# Right, Left, Right) and set the password there.
set -euo pipefail
cd "$(dirname "$0")/.."
ROKU=${1:?usage: ROKU_PASSWORD=... sideload.sh <roku-ip> [package.zip]}
ZIP=${2:-out/tachyon-roku.zip}
[ -f "$ZIP" ] || { echo "no $ZIP: run tools/package.sh first" >&2; exit 1; }
if [ -z "${ROKU_PASSWORD:-}" ]; then read -r -s -p "Roku developer password: " ROKU_PASSWORD; echo; fi
# --digest: the Roku's developer web server uses HTTP digest auth, user "rokudev"
out=$(curl -sS --digest -u "rokudev:$ROKU_PASSWORD" -F "mysubmit=Install" -F "archive=@$ZIP" "http://$ROKU/plugin_install")
case "$out" in
  *"Install Success"*|*"Identical to previous version"*) echo "installed and started on $ROKU" ;;
  *) echo "the Roku did not accept it:" >&2; echo "$out" | sed 's/<[^>]*>/ /g' | tr -s ' \n' | head -c 600 >&2; echo >&2; exit 1 ;;
esac
