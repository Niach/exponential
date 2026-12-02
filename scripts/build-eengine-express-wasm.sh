#!/usr/bin/env bash
# VAPP-317: builds App Express's engine (apps/desktop/crates/
# eengine-express-wasm over eengine-core) into packages/eengine/wasm/
# (gitignored): load, check, run, eval, decimal and the log hashes, JSON in,
# JSON out. `cd packages/eengine && bun run test:wasm` replays every
# express-*.json case through it and gates the size (≤ 500 KB gzip;
# release-suite.yml `eengine-express-wasm`).
#
# Needs the wasm32-unknown-unknown target and wasm-bindgen-cli at EXACTLY the
# wasm-bindgen version in apps/desktop/Cargo.lock:
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version <lock version> --locked
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
desktop="$root/apps/desktop"
out="${1:-$root/packages/eengine/wasm}"
cd "$desktop"

want="$(awk '/^name = "wasm-bindgen"$/{getline; gsub(/version = |"/, ""); print; exit}' Cargo.lock)"
have="$(wasm-bindgen --version 2>/dev/null | awk '{print $2}' || true)"
if [[ "$have" != "$want" ]]; then
  echo "wasm-bindgen-cli $want required (found ${have:-none}): cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

# Size over speed, like eUI Motion's wasm: the engine is pure and small.
cargo build --locked -p eengine-express-wasm --target wasm32-unknown-unknown --profile motion-wasm

target_dir="${CARGO_TARGET_DIR:-$desktop/target}"
rm -rf "$out"
wasm-bindgen --target web --out-dir "$out" \
  "$target_dir/wasm32-unknown-unknown/motion-wasm/eengine_express_wasm.wasm"

wasm="$out/eengine_express_wasm_bg.wasm"
raw=$(wc -c < "$wasm" | tr -d ' ')
gz=$(gzip -9 -c "$wasm" | wc -c | tr -d ' ')
echo "eengine-express wasm: $raw bytes, $gz gzipped -> $out"
