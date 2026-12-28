#!/bin/zsh
# Builds dist/mou.app. Everything it needs and creates stays inside of the project folder.
#   build.sh           builds what has changed
#   build.sh --clean   builds everything again
#   build.sh --share   builds .build/share.noindex/mou.app, which knows nothing about this Mac; package.sh uses this
#   build.sh --ad-hoc  signs without a certificate; the permission is then lost with every build
set -euo pipefail

clean=false
share=false
adhoc=false
for a in "$@"; do
  case "$a" in
    --clean) clean=true ;;
    --ad-hoc) adhoc=true ;;
    --share) share=true ;;
    *) echo "unknown option $a" >&2; exit 2 ;;
  esac
done

source "${0:A:h}/env.sh"
cd "$MOU_APP"
[[ -x "$CARGO_HOME/bin/cargo" ]] || ./scripts/install-rust.sh

export MACOSX_DEPLOYMENT_TARGET=27.0
# Otherwise the app would contain the paths of this Mac, and with them the name of the user.
export RUSTFLAGS="--remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=$RUSTUP_HOME=/rustup --remap-path-prefix=$MOU_ROOT=/mou"
result="$MOU_ROOT/dist"
kind=""
without=()
if $share; then
  # Spotlight leaves out folders with this ending.
  result="$MOU_ROOT/.build/share.noindex"
  kind="-share"
  # The uninstaller remembers the project folder, so that it can leave it alone. Other people have none.
  without=(-u MOU_ROOT)
  # Next to the other results, or each kind of build would throw away what the other one made.
  export CARGO_TARGET_DIR="$MOU_ROOT/.build/target-share"
fi
if $clean; then
  cargo clean --quiet --release
fi
echo "Compiling"
env $without cargo build --quiet --release --locked --target-dir "$CARGO_TARGET_DIR"
version="$("$CARGO_TARGET_DIR/release/mou" --version | cut -d ' ' -f 2)"

echo "Assembling"
# Assembled next to the final place, so that the result is never half finished.
new="$MOU_ROOT/.build/package$kind.noindex/mou.app"
rm -rf "$MOU_ROOT/.build/package$kind.noindex"
mkdir -p "$new/Contents/MacOS" "$new/Contents/Helpers" "$new/Contents/Resources"
cp "$CARGO_TARGET_DIR/release/mou" "$new/Contents/MacOS/mou"
cp "$CARGO_TARGET_DIR/release/mou-uninstall" "$new/Contents/Helpers/mou-uninstall"
# Names of functions stay for crash reports; the paths of intermediate files on this Mac go.
strip -S "$new/Contents/MacOS/mou" "$new/Contents/Helpers/mou-uninstall" 2>/dev/null
sed "s/@VERSION@/$version/" assets/Info.plist > "$new/Contents/Info.plist"
plutil -lint -s "$new/Contents/Info.plist"
# With these folders, macOS offers both languages for mou, and its own dialogs in mou follow.
for l in en vi; do
  mkdir -p "$new/Contents/Resources/$l.lproj"
  [[ -f "assets/$l.strings" ]] && cp "assets/$l.strings" "$new/Contents/Resources/$l.lproj/InfoPlist.strings"
done
plutil -lint -s "$new"/Contents/Resources/*.lproj/InfoPlist.strings
{ cat LICENSE; echo; cat THIRD_PARTY.md; echo; ./scripts/licenses.py; } > "$new/Contents/Resources/Licenses.txt"
printf 'APPL????' > "$new/Contents/PkgInfo"

icons="$MOU_ROOT/.build/package$kind.noindex/mou.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
  sips -s format png -z $size $size assets/icon.svg --out "$icons/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -s format png -z $double $double assets/icon.svg --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$new/Contents/Resources/mou.icns"

echo "Signing"
if $adhoc; then
  codesign --force --sign - --options runtime "$new/Contents/Helpers/mou-uninstall"
  codesign --force --sign - --options runtime --entitlements assets/entitlements.plist "$new"
else
  ./scripts/signing.sh "$new"
fi
# The signature is made with strict file modes. Other users of the same Mac have to be able to read it, too.
chmod -R go+rX "$new"
codesign --verify --strict --deep "$new"

mkdir -p "$result"
rm -rf "$result/mou.app"
mv "$new" "$result/mou.app"
rm -rf "$MOU_ROOT/.build/package$kind.noindex"
echo "Done: $result/mou.app (version $version)"
