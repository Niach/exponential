"""Seeds the Element rig's throwaway homeserver (server.sh, started with
--register) through the client-server API: two test users with passwords
this script generates (kept 0600 in <rig>/hs/users.json, never printed) and
three rooms with made-up messages. Idempotent: an existing users.json means
it is done.

    python3 -I seed.py <rig dir>

Also writes <rig>/hs/rooms.json (room name -> room id; the live test
opens a room by Element's deep link at launch, never by input).

Who reads: `reader` (logged in to Element by the live test). `writer` posts
the messages the reader has not read, so Element shows unread counts:
  Garden Club  reader 1, then writer 3   -> 3 unread
  Book Swap    writer 2                  -> 2 unread
  Rig Notes    reader 2                  -> 0 unread
"""

import json
import os
import secrets
import sys
import time
import urllib.parse
import urllib.request

PORT = int(os.environ.get("ELEMENT_RIG_PORT", "38461"))
BASE = f"http://127.0.0.1:{PORT}"

ROOMS = [
    ("Garden Club", [
        ("reader", "Has anyone seen the new tulip beds by the pond?"),
        ("writer", "Yes, the yellow ones opened this morning."),
        ("writer", "Bring gloves on Saturday, we are moving the compost."),
        ("writer", "Seed swap is at ten, next to the shed."),
    ]),
    ("Book Swap", [
        ("writer", "I left three mystery novels on the shelf."),
        ("writer", "Who borrowed the atlas? It is due back."),
    ]),
    ("Rig Notes", [
        ("reader", "Note to self: water the ferns."),
        ("reader", "Second note: the kettle is descaled."),
    ]),
]


def call(method, path, body=None, token=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(BASE + path, data=data, method=method)
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            return json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        payload = json.loads(e.read() or b"{}")
        if e.code == 401 and "session" in payload:
            return payload
        raise SystemExit(f"seed.py: {method} {path.split('?')[0]}: {e.code} {payload.get('errcode')} {payload.get('error')}")


def register(name, password, reg_token):
    first = call("POST", "/_matrix/client/v3/register", {"username": name, "password": password, "inhibit_login": False})
    if "access_token" in first:
        return first
    auth = {"type": "m.login.registration_token", "token": reg_token, "session": first["session"]}
    return call("POST", "/_matrix/client/v3/register", {"username": name, "password": password, "auth": auth, "initial_device_display_name": "seed"})


def write_rooms(rooms_file, writer, token=None):
    """The seeded rooms by name, as the writer (never the reader: its read
    state is what Element shows) sees them."""
    own = token is None
    if own:
        token = call("POST", "/_matrix/client/v3/login", {"type": "m.login.password", "identifier": {"type": "m.id.user", "user": writer["user_id"]}, "password": writer["password"], "initial_device_display_name": "seed"})["access_token"]
    rooms = {}
    for room in call("GET", "/_matrix/client/v3/joined_rooms", None, token)["joined_rooms"]:
        name = call("GET", f"/_matrix/client/v3/rooms/{urllib.parse.quote(room)}/state/m.room.name/", None, token).get("name")
        if name in [n for n, _ in ROOMS]:
            rooms[name] = room
    if own:
        call("POST", "/_matrix/client/v3/logout", {}, token)
    with open(rooms_file, "w") as f:
        json.dump(rooms, f)


def rig_dir(arg):
    """The rig lives under ~/.cache/exp-<session> (as fetch.sh and
    server.sh insist): a wrong argument never gets the users' passwords."""
    rig = os.path.realpath(arg)
    cache = os.path.realpath(os.path.expanduser("~/.cache"))
    first = os.path.relpath(rig, cache).split(os.sep)[0]
    if not first.startswith("exp-"):
        sys.exit(f"seed.py: the rig lives under ~/.cache/exp-<session>, not {rig}")
    return rig


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: python3 -I seed.py <rig dir>")
    rig = rig_dir(sys.argv[1])
    hs = os.path.join(rig, "hs")
    users_file = os.path.join(hs, "users.json")
    rooms_file = os.path.join(hs, "rooms.json")
    if os.path.exists(users_file):
        if not os.path.exists(rooms_file):
            write_rooms(rooms_file, json.load(open(users_file))["writer"])
        print("seeded already")
        return
    reg_token = open(os.path.join(hs, "registration-token")).read().strip()
    users = {}
    tokens = {}
    for name, display in (("reader", "Rig Reader"), ("writer", "Rig Writer")):
        password = secrets.token_urlsafe(18)
        r = register(name, password, reg_token)
        users[name] = {"user_id": r["user_id"], "password": password}
        tokens[name] = r["access_token"]
        call("PUT", f"/_matrix/client/v3/profile/{urllib.parse.quote(r['user_id'])}/displayname", {"displayname": display}, tokens[name])
    for room_name, messages in ROOMS:
        room = call("POST", "/_matrix/client/v3/createRoom", {"name": room_name, "preset": "private_chat", "invite": [users["writer"]["user_id"]]}, tokens["reader"])["room_id"]
        call("POST", f"/_matrix/client/v3/join/{urllib.parse.quote(room)}", {}, tokens["writer"])
        for i, (who, text) in enumerate(messages):
            txn = f"seed-{int(time.time() * 1000)}-{i}"
            event = call("PUT", f"/_matrix/client/v3/rooms/{urllib.parse.quote(room)}/send/m.room.message/{txn}", {"msgtype": "m.text", "body": text}, tokens[who])
            if who == "reader":
                # The reader has read up to their own message.
                call("POST", f"/_matrix/client/v3/rooms/{urllib.parse.quote(room)}/receipt/m.read/{urllib.parse.quote(event['event_id'])}", {}, tokens["reader"])
            time.sleep(0.05)
    write_rooms(rooms_file, users["writer"], tokens["writer"])
    # The seeding devices go: Element logs in as a device of its own.
    for name in tokens:
        call("POST", "/_matrix/client/v3/logout", {}, tokens[name])
    fd = os.open(users_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w") as f:
        json.dump(users, f)
    print(f"seeded: 2 users, {len(ROOMS)} rooms, {sum(len(m) for _, m in ROOMS)} messages")


if __name__ == "__main__":
    main()
