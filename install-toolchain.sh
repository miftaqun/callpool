#!/usr/bin/env bash
# CallPool hackathon toolchain installer — reproducible.
# Installs rustup + Rust and the Solana/Agave CLI into ./toolchain (persistent).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
TC="$ROOT/toolchain"
export RUSTUP_HOME="$TC/rustup"
export CARGO_HOME="$TC/cargo"
AGAVE_VERSION="${AGAVE_VERSION:-v2.2.20}"

mkdir -p "$TC"

# --- Rust via rustup ---
if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --default-toolchain stable --profile minimal
fi
export PATH="$CARGO_HOME/bin:$PATH"
rustc --version; cargo --version

# --- Solana / Agave CLI (prebuilt tarball, never built from source) ---
if [ ! -x "$TC/solana-release/bin/solana" ]; then
  cd "$TC"
  curl -sSfL -o solana-release.tar.bz2 \
    "https://github.com/anza-xyz/agave/releases/download/${AGAVE_VERSION}/solana-release-x86_64-unknown-linux-gnu.tar.bz2"
  tar --no-same-owner -xjf solana-release.tar.bz2
  rm -f solana-release.tar.bz2
fi
"$TC/solana-release/bin/solana" --version
echo "Toolchain ready in $TC"
