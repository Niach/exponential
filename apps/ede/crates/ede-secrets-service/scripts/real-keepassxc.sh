#!/usr/bin/env bash
# #EDE-316: runs tests/real_keepassxc.rs against a REAL, isolated KeePassXC
# (2.8.0 measured). Never the person's: everything lives in a throwaway
# folder (own HOME, XDG folders, XDG_RUNTIME_DIR, TMPDIR), on a private
# session bus (dbus-run-session) and a private Xvfb display; the databases,
# their random passwords, the association keys and the passkey's key are
# made here and never printed. Only the PIDs this script started are
# stopped.
#
#   scripts/real-keepassxc.sh <the real_keepassxc test binary> [work folder]
#
# The binary: `cargo test -p ede-secrets-service --test real_keepassxc --no-run`.
# The work folder must have a short path: KeePassXC's browser socket lives
# under it and a unix socket path holds at most 107 bytes (`/tmp` fits;
# a deep folder answers EINVAL on connect).
set -euo pipefail
bin="$1"
base="${2:-${TMPDIR:-/tmp}}"
T="$(mktemp -d "$base/kpx.XXXXXX")"
umask 077
mkdir -p "$T"/{home,config/keepassxc,data,cache,run,tmp}
chmod 700 "$T/run"
rand() { head -c "$1" /dev/urandom | base64 | tr -d '\n'; }
b64url() { head -c "$1" /dev/urandom | base64 | tr '+/' '-_' | tr -d '=\n'; }
uuid() { head -c 16 /dev/urandom | base64 | tr -d '\n'; }
pw_work="$(rand 18)"
work_key="$(rand 32)"; home_key="$(rand 32)"
openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "$T/tmp/pk.pem" 2>/dev/null
pem="$(cat "$T/tmp/pk.pem")"; rm -f "$T/tmp/pk.pem"
s() { printf '<String><Key>%s</Key><Value>%s</Value></String>' "$1" "$2"; }
db_xml() { # name, association id, key, entries
  printf '<?xml version="1.0" encoding="utf-8" standalone="yes"?><KeePassFile><Meta><Generator>KeePassXC</Generator><DatabaseName>%s</DatabaseName><CustomData><Item><Key>KPXC_BROWSER_%s</Key><Value>%s</Value></Item></CustomData></Meta><Root><Group><UUID>%s</UUID><Name>Root</Name>%s</Group></Root></KeePassFile>' "$1" "$2" "$3" "$(uuid)" "$4"
}
login="<Entry><UUID>$(uuid)</UUID>$(s Title Forge)$(s UserName throwaway)$(s Password fake-1)$(s URL https://forge.example)</Entry>"
passkey="<Entry><UUID>$(uuid)</UUID>$(s Title Passkey)$(s UserName throwaway)$(s URL https://passkey.example)$(s KPEX_PASSKEY_USERNAME throwaway)$(s KPEX_PASSKEY_CREDENTIAL_ID "$(b64url 16)")$(s KPEX_PASSKEY_PRIVATE_KEY_PEM "$pem")$(s KPEX_PASSKEY_RELYING_PARTY passkey.example)$(s KPEX_PASSKEY_USER_HANDLE "$(b64url 16)")</Entry>"
bank="<Entry><UUID>$(uuid)</UUID>$(s Title Bank)$(s UserName throwaway)$(s Password fake-home)$(s URL https://bank.example)</Entry>"
db_xml Work ede-test "$work_key" "$login$passkey" > "$T/tmp/work.xml"
db_xml Home ede-home "$home_key" "$bank" > "$T/tmp/home.xml"
pw_home="$(rand 18)"
cli() { env -i HOME="$T/home" XDG_CONFIG_HOME="$T/config" TMPDIR="$T/tmp" LC_ALL=C PATH=/usr/bin:/bin keepassxc-cli "$@"; }
printf '%s\n%s\n' "$pw_work" "$pw_work" | cli import -q -p "$T/tmp/work.xml" "$T/data/Work.kdbx" >/dev/null
printf '%s\n%s\n' "$pw_home" "$pw_home" | cli import -q -p "$T/tmp/home.xml" "$T/data/Home.kdbx" >/dev/null
rm -f "$T/tmp/"*.xml
cat > "$T/config/keepassxc/keepassxc.ini" <<'INI'
[General]
ConfigVersion=2
SingleInstance=true
RememberLastDatabases=false
RememberLastKeyFiles=false
OpenPreviousDatabasesOnStartup=false
UpdateCheckMessageShown=true
[GUI]
CheckForUpdates=false
ShowTrayIcon=false
MinimizeOnStartup=false
[Browser]
Enabled=true
AlwaysAllowAccess=true
SearchInAllDatabases=false
AllowGetDatabaseEntriesRequest=true
INI
# A free private display.
d=90; while [ -e "/tmp/.X11-unix/X$d" ] || [ -e "/tmp/.X$d-lock" ]; do d=$((d+1)); done
Xvfb ":$d" -nolisten tcp -screen 0 1280x800x24 >/dev/null 2>&1 & xvfb=$!
cleanup() { kill "$xvfb" 2>/dev/null || true; wait "$xvfb" 2>/dev/null || true; rm -rf "$T"; }
trap cleanup EXIT
for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$d" ] && break; sleep 0.1; done
# A session bus that activates nothing (one empty service folder).
mkdir -p "$T/services"
cat > "$T/tmp/bus.conf" <<XML
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:dir=$T/run</listen><servicedir>$T/services</servicedir>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>
XML
inner="$T/tmp/inner.sh"
cat > "$inner" <<'SH'
set -eu
# Work unlocked; Home opened with a wrong password: it stays locked. The
# test brings the tabs to the front it needs (ctrl+Page_Down).
printf '%s\n%s\n' "$PW_WORK" "not-the-password" | keepassxc --pw-stdin "$T/data/Work.kdbx" "$T/data/Home.kdbx" >/dev/null 2>&1 &
kp=$!
unset PW_WORK
sock="$XDG_RUNTIME_DIR/app/org.keepassxc.KeePassXC/org.keepassxc.KeePassXC.BrowserServer"
for _ in $(seq 200); do [ -S "$sock" ] && break; sleep 0.1; done
sleep 3
status=0
KEEPASSXC_SOCKET="$sock" "$BIN" --ignored --nocapture --test-threads 1 || status=$?
kill "$kp" 2>/dev/null || true
wait "$kp" 2>/dev/null || true
exit $status
SH
env -i HOME="$T/home" XDG_CONFIG_HOME="$T/config" XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_RUNTIME_DIR="$T/run" TMPDIR="$T/tmp" \
  PATH=/usr/bin:/bin DISPLAY=":$d" KPX_DISPLAY=":$d" QT_QPA_PLATFORM=xcb T="$T" BIN="$bin" PW_WORK="$pw_work" \
  KPX_WORK_ID=ede-test KPX_WORK_KEY="$work_key" KPX_HOME_ID=ede-home KPX_HOME_KEY="$home_key" \
  dbus-run-session --config-file="$T/tmp/bus.conf" -- sh "$inner"
