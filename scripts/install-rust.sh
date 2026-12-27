#!/bin/zsh
# Installs the Rust toolchain into .tools, without touching shell files or an existing Rust.
set -euo pipefail
source "${0:A:h}/env.sh"
mkdir -p "$MOU_ROOT/.tools"
installer="$MOU_ROOT/.tools/rustup-init"
url="https://static.rust-lang.org/rustup/dist/aarch64-apple-darwin/rustup-init"
curl --proto '=https' --tlsv1.2 -fsS "$url" -o "$installer"
expected="$(curl --proto '=https' --tlsv1.2 -fsS "$url.sha256" | cut -d ' ' -f 1)"
echo "$expected  $installer" | shasum -a 256 -c - >/dev/null
chmod +x "$installer"
"$installer" -y --no-modify-path --profile minimal --default-toolchain 1.101.0 -c clippy -c rustfmt
