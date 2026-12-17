# Device registry v1 (#ARC-5)

A user's devices, peer to peer. Reference: `crates/device-registry`; vectors:
`fixtures/registry/*.json` (the firmware and the phones replay them). The
crate is product-neutral (a kit candidate for Exponential and Rerusted).

Integers are **little-endian**; times are **unix seconds** unless named `_ms`.
Every signature is Ed25519 (RFC 8032) over `context ‖ bytes`, where `context`
is the ASCII string named, no terminator.

## User key

| | |
|---|---|
| seed | 32 random bytes; whoever holds it is the user |
| words | BIP39 English over the seed: 256 bits + the first 8 bits of SHA-256(seed), 24 × 11 bits. No PBKDF2 |
| user key | Ed25519 with secret seed `SHA-256("rerusted/user/1" ‖ seed)` |
| user_pk | its public key, 32 B |

The formulas are Rerusted's `identity::user`, unchanged: the same 24 words
are the same user there (its `user-v1` vectors are in `words.json`). The user
key lives on the devices that approve others (phones), in the OS keystore,
and is restored from the words.

## Why not Rerusted's `identity` as a dependency

Rerusted's crate (github.com/Niach/rerusted `crates/identity` at eba1129) was
ported, not depended on: its certificate (user, device, signer; 161 B) has no
kind, capabilities, name or times; revocation and membership live in its team
log, not in eNet's last-writer-wins records; its `UserKey` signs only its own
format; and it pulls in `teamlog` and HPKE. The user key and the 24 words are
kept byte for byte, so the same words are the same user in both.

**Trade-off:** Rerusted keeps the seed on no device
and lets devices vouch for each other in certificate chains. Here:

- the user key lives on the approving phones (OS keystore), restored from the
  words;
- there are no chains: the user key signs every certificate, so a cert is one
  fixed ≤ 183 B record and a firmware checks it with one Ed25519 verify;
- a lost or stolen approving phone holds the user key: re-seed (new 24 words,
  re-pair every device) and revoke the lost phone under the old key so the
  devices still on it refuse it meanwhile.

## Certificate

```text
off  size
0    1    ver = 1
1    32   user_pk
33   32   device_pk        the device's ed25519 key = its eNet endpoint id
65   1    kind             1 remote, 2 phone, 3 runner, 4 desktop, other = kept
66   4    caps             bit 0 remote, 1 runner, 2 local-model; unknown bits kept
70   8    issued_at
78   8    expires_at       0 = never
86   1    name_len         ≤ 32
87   n    name             UTF-8
87+n 64   sig              Ed25519(user key, "device-registry/cert/v1" ‖ bytes[0 .. 87+n])
```

151 + n bytes, at most 183. It travels as key 2 of the Noise handshake
payloads (`docs/proto.md`). A verifier with Monocypher:

1. `ver == 1`, `len == 151 + name_len`, `name_len ≤ 32`;
2. `user_pk` == the user it was paired to; `device_pk` == the peer's
   ed25519 key from payload key 1 (whose X25519 form arc-proto already
   matched to the Noise static);
3. `crypto_ed25519_check(sig, user_pk, "device-registry/cert/v1" ‖ bytes[0..87+n])`;
4. `expires_at == 0 || now < expires_at` (when it knows the time);
5. the caps it needs: the ARC accepts an endpoint whose caps have `runner`
   or `local-model`; an endpoint needs `remote` from the ARC;
6. `device_pk` not in its revocation list.

Only the user key signs certificates (no chains): one verify, one fixed
record. A newer certificate (larger `issued_at`) for the same device replaces
the older one; that is how caps or the name change.

`chain.json` carries the whole chain: user → ARC cert + endpoint cert → a
handshake whose msg2/msg3 payloads carry them (the seeds and ephemerals of
`fixtures/proto/handshake.json`). Once a user is pinned, the ARC checks the
msg2 cert itself and presents its own in msg3. The phone hands the ARC its
cert and revocations over LOCAL `cert` / `revoked` (#ARC-3 amendments 2).

## Revocation

```text
0   1   ver = 1
1   32  user_pk
33  32  device_pk
65  8   revoked_at
73  64  sig   Ed25519(user key, "device-registry/revoke/v1" ‖ bytes[0..73])
```

137 bytes. A revocation is kept forever: every certificate issued at or
before `revoked_at` stays refused, the one the device still carries
included. Only a certificate the user key signs later (`issued_at >
revoked_at`) brings the key back: that is how scanning a forgotten ARC's QR
pairs it again (#ARC-18; the phone issues it at `revoked_at + 1` or later). A
newer revocation revokes it again. Every holder reaches the same verdict in
any order. An ARC is only told the revocations in force.

## Rules (enet-core `install_trust`, applied to devices)

- The list grows only by a certificate the device verified itself.
- It shrinks by a revocation; a revocation once seen is kept, whatever the
  records space later says.
- eNet access follows the list: current devices are allowed, revoked and
  expired ones are refused and their links cut.

## Records space

Space id = `SHA-256("device-registry/space/v1" ‖ user_pk)`, on enet-core's
signed last-writer-wins records. Keys (lowercase hex of the device key):

| key | value | written by |
|---|---|---|
| `cert/<hex>` | certificate | an approver |
| `revoked/<hex>` | revocation | an approver; every holder writes it back if overwritten |
| `seen/<hex>` | `seen_ms u64 ‖ enet1… ticket (UTF-8)` | that device only (record author == key) |

Values are checked by the rules above, never trusted for being in the space.

## Pairing

The new device shows its `enet1…` ticket (QR); an approver scans it and they
talk over eNet chat (the new device opens its access for the pairing window).
Over BLE the same bytes travel on the link. Every message is `tag u8 ‖ body`:

| tag | message | body |
|---|---|---|
| 1 | offer (approver →) | `user_pk [32]` |
| 2 | request (→ approver) | `ver=1 ‖ device_pk [32] ‖ kind u8 ‖ caps u32 ‖ name_len u8 ‖ name ‖ sig [64]`, sig = Ed25519(device key, `"device-registry/pair/v1"` ‖ bytes before sig) |
| 3 | grant (approver →) | `cert_len u8 ‖ cert ‖ registry export` |
| 4 | decline | empty |

Registry export = `user_pk [32]`, then per entry `tag u8 (1 cert, 2 revocation) ‖ len u16 ‖ bytes`.

Both screens show the **pairing code**: enet-core's install code of the
device key (`install_code(hex device_pk)`, the first 50 bits of
`SHA-256("exp/enet/install-code/1" ‖ 0x00 ‖ device_pk)` in Crockford base32,
`XXXXX XXXXX`), the same code Exponential shows to approve an install.

An ARC pairs over BLE: the phone reads its `IdentityRecord` (arc-proto,
verified), shows the code of its ed25519 key, and certifies it with
`Approver::certify` (no request message: the IdentityRecord's signature
already proves the key).

## Presence

Each device writes `seen/<own hex>` (now + its ticket) periodically; a device
is online when it is connected now or announced within a TTL the app picks.
