#!/bin/bash
# run.sh <built products> <simulator udid> <out folder> [test…]: runs the
# tests against server.sh (start this inside it). Without names: every one the
# build has, the first three first. Exit 1 when one fails.
#   RUN_TESTS  names, when none are given    RUN_LOOK  light | dark
#   RUN_TEXT   a text size category
set -uo pipefail
B=$1 U=$2 O=$3; shift 3; mkdir -p "$O"
T=("$@"); if [ ${#T[@]} = 0 ]; then for t in ${RUN_TESTS:-}; do T+=("FileRunTests/$t"); done; fi
X=$(ls "$B"/Exponential_*.xctestrun | head -1)
has() { grep -rq "$1" "$B"/*/ExponentialUITests-Runner.app/PlugIns/ExponentialUITests.xctest; }
if [ ${#T[@]} = 0 ]; then
  if has FileRunTests; then T+=(FileRunTests/testOpen FileRunTests/testSignOutWhilePlaying FileRunTests/testSecondAccount FileRunTests/testSecondAccountNoKeys FileRunTests/testShareFile FileRunTests/testWalk FileRunTests/testDamaged FileRunTests/testOffline FileRunTests/testSignOut FileRunTests/testBackground FileRunTests/testKill FileRunTests/testLock FileRunTests/testViewer FileRunTests/testAnswer FileRunTests/testSharePicture FileRunTests/testSignOutWhileSharing FileRunTests/testMeasure); fi
  if has UploadRunTests; then T+=(UploadRunTests/testOneOfThree UploadRunTests/testOffline UploadRunTests/testSubIssue UploadRunTests/testShare); fi
fi
limit() { local n=$1; shift; perl -e 'alarm shift; exec @ARGV' "$n" "$@"; }
# 420 s from the test's own start (the tool may take minutes to get there),
# and 600 s for getting there. What was stopped leaves no app behind.
timed() {
  perl -e '
    my $log = shift; my $pid = fork // die; if (!$pid) { exec @ARGV or exit 127 }
    my ($at, $begun) = (time, 0); use POSIX ":sys_wait_h";
    while (waitpid($pid, WNOHANG) == 0) {
      if (!$begun && open(my $f, "<", $log)) { while (<$f>) { if (/Start Test at/) { $begun = time; last } } }
      if ($begun ? time - $begun > 420 : time - $at > 600) {
        print STDERR $begun ? "STOPPED: the test ran for 420 s\n" : "STOPPED: the test did not begin in 600 s\n";
        kill "TERM", $pid; sleep 5; kill "KILL", $pid; waitpid($pid, 0); exit 142 }
      select(undef, undef, undef, 0.5) }
    exit($? & 127 ? 128 + ($? & 127) : $? >> 8)' "$@"
  local e=$?; [ $e != 142 ] || xcrun simctl terminate "$U" at.exponential 2>/dev/null; return $e
}
xcrun simctl boot "$U" 2>/dev/null; limit 300 xcrun simctl bootstatus "$U" >/dev/null || { echo "the simulator did not start"; exit 8; }
xcrun simctl keychain "$U" add-root-cert "$RUN_DIR/tls.crt" || { echo "the certificate was not added"; exit 8; }
xcrun simctl status_bar "$U" override --time 9:41 --batteryState charged --batteryLevel 100 --wifiBars 3 --cellularBars 4
xcrun simctl addmedia "$U" "$MEDIA"/pick-3.jpg "$MEDIA"/pick-2.jpg "$MEDIA"/pick-1.jpg
big=$($PSQL -qAt -c "select string_agg(id::text, ',' order by size_bytes) from attachments where sealed and size_bytes > 40000000" 2>/dev/null)
bad=0
for t in "${T[@]}"; do
  o=$O/${t#*/}; n=2; while [ -e "$o" ]; do o=$O/${t#*/}-$n; n=$((n + 1)); done; mkdir -p "$o/dir"; echo ok > "$RUN_DIR/mode"; : > "$RUN_DIR/mode.log"; at=$SECONDS
  one() { timed "$RUN_DIR/${t#*/}.log" env ${RUN_LOOK:+TEST_RUNNER_EXP_APPEARANCE=$RUN_LOOK} ${RUN_TEXT:+TEST_RUNNER_RUN_TEXT=$RUN_TEXT} ${RUN_STORE:+TEST_RUNNER_RUN_STORE=1} TEST_RUNNER_RUN_OUT="$o" TEST_RUNNER_RUN_DIR="$o/dir" TEST_RUNNER_RUN_KEYS="$RUN_DIR/keys.json" TEST_RUNNER_RUN_MODE="$RUN_DIR/mode" TEST_RUNNER_RUN_BIG="$big" \
    TEST_RUNNER_RUN_CONTAINERS="$HOME/Library/Developer/CoreSimulator/Devices/$U/data/Containers/Data/Application" TEST_RUNNER_SNAPSHOT_INSTANCE_URL=https://localhost:5214 \
    xcodebuild test-without-building -xctestrun "$X" -destination "id=$U" -parallel-testing-enabled NO \
    -derivedDataPath "$RUN_DIR/results" -collect-test-diagnostics never -only-testing:"ExponentialUITests/$t" > "$RUN_DIR/${t#*/}.log" 2>&1; }
  one; e=$?
  # The simulator, not the app: once more, and said so.
  if [ $e != 0 ] && grep -qE "Failed to launch|Timed out while launching|crashed while preparing to run tests" "$RUN_DIR/${t#*/}.log"; then
    echo "== $t: the simulator didn't start the test, once more (the app $([ -e "$o/dir/log" ] && echo "HAD started" || echo "had not started"))"
    grep -E "crashed|Failed to launch|Timed out while launching" "$RUN_DIR/${t#*/}.log" | cut -c1-240 | sort -u | head -3; rm -rf "$o"; mkdir -p "$o/dir"; echo ok > "$RUN_DIR/mode"; one; e=$?
  fi
  [ $e = 0 ] || bad=1
  echo "== $t: exit $e, $((SECONDS - at)) s"; cat "$o/result.txt" 2>/dev/null; cat "$o/dir/log" 2>/dev/null; grep -E "^(stall|blocked)" "$o/dir/stalls" 2>/dev/null
  grep -E "^ +t = " "$RUN_DIR/${t#*/}.log" | cut -c1-200 > "$o/steps.txt"; cp "$RUN_DIR/mode.log" "$o/answers.txt"
  if [ $e != 0 ]; then
    echo "-- its last steps"; grep -E "^ +t = " "$RUN_DIR/${t#*/}.log" | cut -c1-170 | tail -12
    grep -E "TEST EXECUTE|Testing failed|Restarting after|crashed|Lost connection|^STOPPED" "$RUN_DIR/${t#*/}.log" | cut -c1-240 | sort -u | head -5
  fi
  # Also when the test passed.
  find "$HOME/Library/Logs/DiagnosticReports" -name "Exponential*.ips" -newer "$o/dir" -maxdepth 1 2>/dev/null | head -2 | while read -r c; do
    echo "-- $(basename "$c" | cut -d- -f1) ended: $(tail -n +2 "$c" | python3 -c 'import json,sys; r=json.load(sys.stdin); t=next((t for t in r["threads"] if t.get("triggered")), r["threads"][0]); print(r.get("exception",{}).get("type"), r.get("termination",{}).get("indicator"), [f.get("symbol") for f in t["frames"][:14]])')"
  done
  grep -E "error:" "$RUN_DIR/${t#*/}.log" | sed 's/^.*error: //' | cut -c1-240 | sort -u | head -5
done
echo ok > "$RUN_DIR/mode"
echo "== Issues of the run: title | how many | files | pictures in the text"
$PSQL -qAt -c "select i.title, count(*) over (partition by i.title), (select count(*) from attachments a where a.issue_id = i.id), regexp_count(coalesce(i.description, ''), '!\[') from issues i where i.title like 'Run %' order by 1"
echo "== Cards of the run: chat | kind | answered"
$PSQL -qAt -c "select s.title, m.card->>'kind', m.answered_at is not null from messages m join sessions s on s.id = m.root_id where s.title like '%front page' and m.card is not null order by 1"
echo "== Drafts left: $($PSQL -qAt -c "select count(*) from issue_drafts where title like 'Run %'")"
exit $bad
