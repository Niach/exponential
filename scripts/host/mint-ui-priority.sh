#!/bin/sh
# #EXP-2555 (workstream 3): what mint needs from root so the desktop's UI
# wins the CPU and the disk against our own background work. Everything an
# app can do from user space is in the apps (the IDE's and eDE's UI threads
# via rtkit, their background threads at nice 10); this is the rest.
#
#   sudo scripts/host/mint-ui-priority.sh            # apply (idempotent)
#   sudo scripts/host/mint-ui-priority.sh --revert   # undo everything below
#   scripts/host/mint-ui-priority.sh --status        # show, no root needed
#
# Measured 2026-12-08 (read-only cpu.stat sampling, 610 s, load 7-10, 3.83
# of 32 cores busy on average):
#   - 80 % of the busy CPU was already in expbg.slice (CPUWeight=idle);
#   - the non-idle rest was ~0.8 cores: session-c2.scope 0.40 (already at
#     CPUWeight=1000 by PERF-4's session-.scope.d drop-in), system.slice 0.25
#     (7 docker containers ~0.03 of it, Xorg 0.01), session.slice 0.08,
#     app.slice 0.07;
#   - every NVMe runs the `none` scheduler and io.cost is off, so the
#     IOWeight=10 that expbg.slice and expci.slice ask for does nothing:
#     a build's or an agent's IO competes with the person's at full weight;
#   - and user@1000.service delegates only cpu, memory and pids: expbg.slice
#     (inside it) has no io.weight file at all, so its IOWeight=10 cannot
#     apply even with io.cost on.
# Deliberately NOT changed (measured, no reason): the governor/EPP (already
# intel_pstate powersave + balance_performance, the latency-friendly
# default; `performance` EPP would only raise idle power), autogroup (on, and
# without effect: every task sits in a cgroup with the cpu controller, so
# nice is cgroup-local already), session-.scope.d (PERF-4 already gives the
# graphical session 1000).
set -eu

marker="# Exponential #EXP-2555 (scripts/host/mint-ui-priority.sh)"
docker_dropin=/etc/systemd/system/docker-.scope.d/50-exp-ui-priority.conf
containerd_dropin=/etc/systemd/system/containerd.service.d/50-exp-ui-priority.conf
dockerd_dropin=/etc/systemd/system/docker.service.d/50-exp-ui-priority.conf
user_dropin=/etc/systemd/system/user.slice.d/50-exp-ui-priority.conf
iocost_unit=/etc/systemd/system/exp-iocost.service
delegate_dropin=/etc/systemd/system/user@.service.d/50-exp-io-delegate.conf
# The disk / lives on (vgmint-root on nvme0n1p3_crypt): the builds, the
# worktrees, the cargo targets and the person's home all hit this one.
root_disk=$(lsblk -snlo NAME,TYPE "$(findmnt -no SOURCE /)" | awk '$2=="disk"{print $1; exit}')
[ -n "$root_disk" ] || root_disk=nvme0n1
root_majmin=$(cat "/sys/block/$root_disk/dev")

status() {
  echo "user.slice:   $(systemctl show user.slice -p CPUWeight -p IOWeight | tr '\n' ' ')"
  echo "system.slice: $(systemctl show system.slice -p CPUWeight -p IOWeight | tr '\n' ' ')"
  for s in /sys/fs/cgroup/system.slice/docker-*.scope; do [ -d "$s" ] && echo "$(basename "$s" | cut -c1-20)…: cpu.weight $(cat "$s/cpu.weight")"; done
  echo "containerd.service: $(systemctl show containerd.service -p CPUWeight | tr '\n' ' ')"
  echo "io.cost.qos: $(cat /sys/fs/cgroup/io.cost.qos 2>/dev/null || echo '(none)')"
  echo "$root_disk scheduler: $(cat "/sys/block/$root_disk/queue/scheduler")"
  echo "user@1000 delegates: $(cat /sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service/cgroup.subtree_control)"
  echo "expbg io.weight: $(cat /sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service/expbg.slice/io.weight 2>/dev/null || echo '(none: io not delegated yet)')"
}

case "${1:-}" in
  --status) status; exit 0 ;;
  --revert|"") ;;
  *) echo "usage: $0 [--revert|--status]" >&2; exit 2 ;;
esac
[ "$(id -u)" = 0 ] || { echo "run with sudo (or --status)" >&2; exit 1; }

