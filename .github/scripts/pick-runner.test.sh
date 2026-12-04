#!/usr/bin/env bash
# The dry run of pick-runner.yml's `pick` step: its own script, extracted from
# the workflow, against a stub `gh` serving canned API replies (no network, no
# token). Also checks that a merge-train run of test.yml starts no Mac leg.
# Runs in test.yml's `actionlint` job.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
wf="$root/.github/workflows/pick-runner.yml"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
bad=0
fail() { echo "::error::$1"; bad=1; }

# The step's `run: |` block, de-indented.
awk '/^        run: \|$/ { on = 1; next } on && /^          / { print substr($0, 11); next } on && NF { exit }' "$wf" >"$tmp/pick.sh"
grep -q 'mac=' "$tmp/pick.sh" || { echo "::error::no pick step in $wf"; exit 1; }

# The stub: `gh api <url> [-q <filter>]` = jq over $FIXTURES/{runners,runs-queued,runs-in_progress,jobs-<id>}.json.
mkdir "$tmp/bin"
cat >"$tmp/bin/gh" <<'EOF'
#!/usr/bin/env bash
url="$2"; filter=.
[ "${3:-}" = -q ] && filter="$4"
case "$url" in
  */actions/runners*) f=runners ;;
  *status=queued*) f=runs-queued ;;
  *status=in_progress*) f=runs-in_progress ;;
  */jobs*) f="jobs-$(sed -E 's#.*/runs/([0-9]+)/jobs.*#\1#' <<<"$url")" ;;
esac
[ -f "$FIXTURES/$f.json" ] || exit 1
jq -r "$filter" "$FIXTURES/$f.json"
EOF
chmod +x "$tmp/bin/gh"

runner() { jq -nc --arg l "$1" --arg s "$2" --argjson b "$3" '{status: $s, busy: $b, labels: [{name: "self-hosted"}, {name: $l}]}'; }
job() { jq -nc --arg l "$1" --arg s "$2" '{status: $s, labels: ["self-hosted", $l]}'; }

