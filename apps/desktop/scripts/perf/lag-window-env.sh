#!/bin/sh
# #EXP-2555 (lag-window.sh): runs a command in the rig's isolated
# environment: its own HOME/XDG dirs, the private display, Mesa software
# rendering (lavapipe Vulkan, Mesa EGL), no GPU for the speech worker.
#   lag-window-env.sh <rig dir> <display> [VAR=value...] <command...>
set -eu
rig=$1 D=$2
shift 2
case "$D" in ""|:0|:1|:2|:0.0|:1.0) echo "lag-window-env: refusing display '$D'" >&2; exit 2 ;; esac
exec env -i PATH=/usr/local/bin:/usr/bin:/bin HOME="$rig/home" XDG_RUNTIME_DIR="$rig/run" \
  XDG_CONFIG_HOME="$rig/home/.config" XDG_DATA_HOME="$rig/home/.local/share" XDG_CACHE_HOME="$rig/home/.cache" \
  DISPLAY="$D" CUDA_VISIBLE_DEVICES= __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
  VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json "$@"
