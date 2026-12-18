# #EDE-327 (M1), spliced into every package's install script: the
# compositor gets cap_sys_nice as a FILE capability, so the loader runs it
# with AT_SECURE (no LD_* honoured) and the kernel makes it non-dumpable (no
# other process of the person's reads or traces it), which the grants
# service checks at every request. The compositor drops the capability at
# its start. Fails the install loudly when it does not hold.
exponential_compositor_caps() {
  if [ "$(cat /proc/sys/fs/suid_dumpable 2>/dev/null)" = 1 ]; then
    echo "exponential-desktop: fs.suid_dumpable is 1, so the compositor would stay dumpable: set it to 0 or 2" >&2
    return 1
  fi
  setcap cap_sys_nice+ep /usr/bin/exponential-compositor || return 1
  if ! getcap /usr/bin/exponential-compositor | grep -q cap_sys_nice; then
    echo "exponential-desktop: setcap cap_sys_nice+ep /usr/bin/exponential-compositor did not hold (a file system without file capabilities?)" >&2
    return 1
  fi
}
