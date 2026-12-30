#!/bin/sh
# Exponential CLI installer (EXP-403) — served at https://exponential.at/install.sh
#
#   curl -fsSL https://exponential.at/install.sh | sh
#   curl -fsSL https://exponential.at/install.sh | EXP_INSTANCE=https://issues.example.com sh
#
# ONE script for cloud and self-hosted: a self-hosted deployment ships only
# the web app (no marketing pages), so the script always lives on the cloud
# site and the target instance rides EXP_INSTANCE. EXP-1111: it installs the
# latest `cli-v*` release binary to ~/.local/bin/exponential
# (checksum-verified), turns CLI auto-update on, signs in (a terminal or
# not: the device code is printed and approved in any browser), then
# installs the daemon as a login/boot service so this machine shows up as a
# device, and ends with a summary.
#
# Environment:
#   EXP_INSTANCE        the instance URL (default: the cloud)
#   EXP_INSTALL_TOKEN   one-time expi_... token from the web's Add device
#                       dialog: signs in without any approval step
#   EXP_TOKEN           an existing expu_... API key (or session token)
#   EXP_DEVICE_LABEL    the name this machine gets in the Devices list
#   EXP_NO_DAEMON=1     skip the daemon service
#   EXP_NO_AUTOUPDATE=1 leave auto-update off
#   EXP_INSTALL_DIR     where the binary goes (default ~/.local/bin)
#   EXP_ARC=1           only answer your ARC from this machine (#EXP-2807): no
#                       Exponential account; pairs with the ARC app instead

set -eu

REPO="Niach/exponential"
INSTALL_DIR="${EXP_INSTALL_DIR:-$HOME/.local/bin}"
BIN_NAME="exponential"

say() { printf '%s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || fail "curl is required"

# --- Target detection (linux x86_64/aarch64, darwin arm64) -------------------
os=$(uname -s)
arch=$(uname -m)
case "$os" in
  Linux)
    case "$arch" in
      x86_64) target="x86_64-unknown-linux-gnu" ;;
      aarch64 | arm64) target="aarch64-unknown-linux-gnu" ;;
      *) fail "unsupported Linux architecture: $arch" ;;
    esac
    ;;
  Darwin)
    case "$arch" in
      arm64) target="aarch64-apple-darwin" ;;
      x86_64)
        # A Rosetta-translated shell on an M-series Mac reports x86_64; macOS
        # runs arm64 binaries regardless of the invoking shell's translation
        # state, so only a genuine Intel Mac is unsupported.
        if [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = "1" ]; then
          target="aarch64-apple-darwin"
        else
          fail "unsupported macOS architecture: $arch (Apple Silicon only)"
        fi
        ;;
      *) fail "unsupported macOS architecture: $arch (Apple Silicon only)" ;;
    esac
    ;;
  *) fail "unsupported OS: $os (Linux and macOS only)" ;;
esac

# --- Resolve the latest cli-v* release ---------------------------------------
say "Looking up the latest CLI release..."
releases_url="https://github.com/$REPO/releases/download"
# Our own server names it. api.github.com allows 60 requests an hour per network,
# too few for an office. GitHub's `releases/latest` is the desktop app's release.
version=$(curl -fsSL --max-time 15 https://app.exponential.at/api/version 2>/dev/null |
  sed -n 's/.*"cli": *{[^}]*"latest": *"\([0-9][0-9.]*\)".*/\1/p' | head -n 1) || version=""
tag=""
if [ -n "$version" ] && curl -fsSL "$releases_url/cli-v$version/SHA256SUMS.txt" 2>/dev/null |
  grep " $BIN_NAME-$target\$" >/dev/null; then
  tag="cli-v$version"
