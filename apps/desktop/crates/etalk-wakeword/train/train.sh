#!/usr/bin/env bash
# EXP-1424: train a wake-word classifier for etalk-wakeword, reproducibly.
#
#   train/train.sh [config.yaml] [workdir] [stage…]
#
# Stages: env setup generate augment train export eval (default: all, in
# that order). On a shared machine (NEW-129: mint's heavy lane has a 45 min
# hold) run them a few per call, with staged.py's cuts in place of the long
# ones: generate-fast for generate, augment-clips + features for augment,
# `german` (hey_claude's German clips) after
# it, train-resume for train (checkpoints every 5,000 steps).
#
# Defaults: train/hey_spezl.yaml, ~/.cache/etalk-wakeword-train (any disk
# with ~40 GB free for the 25k-sample settings: the setup step downloads livekit-wakeword's
# pre-computed ACAV100M negative features (~16 GB), MUSAN noise (~1.1 GB), MIT
# room impulse responses and the Piper VITS checkpoint (~166 MB)).
# Needs uv (0.7+), espeak-ng and ffmpeg (macOS: brew install uv espeak-ng ffmpeg).
# On a desktop, run it cut off from the sound server (NEW-129): the
# phonemizer starts `espeak-ng` once per clip, and espeak-ng registers an
# audio client even with -q (bwrap with a tmpfs over /dev/snd and
# $XDG_RUNTIME_DIR, PIPEWIRE_REMOTE and PULSE_SERVER pointing nowhere).
# Trains on CUDA, Apple MPS or the CPU (livekit-wakeword picks).
#
# Output: <workdir>/output/<model_name>/<model_name>.onnx = the classifier
# (input `embeddings` (1, 16, 96), output `score`), its sha256 and size for
# `crates/etalk-wakeword/src/models.rs`, and <model_name>_eval.json (the
# threshold to ship = `optimal_threshold`).
set -euo pipefail

# livekit-wakeword at a pinned revision (Apache-2.0).
LIVEKIT_WAKEWORD_REV=cdb82b8ebc179b216e1c5bf360dbdc1ccd5288f2

here="$(cd "$(dirname "$0")" && pwd)"
config="$(cd "$(dirname "${1:-$here/hey_spezl.yaml}")" && pwd)/$(basename "${1:-$here/hey_spezl.yaml}")"
work="${2:-$HOME/.cache/etalk-wakeword-train}"
shift $(($# < 2 ? $# : 2))
[ $# -gt 0 ] || set -- env setup generate augment train export eval
mkdir -p "$work"
cd "$work"

py="$work/livekit-wakeword/.venv/bin/python"
lkww() { (cd "$work" && "$py" -m livekit.wakeword "$@"); }
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi; }

for stage in "$@"; do
  echo "== $stage: $(date -u +%FT%TZ)"
  case "$stage" in
    env)
      if [ ! -d livekit-wakeword ]; then
        git clone https://github.com/livekit/livekit-wakeword livekit-wakeword
      fi
      git -C livekit-wakeword fetch --quiet origin "$LIVEKIT_WAKEWORD_REV" || true
      git -C livekit-wakeword checkout --quiet "$LIVEKIT_WAKEWORD_REV"
      # Python 3.11 + the train, export and eval extras, isolated in the workdir.
      (cd livekit-wakeword && uv sync --python 3.11 --extra train --extra export --extra eval)
      ;;
    setup)
      # The config livekit-wakeword reads: `negative_weights` (ours) becomes
      # repeated `custom_negative_phrases` lines.
      "$py" - "$config" "$work/config.yaml" <<'PY'
import sys, yaml
config = yaml.safe_load(open(sys.argv[1]))
weights = config.pop("negative_weights", None) or {}
phrases = config.get("custom_negative_phrases") or []
for phrase in weights:
    assert phrase in phrases, f"negative_weights: {phrase!r} is not in custom_negative_phrases"
config["custom_negative_phrases"] = [phrase for phrase in phrases for _ in range(int(weights.get(phrase, 1)))]
yaml.safe_dump(config, open(sys.argv[2], "w"), sort_keys=False, allow_unicode=True)
PY
      lkww setup --config "$work/config.yaml" ${SETUP_SKIP_ACAV:+--skip-acav}
      ;;
    acav)
      "$py" -c "from huggingface_hub import hf_hub_download as h; h(repo_id='binhpham/livekit_wakeword_features',filename='openwakeword_features_ACAV100M_2000_hrs_16bit.npy',local_dir='data/features',repo_type='dataset')"
      ;;
    generate | augment | train | export | eval)
      lkww "$stage" "$work/config.yaml"
      ;;
    german)
      # The German clips of hey_claude (german.py); piper-tts in an env of its own (GPL, a tool only).
      if [ ! -x ttsenv/bin/python ]; then
        uv venv -q --python 3.11 ttsenv && uv pip install -q --python ttsenv/bin/python piper-tts scipy
      fi
      mkdir -p voices
      for voice in thorsten/medium/de_DE-thorsten-medium thorsten/high/de_DE-thorsten-high thorsten_emotional/medium/de_DE-thorsten_emotional-medium kerstin/low/de_DE-kerstin-low; do
        for ext in onnx onnx.json; do
          [ -f "voices/${voice##*/}.$ext" ] || curl -sSfL -o "voices/${voice##*/}.$ext" "https://huggingface.co/rhasspy/piper-voices/resolve/main/de/de_DE/$voice.$ext"
        done
      done
      "$py" "$here/german.py" accent "$work/config.yaml"
      ttsenv/bin/python "$here/german.py" voices voices "output/$(sed -n 's/^model_name: *//p' "$work/config.yaml")"
      ;;
    generate-fast | augment-clips | features | train-resume)
      (cd "$work" && "$py" "$here/staged.py" "$work/config.yaml" "$stage")
      ;;
    *)
      echo "unknown stage: $stage" >&2
      exit 2
      ;;
  esac
done

name="$(sed -n 's/^model_name: *//p' "$work/config.yaml" 2>/dev/null || true)"
model="$work/output/$name/$name.onnx"
if [ -f "$model" ]; then
  echo "model: $model ($(wc -c < "$model" | tr -d ' ') bytes)"
  sha256 "$model"
fi
