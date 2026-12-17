#!/usr/bin/env bash
# #EXP-2827 (option 1b): the SIGNED epoch-2 candidate on a throwaway hosted
# Mac (`check-desktop-macos.yml` (jobs `tcc-epoch-*`, dispatch only) job `candidate`; it downloads the candidate's
# DMGs into candidate/, candidate2/ and staging/). Proves with our real
# Developer ID chain what proof.sh proves with stand-ins: the requirement it
# carries, that TCC keeps a grant to it away from older releases, the app's
# own once-only reset, and the updater from OLD_VERSION and between two
# epoch-2 builds. Needs EXP_DISPOSABLE_MAC=1; edits the system TCC.db.
set -euo pipefail
[ "${EXP_DISPOSABLE_MAC:-}" = 1 ] || { echo "candidate.sh: not a throwaway Mac"; exit 2; }
REPO="${GITHUB_WORKSPACE:?}"; WORK="$1"; mkdir -p "$WORK"
ok() { echo "PROOF ok: $*"; }
fail() { echo "PROOF FAILED: $*"; exit 1; }
mount_copy() { # <dmg> <dest dir>
  local m; m="$(mktemp -d)"; hdiutil attach -quiet -nobrowse -readonly -mountpoint "$m" "$1"
  mkdir -p "$2"; cp -R "$m"/*.app "$2/"; hdiutil detach -quiet "$m"
}
mount_copy "$REPO/candidate/Exponential-production.dmg" "$WORK/cand"
mount_copy "$REPO/candidate2/Exponential-production.dmg" "$WORK/cand2"
mount_copy "$REPO/staging/Exponential-staging.dmg" "$WORK/staging"
curl -fsSL -o "$WORK/old.dmg" "https://github.com/Niach/exponential/releases/download/desktop-v${OLD_VERSION}/Exponential-production.dmg"
curl -fsSL -o "$WORK/older.dmg" "https://github.com/Niach/exponential/releases/download/desktop-v0.14.150/Exponential-production.dmg"
mount_copy "$WORK/old.dmg" "$WORK/old"; mount_copy "$WORK/older.dmg" "$WORK/older"
APP="$WORK/cand/Exponential.app"
codesign -d -r- "$APP" 2>&1 | sed -n 's/^designated => //p' > "$WORK/new.req"
cat "$WORK/new.req"
grep -qE 'info ?\[ExpTccEpoch\] = "?2"?' "$WORK/new.req" && grep -q 'anchor apple generic' "$WORK/new.req" && grep -q 'V6W7BVCSM8' "$WORK/new.req" \
  || fail "the candidate's requirement is not the epoch's"
ok "the candidate carries the epoch's requirement on our Developer ID chain"
codesign -d -r- "$WORK/staging/Exponential (staging).app" 2>&1 | grep -q 'at.exponential.desktop.staging".*ExpTccEpoch' \
  && ok "staging carries its own id with the same epoch" || fail "staging's requirement"
spctl --assess --type execute "$APP" && ok "Gatekeeper accepts the notarised candidate" || fail "Gatekeeper refused the candidate"
codesign --verify --strict -R "$WORK/new.req" "$WORK/cand2/Exponential.app" && ok "a second epoch-2 build meets it" || fail "the second build fails it"
for old in old older; do
  codesign --verify --strict -R "$WORK/new.req" "$WORK/$old/Exponential.app" 2>/dev/null && fail "$old meets the new requirement" || ok "$old fails the new requirement"
done
# --- TCC with the real app ----------------------------------------------------
# The app runs `$SHELL -lic` at start (eagent::spawn::resolve_login_path): a
# stand-in shell started that way reports what macOS lets the APP do (its
# responsible process), as #EXP-2827's check did.
BUNDLE_ID=at.exponential.desktop
DB="/Library/Application Support/com.apple.TCC/TCC.db"
swiftc -O "$REPO/apps/desktop/scripts/tcc-epoch-proof/standin.swift" -o "$WORK/probe-shell"
grant() { # <service> <requirement file>
  csreq -r "$2" -b "$WORK/grant.csreq"
  local hex; hex="$(xxd -p "$WORK/grant.csreq" | tr -d '\n')"
  sudo sqlite3 "$DB" "DELETE FROM access WHERE service='$1' AND client='$BUNDLE_ID';
    INSERT INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, flags, last_modified)
    VALUES ('$1', '$BUNDLE_ID', 0, 2, 4, 1, X'$hex', 0, CAST(strftime('%s','now') AS INTEGER));"
}
rows() { sudo sqlite3 "$DB" "SELECT count(*) FROM access WHERE client='$BUNDLE_ID' AND service IN ('kTCCServiceScreenCapture','kTCCServiceAccessibility');"; }
show_rows() { # <label>: each row's service, auth value and the requirement it stores
  echo "grant rows ($1):"
  local service auth hex
  while IFS='|' read -r service auth hex; do
    [ -n "$service" ] || continue
    printf '%s' "$hex" | xxd -r -p > "$WORK/row.csreq"
    echo "  $service auth_value=$auth requirement: $(csreq -r "$WORK/row.csreq" -t 2>&1 | tr '\n' ' ')"
  done < <(sudo sqlite3 "$DB" "SELECT service, auth_value, hex(csreq) FROM access WHERE client='$BUNDLE_ID' AND service IN ('kTCCServiceScreenCapture','kTCCServiceAccessibility') ORDER BY service;")
  [ "$(rows)" != 0 ] || echo "  (none)"
}
# What tccd answered the APP itself since <start>, for Accessibility and
# Screen Recording only. At every start the app preflights
# `AXIsProcessTrusted() || CGPreflightScreenCaptureAccess()`
# (`tcc_epoch::holds_either`): Screen Recording is asked only when
# Accessibility answered no, so (b) measures each service in its own start.
# Prints one line per answer: "<service> authValue=<n> responsible=<path>".
tcc_answers() { # <log start, "YYYY-MM-DD HH:MM:SS"> <app path>
  sudo log show --start "$1" --style compact --info --debug --predicate 'process == "tccd"' 2>/dev/null > "$WORK/tccd.log" || true
  echo "tccd lines since $1: $(wc -l < "$WORK/tccd.log" | tr -d ' ')" >&2
  # tccd (macOS 26, read on the hosted runner, run 49961390377) logs one line
  # per decision: "Handling access request to <service>, from Sub:{…}Resp:
  # {TCCDProcess: … binary_path=<the responsible executable>}, ReqResult(Auth
  # Right: Allowed|Denied …". Only decisions whose RESPONSIBLE process is the
  # candidate count. Allowed = authValue=2, Denied = authValue=0, else ?.
  awk -v app="$2/Contents/MacOS/" '
    !/Handling access request to kTCCService(Accessibility|ScreenCapture),/ { next }
    {
      match($0, /kTCCService[A-Za-z]+/); svc = substr($0, RSTART, RLENGTH)
      if (!match($0, /Resp:\{[^}]*\}/) || !index(substr($0, RSTART, RLENGTH), app)) next
      right = "?"; if (match($0, /Auth Right: [^,)]*\)?/)) right = substr($0, RSTART + 12, RLENGTH - 12)
      value = right ~ /^Allowed/ ? "authValue=2" : right ~ /^Denied/ ? "authValue=0" : "authValue=?"
      print svc, value, "(" right ")"
    }
  ' "$WORK/tccd.log"
}
ask() { # <app> → the probe's line (the app is quit after it answered)
  rm -f "$WORK/out.txt"
  open -n --env "SHELL=$WORK/probe-shell" --env "STANDIN_OUT=$WORK/out.txt" "$1"
  for _ in $(seq 1 60); do [ -s "$WORK/out.txt" ] && break; sleep 1; done
  pkill -f "$1/Contents/MacOS/exp-desktop" || true
  sleep 2
  cat "$WORK/out.txt" 2>/dev/null || echo "no answer"
}
cat_req() { echo "requirement compared ($1): $(cat "$2")"; }
codesign -d -r- "$WORK/old/Exponential.app" 2>&1 | sed -n 's/^designated => //p' > "$WORK/old.req"

# (a) 0.14.x granted, the candidate started: it resets once, the old grant is gone.
cat_req "the candidate's own, new" "$WORK/new.req"
cat_req "0.14.x, old" "$WORK/old.req"
grant kTCCServiceScreenCapture "$WORK/old.req"; grant kTCCServiceAccessibility "$WORK/old.req"
show_rows "the old requirement written"
answer="$(ask "$WORK/old/Exponential.app")"
echo "old with its grant: $answer"
# 0.14.x predates #300: its login shell still runs under the app's
# responsibility, so the stand-in reads the app's grants (this gives (b)'s
# "old is refused" its meaning).
[ "$answer" = "accessibility=true screen=true" ] && ok "(a) the stand-in reads an old release's grants" || fail "(a) old with its grant: \"$answer\""
echo "candidate, first start: $(ask "$APP")"
show_rows "after the candidate's first start"
[ "$(rows)" = 0 ] && ok "(a) the candidate's first start reset both grants" || fail "(a) grants left after the first start"
# The real app's own check, with codesign, ditto and tccutil started through
# the disclaiming wrapper (#300): the stand-in job runs them plainly, so only
# this build shows the disclaimed form works.
LOGS="$HOME/Library/Application Support/at.exponential/logs"
grep -rq 'the permission canary read OldAccepted' "$LOGS" 2>/dev/null \
  && ok "(a) the real app's own check (disclaimed codesign/ditto) read the old row as accepted" \
  || fail "(a) the real app's own check did not read the old row as accepted (see its log)"
grep -rq 'permissions reset: the stored grant accepted older builds' "$LOGS" 2>/dev/null \
  && ok "(a) the reset (disclaimed tccutil) ran and logged once" || fail "(a) the reset's log line is missing"
grep -rh 'the permission check took' "$LOGS" 2>/dev/null | tail -2
grant kTCCServiceScreenCapture "$WORK/new.req"; grant kTCCServiceAccessibility "$WORK/new.req"
show_rows "the new requirement written"
echo "candidate, second start: $(ask "$APP")"
show_rows "after the candidate's second start"
[ "$(rows)" = 2 ] && ok "(a) the second start does not reset again" || fail "(a) the second start reset again"
grep -rq 'the permission canary read OldRefused' "$LOGS" 2>/dev/null \
  && ok "(a) the second start's own check read the new row as refused" || fail "(a) the second start's check did not read refused"

# (b) a grant under the new requirement: the candidate yes, older releases no.
mkdir -p "$WORK/elsewhere" && cp -R "$WORK/old/Exponential.app" "$WORK/elsewhere/"
# Since #300 the app starts its login shell DISCLAIMED (eagent::spawn,
# resolve_login_path), so the stand-in shell answers for itself, not for the
# candidate: it must read false/false. Whether TCC grants the candidate is
# read from tccd's own answers to the app (tcc_answers), one service per start.
granted() { # <service> <label>: the candidate's start answered by tccd for <service>, every answer 2
  local since answer values
  since="$(date '+%Y-%m-%d %H:%M:%S')"; sleep 1
  answer="$(ask "$APP")"
  echo "(b) $2: the candidate's login shell answered: $answer"
  [ "$answer" = "accessibility=false screen=false" ] \
    && ok "(b) $2: the candidate's login shell runs without the app's grants (#300)" \
    || fail "(b) $2: the candidate's login shell answered \"$answer\", not false/false"
  tcc_answers "$since" "$APP" > "$WORK/answers.txt"
  cat "$WORK/answers.txt"
  values="$(awk -v s="$1" '$1 == s { print $2 }' "$WORK/answers.txt" | sort -u | tr '\n' ' ')"
  if [ -z "$values" ]; then
    echo "tccd decisions in that start:"; grep -E 'Handling access request|AUTHREQ_CTX|AUTHREQ_RESULT' "$WORK/tccd.log" | tail -60 || true
    fail "(b) $2: cannot tell: no tccd answer for $1 attributed to the candidate in the log"
  fi
  [ "$values" = "authValue=2 " ] && ok "(b) $2: tccd granted the candidate $1 under the new row" \
    || fail "(b) $2: tccd answered the candidate $1 with: $values"
}
cat_req "the new row's" "$WORK/new.req"
show_rows "before (b), both new rows"
granted kTCCServiceAccessibility "both rows"
# Screen Recording alone: Accessibility answers no, so the start reaches the
# Screen Recording preflight.
sudo sqlite3 "$DB" "DELETE FROM access WHERE service='kTCCServiceAccessibility' AND client='$BUNDLE_ID';"
show_rows "Screen Recording's new row alone"
granted kTCCServiceScreenCapture "the Screen Recording row alone"
grant kTCCServiceAccessibility "$WORK/new.req"
show_rows "both new rows again, for the older releases"
for old in elsewhere older; do
  answer="$(ask "$WORK/$old/Exponential.app")"
  echo "(b) $old answered: $answer"
  [ "$answer" = "accessibility=false screen=false" ] && ok "(b) $old is refused" || fail "(b) $old: \"$answer\", not refused"
done

# The canary under our Developer ID: copied out of the candidate, started
# disclaimed, under a row of the OLD requirement (accepted) and of the NEW one
# (refused).
clang -O2 -o "$WORK/disclaim_run" "$REPO/apps/desktop/scripts/tcc-epoch-proof/disclaim_run.c"
CANARY_COPY="$(mktemp -d)/ExpTccCanary.app"
ditto "$APP/Contents/Helpers/ExpTccCanary.app" "$CANARY_COPY"
codesign -d --entitlements - --xml "$CANARY_COPY" 2>/dev/null | grep -q . && fail "the canary carries entitlements" || ok "the canary carries no entitlements"
codesign --verify --strict -R "$WORK/old.req" "$CANARY_COPY" && ok "the canary meets the older requirement" || fail "the canary fails the older requirement"
canary_reads() { "$WORK/disclaim_run" "$CANARY_COPY/Contents/MacOS/exp-tcc-canary" </dev/null | tail -1; }
grant kTCCServiceScreenCapture "$WORK/old.req"; grant kTCCServiceAccessibility "$WORK/old.req"
sudo killall tccd 2>/dev/null || true; killall tccd 2>/dev/null || true; sleep 3
show_rows "the old requirement written for the canary"
answer="$(canary_reads)"; echo "canary, old row: $answer"
echo "$answer" | grep -q 'accessibility=true screen=true' && ok "the canary reads an old row as accepted" || fail "the canary misread an old row"
grant kTCCServiceScreenCapture "$WORK/new.req"; grant kTCCServiceAccessibility "$WORK/new.req"
sudo killall tccd 2>/dev/null || true; killall tccd 2>/dev/null || true; sleep 3
show_rows "the new requirement written for the canary"
answer="$(canary_reads)"; echo "canary, new row: $answer"
echo "$answer" | grep -q 'accessibility=false screen=false' && ok "the canary reads a new row as refused" || fail "the canary misread a new row"

# (c) the updater: OLD_VERSION → candidate, candidate → candidate2 (cargo
# test in the workflow's next step reads these).
mkdir -p "$WORK/installed" && cp -R "$WORK/old/Exponential.app" "$WORK/installed/"
echo "$WORK/installed/Exponential.app" > "$WORK/bundle.path"
echo "$REPO/candidate/Exponential-production.dmg" > "$WORK/first.dmg"
echo "$REPO/candidate2/Exponential-production.dmg" > "$WORK/second.dmg"
cp "$WORK/new.req" "$WORK/new.req.keep"