fi
if [ -z "$tag" ]; then
  # per_page=100 (the GitHub max): the list is shared with the desktop/android/
  # ios release trains, which must not bury the newest cli-v* entry.
  # Capture curl separately so an unreachable/rate-limited API is not reported
  # as "no release".
  releases=$(curl -fsSL "https://api.github.com/repos/$REPO/releases?per_page=100") ||
    fail "could not look up the latest version: asked app.exponential.at and api.github.com, got no usable answer. Nothing was installed. Check your connection and try again later."
  tag=$(printf '%s\n' "$releases" |
    grep -o '"tag_name": *"cli-v[^"]*"' |
    head -n 1 |
    sed 's/.*"\(cli-v[^"]*\)".*/\1/')
fi
[ -n "$tag" ] || fail "no cli-v* release found on github.com/$REPO"
say "Installing exponential ${tag#cli-v} for $target"

base="$releases_url/$tag"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fSL --progress-bar "$base/$BIN_NAME-$target" -o "$tmp/$BIN_NAME-$target" ||
  fail "download failed: $base/$BIN_NAME-$target"
curl -fsSL "$base/SHA256SUMS.txt" -o "$tmp/SHA256SUMS.txt" ||
  fail "download failed: $base/SHA256SUMS.txt"

# --- Verify ------------------------------------------------------------------
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$tmp" && grep " $BIN_NAME-$target\$" SHA256SUMS.txt | sha256sum -c - >/dev/null) ||
    fail "checksum verification failed"
elif command -v shasum >/dev/null 2>&1; then
  (cd "$tmp" && grep " $BIN_NAME-$target\$" SHA256SUMS.txt | shasum -a 256 -c - >/dev/null) ||
    fail "checksum verification failed"
else
  warn "no sha256 tool found — skipping checksum verification"
fi

# --- Install -----------------------------------------------------------------
mkdir -p "$INSTALL_DIR"
# The ARC app notes that it brought the binary; from here on it is the person's.
rm -f "$INSTALL_DIR/.exponential-from-arc"
install -m 755 "$tmp/$BIN_NAME-$target" "$INSTALL_DIR/$BIN_NAME"
say "Installed $INSTALL_DIR/$BIN_NAME"

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    warn "$INSTALL_DIR is not on your PATH"
    say "  add it with: export PATH=\"$INSTALL_DIR:\$PATH\""
    ;;
esac

# --- Auto-update (default on) ----------------------------------------------
# Set BEFORE the first command that would otherwise ask about it. A CLI
# without `--auto` must not abort the install (`set -eu`): warn and go on.
bin="$INSTALL_DIR/$BIN_NAME"
if [ "${EXP_NO_AUTOUPDATE:-}" = "1" ]; then
  autoupdate="off"
else
  autoupdate="on"
fi
if ! "$bin" update --auto "$autoupdate" >/dev/null 2>&1; then
  warn "could not turn auto-update $autoupdate — later: $bin update --auto $autoupdate"
  autoupdate="not set"
fi

# --- ARC only (#EXP-2807) --------------------------------------------------
# The same binary and daemon, under its second name `arcd`.
if [ "${EXP_ARC:-}" = "1" ]; then
  arcd="$INSTALL_DIR/arcd"
  if [ -L "$arcd" ] || [ ! -e "$arcd" ]; then
    ln -sfn "$bin" "$arcd"
  fi
  if "$bin" arc migrate --dry-run >/dev/null 2>&1; then
    # Moving a paired arcd stops it: the person's call, not the installer's.
    say "An older arcd on this machine is paired already. Bring its pairing over with:"
    say "  $bin arc migrate --dry-run   (what it does)"
    say "  $bin arc migrate"
    exit 0
  fi
  if ! "$bin" backends list 2>/dev/null | grep -q '[[:space:]]arc[[:space:]]'; then
    "$bin" arc pair </dev/null || fail "pairing failed — rerun: $bin arc pair"
  fi
  if [ "${EXP_NO_DAEMON:-}" != "1" ]; then
    "$bin" arc install </dev/null || warn "daemon install failed"
  fi
  say ""
  "$bin" arc doctor </dev/null || true
  exit 0
fi