# scenario <name> <expected linux> <expected mac> <runners...> -- <queued jobs, one run each...>
scenario() {
  local name="$1" want_linux="$2" want_mac="$3"; shift 3
  local fx="$tmp/$name" rs=() id=100 ids=()
  mkdir -p "$fx"
  while [ $# -gt 0 ] && [ "$1" != -- ]; do rs+=("$(runner $1)"); shift; done
  [ $# -gt 0 ] && shift
  printf '%s\n' "${rs[@]+"${rs[@]}"}" | jq -s '{runners: .}' >"$fx/runners.json"
  while [ $# -gt 0 ]; do
    id=$((id + 1)); ids+=("$id")
    job $1 | jq -s '{jobs: .}' >"$fx/jobs-$id.json"; shift
  done
  printf '%s\n' "${ids[@]+"${ids[@]}"}" | jq -R 'select(length > 0) | {id: tonumber}' | jq -s '{workflow_runs: .}' >"$fx/runs-in_progress.json"
  echo '{"workflow_runs":[]}' >"$fx/runs-queued.json"
  : >"$fx/out"
  PATH="$tmp/bin:$PATH" FIXTURES="$fx" GITHUB_OUTPUT="$fx/out" GITHUB_REPOSITORY=Niach/exponential GH_TOKEN="${STUB_TOKEN-stub}" \
    LINUX_SELF_HOSTED="${LINUX_SELF_HOSTED:-true}" LINUX_FALLBACK=ubuntu-latest MAC_FALLBACK=xcode-27 LINUX_OVERFLOW=2 MAC_OVERFLOW=1 RELEASE="${RELEASE:-false}" \
    bash "$tmp/pick.sh" >"$fx/log" 2>&1 || { cat "$fx/log"; fail "$name: the step failed"; return; }
  local linux mac
  linux="$(sed -n 's/^linux=//p' "$fx/out")"; mac="$(sed -n 's/^mac=//p' "$fx/out")"
  if [ "$linux" = "$want_linux" ] && [ "$mac" = "$want_mac" ]; then
    echo "ok  $name: linux=$linux mac=$mac"
  else
    cat "$fx/log"; fail "$name: linux=$linux mac=$mac, want linux=$want_linux mac=$want_mac"
  fi
}

SL='["self-hosted","exp-linux"]'; SM='["self-hosted","exp-mac"]'; HL='"ubuntu-latest"'; HM='"xcode-27"'
L="exp-linux online false"; LB="exp-linux online true"; M="exp-mac online false"; MB="exp-mac online true"; MOFF="exp-mac offline false"

scenario idle-machines "$SL" "$SM" "$L" "$L" "$M" "$M" --
scenario macs-offline "$SL" "$HM" "$L" "$L" "$MOFF" "$MOFF" --
# Today's numbers (2026-11-30): both Macs busy, 13 Mac jobs waiting.
thirteen=(); for _ in $(seq 13); do thirteen+=("exp-mac queued"); done
scenario macs-busy-13-waiting "$SL" "$HM" "$L" "$L" "$MB" "$MB" -- "${thirteen[@]}"
scenario macs-busy-3-waiting "$SL" "$HM" "$L" "$L" "$MB" "$MB" -- "exp-mac queued" "exp-mac queued" "exp-mac queued"
scenario macs-busy-2-waiting "$SL" "$SM" "$L" "$L" "$MB" "$MB" -- "exp-mac queued" "exp-mac queued"
scenario one-mac-idle-3-waiting "$SL" "$SM" "$L" "$L" "$M" "$MB" -- "exp-mac queued" "exp-mac queued" "exp-mac queued"
scenario one-mac-online-2-waiting "$SL" "$HM" "$L" "$L" "$MB" "$MOFF" -- "exp-mac queued" "exp-mac queued"
scenario running-jobs-dont-count "$SL" "$SM" "$L" "$L" "$MB" "$MB" -- "exp-mac in_progress" "exp-mac in_progress" "exp-mac in_progress"
scenario mint-busy-5-waiting "$HL" "$SM" "$LB" "$LB" "$M" "$M" -- "exp-linux queued" "exp-linux queued" "exp-linux queued" "exp-linux queued" "exp-linux queued"
scenario mint-busy-4-waiting "$SL" "$SM" "$LB" "$LB" "$M" "$M" -- "exp-linux queued" "exp-linux queued" "exp-linux queued" "exp-linux queued"
RELEASE=true scenario release-ref "$HL" "$HM" "$L" "$L" "$M" "$M" --
# #EXP-2377: the default, no GitHub runners on the Mint even when one is online.
LINUX_SELF_HOSTED=false scenario linux-self-hosted-off "$HL" "$SM" "$L" "$L" "$M" "$M" --
STUB_TOKEN= scenario no-token "$HL" "$HM" "$L" "$L" "$M" "$M" --

# The jobs API failing = no overflow, never a failed pick.
fx="$tmp/macs-busy-13-waiting"; rm "$fx"/jobs-101.json
: >"$fx/out"
PATH="$tmp/bin:$PATH" FIXTURES="$fx" GITHUB_OUTPUT="$fx/out" GITHUB_REPOSITORY=Niach/exponential GH_TOKEN=stub \
  LINUX_SELF_HOSTED=true LINUX_FALLBACK=ubuntu-latest MAC_FALLBACK=xcode-27 LINUX_OVERFLOW=2 MAC_OVERFLOW=1 RELEASE=false bash "$tmp/pick.sh" >/dev/null 2>&1
[ "$(sed -n 's/^mac=//p' "$fx/out")" = "$SM" ] && echo "ok  api-error: no overflow" || fail "api-error: want mac=$SM"

# A merge-train run (`changes.train`) starts no Mac leg (#FEED-221).
for leg in ios-core ios-app ios-runner eui-swift eui-swift-info; do
  cond="$(awk -v j="  $leg:" '$0 == j { on = 1; next } on && /^    if: / { sub(/^    if: /, ""); print; exit } on && /^  [a-z]/ { exit }' "$root/.github/workflows/test.yml")"
  if grep -qF "needs.changes.outputs.train != 'true'" <<<"$cond"; then echo "ok  test.yml $leg skips train runs"; else fail "test.yml $leg runs on merge-train runs: $cond"; fi
done

[ "$bad" = 0 ] && echo "pick-runner dry run: ok"
exit "$bad"
