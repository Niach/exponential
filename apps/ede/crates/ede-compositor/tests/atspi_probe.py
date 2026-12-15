"""#EDE-322: what an AT-SPI client of the person's user sees of, and does
to, a sealed prompt. Run by tests/sealed_prompts.rs with `python3 -I`, on
the test's own session bus and accessibility bus (never the person's).

    atspi_probe.py <app name> dump
    atspi_probe.py <app name> grab <accessible name>
    atspi_probe.py <app name> press <accessible name>

Prints one JSON object: `nodes` (role, name, states, interfaces of every
node of the app's tree) and, for grab / press, `result` (what the call
returned, or the error).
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


def main():
    name, verb = sys.argv[1], sys.argv[2]
    app = app_named(name)
    if app is None:
        print(json.dumps({"error": f"no application {name} on the accessibility bus"}))
        return
    nodes = []
    walk(app, nodes)
    result = None
    if verb in ("grab", "press"):
        target = sys.argv[3]
        found = [n for n in nodes if n["name"] == target]
        if not found:
            result = f"no node named {target}"
        else:
            node = found[0]["node"]
            try:
                if verb == "grab":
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