# --- Sign in ---------------------------------------------------------------
# EXP_INSTANCE / EXP_INSTALL_TOKEN / EXP_TOKEN flow through the environment
# (never argv, so no token shows up in `ps`). Under `curl | sh` stdin is the
# script pipe, so an interactive login attaches to the controlling terminal;
# with none (CI, cloud-init, a provisioning run) the login still happens:
# it prints the device code and waits for the approval. The tty probe
# actually OPENS /dev/tty — a permission test alone passes in CI/cron where
# the open would fail with "no such device or address".
has_tty=0
( : < /dev/tty ) 2>/dev/null && has_tty=1

# A re-run keeps an existing sign-in — for the SAME instance only. `whoami`
# prints one "<email> on <instance url>" line per account, the URL normalized
# like `exponential login` does it (no trailing slash, https:// when
# schemeless); unset EXP_INSTANCE = the cloud.
signed_in=0
instance="${EXP_INSTANCE:-https://app.exponential.at}"
while [ "${instance%/}" != "$instance" ]; do instance="${instance%/}"; done
case "$instance" in
  http://*|https://*) ;;
  *) instance="https://$instance" ;;
esac
if [ -z "${EXP_INSTALL_TOKEN:-}" ] && [ -z "${EXP_TOKEN:-}" ]; then
  if who=$("$bin" whoami 2>/dev/null); then
    while IFS= read -r line; do
      case "$line" in
        *" on $instance") signed_in=1 ;;
      esac
    done <<WHOAMI
$who
WHOAMI
  fi
fi

if [ "$signed_in" = "1" ]; then
  say "Already signed in."
elif [ -n "${EXP_INSTALL_TOKEN:-}" ] || [ -n "${EXP_TOKEN:-}" ]; then
  "$bin" login </dev/null || fail "sign-in failed"
elif [ "$has_tty" = "1" ]; then
  "$bin" login </dev/tty || fail "sign-in failed — rerun: $bin login"
else
  say "No terminal attached: approve this device code from any browser."
  "$bin" login --no-browser </dev/null || fail "sign-in failed — rerun: $bin login"
fi

# --- Daemon (default on) ---------------------------------------------------
# The service registers this machine as a device (remote starts from the
# web, mobile and other CLIs) and starts at login/boot; on Linux it also
# enables lingering, or prints the one sudo line that does.
if [ "${EXP_NO_DAEMON:-}" = "1" ]; then
  daemon="skipped (EXP_NO_DAEMON=1; run \`$bin daemon install\` later)"
else
  if [ -n "${EXP_DEVICE_LABEL:-}" ]; then
    "$bin" daemon install --label "$EXP_DEVICE_LABEL" </dev/null || warn "daemon install failed"
  else
    "$bin" daemon install </dev/null || warn "daemon install failed"
  fi
  if "$bin" daemon status >/dev/null 2>&1; then
    daemon="running"
    # Its first register lands a moment after the process is up.
    tries=0
    while [ "$tries" -lt 10 ] && ! "$bin" devices 2>/dev/null | grep -q '(this machine)'; do
      sleep 1
      tries=$((tries + 1))
    done
  else
    daemon="NOT running (see \`$bin daemon status\`)"
  fi
fi

# --- Summary ---------------------------------------------------------------
account=$("$bin" whoami 2>/dev/null | head -n 1) || account=""
device=$("$bin" status 2>/dev/null | sed -n 's/^Device    //p' | head -n 1) || device=""
say ""
say "Exponential CLI ${tag#cli-v} is set up."
say "  Account:      ${account:-not signed in}"
say "  Device:       ${device:-unknown}"
say "  Daemon:       $daemon"
say "  Auto-update:  $autoupdate"
say ""
# The device readiness block (git, agent CLIs, computer use): the same rows
# every client shows for this machine. Informational: never fails the install.
"$bin" doctor </dev/null || true
say ""
say "Next: \`$BIN_NAME devices\` lists your machines; \`$BIN_NAME doctor\` re-checks this one."
