# Source this before every build command: `source scripts/env.sh`
# Keeps the Rust toolchain, caches, build output, and temporary files inside of the project folder, and changes
# nothing outside of this shell.
if [ -n "${ZSH_VERSION:-}" ]; then
  _mou_env_file="${(%):-%x}"
else
  _mou_env_file="${BASH_SOURCE[0]}"
fi
# The folder with the source code.
MOU_APP="$(cd "$(dirname "$_mou_env_file")/.." && pwd -P)"
unset _mou_env_file
# The folder for everything else: the same one, or the one around it if the tools are already there.
if [ -d "$MOU_APP/../.tools/cargo" ]; then
  MOU_ROOT="$(cd "$MOU_APP/.." && pwd -P)"
else
  MOU_ROOT="$MOU_APP"
fi
export MOU_APP MOU_ROOT
export RUSTUP_HOME="$MOU_ROOT/.tools/rustup"
export CARGO_HOME="$MOU_ROOT/.tools/cargo"
export CARGO_TARGET_DIR="$MOU_ROOT/.build/target"
export TMPDIR="$MOU_ROOT/.build/tmp/"
# Clang and Swift would otherwise keep compiled modules in the user's cache folder.
export CLANG_MODULE_CACHE_PATH="$MOU_ROOT/.build/clang-modules"
mkdir -p "$TMPDIR" "$CLANG_MODULE_CACHE_PATH"
case ":$PATH:" in
  *":$CARGO_HOME/bin:"*) ;;
  *) export PATH="$CARGO_HOME/bin:$PATH" ;;
esac
