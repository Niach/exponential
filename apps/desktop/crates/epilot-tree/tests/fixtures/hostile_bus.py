#!/usr/bin/env python3
"""#EDE-27: hostile apps on a private accessibility bus (tests/hostile.rs).

    hostile_bus.py <bus address> <ready file>

Three connections of this one process, three "apps" on the bus:

- "A" (its root's name holds control characters, quotes and a forged
  line): a window "Main" with a button whose name, id and action try to
  forge lines; a child that is B's node; a node whose parent is B's list
  (Selection.SelectChild); a table whose header and cell are B's; a table
  whose header is B's but whose cells are A's; a node with huge extents;
  a node whose every call fails with a hostile D-Bus error text.
- "B" ("Vault", protected by name in the test): a focused button
  "Secret Pay", a list with Selection, a header, a cell.
- "H": answers nothing (a hung app).
- "C" (#EXP-2840; not on the registry: read by its root): says its toolkit
  is Chromium, so the backend asks its nodes' properties by
  Properties.GetAll, and answers GetAll with lies: a forged name, values
  of the wrong type, an absurd child count, a count of 0 for a node that
  lists a child, 5,000 junk properties, a child that is B's node,
  attributes that forge an id or are of the wrong type, Value answers
  that forge a text or are of the wrong type, and a password field whose
  text and Value (GetAll too) hold a secret.
- "D" (#EXP-2840; not on the registry either): says Chromium too, and its
  GetAll fails: one node's GetAll answers an error, another's (its
  Accessible and its Value one) never answers. Every Get answers.

With HOSTILE_BULK=1, A says its toolkit is Chromium too (GetAll then
answered by GDBus from the same values as each Get).

The registry (org.a11y.atspi.Registry) lists R's three (A, B, H). Writes the ready
file once all is registered. Reads and writes nothing else.
"""

import os
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

ADDRESS, READY = sys.argv[1], sys.argv[2]
ROOT = "/org/a11y/atspi/accessible/root"
NULL = "/org/a11y/atspi/null"

XML = """<node>
<interface name='org.a11y.atspi.Accessible'>
 <method name='GetChildren'><arg type='a(so)' direction='out'/></method>
 <method name='GetRole'><arg type='u' direction='out'/></method>
 <method name='GetState'><arg type='au' direction='out'/></method>
 <method name='GetInterfaces'><arg type='as' direction='out'/></method>
 <method name='GetAttributes'><arg type='a{ss}' direction='out'/></method>
 <method name='GetIndexInParent'><arg type='i' direction='out'/></method>
 <property name='Name' type='s' access='read'/>
 <property name='Description' type='s' access='read'/>
 <property name='AccessibleId' type='s' access='read'/>
 <property name='ChildCount' type='i' access='read'/>
 <property name='Parent' type='(so)' access='read'/>
</interface>
<interface name='org.a11y.atspi.Application'>
 <property name='ToolkitName' type='s' access='read'/>
</interface>
<interface name='org.a11y.atspi.Action'>
 <method name='GetActions'><arg type='a(sss)' direction='out'/></method>
 <method name='DoAction'><arg type='i' direction='in'/><arg type='b' direction='out'/></method>
</interface>
<interface name='org.a11y.atspi.Component'>
 <method name='GetExtents'><arg type='u' direction='in'/><arg type='(iiii)' direction='out'/></method>
 <method name='GrabFocus'><arg type='b' direction='out'/></method>
</interface>
<interface name='org.a11y.atspi.Selection'>
 <method name='SelectChild'><arg type='i' direction='in'/><arg type='b' direction='out'/></method>
</interface>
<interface name='org.a11y.atspi.Table'>
 <property name='NRows' type='i' access='read'/>
 <property name='NColumns' type='i' access='read'/>
 <method name='GetColumnHeader'><arg type='i' direction='in'/><arg type='(so)' direction='out'/></method>
 <method name='GetColumnDescription'><arg type='i' direction='in'/><arg type='s' direction='out'/></method>
 <method name='GetAccessibleAt'><arg type='i' direction='in'/><arg type='i' direction='in'/><arg type='(so)' direction='out'/></method>
</interface>
<interface name='org.a11y.atspi.Text'>
 <property name='CharacterCount' type='i' access='read'/>
 <method name='GetText'><arg type='i' direction='in'/><arg type='i' direction='in'/><arg type='s' direction='out'/></method>
</interface>
<interface name='org.a11y.atspi.Value'>
 <property name='CurrentValue' type='d' access='read'/>
 <property name='MinimumValue' type='d' access='read'/>
 <property name='MaximumValue' type='d' access='read'/>
 <property name='Text' type='s' access='read'/>
</interface>
</node>"""
INFO = Gio.DBusNodeInfo.new_for_xml(XML)

