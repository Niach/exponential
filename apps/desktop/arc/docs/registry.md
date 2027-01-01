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
| 5 | scanned offer (approver →) | `ver=1 ‖ user_pk [32] ‖ answer u8 ‖ name_len u8 ‖ name ‖ proof [32]` ([Scanning](#scanning)) |
| 6 | scan refused (→ approver) | `reason u8`: 1 used or too old, 2 wrong proof (an unknown one = 2) |

Registry export = `user_pk [32]`, then per entry `tag u8 (1 cert, 2 revocation) ‖ len u16 ‖ bytes`.

The **pairing code** (a computer uses the [compare code](#comparing)
instead) is enet-core's install code of the
device key (`install_code(hex device_pk)`, the first 50 bits of
`SHA-256("exp/enet/install-code/1" ‖ 0x00 ‖ device_pk)` in Crockford base32,
`XXXXX XXXXX`), the same code Exponential shows to approve an install.

### Scanning

A computer's QR code is a web link, so the phone's own camera opens the app:
`https://agentremotecontrols.com/c#1` + base64url(`secret [16] ‖ ticket bytes`).
The secret is 128 fresh random bits per code, works once and for 3 minutes;
the computer then shows a new code. The approver that scanned it sends the
scanned offer (tag 5) in place of the plain one:

- `proof` = keyed BLAKE2b-256(key = secret, `"device-registry/scan/v1"` ‖
  device_pk ‖ approver_pk ‖ the body before the proof). `approver_pk` is the
  approver's eNet endpoint id, `device_pk` the ticket's.
- `answer` = who the person wants to answer: 0 not chosen, 1 Exponential,
  2 Claude or Codex on the computer (an unknown one = 0). `name` = the
  approver's name. Only this offer carries them.
- An offer that isn't taken changes nothing on the computer and is answered
  with `scan refused`: 1 = scan the new code, 2 = go on with the plain offer
  (tag 1) and compare the codes.

A good proof means no codes are compared, and the computer hears nobody but
that approver from then on. The same offer once more gets the request again.
An approver that does not grant within 30 s is dropped and a new code shows.

The proof tells the computer about the phone, not the reverse: anyone can make
a link or print a code. So the phone:

- sends the scanned offer only for a link that the app's own scanner read. One
  from anywhere else (the phone's camera, a link, a message, a paste) or of
  unknown origin asks first ("Connect this computer?"), and then goes on with
  the plain offer to the link's ticket: both sides [compare](#comparing);
- never lets a computer from such a link replace the agent that answers now
  without asking;
- shows the computer's name only cleaned and shortened: the computer picks it;
- takes answers only from the ticket's endpoint id, and lets only that id dial
  back, only while it pairs;
- grants with `Approver::approve_scanned`: the request's `device_pk` is the
  ticket's, its kind is runner, and the certificate gets the cap `runner` and
  nothing else, whatever was asked for. The same rules hold when the codes
  were compared;
- never logs, stores or copies the link, and reads `https` links only;
- after "wrong proof" goes on to comparing only when the person chooses to.

The web page at `/c` (the app is not installed) loads no third-party script or
analytics, keeps nothing, and clears the fragment with `history.replaceState`.

### Comparing

A pasted `enet1…` ticket has no secret, and a link from outside the app's own
scanner proves nothing to the phone, so both people look: the phone sends the
plain offer (also while the scan code is showing), and both screens show the
compare code = the pairing code of `SHA-256("device-registry/compare/v1" ‖
device_pk ‖ user_pk)` (vector: `pairing.json` `compare_code`). It names both
ends. The phone grants once its person confirms; the computer holds the grant
until its own person confirms too. A no there forgets that peer, and its plain
offers are ignored until pairing is started again there (a scan by the app's
scanner is still taken). The no isn't sent, so a phone that already said yes
keeps the computer on its list and can't reach it. A no on the phone sends
`decline`, and the computer shows a new code. Only the peer whose offer the
computer took may grant or decline.

Vectors: `fixtures/registry/scan.json`.

An ARC pairs over BLE: the phone reads its `IdentityRecord` (arc-proto,
verified), shows the code of its ed25519 key, and certifies it with
`Approver::certify` (no request message: the IdentityRecord's signature
already proves the key).

## Presence

Each device writes `seen/<own hex>` (now + its ticket) periodically; a device
is online when it is connected now or announced within a TTL the app picks.
