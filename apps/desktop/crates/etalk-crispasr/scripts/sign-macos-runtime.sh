#!/usr/bin/env bash
# CrispASR's prebuilt Metal runtime, signed by us, as one archive for programs
# outside an app bundle (the CLI, and the copy of it ARC.app installs): a
# program with the hardened runtime loads only libraries of its own team.
#
#   sign-macos-runtime.sh <identity | -> <out.tar.gz>
#
# Same source, pin and file names as bundle-macos.sh. Inside, regular files only:
# `crispasr-<version>-macos-arm64/lib/libcrispasr.1.dylib`, …, and the maker's
# LICENSE and THIRD_PARTY_NOTICES.txt. `-` = ad-hoc, for trying it out.
set -euo pipefail
IDENTITY="${1:?usage: sign-macos-runtime.sh <identity | -> <out.tar.gz>}"
OUT="${2:?usage: sign-macos-runtime.sh <identity | -> <out.tar.gz>}"
HERE="$(cd "$(dirname "$0")" && pwd)"
eval "$(grep -E '^CRISPASR_(URL|SHA256|TOP|DYLIBS)=' "$HERE/bundle-macos.sh")"
W="$(mktemp -d)"; trap 'rm -rf "$W"' EXIT

curl -fsSL --retry 3 -o "$W/maker.tar.gz" "$CRISPASR_URL"
[ "$(shasum -a 256 "$W/maker.tar.gz" | cut -d' ' -f1)" = "$CRISPASR_SHA256" ] \
  || { echo "CrispASR runtime failed verification" >&2; exit 1; }
version="$(sed -n 's/^pub const VERSION: &str = "\(.*\)";$/\1/p' "$HERE/../src/platform.rs")"
[ -n "$version" ] || { echo "no VERSION in platform.rs" >&2; exit 1; }
top="crispasr-$version-macos-arm64"; lib="$W/pack/$top/lib"
mkdir -p "$W/maker" "$lib"
# take <file in the maker's archive> <where>: a regular file only.
take() {
  tar -xzf "$W/maker.tar.gz" -C "$W/maker" "$1"
  [ -f "$W/maker/$1" ] && [ ! -L "$W/maker/$1" ] || { echo "CrispASR archive: $1 is not a regular file" >&2; exit 1; }
  cp "$W/maker/$1" "$2"
}
for f in LICENSE THIRD_PARTY_NOTICES.txt; do take "${CRISPASR_TOP%/lib}/$f" "$W/pack/$top/$f"; done
sign=(--force --sign "$IDENTITY")
[ "$IDENTITY" = - ] || sign+=(--options runtime --timestamp)
for pair in $CRISPASR_DYLIBS; do
  take "$CRISPASR_TOP/${pair%%:*}" "$lib/${pair##*:}"
  codesign "${sign[@]}" "$lib/${pair##*:}"
  codesign --verify --strict "$lib/${pair##*:}"
done

# It loads as the program loads it: by absolute path, from a plain folder, in
# a program signed like ours (hardened runtime, library validation on).
cat > "$W/load.c" <<'C'
#include <dlfcn.h>
#include <stdio.h>
int main(int n, char **a) {
  void *lib = n > 1 ? dlopen(a[1], RTLD_NOW) : 0;
  if (!lib || !dlsym(lib, "crispasr_set_gpu_backend")) { fprintf(stderr, "%s\n", dlerror()); return 1; }
  return 0;
}
C
cc -arch arm64 -o "$W/loader" "$W/load.c"
codesign "${sign[@]}" "$W/loader"
"$W/loader" "$lib/libcrispasr.1.dylib"
echo "loads: libcrispasr.1.dylib" >&2

COPYFILE_DISABLE=1 tar -czf "$OUT" -C "$W/pack" "$top"
