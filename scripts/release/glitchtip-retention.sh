#!/bin/bash
# usage: glitchtip-retention.sh [--apply]
# #EXP-2147: GlitchTip's debug-file retention on the deploy host, right now: per platform
# the last 2 releases + the advertised one + the floor release stay, nothing below the floor (#ERR-40) (.github/hetzner/glitchtip_maintenance.py,
# the same script the daily Coolify task and disk-keeper's first aid run), then the
# unreferenced upload chunks go. Without --apply it only prints what it would delete.
# advert.sh runs it with --apply after a client advert: a new release pushes one out of
# the last 2, a raised floor frees everything below. DRY_RUN=1 prints the host command only.
. "$(dirname "$0")/env.sh"; [ -z "$DRY_RUN" ] && need EXP_SSH
W=${EXP_GLITCHTIP_WORKER:-worker-ngxw7jcbbzgooaq225d1ffqt}
cmd="docker exec -e GLITCHTIP_DIF_KEEP=2 $W python /ops/glitchtip_maintenance.py retention"
[ "${1:-}" = "--apply" ] && cmd="$cmd --apply"
if [ -n "$DRY_RUN" ]; then echo "would run on the host: $cmd"; exit 0; fi
on_host "df -B1 --output=avail / | tail -1 | sed 's/^/free before: /'"
on_host "$cmd" || { echo "GLITCHTIP RETENTION: failed or refused (nothing deleted on a refusal)"; exit 1; }
on_host "df -B1 --output=avail / | tail -1 | sed 's/^/free after: /'"
