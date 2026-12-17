#!/usr/bin/env bash
# Regenerate the COMMITTED Swift + Kotlin binding sources from the host
# library (macOS: .dylib, Linux: .so), without building device targets.
#   bash apps/desktop/crates/domain-ffi/generate-bindings.sh
# The phones link the code through exponential-mobile-ffi (its build-ios.sh /
# build-android.sh); these sources are what ExpCore and the Android app compile.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
DESKTOP="$(cd "$HERE/../.." && pwd)"
cd "$DESKTOP"
TARGET="${CARGO_TARGET_DIR:-$DESKTOP/target}"
export CARGO_TARGET_DIR="$TARGET"
case "$(uname -s)" in Darwin) EXT=dylib ;; *) EXT=so ;; esac
# BINDINGS_PROFILE=dev builds debug (CI's drift check: the bindings come from
# the library's metadata, the same in every profile); default release.
PROFILE="${BINDINGS_PROFILE:-release}"
case "$PROFILE" in dev|debug) PROFILE=dev; PROFILE_DIR=debug ;; *) PROFILE_DIR="$PROFILE" ;; esac
LIB="$TARGET/$PROFILE_DIR/libdomain_ffi.$EXT"
MODULE=ExponentialDomainFFI
cargo build -p domain-ffi --profile "$PROFILE" --features cli
for LANG in swift kotlin; do
  rm -rf "$HERE/out/$LANG" && mkdir -p "$HERE/out/$LANG"
  cargo run -q -p domain-ffi --profile "$PROFILE" --features cli --bin uniffi-bindgen -- generate \
    --library "$LIB" --language "$LANG" --out-dir "$HERE/out/$LANG"
done
mkdir -p "$HERE/bindings/swift" "$HERE/bindings/kotlin"
rm -f "$HERE"/bindings/swift/*.swift "$HERE"/bindings/swift/*.h
cp "$HERE/out/swift/$MODULE.swift" "$HERE/bindings/swift/$MODULE.swift"
cp "$HERE/out/swift/${MODULE}FFI.h" "$HERE/bindings/swift/${MODULE}FFI.h"
# uniffi names it <module>FFI.modulemap; an xcframework needs module.modulemap.
cp "$HERE/out/swift/${MODULE}FFI.modulemap" "$HERE/bindings/swift/module.modulemap"
rm -rf "$HERE/bindings/kotlin/at"
cp -R "$HERE/out/kotlin/at" "$HERE/bindings/kotlin/"
rm -rf "$HERE/out"
# #EXP-2500: the Android fast transport, generated from the Kotlin binding.
bun "$HERE/gen-fast.ts"
# #EXP-2514: the iOS fast reader, patched into the Swift binding.
bun "$HERE/gen-fast-swift.ts"
echo "bindings regenerated from $LIB into $HERE/bindings"
