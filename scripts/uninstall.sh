#!/bin/zsh
# Removes mou from this Mac. The project folder stays.
#   uninstall.sh             shows what will be removed and asks
#   uninstall.sh --dry-run   only lists it
#   uninstall.sh --yes       does not ask
set -euo pipefail

source "${0:A:h}/env.sh"
# Any copy will do, because all of them look in the same places.
for app in "$MOU_ROOT/dist/mou.app" /Applications/mou.app "$HOME/Applications/mou.app" "$HOME/.Trash/mou.app"; do
  helper="$app/Contents/Helpers/mou-uninstall"
  if [[ -x "$helper" ]]; then
    exec "$helper" "$@"
  fi
done
echo "No built uninstaller was found, so it is compiled now."
cd "$MOU_APP"
[[ -x "$CARGO_HOME/bin/cargo" ]] || ./scripts/install-rust.sh
cargo build --quiet --release --locked -p mou-uninstall
exec "$CARGO_TARGET_DIR/release/mou-uninstall" "$@"
