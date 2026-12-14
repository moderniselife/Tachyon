#!/usr/bin/env bash
# Makes the two signing keys the sideload builds need so every new build installs over the last one,
# and saves them as GitHub Actions secrets for moderniselife/Tachyon. Run it once, on your own
# computer, signed in with `gh auth login`. Keep the folder it prints somewhere safe (a password
# manager): losing the keys means everyone uninstalls once more.
#
#   Android / Android TV / Fire TV: ANDROID_KEYSTORE_BASE64, ANDROID_KEYSTORE_PASSWORD,
#                                   ANDROID_KEY_ALIAS, ANDROID_KEY_PASSWORD
#   Xbox / Windows:                 XBOX_CERT_PFX_BASE64, XBOX_CERT_PASSWORD
#
# Needs: keytool (any JDK), openssl, gh.
set -euo pipefail
repo="${1:-moderniselife/Tachyon}"
for t in keytool openssl gh; do command -v "$t" >/dev/null || { echo "Needs $t" >&2; exit 1; }; done

dir="$HOME/tachyon-signing-$(date +%Y%m%d)"
mkdir -p "$dir" && chmod 700 "$dir"
pw() { openssl rand -hex 24; }

# Android: one key for every flavour, valid ~27 years.
akpw=$(pw)
keytool -genkeypair -keystore "$dir/tachyon-release.jks" -storetype PKCS12 -alias tachyon \
  -keyalg RSA -keysize 4096 -validity 10000 -storepass "$akpw" -keypass "$akpw" \
  -dname "CN=Tachyon, O=Mojo Layers" >/dev/null
base64 < "$dir/tachyon-release.jks" | tr -d '\n' | gh secret set ANDROID_KEYSTORE_BASE64 -R "$repo"
printf %s "$akpw" | gh secret set ANDROID_KEYSTORE_PASSWORD -R "$repo"
printf %s "tachyon" | gh secret set ANDROID_KEY_ALIAS -R "$repo"
printf %s "$akpw" | gh secret set ANDROID_KEY_PASSWORD -R "$repo"

# Xbox / Windows: a code-signing certificate whose subject is the package Publisher (CN=Tachyon).
xpw=$(pw)
openssl req -x509 -newkey rsa:3072 -sha256 -days 3650 -nodes -subj "/CN=Tachyon" \
  -addext "extendedKeyUsage=codeSigning" -addext "basicConstraints=critical,CA:FALSE" \
  -addext "keyUsage=critical,digitalSignature" \
  -keyout "$dir/tachyon-xbox.key" -out "$dir/Tachyon-test.cer" 2>/dev/null
openssl pkcs12 -export -inkey "$dir/tachyon-xbox.key" -in "$dir/Tachyon-test.cer" \
  -out "$dir/tachyon-xbox.pfx" -passout "pass:$xpw" -keypbe AES-256-CBC -certpbe AES-256-CBC -macalg sha256
base64 < "$dir/tachyon-xbox.pfx" | tr -d '\n' | gh secret set XBOX_CERT_PFX_BASE64 -R "$repo"
printf %s "$xpw" | gh secret set XBOX_CERT_PASSWORD -R "$repo"
printf 'android: %s\nxbox: %s\n' "$akpw" "$xpw" > "$dir/passwords.txt"
chmod 600 "$dir"/*

echo "Saved the secrets to $repo. Keys and passwords are in $dir: move them to your password manager."
echo "The next nightly build is signed with them. Uninstall the old apps one last time, then"
echo "install that build (and trust its Tachyon-test.cer on Windows/Xbox once); after that,"
echo "new builds install over the old ones."
