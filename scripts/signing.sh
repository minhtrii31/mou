#!/bin/zsh
# Signs an app with mou's own certificate, which lives in its own keychain inside of the project folder.
# Usage: signing.sh <path of the app>
#
# macOS connects a permission with the signature of an app. An ad-hoc signature changes with every build, so
# the permission would have to be given again each time. A certificate, even one nobody else trusts, keeps the
# identity stable. No trust settings are changed.
set -euo pipefail
umask 077

app="$1"
source "${0:A:h}/env.sh"
root="$MOU_ROOT"
folder="$root/.tools/signing"
keychain="$folder/mou.keychain-db"
password_file="$folder/keychain-password"
name="mou local signing"

# The search list belongs to the user. Whatever happens below, it ends up as it was.
saved=("${(@f)$(security list-keychains -d user | sed -e 's/^ *"//' -e 's/"$//')}")
restore() {
  security list-keychains -d user -s "${saved[@]}"
  security lock-keychain "$keychain" 2>/dev/null || true
}
trap restore EXIT INT TERM HUP

if [[ ! -f "$keychain" || ! -f "$password_file" ]]; then
  echo "Creating a certificate for signing in .tools/signing"
  mkdir -p "$folder"
  rm -f "$keychain"
  openssl rand -hex 24 > "$password_file"
  password="$(<"$password_file")"
  work="$(mktemp -d "$folder/new.XXXXXX")"
  cat > "$work/config" <<CONFIG
[req]
distinguished_name = subject
x509_extensions = extensions
prompt = no
[subject]
CN = $name
[extensions]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
CONFIG
  openssl req -x509 -newkey rsa:2048 -sha256 -nodes -days 7300 -config "$work/config" \
    -keyout "$work/key.pem" -out "$work/certificate.pem" 2>/dev/null
  openssl pkcs12 -export -name "$name" -inkey "$work/key.pem" -in "$work/certificate.pem" \
    -out "$work/identity.p12" -passout "file:$password_file"
  security create-keychain -p "$password" "$keychain"
  # Without a time limit, so that a long build does not lock it.
  security set-keychain-settings "$keychain"
  security unlock-keychain -p "$password" "$keychain"
  security import "$work/identity.p12" -k "$keychain" -P "$password" -T /usr/bin/codesign >/dev/null
  # Lets codesign use the key without a dialog.
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
  cp "$work/certificate.pem" "$folder/certificate.pem"
  rm -f "$work/config" "$work/key.pem" "$work/certificate.pem" "$work/identity.p12"
  rmdir "$work"
fi

security unlock-keychain -p "$(<"$password_file")" "$keychain"
identity="$(openssl x509 -in "$folder/certificate.pem" -noout -fingerprint -sha1 | sed -e 's/.*=//' -e 's/://g')"
security list-keychains -d user -s "${saved[@]}" "$keychain"

sign() {
  codesign --force --sign "$identity" --keychain "$keychain" --timestamp=none --options runtime "$@"
}
# Programs inside first, because the signature of the app covers them.
if [[ -d "$app/Contents/Helpers" ]]; then
  for helper in "$app"/Contents/Helpers/*(N); do
    sign --identifier "local.mou.app.${helper:t}" "$helper"
  done
fi
sign --entitlements "$MOU_APP/assets/entitlements.plist" "$app"
