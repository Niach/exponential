# #EXP-2365: the cloud device guest's root filesystem. Built by build.sh
# (docker build → docker export → mkfs.ext4 -d), never run as a container.
# The VM boots it READ-ONLY as vda; /sbin/exp-overlay-init lays the user's
# overlay (vdb) over it, so an image update replaces this layer and keeps
# every file the user changed.
#
# Pins: the base by digest, Node by major, the agents by exact version
# (build args, bumped together with a cloud-image-v* tag).
FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

ARG CLAUDE_CODE_VERSION=2.1.335
ARG CODEX_VERSION=0.173.0
ARG NODE_MAJOR=22

ENV DEBIAN_FRONTEND=noninteractive
# systemd as init, the tools every agent expects, and nothing that listens.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      systemd systemd-sysv dbus udev iproute2 iputils-ping ca-certificates curl gnupg \
      git openssh-client build-essential pkg-config python3 python3-venv python3-pip \
      ripgrep jq less nano procps sudo tzdata locales e2fsprogs \
 && curl -fsSL "https://deb.nodesource.com/setup_${NODE_MAJOR}.x" -o /tmp/nodesource.sh \
 && bash /tmp/nodesource.sh && rm /tmp/nodesource.sh \
 && apt-get install -y --no-install-recommends nodejs \
 && npm install -g --no-fund --no-audit \
      "@anthropic-ai/claude-code@${CLAUDE_CODE_VERSION}" "@openai/codex@${CODEX_VERSION}" \
 && npm cache clean --force \
 && apt-get clean && rm -rf /var/lib/apt/lists/* /var/cache/apt/*

# The unprivileged user the daemon and every agent run as (claude refuses
# to bypass permissions as root). uid 1000 is part of the contract with the
# overlay: its home lives on vdb.
RUN useradd --create-home --uid 1000 --shell /bin/bash exp \
 && echo 'en_US.UTF-8 UTF-8' > /etc/locale.gen && locale-gen

# Our two binaries (build.sh stages them in bin/): the CLI and the guest
# helper (crates/cloud-guest).
COPY bin/exponential bin/exponential-cloud-guest /usr/local/bin/
# rootfs/ mirrors the merged-/usr layout (/sbin is a symlink to usr/sbin:
# never ship a top-level sbin/ or bin/ here, COPY would replace the link).
COPY rootfs/ /

# A VM has no use for these; the serial console is ttyS0; the mount points
# exp-overlay-init needs exist in the read-only base; resolv.conf is
# written per boot from MMDS (the base's must be a plain file, not the
# container's bind-mount leftover).
RUN test -L /sbin && test -x /sbin/init \
 && chmod 0755 /usr/sbin/exp-overlay-init /usr/local/bin/exponential /usr/local/bin/exponential-cloud-guest \
 && mkdir -p /overlay /newroot /oldroot /etc/exponential /var/lib/exponential-cloud \
 && systemctl mask systemd-timesyncd.service apt-daily.timer apt-daily-upgrade.timer \
      getty@tty1.service systemd-firstboot.service \
 && systemctl enable exponential-cloud-boot.service \
      exponential-cloud-agent.service exponential-daemon.service \
 && echo exponential-cloud > /etc/hostname \
 && : > /etc/machine-id \
 && passwd -l root
