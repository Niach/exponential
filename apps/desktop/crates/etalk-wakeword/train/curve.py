"""NEW-129 gate: recall and false accepts/h at fixed thresholds, from the trainer eval's own data."""
import json, sys
import numpy as np, onnxruntime as ort
from livekit.wakeword.config import load_config
from livekit.wakeword.eval.evaluate import _load_validation_features, _predict_onnx

config = load_config(sys.argv[1])
out = config.model_output_dir
s = ort.InferenceSession(str(out / f"{config.model_name}.onnx"), providers=["CPUExecutionProvider"])
pos, neg = _load_validation_features(config)
ps, ns = _predict_onnx(s, pos), _predict_onnx(s, neg)
# negative sources, in the loader's order
n_adv = np.load(str(out / "negative_features_test.npy"), mmap_mode="r").shape[0]
n_bg = np.load(str(out / "background_noise_features_test.npy"), mmap_mode="r").shape[0]
dur = config.augmentation.clip_duration
parts = {"adversarial": ns[:n_adv], "background": ns[n_adv:n_adv + n_bg], "validation_set": ns[n_adv + n_bg:]}
n_en = 5000 * config.augmentation.rounds  # positives: English clips first, German after
rows = []
for t in [0.01, 0.02, 0.05, 0.1, 0.2, 0.3, 0.5, 0.7, 0.9]:
    row = {"threshold": t, "recall": float(np.mean(ps >= t)), "recall_en": float(np.mean(ps[:n_en] >= t)), "recall_de": float(np.mean(ps[n_en:] >= t)) if len(ps) > n_en else None,
           "fa_per_h": float(np.sum(ns >= t) / (len(ns) * dur / 3600))}
    for k, v in parts.items():
        row[f"fa_per_h_{k}"] = float(np.sum(v >= t) / max(len(v) * dur / 3600, 1e-9))
        row[f"fa_rate_{k}"] = float(np.mean(v >= t)) if len(v) else None
    rows.append(row)
res = {"n_positive": len(ps), "n_positive_en": min(n_en, len(ps)), "n_negative": len(ns), "hours": {k: len(v) * dur / 3600 for k, v in parts.items()}, "curve": rows}
(out / f"{config.model_name}_curve.json").write_text(json.dumps(res, indent=2) + "\n")
for r in rows:
    print(f"t={r['threshold']:.2f} recall={r['recall']:.3f} (en {r['recall_en']:.3f} de {r['recall_de']}) FA/h={r['fa_per_h']:.1f} adv_rate={r['fa_rate_adversarial']:.3f} val_set FA/h={r['fa_per_h_validation_set']:.1f}")
