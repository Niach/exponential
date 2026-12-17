#!/usr/bin/env bash
# Dry run of desktop-release-files.sh: which file sets may become a release.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/desktop-release-files.sh"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
unset GITHUB_OUTPUT GITHUB_STEP_SUMMARY
L=Exponential-production-x86_64.AppImage W=Exponential-production-x86_64-windows.exe M=Exponential-production.dmg Z=exp-desktop-production.zip
bad=0
# expect <ok|stop> <name> <hold text or -> <file>…   (an `empty:` prefix = a 0-byte file)
expect() {
  local want="$1" name="$2" hold="$3" got=ok out f; shift 3
  rm -rf "$tmp/dist" "$tmp/hold"; mkdir "$tmp/dist"
  [ "$hold" = - ] || printf '%b' "$hold" >"$tmp/hold"
  for f in "$@"; do case "$f" in empty:*) : >"$tmp/dist/${f#empty:}" ;; *) echo x >"$tmp/dist/$f" ;; esac; done
  out="$(bash "$script" check "$tmp/dist" "$tmp/hold" 2>&1)" || got=stop
  if [ "$got" = "$want" ]; then echo "ok: $name ($got) ${out}"; else echo "FAIL: $name: wanted $want, got $got: $out"; bad=1; fi
}
HOLD='# comment\nreason: The macOS build follows separately.\nmacos-version: 0.14.210\n'
expect ok   "no hold, all files"            - "$L" "$M" "$W"
expect ok   "no hold, .exe still building"  - "$L" "$M"
expect ok   "no hold, ad-hoc mac zip"       - "$L" "$Z"
expect stop "no hold, no macOS"             - "$L" "$W"
expect stop "no hold, empty .dmg"           - "$L" "$W" "empty:$M"
expect stop "no hold, no Linux"             - "$M" "$W"
expect ok   "hold, no macOS"                "$HOLD" "$L" "$W"
expect stop "hold, a .dmg"                  "$HOLD" "$L" "$W" "$M"
expect stop "hold, an empty .dmg"           "$HOLD" "$L" "$W" "empty:$M"
expect stop "hold, a mac zip"               "$HOLD" "$L" "$W" "$Z"
expect stop "hold, no Windows"              "$HOLD" "$L"
expect stop "hold, no Linux"                "$HOLD" "$W"
expect stop "empty hold file, no macOS"     '' "$L" "$W"
expect stop "empty hold file, all files"    '' "$L" "$W" "$M"
expect stop "hold without a reason"         'reason:   \nmacos-version: 0.14.210\n' "$L" "$W"
expect stop "hold without a version"        'reason: later\n' "$L" "$W"
expect stop "only a comment"                '# reason: later\n' "$L" "$W"

# What the workflow reads: outputs and the run summary.
printf '%b' "$HOLD" >"$tmp/hold"
GITHUB_OUTPUT="$tmp/out" GITHUB_STEP_SUMMARY="$tmp/sum" bash "$script" hold "$tmp/hold" >/dev/null
grep -qx 'held=true' "$tmp/out" && grep -q '^note=.*stays on 0.14.210' "$tmp/out" && grep -q 'stays on 0.14.210' "$tmp/sum" \
  || { echo "FAIL: outputs of a held release"; bad=1; }
GITHUB_OUTPUT="$tmp/out2" GITHUB_STEP_SUMMARY="$tmp/sum2" bash "$script" hold "$tmp/none" >/dev/null
[ "$(cat "$tmp/out2")" = $'held=false\nnote=' ] && [ ! -e "$tmp/sum2" ] || { echo "FAIL: outputs without a hold"; bad=1; }
[ "$bad" = 0 ] && echo "desktop release files: ok"
exit "$bad"
