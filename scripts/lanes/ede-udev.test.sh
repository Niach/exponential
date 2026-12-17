#!/bin/sh
# ede-udev.sh (`bun run test:lanes`), in a private root with stand-ins for
# pkg-config and dpkg: nothing of the machine's packages is read.
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d "${TMPDIR:-/tmp}/exp-ede-udev-test.XXXXXX")
trap 'rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }
# GNU mv only (`mv -T`): the backend is Linux's.
[ "$(uname)" = Linux ] || { echo "ok - skipped: Linux only"; exit 0; }

mkdir "$root/bin" "$root/usrlib"
cat > "$root/bin/pkg-config" <<'EOF'
#!/bin/sh
[ -e "$FAKE/dev-installed" ]
EOF
printf '#!/bin/sh\necho amd64\n' > "$root/bin/dpkg"
printf '#!/bin/sh\necho x86_64-linux-gnu\n' > "$root/bin/dpkg-architecture"
cat > "$root/bin/dpkg-query" <<'EOF'
#!/bin/sh
case "$*" in
  *libseat1:amd64) printf '0.8.0-1' ;;
  *libinput10:amd64) printf '1.25.0-1ubuntu3.7' ;;
  *libgbm1:amd64) cat "$FAKE/gbm" ;;
  *libdrm2:amd64) printf '1:2.4.125-1ubuntu0.1~24.04.2' ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$root"/bin/*
printf '25.2.8-0ubuntu0.24.04.5' > "$root/gbm"
for so in libseat.so.1 libinput.so.10 libgbm.so.1 libdrm.so.2; do : > "$root/usrlib/$so"; done
export FAKE="$root" PATH="$root/bin:$PATH" EDE_UDEV_ROOT="$root/cache" EDE_UDEV_LIBDIR="$root/usrlib"
unset PKG_CONFIG_PATH
run() { sh "$here/ede-udev.sh" "$@"; }

d=$(run)
[ -f "$d/gbm.pc" ] && [ "$(ls "$d" | tr '\n' ' ')" = "gbm.pc libdrm.pc libinput.pc libseat.pc " ] && ok "one .pc per library" || no "one .pc per library ($d)"
v=$(sed -n 's/^Version: //p' "$d/gbm.pc" "$d/libdrm.pc" "$d/libinput.pc" "$d/libseat.pc" | tr '\n' ' ')
[ "$v" = "25.2.8 2.4.125 1.25.0 0.8.0 " ] && ok "the installed packages' versions" || no "the installed packages' versions ($v)"
l=$(sed -n 's/^libdir=//p' "$d/libseat.pc")
[ "$(readlink "$l/libseat.so")" = "$root/usrlib/libseat.so.1" ] && [ "$(readlink "$l/libinput.so")" = "$root/usrlib/libinput.so.10" ] && ok "links to the runtime libraries, from where it ended up" || no "links to the runtime libraries ($l)"
[ "$(run sh -c 'echo "$PKG_CONFIG_PATH"')" = "$d" ] && [ "$(PKG_CONFIG_PATH=/mine run sh -c 'echo "$PKG_CONFIG_PATH"')" = "$d:/mine" ] && ok "the command gets it, before its own path" || no "the command gets it, before its own path"
run sh -c 'exit 7'; [ $? -eq 7 ] && ok "the command's exit" || no "the command's exit"

# Many at once: one directory, nothing half made left behind.
rm -rf "$root/cache"
pids=
for i in 1 2 3 4 5 6 7 8; do run > "$root/out.$i" & pids="$pids $!"; done
bad=0; for p in $pids; do wait "$p" || bad=1; done
[ $bad -eq 0 ] && [ "$(cat "$root"/out.* | sort -u)" = "$d" ] && [ "$(ls -A "$root/cache" | wc -l)" -eq 1 ] && ok "eight at once make one" || no "eight at once make one ($(ls -A "$root/cache"))"

# An upgraded library: a new directory, the old one as it was.
printf '25.3.0-1' > "$root/gbm"; e=$(run)
[ "$e" != "$d" ] && grep -q '^Version: 25.3.0$' "$e/gbm.pc" && grep -q '^Version: 25.2.8$' "$d/gbm.pc" && ok "an upgrade gets its own" || no "an upgrade gets its own"

rm "$root/usrlib/libseat.so.1"
err=$(run 2>&1); [ $? -ne 0 ] && case "$err" in *"install libseat1"*) true ;; *) false ;; esac && ok "a missing library is named" || no "a missing library is named ($err)"
touch "$root/dev-installed"
[ -z "$(run)" ] && [ -z "$(run sh -c 'echo "${PKG_CONFIG_PATH-}"')" ] && ok "the real -dev packages: nothing added" || no "the real -dev packages: nothing added"

[ $fails -eq 0 ] || { echo "$fails failed"; exit 1; }
