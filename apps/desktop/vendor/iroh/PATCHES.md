# Vendored iroh 1.4.1 (Exponential patch, #EXP-1484)

Source: the `iroh` 1.4.1 crate as published on crates.io
(checksum `e3689cab508af9bcef7816c1201b403595ec6aa20e7d15e1f9683bb4be4a5b17`),
by n0, inc. and the iroh contributors, licensed MIT OR Apache-2.0
(https://github.com/n0-computer/iroh). `LICENSE-BSD3` is the crate's own
notice for the Tailscale-derived code and is kept unchanged.

Consumed through `[patch.crates-io]` in `apps/desktop/Cargo.toml`. Remove the
patch and this directory once an iroh release carries the fix.

## Changes (Apache-2.0 section 4(b))

- `src/socket/remote_map/remote_state.rs`, `handle_connection_close`: when a
  closed connection was the only one carrying the selected path while other
  connections to the same remote remain, clear `selected_path` and call
  `select_path()`. Upstream keeps the dead path selected, so the next
  handshake to a peer that restarted on a new address and redialed goes to the
  dead socket until the handshake times out.
- ARC-88, a direct path that loses one direction:
  - `remote_state.rs`, `remote_state/path_state.rs`: a direct path that times
    out while the remote was heard over the relay marks its address silent for
    30 s, doubled up to 5 minutes when it happens again soon. The path is
    closed on the other connections too, and when the remote opens it again
    meanwhile. A major network change forgets it. If the relay was quiet as
    well (one side slept, no network), nothing is marked. Either way a direct
    path is looked for again once the remote is heard and no address is silent.
    And until the remote is heard no path is opened: a new one restarts the
    connection's idle timer, and a remote that is gone looked alive 6 s longer.
  - A dial leaves silent addresses out at first, uses the relay alone from 2 s
    on, everything from 5 s on, and then both in turns of 3 s: the remote
    answers a handshake only on the path whose copy came first, so one begun
    over the relay alone (enet-core starts a second one 3 s after the first)
    gets through when the first is answered on a direct path we hear nothing
    on. The direct addresses that did not answer then are silent for 30 s.
  - `remote_state.rs`: once a connection has a relay path, the others we dialled
    before the relay was known get one too: they had nothing to fall back to.
  - `src/fault.rs`, `src/socket.rs`: feature `fault-injection` (tests only)
    loses what arrives directly from a port, or everything.
- Packaging only: dropped `examples/`, `tests/`, `Cargo.lock`,
  `Cargo.toml.orig`, `.cargo_vcs_info.json` and the matching `[[example]]` /
  `[[test]]` targets from `Cargo.toml`. No other source is modified.
