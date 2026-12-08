#!/usr/bin/env python3
"""The X11 half of eDE's latency bench (#EXP-2560): input -> paint on a plain
X server (a PRIVATE Xvfb), the reference eDE's numbers are read against.

Injects XTest motion / key / wheel events and polls one pixel with
XGetImage until it changes (the page in latency-page.html flips the body's
colour on every mousemove, keydown and wheel). Needs python3-xlib.

  DISPLAY=:77 latency-xprobe.py motion|key|scroll --samples 300 --at X,Y [--label L] [--json FILE]

Refuses DISPLAY :0 (a person's screen).
"""
import json
import os
import random
import sys
import time

from Xlib import X, XK, display
from Xlib.ext import xtest


def pct(values, p):
    if not values:
        return float("nan")
    s = sorted(values)
    rank = max(1, -(-int(p * len(s)) // 100))
    return s[min(rank, len(s)) - 1]


def main():
    args = sys.argv[1:]
    mode = args[0]
    samples, at, label, out = 300, (200, 200), "xvfb", None
    i = 1
    while i < len(args):
        if args[i] == "--samples":
            samples = int(args[i + 1])
        elif args[i] == "--at":
            x, y = args[i + 1].split(",")
            at = (int(x), int(y))
        elif args[i] == "--label":
            label = args[i + 1]
        elif args[i] == "--json":
            out = args[i + 1]
        i += 2
    disp = os.environ.get("DISPLAY", "")
    if disp in ("", ":0", ":0.0"):
        sys.exit("refusing DISPLAY %r: a private Xvfb only" % disp)
    d = display.Display()
    root = d.screen().root
    key = d.keysym_to_keycode(XK.string_to_keysym("a"))

    def pixel():
        img = root.get_image(at[0], at[1], 1, 1, X.ZPixmap, 0xFFFFFFFF)
        return img.data

    xtest.fake_input(d, X.MotionNotify, x=at[0], y=at[1])
    d.sync()
    time.sleep(0.3)
    paint, lost = [], 0
    for n in range(samples):
        time.sleep(0.002 + random.random() / 60)
        before = pixel()
        t0 = time.monotonic()
        if mode == "motion":
            xtest.fake_input(d, X.MotionNotify, x=at[0] + (10 if n % 2 else -10), y=at[1])
        elif mode == "key":
            xtest.fake_input(d, X.KeyPress, key)
        elif mode == "scroll":
            xtest.fake_input(d, X.ButtonPress, 4 + n % 2)
            xtest.fake_input(d, X.ButtonRelease, 4 + n % 2)
        d.sync()
        while True:
            if pixel() != before:
                paint.append((time.monotonic() - t0) * 1000)
                break
            if time.monotonic() - t0 > 1:
                lost += 1
                break
        if mode == "key":
            xtest.fake_input(d, X.KeyRelease, key)
            d.sync()
    summary = {k: round(pct(paint, p), 2) for k, p in (("p50", 50), ("p95", 95), ("p99", 99))}
    summary.update(n=len(paint), max=round(max(paint), 2) if paint else None, mean=round(sum(paint) / len(paint), 2) if paint else None)
    print(f"{label:<14} x-{mode:<20} to_paint_ms      n={summary['n']} p50={summary['p50']} p95={summary['p95']} p99={summary['p99']} max={summary['max']} mean={summary['mean']} lost={lost}")
    if out:
        with open(out, "a") as f:
            f.write(json.dumps({"mode": "x-" + mode, "label": label, "to_paint_ms": summary, "extra": {"lost": lost}}) + "\n")


if __name__ == "__main__":
    main()
