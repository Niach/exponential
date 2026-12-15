"""#EDE-322: what an AT-SPI client of the person's user sees of, and does
to, a sealed prompt. Run by tests/sealed_prompts.rs with `python3 -I`, on
the test's own session bus and accessibility bus (never the person's).

    atspi_probe.py <app name> dump
    atspi_probe.py <app name> grab <accessible name>
    atspi_probe.py <app name> press <accessible name>
    atspi_probe.py <app name> settext <role name> <text>
    atspi_probe.py <app name> listen <seconds>

Prints one JSON object: `nodes` (role, name, states, interfaces of every
node of the app's tree) and, for grab / press / settext, `result` (what
the call returned, or the error). `listen` says `listening` on stderr once
it listens, then prints `events`: every event of the app's tree for that
long (its type, its source's role and name, its detail and its data).
"""

import json
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402


def app_named(name, wait=20.0):
    deadline = time.time() + wait
    while time.time() < deadline:
        desktop = Atspi.get_desktop(0)
        for i in range(desktop.get_child_count()):
            app = desktop.get_child_at_index(i)
            if app is not None and app.get_name() == name:
                # The tree comes once the window has drawn.
                if app.get_child_count() > 0:
                    return app
        time.sleep(0.2)
    return None


def walk(node, out, depth=0):
    if node is None or depth > 64:
        return
    try:
        states = [Atspi.StateType(s).value_nick for s in node.get_state_set().get_states()]
    except Exception:  # noqa: BLE001
        states = []
    out.append(
        {
            "role": node.get_role_name(),
            "name": node.get_name() or "",
            "states": states,
            "interfaces": list(node.get_interfaces()),
            "node": node,
        }
    )
    for i in range(node.get_child_count()):
        walk(node.get_child_at_index(i), out, depth + 1)


def listen(app, seconds):
    from gi.repository import GLib  # noqa: E402

    events = []
    pid = app.get_process_id()

    def heard(event):
        try:
            source = event.source
            if source is None or source.get_process_id() != pid:
                return
            data = event.any_data
            events.append(
                {
                    "type": event.type,
                    "role": source.get_role_name(),
                    "name": source.get_name() or "",
                    "detail1": event.detail1,
                    "detail2": event.detail2,
                    "data": data if isinstance(data, (str, int, float, bool)) else repr(data),
                }
            )
        except Exception as e:  # noqa: BLE001
            events.append({"type": "error", "data": str(e)})

    listener = Atspi.EventListener.new(heard)
    for kind in ("object:", "window:", "focus:"):
        listener.register(kind)
    print("listening", file=sys.stderr, flush=True)
    loop = GLib.MainLoop()
    GLib.timeout_add(int(seconds * 1000), loop.quit)
    loop.run()
    print(json.dumps({"events": events}))


def main():
    name, verb = sys.argv[1], sys.argv[2]
    app = app_named(name)
    if app is None:
        if verb == "listen":
            print("no application", file=sys.stderr, flush=True)
        print(json.dumps({"error": f"no application {name} on the accessibility bus"}))
        return
    if verb == "listen":
        listen(app, float(sys.argv[3]))
        return
    nodes = []
    walk(app, nodes)
    result = None
    if verb in ("grab", "press", "settext"):
        target = sys.argv[3]
        key = "role" if verb == "settext" else "name"
        found = [n for n in nodes if n[key] == target]
        if not found:
            result = f"no node named {target}"
        else:
            node = found[0]["node"]
            try:
                if verb == "settext":
                    editable = node.get_editable_text_iface()
                    result = "no EditableText" if editable is None else bool(editable.set_text_contents(sys.argv[4]))
                elif verb == "grab":
                    component = node.get_component_iface()
                    result = "no Component" if component is None else bool(component.grab_focus())
                else:
                    action = node.get_action_iface()
                    result = "no Action" if action is None else bool(action.do_action(0))
            except Exception as e:  # noqa: BLE001
                result = f"error: {e}"
        # What the call left: the states again.
        time.sleep(0.5)
        nodes = []
        walk(app, nodes)
    for n in nodes:
        del n["node"]
    print(json.dumps({"nodes": nodes, "result": result}))


if __name__ == "__main__":
    main()
