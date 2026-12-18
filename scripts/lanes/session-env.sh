# Sourced by lane.sh. A lane job never reaches the person's desktop session.
#
# 2026-12-18: a session's `cargo test` started a development build of the
# daemon with the inherited display variables and raised an "Allow" prompt on
# Danny's screen (00:01Z); other sessions' test binaries reached his
# compositor and were refused at 00:24, 01:25 and 03:08-03:13Z. The rule is no
# test prompts in the person's session, and it must not depend on every session
# remembering it: lane.sh starts EVERY job without the variables that lead to
# the person's display, session bus, audio or eDE. On Linux the job also gets
# a private, empty XDG_RUNTIME_DIR: Wayland clients fall back to
# $XDG_RUNTIME_DIR/wayland-0 and D-Bus to $XDG_RUNTIME_DIR/bus, so unsetting
# WAYLAND_DISPLAY and DBUS_SESSION_BUS_ADDRESS alone would not be enough.
#
# A job that truly needs a display starts its own nested or headless
# compositor (or Xvfb) and sets the variables for it itself
# (scripts/lanes/capture.sh, packages/shots/src/desktop-xvfb.ts).
#
# This guards against ACCIDENTS, it is no sandbox: a job runs as the same
# user and can still open /run/user/$UID/wayland-0 or …/bus by absolute path.
#
# lane.sh unsets them only on the job's command line (`env -u …`), after
# its own `systemd-run --user`, which needs the session bus to reach the
# person's user manager.

# Exact names.
SESSION_ENV_NAMES='DISPLAY XAUTHORITY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS
AT_SPI_BUS_ADDRESS PIPEWIRE_REMOTE PIPEWIRE_RUNTIME_DIR PULSE_SERVER PULSE_RUNTIME_PATH
SWAYSOCK I3SOCK HYPRLAND_INSTANCE_SIGNATURE XDG_CURRENT_DESKTOP XDG_SESSION_TYPE
XDG_SESSION_ID XDG_SESSION_DESKTOP XDG_SEAT XDG_VTNR DESKTOP_SESSION GNOME_KEYRING_CONTROL
EXPONENTIAL_DESKTOP_SOCKET'
# The person's agents: a confirm-on-use ssh key (`ssh-add -c`, gcr) or
# gpg-agent's pinentry asks on the person's screen whatever the job's DISPLAY,
# and a job could sign as them unasked. Git dependencies go over https.
# LANE_KEEP_AGENTS=1 keeps them for a job that really needs them.
[ "${LANE_KEEP_AGENTS:-0}" = 1 ] || SESSION_ENV_NAMES="$SESSION_ENV_NAMES SSH_AUTH_SOCK SSH_AGENT_PID GPG_AGENT_INFO"
# Prefixes: eDE's own (sockets, fds, tokens) and Computer Use's socket + token.
SESSION_ENV_PREFIXES='EDE_ EXP_COMPUTER_'

# The names in this environment that a job must not see, one per line.
session_env_names() {
  for n in $SESSION_ENV_NAMES; do
    eval "[ -n \"\${$n+x}\" ]" && echo "$n"
  done
  # ENVIRON's keys: exact names, never a line of a multi-line value.
  awk 'BEGIN { for (k in ENVIRON) print k }' | while IFS= read -r n; do
    for p in $SESSION_ENV_PREFIXES; do
      case "$n" in "$p"*) echo "$n" ;; esac
    done
  done
}

# A private runtime dir for the job (Linux only), printed; empty when none.
session_env_runtime_dir() {
  [ "$(uname -s)" = Linux ] || return 0
  d=$(mktemp -d "${TMPDIR:-/tmp}/exp-lane-run.XXXXXX") || return 1
  chmod 700 "$d" && echo "$d"
}