if [ "${1:-}" = --revert ]; then
  rm -f "$docker_dropin" "$containerd_dropin" "$dockerd_dropin" "$user_dropin" "$delegate_dropin"
  rmdir --ignore-fail-on-non-empty /etc/systemd/system/docker-.scope.d /etc/systemd/system/containerd.service.d /etc/systemd/system/docker.service.d /etc/systemd/system/user.slice.d 2>/dev/null || true
  if [ -f "$iocost_unit" ]; then
    systemctl disable --now exp-iocost.service 2>/dev/null || true
    rm -f "$iocost_unit"
  fi
  echo "$root_majmin enable=0" > /sys/fs/cgroup/io.cost.qos 2>/dev/null || true
  systemctl daemon-reload
  # The weights back to the defaults at once (the drop-ins only act on start).
  systemctl set-property --runtime user.slice CPUWeight= 2>/dev/null || true
  systemctl set-property --runtime containerd.service CPUWeight= 2>/dev/null || true
  systemctl set-property --runtime docker.service CPUWeight= 2>/dev/null || true
  for s in $(systemctl list-units 'docker-*.scope' --no-legend --plain | awk '{print $1}'); do
    systemctl set-property --runtime "$s" CPUWeight= 2>/dev/null || true
  done
  echo "reverted"; status; exit 0
fi

write() { # <file> <content>: only when it differs (idempotent)
  mkdir -p "$(dirname "$1")"
  if [ ! -f "$1" ] || [ "$(cat "$1")" != "$2" ]; then printf '%s\n' "$2" > "$1"; echo "wrote $1"; fi
}

# 1. Docker containers at a fifth of the default weight. Measured: not hot
#    now (~0.03 cores for 7 containers), but they sit in system.slice at full
#    weight and the test stacks (Postgres, Electric) spike during agent test
#    runs, which are themselves idle-weight; 20, not idle, so a container a
#    person's own `bun run backend` uses is never starved outright.
write "$docker_dropin" "$marker
[Scope]
CPUWeight=20"
write "$containerd_dropin" "$marker
[Service]
CPUWeight=20"
write "$dockerd_dropin" "$marker
[Service]
CPUWeight=20"

# 2. user.slice (the person's session, their user manager, the agents'
#    expbg) four times system.slice. Measured: system.slice used 0.25 cores,
#    but nothing stops a system service (an apt/mintupdate run, a docker
#    image build, fwupd) from taking half of every contended core from the
#    desktop; at 400:100 it gets a fifth. expci.slice stays idle (its own unit).
write "$user_dropin" "$marker
[Slice]
CPUWeight=400"

# 3. blk-iocost on the root NVMe, so cgroup IOWeight means something:
#    expbg.slice and expci.slice ask for IOWeight=10 (a build's, an agent's
#    and a CI job's reads/writes behind the person's), which with the `none`
#    scheduler and io.cost off was ignored. iocost works with `none` (no
#    BFQ, no throughput loss on NVMe); the model is the kernel's default
#    linear model for the device. A oneshot unit re-applies it at boot
#    (sysfs does not persist).
write "$iocost_unit" "$marker
[Unit]
Description=Exponential: blk-iocost on the root NVMe (IOWeight works)
After=local-fs.target
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/bin/sh -c 'echo \"$root_majmin enable=1\" > /sys/fs/cgroup/io.cost.qos'
ExecStop=/bin/sh -c 'echo \"$root_majmin enable=0\" > /sys/fs/cgroup/io.cost.qos'
[Install]
WantedBy=multi-user.target"

# 4. The io controller delegated to the user manager, so expbg.slice's
#    IOWeight=10 (agents, heavy-lane builds) lands against app.slice's and
#    session.slice's 100. Measured: user@1000 delegates cpu memory pids only.
#    Takes effect when the user manager starts again (the next login).
write "$delegate_dropin" "$marker
[Service]
Delegate=cpu cpuset io memory pids"

systemctl daemon-reload
systemctl enable --now exp-iocost.service >/dev/null
# The weights now, without a restart (the drop-ins cover the next start).
systemctl set-property --runtime user.slice CPUWeight=400
systemctl set-property --runtime containerd.service CPUWeight=20 2>/dev/null || true
systemctl set-property --runtime docker.service CPUWeight=20 2>/dev/null || true
for s in $(systemctl list-units 'docker-*.scope' --no-legend --plain | awk '{print $1}'); do
  systemctl set-property --runtime "$s" CPUWeight=20
done
echo "applied (the io delegation needs a fresh login)"; status
