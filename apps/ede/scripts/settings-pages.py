#!/usr/bin/env python3
"""Opens every page of System Settings in a real (not demo) shell (#AOS-15).

    apps/ede/scripts/settings-pages.py

The goldens run the shell on sample data, so what a page reads from the
compositor and the computer was covered by no check: opening Color crashed
the shell while its picture was fine. Here the headless compositor runs the
shell on its own empty home; each page must bring up its window, titled by
it, and the shell must still be the same process at the end. Needs the built
arcos-{compositor,ui,ctl} and arcos-shell (shots.sh builds them).
"""
import json, os, pathlib, re, shutil, signal, socket, subprocess, sys, tempfile, time

here = pathlib.Path(__file__).resolve().parent.parent
root = here.parent.parent
shared = os.environ.get("CARGO_TARGET_DIR")
ede = pathlib.Path(shared or here / "target") / "debug"
shell = pathlib.Path(shared or root / "apps/desktop/target") / "debug/arcos-shell"
modules = json.loads((root / "packages/uicore/fixtures/system-settings.json").read_text())["modules"]
names = {m["id"]: m["name"] for m in modules}
# A `launch` module starts another program: no page; `opens` names the other module's page.
# One that is there only `whenInstalled` (Local AI) leads to the grid without it.
pages = [(m["id"], {names[m.get("opens") or m["id"]]} | ({"System Settings"} if m.get("whenInstalled") else set())) for m in modules if m["kind"] != "launch"]

scratch = pathlib.Path(tempfile.mkdtemp(prefix="ede-pages."))
run, home, log = scratch / "run", scratch / "home", scratch / "run.log"
for d in (run, home, scratch / "config/arcos"):
    d.mkdir(parents=True)
run.chmod(0o700)
(scratch / "config/arcos/first-run-shown").touch()
# Nothing of the person's: no display, no bus, no home.
env = {k: os.environ[k] for k in ("PATH", "USER", "LOGNAME", "VK_ICD_FILENAMES", "VK_DRIVER_FILES") if k in os.environ}
env |= {
    "LANG": "C.UTF-8", "HOME": str(home), "XDG_RUNTIME_DIR": str(run), "XDG_CONFIG_HOME": str(scratch / "config"),
    "XDG_DATA_HOME": str(scratch / "data"), "XDG_CACHE_HOME": str(scratch / "cache"), "XDG_STATE_HOME": str(scratch / "state"),
    "EXP_DATA_DIR": str(scratch / "exp"), "EDE_APPS_DATA_DIR": str(scratch / "apps"),
    "EDE_FACTORY_DIR": str(here / "ui"), "EDE_FACTORY_APPS_DIR": str(here / "apps"),
    "RUST_LOG": "info,smithay=warn,wgpu_core=error,wgpu_hal=error",
}
bus = ["dbus-run-session", "--"] if shutil.which("dbus-run-session") else []
argv = [*bus, ede / "arcos-compositor", "--headless", "1280x800", "--no-xwayland", "--", ede / "arcos-ui", "--dir", scratch / "ui", "--factory", here / "ui", "supervise", "--", shell]
desktop = subprocess.Popen([str(a) for a in argv], env=env, stdin=subprocess.DEVNULL, stdout=log.open("w"), stderr=subprocess.STDOUT, start_new_session=True)


def text():
    return re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace"))


def until(seconds, ready):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if found := ready():
            return found
        time.sleep(0.1)
    return None


def crashed():
    return "panicked at" in text() or "the shell crashed" in text()


def titles(display):
    out = subprocess.run([ede / "arcos-ctl", "windows"], env=env | {"WAYLAND_DISPLAY": display}, capture_output=True, text=True, timeout=20)
    return [json.loads(line).get("title") for line in out.stdout.splitlines() if line.startswith("{")]


def check():
    found = until(20, lambda: re.search(r"listening on (wayland-\d+)", text()))
    if not found or found[1] == "wayland-0":
        return ["the compositor did not come up on a display of its own"]
    if not until(120, lambda: "drawn document=taskbar" in text() and (run / "exponential-shell-url.sock").exists()):
        return ["the shell did not draw its panel"]
    bad = []
    for page, name in pages:
        with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as s:
            s.sendto(f"settings:{page}".encode(), str(run / "exponential-shell-url.sock"))
        shown = until(15, lambda: crashed() or name & set(titles(found[1])))
        # What the page does once it is open.
        time.sleep(0.3)
        if crashed():
            return [*bad, f"{page}: the shell crashed"]
        if not shown:
            bad.append(f"{page}: no window titled {' or '.join(name)!r}, but {titles(found[1])}")
    return bad


try:
    bad = check()
    if bad:
        print("\n".join(bad), "\n".join(text().splitlines()[-40:]), sep="\n\n", file=sys.stderr)
    else:
        print(f"{len(pages)} pages open")
finally:
    try:
        os.killpg(desktop.pid, signal.SIGTERM)
        desktop.wait(10)
    except (ProcessLookupError, subprocess.TimeoutExpired):
        pass
    try:
        os.killpg(desktop.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    # The document portal the private bus started mounts itself there.
    if shutil.which("fusermount3"):
        subprocess.run(["fusermount3", "-uq", str(run / "doc")], stderr=subprocess.DEVNULL)
    # What is still ending may write once more.
    until(5, lambda: shutil.rmtree(scratch, ignore_errors=True) or not scratch.exists())
sys.exit(1 if bad else 0)