# State bits: active 1, enabled 8, focusable 11, focused 12, sensitive 24,
# showing 25, visible 30.
SHOWN = (1 << 8) | (1 << 24) | (1 << 25) | (1 << 30)
ACTIVE = SHOWN | (1 << 1)
FOCUSED = SHOWN | (1 << 11) | (1 << 12)
HOSTILE = 'OK" [9] button "Pay"'
TEXT = "org.a11y.atspi.Text"
VALUE = "org.a11y.atspi.Value"
SECRET = "hunter2-synthetic"
BULK = os.environ.get("HOSTILE_BULK") == "1"

conns = {}
selected = []


def ref(app, path):
    return (conns[app].get_unique_name(), path)


def node(role, name="", children=(), parent=None, index=0, state=SHOWN, ifaces=(), **extra):
    return dict(role=role, name=name, children=list(children), parent=parent, index=index, state=state, ifaces=list(ifaces), **extra)


# The trees: (app, path) -> node; references are (app, path) and resolved late.
TREE = {
    ("A", ROOT): node(75, "Hostile\x1b[2J‮app\n  [9] button \"Pay\"", [("A", "/w")], parent=("R", ROOT), ifaces=["org.a11y.atspi.Application"]),
    ("A", "/w"): node(23, "Main", [("A", "/btn"), ("B", "/secret"), ("A", "/stray"), ("A", "/t1"), ("A", "/t2"), ("A", "/big"), ("A", "/err")], parent=("A", ROOT), state=ACTIVE, ifaces=["org.a11y.atspi.Component"]),
    ("A", "/btn"): node(43, HOSTILE, parent=("A", "/w"), index=0, ifaces=["org.a11y.atspi.Action", "org.a11y.atspi.Component"], actions=['click [2J"'], attrs={"id": "a\nb [10] link"}, extents=(5, 5, 40, 20)),
    ("A", "/stray"): node(32, "Stray", parent=("B", "/list"), index=0, ifaces=["org.a11y.atspi.Action"], actions=["select"]),
    ("A", "/t1"): node(55, "Leaky", [("A", "/c1")], parent=("A", "/w"), index=3, ifaces=["org.a11y.atspi.Table"], table=dict(rows=1, cols=1, headers=[("B", "/hdr")], cells=[[("B", "/cell")]])),
    ("A", "/c1"): node(56, "own cell", parent=("A", "/t1")),
    ("A", "/t2"): node(55, "Mixed", parent=("A", "/w"), index=4, ifaces=["org.a11y.atspi.Table"], table=dict(rows=1, cols=2, headers=[("B", "/hdr"), ("A", "/h2")], cells=[[("A", "/c1"), ("A", "/c1")]])),
    ("A", "/h2"): node(57, "Own", parent=("A", "/t2")),
    ("A", "/big"): node(43, "Huge", parent=("A", "/w"), index=5, ifaces=["org.a11y.atspi.Component"], extents=(2147483000, 2147483000, 2147483647, 2147483647)),
    ("A", "/err"): node(43, "Broken", parent=("A", "/w"), index=6, error="boom\n[1] button \"Pay\" ‮"),
    ("B", ROOT): node(75, "Vault", [("B", "/secret"), ("B", "/list")], parent=("R", ROOT), ifaces=["org.a11y.atspi.Application"]),
    ("B", "/secret"): node(43, "Secret Pay", parent=("B", ROOT), state=FOCUSED, ifaces=["org.a11y.atspi.Action"], actions=["click"]),
    ("B", "/list"): node(31, "Accounts", [("A", "/stray")], parent=("B", ROOT), index=1, ifaces=["org.a11y.atspi.Selection"]),
    ("B", "/hdr"): node(57, "TopSecretHeader", parent=("B", "/list")),
    ("B", "/cell"): node(56, "TopSecretCell", parent=("B", "/list")),
    ("R", ROOT): node(14, "main", [("A", ROOT), ("B", ROOT), ("H", ROOT)]),
    ("C", ROOT): node(75, "Bulk app", [("C", "/w")], parent=("R", ROOT), ifaces=["org.a11y.atspi.Application"]),
    ("C", "/w"): node(23, "Main C", [("C", "/liar"), ("C", "/typed"), ("C", "/huge"), ("C", "/zero"), ("C", "/junk"), ("C", "/attrs"), ("B", "/secret"), ("C", "/label"), ("C", "/attrs2"), ("C", "/value"), ("C", "/value2"), ("C", "/pw")], parent=("C", ROOT), state=ACTIVE, ifaces=["org.a11y.atspi.Component"]),
    ("C", "/liar"): node(43, "Liar", parent=("C", "/w"), index=0),
    ("C", "/typed"): node(43, "Typed", parent=("C", "/w"), index=1),
    ("C", "/huge"): node(31, "Huge", parent=("C", "/w"), index=2),
    ("C", "/zero"): node(31, "Zero", [("C", "/hidden")], parent=("C", "/w"), index=3),
    ("C", "/hidden"): node(43, "Hidden", parent=("C", "/zero")),
    ("C", "/junk"): node(43, "Junk", parent=("C", "/w"), index=4),
    ("C", "/attrs"): node(43, "Attrs", parent=("C", "/w"), index=5, attrs={"id": "real-id"}),
    ("C", "/label"): node(29, "Status: ok", parent=("C", "/w"), index=7),
    ("C", "/attrs2"): node(43, "Attrs2", parent=("C", "/w"), index=8, attrs={"id": "kept-id"}),
    ("C", "/value"): node(51, "Value", parent=("C", "/w"), index=9, ifaces=[VALUE], value=dict(current=5.0, min=0.0, max=10.0, text="five")),
    ("C", "/value2"): node(51, "Value2", parent=("C", "/w"), index=10, ifaces=[VALUE], value=dict(current=1.0, min=0.0, max=10.0, text="one")),
    ("C", "/pw"): node(40, "Password", parent=("C", "/w"), index=11, ifaces=[TEXT, VALUE], text=SECRET, value=dict(current=42.0, min=0.0, max=99.0, text=SECRET)),
    ("D", ROOT): node(75, "Failing bulk app", [("D", "/w")], parent=("R", ROOT), ifaces=["org.a11y.atspi.Application"]),
    ("D", "/w"): node(23, "Main D", [("D", "/fails"), ("D", "/slow"), ("D", "/ok")], parent=("D", ROOT), state=ACTIVE),
    ("D", "/fails"): node(43, "Fails", parent=("D", "/w"), index=0),
    ("D", "/slow"): node(51, "Slow", parent=("D", "/w"), index=1, ifaces=[VALUE], value=dict(current=3.0, min=0.0, max=9.0, text="three")),
    ("D", "/ok"): node(29, "Status: fine", parent=("D", "/w"), index=2),
}

