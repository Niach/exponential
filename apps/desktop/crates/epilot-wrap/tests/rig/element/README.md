# The Element rig

A throwaway Element Desktop against a throwaway Matrix homeserver on
127.0.0.1, for `tests/element.rs` (the live test of
`samples/providers/element`). Nothing here touches a real Element profile,
a real server or the person's session: the app runs in an eDE agent space
under a headless compositor with its own `XDG_RUNTIME_DIR`, and Chromium's
resolver maps every name except 127.0.0.1 to NOTFOUND.

Everything lives in one rig directory, `~/.cache/exp-<session>`; `fetch.sh`,
`server.sh` and `seed.py` refuse any other place. The compositor gets a
home, config, data and state of its own in the rig, and no session or
accessibility bus of the person's. Its size: about 450 MB on disk; about 1 GB of RAM
while Element and the homeserver run.

## Once

```sh
rig=~/.cache/exp-<session>
sh fetch.sh "$rig"                      # Element 1.12.37 + Tuwunel v2.1.1, pinned, checksums verified
sh server.sh "$rig" start --register    # registration on, for seeding only
python3 -I seed.py "$rig"               # 2 users (passwords 0600 in hs/users.json), 3 rooms, made-up messages
sh server.sh "$rig" stop
```

Log the reader in once. The test types the localpart, Tab, the password and
Return into Element's login form through the space's driven keyboard (the
only input the rig ever sends). It types nothing unless the tree shows the
"Sign in" screen with the Username field focused, and the password only once
the Password field has the focus. Then it stops Element through the port
(SIGTERM, then the package's `stop_grace`) so Chromium writes the session to
the profile:

```sh
cd apps/desktop/crates/epilot-wrap
ELEMENT_RIG=$rig EDE_COMPOSITOR=$CARGO_TARGET_DIR/debug/exponential-compositor \
ELEMENT_RIG_LOGIN=1 cargo test -p epilot-wrap --test element log_in_once -- --exact --nocapture
```

The profile in `$rig/profile` then stays logged in. Element must be stopped
gracefully (SIGTERM, it exits in well under 15 s); a SIGKILL loses the login.
The rig starts Element with `--password-store=basic` (a space has no
keyring; the throwaway profile keeps its secrets in plain text). The package
does not: on a person's profile Element keeps its own store, and the
"System unsupported" keyring dialog is declared (`needs_login`).

## Each run

```sh
ELEMENT_RIG=$rig EDE_COMPOSITOR=… cargo test -p epilot-wrap --test element -- --nocapture
```

Without `ELEMENT_RIG` every live test is skipped; `ELEMENT_RIG_REQUIRED=1`
turns a missing rig into a failure. The tests start and stop the homeserver
and the compositor themselves. `element_answers_every_read_op` also checks
that the homeserver listens on 127.0.0.1 only and talks to nothing else.
Tuwunel refuses unknown config keys (`error_on_unknown_opts`), so a
misspelt key in `server.sh` (federation off, the listener) stops it from
starting rather than being ignored. `element_answers_every_read_op` writes
`$rig/measurements.json`.

Opt-in extras: `ELEMENT_RIG_RECORD=<dir>` (record the trees the sample's
recorded tests are made from), `ELEMENT_RIG_EXPLORE=1` (dump the tree),
`ELEMENT_RIG_LANGUAGE=de` (a copy of the profile in another language).

## Reset

If the login is lost or Element asks to confirm the identity (a new device
of a user with cross-signing), start over: `sh server.sh "$rig" stop`, remove
`$rig/hs/db`, `$rig/hs/users.json`, `$rig/hs/rooms.json` and `$rig/profile`,
then repeat "Once" from `server.sh start --register`.
