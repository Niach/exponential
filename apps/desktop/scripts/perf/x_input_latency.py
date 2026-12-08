#!/usr/bin/env python3
"""#EXP-2555: input-to-paint on a PRIVATE X display, the same way for any app.

An input goes in through XTEST, the clock runs until the next DAMAGE on the
root window inside --region (when given) (the app's presented pixels landing on the screen), per sample.
Xvfb must run with -nocursor (a software cursor damages on every motion) and
the measured app alone on the display.

    x_input_latency.py --display :153 --label app scroll 130 520 60
    x_input_latency.py --display :153 --label app hover 130 300 130 340 60
    x_input_latency.py --display :153 --label app type 1300 866 40
    x_input_latency.py --display :153 --label app click 130 300 130 340 30
    x_input_latency.py --display :153 --label app noise 40

Prints one `[x-lat] <label> <scenario>\tp50\tp95\tp99\tmax\ttimeouts\tn` line.
Refuses :0/:1/:2 and an unset display (never Danny's screen).
"""
import argparse
import random
import select
import statistics
import sys
import time

from Xlib import X, XK, display
from Xlib.ext import damage, xtest

ap = argparse.ArgumentParser()
ap.add_argument("--display", required=True)
ap.add_argument("--label", required=True)
ap.add_argument("--timeout-ms", type=float, default=500.0)
ap.add_argument("--gap-ms", type=float, default=90.0, help="mean pause between samples")
ap.add_argument("--region", type=int, nargs=4, metavar=("X", "Y", "W", "H"), help="count only a damage that CHANGED this rect's pixels (an app repainting its whole window for a spinner or a caret elsewhere is no answer to the input)")
ap.add_argument("--settle-ms", type=float, default=30.0, help="quiet before each sample")
ap.add_argument("scenario")
ap.add_argument("args", nargs="*", type=int)
opts = ap.parse_args()

if opts.display in ("", ":0", ":1", ":2", ":0.0", ":1.0"):
    sys.exit(f"x_input_latency: refusing display {opts.display!r}")

d = display.Display(opts.display)
if not d.has_extension("DAMAGE") or not d.has_extension("XTEST"):
    sys.exit("x_input_latency: DAMAGE + XTEST needed")
root = d.screen().root
d.damage_query_version()
dmg = root.damage_create(damage.DamageReportRawRectangles)
d.sync()


def inside(area):
    if not opts.region:
        return True
    x, y, w, h = opts.region
    return area.x < x + w and x < area.x + area.width and area.y < y + h and y < area.y + area.height


def drain():
    d.sync()
    while d.pending_events():
        d.next_event()


def pixels():
    if not opts.region:
        return None
    x, y, w, h = opts.region
    return root.get_image(x, y, w, h, X.ZPixmap, 0xFFFFFFFF).data


def wait_damage(deadline, before=None):
    """The perf_counter of the first DamageNotify before `deadline` (that
    changed the region's pixels from `before`, when given), else None."""
    fd = d.fileno()
    while True:
        while d.pending_events():
            ev = d.next_event()
            if ev.__class__.__name__ == "DamageNotify" and inside(ev.area):
                at = time.perf_counter()
                if before is None or pixels() != before:
                    return at
        left = deadline - time.perf_counter()
        if left <= 0:
            return None
        r, _, _ = select.select([fd], [], [], left)
        if r:
            # Reads whatever arrived into the queue.
            d.pending_events()


def settle():
    """Wait for `settle_ms` with no damage (an animation, a caret), up to 1 s."""
    end = time.perf_counter() + 1.0
    while time.perf_counter() < end:
        drain()
        if wait_damage(time.perf_counter() + opts.settle_ms / 1e3) is None:
            return


def move(x, y):
    xtest.fake_input(d, X.MotionNotify, x=x, y=y)


def button(b):
    xtest.fake_input(d, X.ButtonPress, b)
    xtest.fake_input(d, X.ButtonRelease, b)


def key(name):
    code = d.keysym_to_keycode(XK.string_to_keysym(name))
    xtest.fake_input(d, X.KeyPress, code)
    xtest.fake_input(d, X.KeyRelease, code)


def sample(send):
    time.sleep(random.uniform(0.5, 1.5) * opts.gap_ms / 1e3)
    settle()
    before = pixels()
    t0 = time.perf_counter()
    send()
    d.flush()
    at = wait_damage(t0 + opts.timeout_ms / 1e3, before)
    return (at - t0) * 1e3 if at is not None else None


a = opts.args
samples = []
if opts.scenario == "scroll":  # x y n: n wheel ticks, 2/3 down then back up
    x, y, n = a
    move(x, y)
    d.sync()
    for k in range(n):
        samples.append(sample(lambda k=k: button(5 if k < n * 2 // 3 else 4)))
elif opts.scenario == "hover":  # xa ya xb yb n: the pointer between two rows
    xa, ya, xb, yb, n = a
    for k in range(n):
        x, y = (xa, ya) if k % 2 == 0 else (xb, yb)
        samples.append(sample(lambda x=x, y=y: move(x, y)))
elif opts.scenario == "type":  # x y n: click to focus, then keys
    x, y, n = a
    move(x, y)
    button(1)
    d.sync()
    time.sleep(0.3)
    keys = ["a", "b", "c", "d", "e", "f"]  # a space alone may change no pixel (a hidden caret)
    for k in range(n):
        samples.append(sample(lambda k=k: key(keys[k % len(keys)])))
    for _ in range(n):
        key("BackSpace")
    d.sync()
elif opts.scenario == "click":  # xa ya xb yb n: alternate two targets
    xa, ya, xb, yb, n = a
    for k in range(n):
        x, y = (xa, ya) if k % 2 == 0 else (xb, yb)
        move(x, y)
        d.sync()
        time.sleep(0.05)
        samples.append(sample(lambda: button(1)))
elif opts.scenario == "publish":  # F9: the Chrome page writes its numbers into its title
    key("F9")
    d.sync()
    sys.exit(0)
elif opts.scenario == "noise":  # n: no input at all (false positives)
    (n,) = a
    for _ in range(n):
        samples.append(sample(lambda: None))
else:
    sys.exit(f"x_input_latency: unknown scenario {opts.scenario}")

got = sorted(s for s in samples if s is not None)
timeouts = len(samples) - len(got)


def pct(p):
    return got[min(len(got) - 1, round((len(got) - 1) * p))] if got else float("nan")


print(f"[x-lat] {opts.label} {opts.scenario}\t{pct(.5):.2f}\t{pct(.95):.2f}\t{pct(.99):.2f}\t{pct(1):.2f}\t{timeouts}\t{len(samples)}", flush=True)
