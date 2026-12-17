#!/usr/bin/env python3
"""#EDE-27: an app with no window and no Wayland connection (a tray app,
a helper) that joins its space's accessibility bus (tests/space.rs).

    bus_app.py

Asks the session bus (DBUS_SESSION_BUS_ADDRESS) for org.a11y.Bus's
address and stays connected to that bus; whenever the bus goes it asks
again, every 50 ms, for as long as it runs. Reads and writes no file.
"""

import time

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

FLAGS = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION

while True:
    try:
        session = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        reply = session.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress", None, GLib.VariantType("(s)"), Gio.DBusCallFlags.NONE, 2000, None)
        a11y = Gio.DBusConnection.new_for_address_sync(reply.unpack()[0], FLAGS, None, None)
        while not a11y.is_closed():
            a11y.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetId", None, None, Gio.DBusCallFlags.NONE, 1000, None)
            time.sleep(0.05)
    except GLib.Error:
        time.sleep(0.05)
