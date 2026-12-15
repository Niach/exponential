#!/usr/bin/env python3
"""#EDE-27: a throwaway app for epilot-tree's headless test (tests/space.rs).

    tree_app.py <gtk3|gtk4|qt> <app id>

One window, "Tree Fixture <toolkit>": an entry named "Query", a password
entry named "Secret" holding "hunter2", a "Press me" button that sets the
label to "pressed <n>", a "Remember" check box, and (GTK3, Qt) a two-column
table "Title"/"User" with two rows. It reads and writes no file.
"""

import sys

TOOLKIT, APP_ID = sys.argv[1], sys.argv[2]
if TOOLKIT == "gtk3":
    # GTK3 names its Wayland app_id after the program, not the application.
    from gi.repository import GLib

    GLib.set_prgname(APP_ID)
TITLE = f"Tree Fixture {TOOLKIT}"
ROWS = [("Mail", "me"), ("Bank", "you")]


def gtk3():
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gio, Gtk

    def activate(app):
        window = Gtk.ApplicationWindow(application=app, title=TITLE)
        window.set_default_size(420, 320)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        entry = Gtk.Entry()
        entry.get_accessible().set_name("Query")
        secret = Gtk.Entry()
        secret.set_visibility(False)
        secret.set_text("hunter2")
        secret.get_accessible().set_name("Secret")
        label = Gtk.Label(label="pressed 0")
        button = Gtk.Button(label="Press me")
        presses = [0]

        def pressed(_):
            presses[0] += 1
            label.set_text(f"pressed {presses[0]}")

        button.connect("clicked", pressed)
        check = Gtk.CheckButton(label="Remember")
        store = Gtk.ListStore(str, str)
        for row in ROWS:
            store.append(list(row))
        table = Gtk.TreeView(model=store)
        table.get_accessible().set_name("Entries")
        for i, title in enumerate(["Title", "User"]):
            table.append_column(Gtk.TreeViewColumn(title, Gtk.CellRendererText(), text=i))
        for widget in (entry, secret, button, label, check, table):
            box.pack_start(widget, False, False, 0)
        window.add(box)
        window.show_all()

    app = Gtk.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)
    app.connect("activate", activate)
    app.run([])


def gtk4():
    import gi

    gi.require_version("Gtk", "4.0")
    from gi.repository import Gio, Gtk

    def activate(app):
        window = Gtk.ApplicationWindow(application=app, title=TITLE)
        window.set_default_size(420, 320)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        entry = Gtk.Entry()
        entry.update_property([Gtk.AccessibleProperty.LABEL], ["Query"])
        secret = Gtk.PasswordEntry()
        secret.set_text("hunter2")
        secret.update_property([Gtk.AccessibleProperty.LABEL], ["Secret"])
        label = Gtk.Label(label="pressed 0")
        button = Gtk.Button(label="Press me")
        presses = [0]

        def pressed(_):
            presses[0] += 1
            label.set_text(f"pressed {presses[0]}")

        button.connect("clicked", pressed)
        check = Gtk.CheckButton(label="Remember")
        for widget in (entry, secret, button, label, check):
            box.append(widget)
        window.set_child(box)
        window.present()

    app = Gtk.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)
    app.connect("activate", activate)
    app.run([])


def qt():
    from PyQt6.QtWidgets import QApplication, QCheckBox, QLabel, QLineEdit, QPushButton, QTableWidget, QTableWidgetItem, QVBoxLayout, QWidget

    app = QApplication(sys.argv[:1])
    app.setDesktopFileName(APP_ID)
    window = QWidget()
    window.setWindowTitle(TITLE)
    window.resize(420, 320)
    layout = QVBoxLayout(window)
    entry = QLineEdit()
    entry.setAccessibleName("Query")
    secret = QLineEdit()
    secret.setEchoMode(QLineEdit.EchoMode.Password)
    secret.setText("hunter2")
    secret.setAccessibleName("Secret")
    label = QLabel("pressed 0")
    button = QPushButton("Press me")
    presses = [0]

    def pressed():
        presses[0] += 1
        label.setText(f"pressed {presses[0]}")

    button.clicked.connect(pressed)
    check = QCheckBox("Remember")
    table = QTableWidget(len(ROWS), 2)
    table.setAccessibleName("Entries")
    table.setHorizontalHeaderLabels(["Title", "User"])
    for r, row in enumerate(ROWS):
        for c, text in enumerate(row):
            table.setItem(r, c, QTableWidgetItem(text))
    for widget in (entry, secret, button, label, check, table):
        layout.addWidget(widget)
    window.show()
    app.exec()


{"gtk3": gtk3, "gtk4": gtk4, "qt": qt}[TOOLKIT]()