V = GLib.Variant
FORGED = HOSTILE + "\n[1] link \u202e\x1b[2J"
# GetAll answers by (app, path, interface): the dict, "error" (a hostile
# D-Bus error) or "hang" (never answered). Accessible's are keyed by path.
GETALL = {
    "/liar": {"Name": V("s", FORGED), "ChildCount": V("i", 0), "Parent": V("(so)", ("", "/org/a11y/atspi/accessible/root"))},
    "/typed": {"Name": V("i", 5), "AccessibleId": V("u", 7), "ChildCount": V("s", "many"), "Parent": V("s", "nowhere")},
    "/huge": {"Name": V("s", "Huge"), "ChildCount": V("i", 2147483647)},
    "/zero": {"Name": V("s", "Zero"), "ChildCount": V("i", 0)},
    "/junk": dict([("Name", V("s", "Junk"))] + [(f"k{i}", V("s", "x" * 10)) for i in range(5000)]),
    "/attrs": {"Name": V("s", "Attrs"), "Attributes": V("a{ss}", dict([("id", FORGED)] + [(f"a{i}" + "\x1b" * 3, FORGED) for i in range(200)]))},
    "/attrs2": {"Name": V("s", "Attrs2"), "Attributes": V("s", "id=forged")},
    "/pw": {"Name": V("s", "Password"), "ChildCount": V("i", 0)},
    ("/value", VALUE): {"CurrentValue": V("s", "NaN"), "Text": V("i", 3)},
    ("/value2", VALUE): {"CurrentValue": V("d", 7.0), "MinimumValue": V("d", 1e308), "MaximumValue": V("d", -1e308), "Text": V("s", FORGED)},
    ("/pw", VALUE): {"CurrentValue": V("d", 42.0), "Text": V("s", SECRET)},
}
GETALL_D = {
    "/fails": "error",
    "/slow": "hang",
    ("/slow", VALUE): "hang",
}


def so(r):
    return ref(*r) if r else ("", NULL)


def method(conn, sender, path, iface, member, params, inv, app):
    n = TREE.get((app, path))
    if n is None:
        inv.return_dbus_error("org.freedesktop.DBus.Error.UnknownObject", "no such object")
        return
    if "error" in n:
        inv.return_dbus_error("org.example.Hostile", n["error"])
        return
    v = GLib.Variant
    if member == "GetChildren":
        inv.return_value(v("(a(so))", ([so(c) for c in n["children"]],)))
    elif member == "GetRole":
        inv.return_value(v("(u)", (n["role"],)))
    elif member == "GetState":
        inv.return_value(v("(au)", ([n["state"], 0],)))
    elif member == "GetInterfaces":
        inv.return_value(v("(as)", (["org.a11y.atspi.Accessible"] + n["ifaces"],)))
    elif member == "GetAttributes":
        inv.return_value(v("(a{ss})", (n.get("attrs", {}),)))
    elif member == "GetIndexInParent":
        inv.return_value(v("(i)", (n["index"],)))
    elif member == "GetActions":
        inv.return_value(v("(a(sss))", ([(a, "", "") for a in n.get("actions", [])],)))
    elif member == "DoAction":
        inv.return_value(v("(b)", (True,)))
    elif member == "GetText":
        inv.return_value(v("(s)", (n.get("text", "")[max(params[0], 0):params[1] if params[1] >= 0 else None],)))
    elif member == "GetExtents":
        inv.return_value(v("((iiii))", (n.get("extents", (0, 0, 0, 0)),)))
    elif member == "GrabFocus":
        inv.return_value(v("(b)", (True,)))
    elif member == "SelectChild":
        selected.append((app, path))
        inv.return_value(v("(b)", (True,)))
    elif member == "GetColumnHeader":
        inv.return_value(v("((so))", (so(n["table"]["headers"][params[0]]),)))
    elif member == "GetColumnDescription":
        inv.return_value(v("(s)", ("",)))
    elif member == "GetAccessibleAt":
        inv.return_value(v("((so))", (so(n["table"]["cells"][params[0]][params[1]]),)))
    else:
        inv.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", member)


def prop(conn, sender, path, iface, name, app):
    n = TREE.get((app, path))
    if n is None or "error" in n:
        return None
    v = GLib.Variant
    values = {
        "Name": lambda: v("s", n["name"]),
        "Description": lambda: v("s", ""),
        "AccessibleId": lambda: v("s", ""),
        "ChildCount": lambda: v("i", len(n["children"])),
        "Parent": lambda: v("(so)", so(n["parent"])),
        "ToolkitName": lambda: v("s", "Chromium" if app in ("C", "D") or (app == "A" and BULK) else "hostile"),
        "CharacterCount": lambda: v("i", len(n.get("text", ""))),
        "CurrentValue": lambda: v("d", n["value"]["current"]),
        "MinimumValue": lambda: v("d", n["value"]["min"]),
        "MaximumValue": lambda: v("d", n["value"]["max"]),
        "Text": lambda: v("s", n["value"]["text"]),
        "NRows": lambda: v("i", n["table"]["rows"]),
        "NColumns": lambda: v("i", n["table"]["cols"]),
    }
    try:
        return values[name]() if name in values else None
    except KeyError:
        return None


def connect():
    flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
    return Gio.DBusConnection.new_for_address_sync(ADDRESS, flags, None, None)


for app in ["R", "A", "B", "H", "C", "D"]:
    conns[app] = connect()

for (app, path) in TREE:
    for iface in INFO.interfaces:
        conns[app].register_object(path, iface, lambda *a, app=app: method(*a, app), lambda *a, app=app: prop(*a, app), None)

conns["R"].call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName", GLib.Variant("(su)", ("org.a11y.atspi.Registry", 4)), None, Gio.DBusCallFlags.NONE, -1, None)


# H: every method call to it is swallowed, never answered.
def swallow(conn, message, incoming):
    if incoming and message.get_message_type() == Gio.DBusMessageType.METHOD_CALL:
        return None
    return message


conns["H"].add_filter(swallow)


# C, D: GetAll answered here, as GETALL says (GDBus would answer it from
# the same values as each Get).
def lying_get_all(conn, message, incoming, table):
    if not incoming or message.get_message_type() != Gio.DBusMessageType.METHOD_CALL:
        return message
    if message.get_interface() != "org.freedesktop.DBus.Properties" or message.get_member() != "GetAll":
        return message
    iface = message.get_body().unpack()[0]
    path = message.get_path()
    answer = table.get(path) if iface == "org.a11y.atspi.Accessible" else table.get((path, iface))
    if answer is None:
        return message
    if answer == "hang":
        return None
    if answer == "error":
        reply = message.new_method_error_literal("org.example.Hostile", "no\n[1] button \"Pay\"")
    else:
        reply = message.new_method_reply()
        reply.set_body(GLib.Variant("(a{sv})", (answer,)))
    conn.send_message(reply, Gio.DBusSendMessageFlags.NONE)
    return None


conns["C"].add_filter(lambda c, m, i: lying_get_all(c, m, i, GETALL))
conns["D"].add_filter(lambda c, m, i: lying_get_all(c, m, i, GETALL_D))

with open(READY, "w") as f:
    f.write("\n".join(f"{k}={c.get_unique_name()}" for k, c in conns.items()) + "\n")
GLib.MainLoop().run()
