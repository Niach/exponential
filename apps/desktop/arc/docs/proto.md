# ARC wire v1

The protocol between the ARC, the phone and an agent endpoint. It is frozen
in #ARC-3 ("ARC wire v1: frozen" + amendments 1–18, 21–23). Changing it needs a v2
or the lead's OK. The reference implementation is `crates/arc-proto`; the
test vectors are in `fixtures/proto/*.json` (all byte strings are lowercase
hex). Every implementation (firmware, phones, `arcd`, bridge) replays those
vectors byte for byte.

Regenerate or check the vectors:

```sh
cargo test -p arc-proto --test fixtures                    # fails on drift
ARC_PROTO_BLESS=1 cargo test -p arc-proto --test fixtures  # rewrites them
```

## Roles and keys

- **ARC** = Noise initiator. **Endpoint** = the agent endpoint the user
  picked: a runner (`arcd`) or the phone itself (local model, bridge
  backends). When the phone is not the endpoint it only relays, and it can't
  read sealed frames.
- Every party has an ed25519 identity (its eNet key). Its Noise static key
  is the X25519 form of that key, as libsodium's
  `crypto_sign_ed25519_{pk,sk}_to_curve25519` computes it:
  - public = the Montgomery u of the Edwards point (rejecting small-order
    and non-prime-order points);
  - secret = `clamp(SHA-512(seed)[0..32])`.
  - `arc_proto::identity::{ed25519_pk_to_x25519, ed25519_sk_to_x25519}`;
    vectors in `identity.json` (`x25519_*`) and `handshake.json`
    (`static_*`).

## GATT

Service `8d3f0001-5b1e-4c6a-9b7e-2c0a6f3c1a00`; characteristics
`8d3f00NN-5b1e-4c6a-9b7e-2c0a6f3c1a00`.

Since amendments 11 (#ARC-18) the link is not bonded: access is gated by the
Noise session. Without one, only identity (02) and HANDSHAKE framing on 04/05
are served; SEALED, LOCAL, DISPLAY and OTA need an established session, and a
connection with no session after 10 s is dropped. (Before: every
characteristic needed an LESC-bonded, encrypted, MITM-protected link.)

| NN | name | props | content |
|---|---|---|---|
| 02 | identity | read | `IdentityRecord` |
| 03 | command | (removed in v1) | |
| 04 | uplink | notify | link frames ARC → phone |
| 05 | downlink | write, write-no-rsp | link frames phone → ARC |
| 06 | display | write-no-rsp | link frames of kind DISPLAY, and SEALED ones with a SCREEN (amendments 31) |

The phone requests an ATT MTU of 247. Each GATT value carries MTU − 3 bytes.

## IdentityRecord

`ver u8 = 1 | ed25519_pk [32] | p256_pk [65, SEC1 uncompressed] | ed_sig [64] | p256_sig_len u8 | p256_sig DER`, at most 235 B.

- `signed_bytes = "arc/identity/v1" ‖ ed25519_pk ‖ p256_pk`
- `ed_sig` = Ed25519(ed25519 key, `signed_bytes`). Verifiers use strict
  verification.
- `p256_sig` = ECDSA-P256-SHA256 with the #CHRM-8 device key over
  `signed_bytes`, DER-encoded (≤ 72 B). This binds the ed25519 key to the
  device key.

`IdentityRecord::{sign, encode, decode, verify}`. Vector: `identity.json`,
including invalid records and the error each must produce.

## Link frames

One GATT value is one fragment: `hdr u8 | seq u8 | body…`.

- `hdr`: bit 7 = FIRST, bit 6 = LAST, bits 0-5 = kind.
- `seq` is a message counter per direction and per characteristic. It
  wraps, and every fragment of one message carries the same value.
- A reassembled body is at most 4096 B.
- The reassembler starts a message on FIRST. When a FIRST arrives while
  another message is incomplete, that message is dropped. A non-FIRST
  fragment whose seq or kind doesn't match the message in progress (or
  that arrives with none in progress) drops the message and is rejected
  (`gap`). A lost *middle* fragment can't be detected here, because all
  fragments share `seq` and carry no index; the AEAD, Noise or CBOR layer
  above rejects the short message instead.
- An empty body is a single FIRST|LAST fragment.

| kind | name | body |
|---|---|---|
| 0x01 | HELLO | `proto_ver u8 = 1 \| max_msg u16 LE \| features u32 LE` (trailing bytes ignored) |
| 0x02 | HANDSHAKE | a Noise message |
| 0x03 | SEALED | a transport message whose plaintext is not audio |
| 0x04 | CLOSE | `code u8`: `0x10` pairing (amendments 11: the ARC shows a pairing code and drops a connection that isn't pairing; back off 30 s, retry only once the advert has no tag) |
| 0x05 | LOCAL | plaintext CBOR, phone ↔ ARC only ([LOCAL](#local-messages)) |
| 0x06 | DISPLAY | plaintext display list (#CHRM-4), display characteristic only; only for an ARC or an endpoint without [amendments 31](#screens-in-the-session) |
| 0x07 | SEALED_AUDIO | a transport message whose plaintext is AUDIO or AUDIO_END |

How the phone writes the downlink: SEALED_AUDIO fragments go out as write
**without** response, every other kind as write **with** response, all in one
queue and in order. A write of one sort never starts before the one ahead of
it is finished (with response: answered; without: taken by the phone's
Bluetooth stack), because fragments share a `seq` and the events around
speech and AUDIO_END must not overtake the audio. Each write with response
takes two connection intervals, 33 a second at 15 ms, and speech is 50
packets a second (#ARC-59). A value the stack refuses is tried again, not
dropped.

Unknown kinds are reassembled and then ignored. Code:
`frame::{fragment, Fragmenter, Reassembler, Hello, Close}`. Vectors:
`frames.json` has every kind, an empty body, multi-fragment messages at
MTU 247 and 23, and `reassembly` step lists with the expected result of
each push (pending | message | gap | too_large).

## Handshake

`Noise_XX_25519_ChaChaPoly_BLAKE2b`, prologue `"arc/noise/v1"`. The ARC
initiates on connect and whenever the endpoint changes.

- msg1 → `e`, empty payload (a non-empty one is ignored)
- msg2 ← `e, ee, s, es`, payload = CBOR `{1: endpoint ed25519_pk (bstr 32), 2: device cert (bstr, optional until #ARC-5), 4: can (uint, optional)}`
- msg3 → `s, se`, payload = CBOR `{1: ARC ed25519_pk, 2: cert (optional), 3: waits_for (uint or null, optional), 4: can (uint, optional)}`

`can` = a bit field of what this side can; bit 0:
[screens in the session](#screens-in-the-session); bit 1, in msg3 only:
[pictures](#pictures), which implies bit 0; bit 2 (value 4, amendments 37), in
msg3 only: the ARC shows [every question in full](#questions). Unknown bits are
ignored, and a value that is no uint counts as 0.

Unknown keys are ignored. `waits_for` (amendments 30, #ARC-109) = the turn
the ARC still waits for the answer to, `null` = for none. An ARC sends the key
only if it repeats a `talk.cancel` that got no session, as the first message of
the next one; and not in its first handshake after a restart, since it doesn't
keep that cancel.

- With the key, the handshake never stops the agent's work. Only these do: the
  person cancels or asks something new, the ARC or its phone is removed, the
  endpoint stops, or the agent's own time limit.
  - A number: that turn goes on, or its answer goes out once more under its
    number, before the first `state`; spoken only if it is at most 60 s old. Of
    the rest, only what never went out is given, and only shown. A number the
    endpoint doesn't know: `state idle`; if another turn of this ARC is at
    work, `thinking` follows within seconds.
  - `null`: a turn at work goes on, also a question not understood yet, and
    the first `state` is `thinking`.
  - The answer to a turn that goes on and that the ARC doesn't wait for is
    shown, not spoken, and then the `state` is `idle`.
- Without it (every older ARC, or a restart) a turn without an answer ends: it
  may have been cancelled, and the cancel lost. One that went on while the
  phone was away still does.
- With `null` or without the key, an answer that never went out goes out once,
  and nothing that was sent is sent again. (An endpoint from before this rule
  takes `null` for no key.)
- What the agent says after its answer is a normal `reply` under the same
  number, shown and not spoken; it waits up to 10 minutes for an ARC that is
  away.
- An open question of the agent is asked again while its turn goes on.
- A new `talk.start` throws away what is kept under its number.
- The first `state` is `thinking` also while a spoken question is not
  understood yet.

Each side checks that the peer's Noise static key equals the X25519 form
of the payload's ed25519 key. It then asks its trust policy about that
key:

- On the ARC, the policy is the endpoint list the phone writes over LOCAL
  `trust`, until #ARC-5 certificates replace it.
- On the endpoint, it is the #ARC-5 registry.

`noise::Initiator::{start, read_msg2}` and
`noise::Responder::{respond, read_msg3}` take the trust callback. They
return `Established { peer, handshake_hash, transport }`.

Vector: `handshake.json` (`msg3_variants`: msg3 with `waits_for`, with
`null` in it, and with a key nobody knows; `sealed_screens`: msg2 and msg3 with
key 4). It has both identities, fixed ephemerals
(`*_with_ephemeral`, feature `test-vectors`, tests only), the three
messages, both payloads, the 64-byte handshake hash and the split keys
`k1` (ARC → endpoint) and `k2` (endpoint → ARC). The generator also checks
these against snow's own transport.

## Transport

After Split, `k1` carries ARC → endpoint and `k2` carries endpoint → ARC.

`ctr u64 LE | ChaCha20-Poly1305-IETF(k, nonce = 00 00 00 00 ‖ ctr LE, aad = empty, plaintext)`

- The overhead is 24 B. Counter 2^64 − 1 is reserved.
- The counter is explicit, so audio over lossy, reordering eNet datagrams
  still decrypts.
- The receiver keeps a 64-message replay window: the newest counter and
  the 63 below it. It rejects a counter it has already seen, or one more
  than 63 behind the newest (`replay`). The window only advances after a
  message authenticates, so a forgery can't burn a counter.
- Counters start at 0 for each handshake.
- Amendments 27 (#ARC-94): when the phone's connection goes, the computer keeps
  the ARC's session for up to 24 hours, in memory only, for the same phone (by
  its key). The keys, the counters and the replay window live and die together:
  never copied, rebuilt or reset, and wiped when the session ends. Frames lost
  meanwhile are a gap, which both sides accept. A new handshake replaces the
  session at any time. Removing the phone or the ARC ends it at once; both are
  checked again when the phone comes back and with every message of the ARC.
  The phone's device list comes first then; without one (none within 2 s, or an
  empty one) the kept session is dropped and the ARC makes a new handshake.
  A question of which nothing arrives for 10 s and whose `talk.end` never came
  is thrown away, never asked. Nor is one that lacks more than 500 ms in one
  piece or 1 s in all: by `seq` from 0, and for its end by the `frames` of
  `talk.end`, else of AUDIO_END. Without either, by the time from the last AUDIO
  and from `talk.start` to `talk.end`; if more than 75 AUDIO came within the
  last second, held back on the way, the time says nothing and the question
  isn't asked either. The ARC gets an empty final `transcript`, a `reply` that
  says to ask again, and `state idle`. Smaller holes are filled with silence.
  Limit, as for a handshake: a removal another device made while the computer
  was offline counts once a device that knows of it tells the computer; the
  returning phone may not know it yet.
- Amendments 38 (#ARC-67), `devices.changed {}`, phone → endpoint, `AV1` COMMAND:
  the phone's device list has a new certificate or removal. It goes to each of
  the user's computers the phone is connected to, once the change is in its own
  list. The endpoint fetches the list again, one fetch at a time and once more if
  another change is announced meanwhile; nothing waits for it. It also fetches
  the list with a phone's first message after its own start, as after a return.
  An older endpoint ignores the message.
- Amendments 39 (#ARC-134), `pictures.web {on: bool, at: uint}`, `AV1`, as a
  COMMAND phone → endpoint and as an EVENT endpoint → phone: "Load pictures from
  the web" and when the person set it (unix seconds). See [Pictures](#pictures).
- Amendments 40 (#ARC-3), `AV1`: a phone signs Claude or Codex in on a computer.
  COMMAND `agent.sign_in`, `agent.sign_in.code` and `agent.sign_in.cancel`, EVENT
  `agent.sign_in.info`. See
  [Claude's and Codex's sign-in](#claudes-and-codexs-sign-in-amendments-40-arc-3).

`transport::{Transport, Sender, Receiver, ReplayWindow}`. Vector:
`transport.json` has messages in both directions and a `receive` sequence
with out-of-order, replayed, too-old, tampered and truncated messages and
the expected result of each (ok | replay | decrypt | malformed).

## Sealed plaintext

`type u8 | body`. Unknown types and unknown `"t"` values are ignored, not
treated as errors.

| type | name | body |
|---|---|---|
| 0x01 | AUDIO | `stream u8 \| seq u16 LE \| Opus frame` (16 kHz mono, 20 ms). Streams 0x00-0x7F: ARC → endpoint (mic); 0x80-0xFF: endpoint → ARC (TTS) |
| 0x02 | AUDIO_END | `stream u8 \| frames u16 LE` |
| 0x10 | COMMAND | CBOR map, ARC → endpoint |
| 0x11 | EVENT | CBOR map, endpoint → ARC |
| 0x12 | PAIR | `proof[32]`, phone → ARC: the first transport message of a session started from a scanned QR ([Scan to connect](#scan-to-connect)) |
| 0x13 | SCREEN | one DISPLAY message, endpoint → ARC, at most 4071 B ([amendments 31](#screens-in-the-session)) |

AUDIO and AUDIO_END travel in SEALED_AUDIO link frames; everything else
travels in SEALED frames (`Sealed::link_kind`).

### Screens in the session

Amendments 31 (#ARC-115). A DISPLAY message in plain can be read by the phone
that relays it and by anyone near enough to hear the radio, and a stranger there
could send one. So the screens go inside the session, as SCREEN:

- The ARC says in msg3 that it takes them (`can` bit 0), the endpoint in msg2
  that it sends them. Both are said in the handshake, encrypted and bound to the
  keys, so nobody on the way can take them out; `display.refresh`, which is
  plain, decides nothing.
- An endpoint that said it sends **every** screen of a session with such an ARC
  as SCREEN. To an ARC that didn't say it, it sends DISPLAY as before.
- An ARC takes **no** DISPLAY in a session whose endpoint said it. From one that
  didn't, it takes them as before.
- What a message says and how screens are asked for stays the same: a lost part,
  or one that doesn't decode, is answered with `display.refresh`.
  `display.clear` and `display.refresh` stay LOCAL. An endpoint that learns that
  something it sent never reached the phone sends a keyframe.
- The ARC takes the SEALED frame on 06 and on 05. The phone writes it on 06,
  without response, so a screen doesn't hold up speech; one that relays knows it
  by the envelope's key 4 ([Over eNet](#over-enet)). An older phone writes it on
  05 like any SEALED.

### Pictures

Amendments 34 (#ARC-134). Whoever lays out the ARC's screen also gets its
pictures ready: loads, crops, scales and packs them. The ARC only fetches the
finished file, checks it and paints it.

- The ARC says in msg3 that it paints pictures: `can` bit 1. It implies bit 0,
  because pictures only travel inside the session. Without it nothing below is
  used, and a picture's description is on the screen as text.
- The screen names a picture with the op `7 IMAGE [7, x, y, w, h, r, pic]`
  ([micro-display.md](../../../../packages/exponential-ui/docs/micro-display.md)),
  only inside a SCREEN. `w` and `h` are the picture's own size, 1 to 466 px each:
  the ARC never scales. `r` = the corner radius, at most half of the shorter side
  (a circle: `r` = `w`/2). `pic` = the first 4 bytes of the file's SHA-256, big
  endian.
- `pic` is only there to find transfer errors. So the ARC always forgets its
  pictures when the session ends or another agent is picked. The list of pictures
  that failed (`pic.bad`) ends with the session too.
- Whoever lays out the screen forgets them with another agent as well. After the
  session of the last ARC it keeps the finished ones for that ARC, in memory only
  and at most 5 minutes, so that a short break doesn't load them again. They go
  before that with a new screen, when loading from the web is switched off, when
  that ARC is removed or another one connects, and when somebody else is signed in.
- The ARC has one request open at a time: COMMAND `pic.get {id, off, n}`, with
  `id` = `pic`. The answer is up to `n` EVENTs `pic.part {id, size, off, d}`, one
  after another from byte `off` on, or `pic.none {id}` when that picture isn't on
  the ARC's current screen (any more) or `off` is at or past its end. Without an
  answer the ARC asks again after 5 s, at most twice.
- `n` = 1 to 8. The sender takes a larger one as 8, a missing one or 0 as 1. It
  stops at the end of the file. A new request replaces what is left of the last.
- Every `pic.part` has exactly 960 B, except the last one of the file.
- `pic.*` counts only inside the session. A LOCAL message of that name is ignored.
- The ARC takes a part only if it answers its open request (`id`, the next `off`,
  and `size` as in the first part), is not empty and stays inside `size`, and
  `size` is at most 48 KB. With all parts there it checks the hash, then the JPEG header.
  Until then the picture's place keeps its plain area.
- COMMAND `pic.bad {id}`: the picture didn't work there: a wrong hash or size, a
  file it can't decode, no memory for it, or no answer after the two repeats. The
  endpoint puts the description in its place and doesn't send this picture again in
  this session. After a `pic.none` it does the same by itself if the ARC's current
  screen has that picture; a late request for an earlier screen spoils nothing.
- The file: a baseline JPEG, 8 bit, 3 components, YCbCr 4:2:0 or 4:4:4, exactly
  `w` x `h`, without metadata, at most 48 KB (25 KB is the aim).
- A screen has at most 4 pictures, together at most as many pixels as the round
  screen has (466 x 466). The rest are descriptions.
- A screen never waits for its pictures. It goes out at once with a plain area in
  their place; once one is ready, the next diff brings its IMAGE op. If one isn't
  ready within 10 s, the diff brings the description.
- Speech goes first: a `pic.part` never holds up audio that is due. The parts of
  one request don't leave in one burst: due audio goes out between them.
- On `talk.start` the sender drops the parts that haven't gone out yet. The ARC
  asks again later.

Where a picture may come from:

- **A file** only for the drawing tool of an agent that runs on this very
  computer. Where a screen comes from travels with it; one from a
  chat or the phone, and one that was stored and read back, names no files. Only a regular file (checked on the opened file), no network path, at
  most 10 MB.
- **`https`** for these screens as well, and for one from a chat, but for that one
  only when the person switched it on (below). Port 443, no user name in the
  address, no cookies, no sign-in, no proxy, at most 3 redirects. Every address the
  name resolves to must be a public one, and the connection goes to exactly the one
  that was checked; each redirect is checked the same way. At most 10 MB, counted
  while reading, and 10 s for everything.
- **Nothing** for the screen of an app, or one of unknown origin: the computer loads
  no picture for it, also after new data and when it was stored and read back. The ARC
  gets the description (`alt`) in its place and the rest of the screen as usual, and a
  picture is no reason to refuse such a screen.
- **The switch** (amendments 39) is one for the person's phones and computers, off
  until they turn it on in the app. Off = no request and no name lookup, and the
  ARC shows the description. Turning it off also stops what is loading and takes
  away what is on the screen.
  - A phone sends `pictures.web` to each of the user's computers it is connected to
    when the person changes it, and again on every new connection. Where it was
    never touched or told, it sends nothing.
  - The computer takes it from a phone in the user's device list, as
    `apps.choose`, and keeps the choice with the newest `at`; of two with the same,
    off. An `at` ahead of its clock counts as now, but only the first time. Off is
    also taken if the kept `at` lies ahead of its clock.
  - It answers with what it keeps, tells a phone that connects, and every connected
    phone when it takes a new choice. Never told = off, and it says nothing.
  - The phone takes over a newer `at`, also where the switch was never touched; of
    two with the same, off. It also takes over an older `at` with the same `on`: its
    own clock was ahead. It passes a newer one on to its other computers.
  - The choice belongs to the person: it goes when another Exponential account is
    signed in on the computer, or none any more, and with the pairing.
  - Older phones and computers ignore the messages.
- PNG, JPEG and WebP, told by the content and not by the name. The dimensions are
  checked before memory is taken for them, and the picture is always encoded anew.
- A phone that lays out screens for an assistant loads by the same rules, never a
  file, and with less: at most 5 MB, 12 megapixels and two at a time. What would
  take too much of its memory to unpack, told from the file's header, is its
  description.
- "Missing", "not allowed" and "not a picture" are one and the same error, and a
  log names at most the host.

**COMMAND** `"t"`:

- `talk.start {turn}`
- `talk.end {turn, frames?: uint}`: `frames` (amendments 28, #ARC-94) = how many
  AUDIO the turn has, as in AUDIO_END, which can get lost or be left over from
  the last turn: the number here always wins. Not a number: as if left out.
- `talk.cancel {turn}`
- `ask.answer {ask, option, turn?}`
- `ping`
- Amendments 13 (#ARC-20), the voice wizard and preview:
  - `voice.new {wizard: uint, lang: "de"|"en"}`: start the wizard;
    `wizard` is allocated by the ARC.
  - `voice.rec.start {wizard, line: uint}`: line `line` (0-based) is being
    read; mic AUDIO on stream **0x01** follows (the talk profile, seq from
    0; talk turns stay on 0x00). Again for the same line = a retake.
  - `voice.rec.end {wizard, line}`
  - `voice.make {wizard}`: make the voice from the good takes.
  - `voice.cancel {wizard}`: drop it; the endpoint deletes every take
    (takes only ever live in memory).
  - `voice.preview {voice: text}`: say a short line in that voice on the
    TTS streams, with no `reply` EVENT.
- Amendments 15 (#ARC-34), [input on painted surfaces](#input-on-painted-surfaces):
  - `display.tap {surface: u32, frame?: u16, el: u16}`: a tap on element `el`
    of the surface's input table, or the orange key on its primary element.
    `frame` is the last frame presented on the ARC; a tap without one is
    checked against the current table (amendments 17), and its ack names the
    frame of the last one sent. Amendments 36: `n?: u32` = the ARC's own number
    for the tap, see [Fast taps](#fast-taps).
  - `display.close {surface: u32}`: the person left the surface.
- Amendments 34 (#ARC-134), [pictures](#pictures):
  - `pic.get {id: u32, off: u32, n: uint}`: up to `n` parts of picture `id` from
    byte `off` on. One request at a time.
  - `pic.bad {id: u32}`: the picture didn't work on the ARC.
- Amendments 35 (#ARC-67), [a computer's apps in the ARC's
  list](#apps-in-the-arcs-list): `apps.open {id}`: the person picked this app.

**EVENT** `"t"`:

- `state {s: "idle"|"listening"|"thinking"|"speaking"}`
- `reply {turn, text}`
- `ask {ask, text, options[]}`, see [Questions](#questions)
- Amendments 37 (#ARC-135): `ask.done {ask}` and `asks.open {asks: [text]}`,
  only to an ARC with `can` bit 2, see [Questions](#questions)
- `notify {title?, text, priority}`
- `pong`
- `transcript {turn, text, final: bool}`: live speech-to-text of the user's
  own turn while talking; the last one has `final: true`.
- `glance {g, items: [{title, state, meta?}]}`, `g` ∈ `tasks` | `ci`
  (unknown `g` ignored): at most 8 items, every text ≤ 120 B; `state` is
  `todo` | `doing` | `done` (tasks) or `running` | `passed` | `failed` (ci).
  Each replaces the previous glance of the same `g`; the endpoint sends it
  after the handshake and whenever the module changes.
- Amendments 13 (#ARC-19/#ARC-20):
  - `voices {items: [{id, name, lang}], default}`: the user's voices on
    the endpoint, at most 16, `name` ≤ 40 B, `lang` ∈ `de` | `en` | `auto`;
    `builtin` ("Standard", `auto`) first. Sent after the handshake and on
    every change. The ARC keeps only its selected `voice` id (amendments 12).
  - `voice.lines {wizard, lang, lines: [text ≤ 120 B]}`: six lines to read.
  - `voice.take {wizard, line, ok: bool, reason?}`: `reason` (with `ok:
    false`) ∈ `quiet` | `loud` | `short` | `long` | `empty`.
  - `voice.making {wizard}`
  - `voice.done {wizard, voice, name}`: the new voice, named "My voice"
    ("My voice 2", …); a fresh `voices` follows.
  - `voice.failed {wizard, reason}`: `takes` (fewer than three good takes) |
    `busy` | `unavailable` | `error`. The wizard is over.
- Amendments 35 (#ARC-67): `apps.on {apps: [{id, name}]}`, [a computer's apps in
  the ARC's list](#apps-in-the-arcs-list).
- Amendments 15: `display.ack {surface, frame, el, ok: bool}`, sent at once
  with the tap's own fields. `ok: true` = accepted, its action started;
  `ok: false` = dropped as stale. Amendments 36: with the tap's `n` if it had
  one.
- Amendments 34 (#ARC-134), [pictures](#pictures):
  - `pic.part {id: u32, size: u32, off: u32, d: bstr}`: 960 B of the picture from
    byte `off` on, fewer only at its end; `size` = the whole file, at most 48 KB.
  - `pic.none {id: u32}`: there is no such picture for the ARC's current screen.

Field types:

| field | type |
|---|---|
| `turn` | uint, allocated by the ARC |
| `ask` | text, the endpoint's id |
| `option` | uint, an index into `options` |
| `options` | [text] |
| `priority` | uint: 0 low, 1 normal, 2 high |
| `s`, `title`, `text` | text |

Every text field is at most 1000 B.

#### Questions

Amendments 37 (#ARC-135). Nobody should agree to words they didn't see, so a
question is never shortened, whoever asks it.

- To an ARC without `can` bit 2 an `ask` goes only if its page shows it whole:
  two lines and 95 B of `text`, 1 to 3 `options` of 27 B, and only characters it
  has (`arc_core::whole::whole`).
- To an ARC with the bit: `text` at most 996 B, 1 to 8 `options` of at most
  200 B, none of them blank, and only the characters of `arc_core::whole::whole_long`;
  a line break only in `text`. The ARC shows all of it and scrolls. 996 and not
  1000, because an older endpoint cuts there.
- What an agent says about an option goes to an ARC with the bit as
  `label: description`, within the option's 200 B. To another ARC such a question
  isn't sent.
- The endpoint turns tabs and non-breaking spaces into plain spaces before it
  checks and sends.
- A question outside the limits isn't sent. It is declined, never approved:
  the person hears where to answer it, or the agent hears that nobody saw it and
  asks again in fewer words. One that is sent again is checked again.
- `ask.done {ask}`: a question that went out needs no answer any more (answered
  elsewhere, withdrawn or declined). The ARC takes it away. An `ask.answer` that
  crosses it does nothing.
- `asks.open {asks}`: after every handshake, before any question is sent again:
  the ids still open for this ARC, also when there are none. The ARC takes every
  other one away. It also comes in a kept session when the phone is back, and
  when a message didn't get to the phone, because an `ask.done` may be missing.

CBOR rules:

- Encoders write `"t"` first, then the fields in the order listed above.
  Lengths are definite and integers use their shortest form.
- Decoders accept any key order and ignore unknown keys.
- Phones map these fields to #ARC-8's bridge shape: `turnId` as a string,
  the option as its text, the priority as a string.

`sealed::{Sealed, Command, Event, State, Priority}`. Vectors are in
`messages.json`: `commands`, `events`, `audio` and `ignored`.

## LOCAL messages

Plaintext CBOR in LOCAL frames, between the phone and the ARC only, with
`"t"` first. Unknown `"t"` values are ignored.

Phone → ARC:

- `trust {keys: [bstr 32]}`: the endpoint ed25519 keys the ARC trusts.
- `endpoint {key: bstr 32, name: text, check?: uint}`: the endpoint the user
  picked. Amendments 16 (#ARC-24): `check: 1` = the phone saw the picked
  computer come back on the relay after a disconnect (a restarted runner, or
  a network gap: the phone can't tell). The ARC sends a sealed `ping` at once:
  a `pong` within 3 s changes nothing (a running turn carries on); no answer
  starts a new handshake, and an ARC already waiting for one with its last
  msg1 ≥ 15 s old sends msg1 again. On its own, after any COMMAND with no
  sealed traffic back for 2 s, the ARC pings too; no `pong` 3 s later = a new
  handshake and the turn ends with "Not connected". Older firmware ignores
  `check`; endpoints already answer `ping`.
- `time {unix: uint, tz: int (minutes)}`
- `cert {cert: bstr, user: bstr 32}`: the ARC's own #ARC-5 certificate
  (`docs/registry.md`). The first one pins `user`; a cert for another user
  is refused until a factory reset.
- `revoked {revs: [bstr]}`: signed #ARC-5 revocations, kept permanently.

After both HELLOs the phone sends `time`, `cert`, `revoked`, `trust`
(only for an ARC with no pinned user: dev and tests), then `endpoint`.

ARC → phone:

- `battery {pct: uint, charging: bool}`: once per connection, then when `pct`
  moved by 2 or `charging` changed, else every 5 minutes; not for a new session
  on a standing connection. From amendments 33 the endpoint gets it too: the
  phone keeps each ARC's last one and sends it again on every new connection to
  the endpoint, as it does with `settings`. The endpoint only shows it (the ARC
  doesn't sign it) and forgets it with the phone.
- `status {endpoint: bstr 32 | null, sealed: bool, reason?: text}`:
  `reason` only when `sealed` is false because the endpoint was refused:
  `cert_layout` | `cert_user` | `cert_key` | `cert_sig` | `cert_caps` |
  `cert_expired` | `revoked` | `untrusted`, and from amendments 11
  `pair_proof` (the PAIR proof doesn't match), `pair_expired` (the QR's
  secret was used or expired) and `owned` (another user is pinned).
  Phones show it in the device row; unknown values as "refused".
- `display.refresh {input?: uint, w?: uint, h?: uint, round?: bool, icons?: uint}`: a DISPLAY part was missing, didn't
  decode, or its `asset_id` isn't the ARC's asset pack; from amendments 15 also
  once after every established session. The endpoint answers with a
  keyframe, or with `display.clear` when it has no surface (the phone as
  the endpoint always does: it paints none). `input` ≥ 1 (amendments 15) =
  the ARC takes input tables; without it none may be sent in this session.
  `w`, `h`, `round` (amendments 17): [the ARC's screen](#the-arcs-screen).
  `icons` (amendments 22) = how many icons the ARC's pack has; without it 329,
  the first pack's. The pack only grows at its end and every frame names the
  first pack (`0x78fb9321`); for an icon the ARC doesn't have, the endpoint
  sends its stand-in (eui-micro `STAND_INS`).

Phone → ARC also: `display.clear {}`: the ARC drops its current surface and
goes back to its own screens. The phone sends a DISPLAY keyframe after every
(re)connect, right after `endpoint`.

Amendments 12 (#ARC-21), the live settings sync:

- ARC → phone `settings {…}`: the full snapshot, after `endpoint` on
  connect and whenever a setting changes on the ARC.
- Phone → ARC `settings.set {key: value, …}`: a partial update; the ARC
  applies it and answers with a fresh `settings` (the ack). The last write
  to reach the ARC wins; the ARC is the source of truth.
- Keys, in this order: `lang` text `auto` | `de` | `en` (one per ARC, `auto`
  by default), `voice` text (a voice id; the list lives on the endpoints),
  `brightness` uint 0–100, `sound` uint 0–100, `haptics` bool, `avatar`
  text, `avatars` array of text (#ARC-64: the looks this ARC can draw, in
  `settings` only; an ARC without it offers `orb` and `clawd`; only its
  texts are kept, and a value that is no array drops the key). Unknown keys are ignored and kept out of the snapshot; a known key
  with a bad type or range is dropped (`local::Settings`).
- Like every LOCAL message after amendments 11, these need an established
  session.

<a id="apps-on-the-arc"></a>
Amendments 32 (#AOS-5), apps that run on the ARC without a computer. The
phone brings each one as a file (genUI, the ARC's small part of it); the ARC
keeps up to 8:

- Phone → ARC `apps {}`: which ones do you have? ARC → phone `apps.list {apps:
  [{id: text, v: uint, h: bstr 8}], free: uint, max: uint, on?: 1}`: `h` = the
  first 8 bytes of the file's SHA-256, `free` = how many more apps fit, `max` =
  the largest file in bytes (16384), `on` (amendments 35) = the ARC has a
  computer's apps in [its own list](#apps-in-the-arcs-list). No answer after two tries of 5 s = the ARC
  needs an update first. The phone sends only what is missing or older.
- Phone → ARC `app.begin {m: bstr, sig: bstr 64}`: an order the user signed.
  `m` = CBOR `{1: the ARC's ed25519_pk (bstr 32), 2: 1 install | 2 remove, 3:
  id (text, 1–32 of a-z 0-9 -), 4: version (uint 32), 5: size, 6: SHA-256
  (bstr 32)}`, a removal only 1–3. `sig` = the user key's ed25519 over
  `"arc/app/v1" ‖ m`, over the bytes as sent. The key is the pinned user's;
  `trust` never counts here.
- ARC → phone `app.next {off: uint}`: send the file from `off`. Phone → ARC
  `app.part {off: uint, b: bstr}`: 1–960 B, exactly from `off`; anything else is
  answered with the current `off` and not kept. While somebody talks or an
  update runs, the ARC holds `app.next` back; without an answer the phone sends
  its last message again after 10 s.
- ARC → phone `app.done {ok: bool, why?: text}`: `sig` (not signed by this
  ARC's user, or for another ARC) | `old` (a higher version is there) | `size` |
  `full` | `hash` | `bad` (not an app, one that can't be shown, or it couldn't
  be stored). The version before stays until the new one is stored whole; a
  removal of an app that isn't there is `ok`.
- A new `app.begin`, another picked agent and the session's end drop an
  unfinished one. "Start fresh" removes every app. The phone never forwards
  these messages to or from an endpoint. The files are stored in plain and are
  no place for anything private.

`app::{install, remove, signed_bytes}`, `local::Local`. Vectors: `messages.json` `local`, and `local_lenient`: valid
messages with values a decoder ignores (`fields` = what is left).

## Input on painted surfaces

Amendments 15 (#ARC-34, #ARC-35). The
endpoint with the session paints the surface and gets its taps.

- The input table travels in the DISPLAY message (flag bit 1; eui-micro's
  `micro-display.md`): the surface's id (u32, not 0) and its elements. An
  endpoint sends it only after `display.refresh {input ≥ 1}` in this session.
- Every show gets a new surface id; diffs and keyframes of the same surface
  keep it, and its frame number keeps counting over a `display.refresh`.
- After `display.close` the surface is over for that ARC, as if the endpoint
  had none: no keyframe on a new session, `display.clear` on a
  `display.refresh`, until the next show. A close for another id is ignored.
- A tap is dropped (`display.ack {ok: false}`) when `surface` isn't the
  current one or `frame` is older (u16, wrapping) than the frame its table,
  or the element's content or action, came from.
- Endpoints answer `ping` with `pong`: the ARC takes a missing one (5 s), or a
  missing `display.ack` (3 s), as a lost endpoint and starts a new handshake.

### Fast taps

Amendments 36 (#ARC-67), for a button where every press counts by itself
("+1"). Everywhere else it stays one tap at a time.

- An element with the flag `REPEAT` (value 2, `micro-display.md`): the ARC
  sends each press at once, with the surface, frame and element the person saw,
  and doesn't wait for the last ack; at most 8 may be unanswered. The endpoint
  sets the flag only for an app's button whose action stores one entry per
  press and takes nothing unsaved from the screen; never for saving a form,
  approving or answering, and never on what an agent draws.
- `n` is any u32 the ARC hasn't used on this surface; the numbers may start
  anywhere and have gaps.
- The endpoint runs each (`surface`, `n`) once and remembers it as long as it
  keeps the surface. The same one again gets the same ack and does nothing.
- The ack goes out once the press is taken, not when it is saved.
- After a dropped connection the ARC sends unanswered presses on `REPEAT`
  elements once more, with the same `n`, after a fresh keyframe of the same
  surface and at most 30 s later; only to an endpoint that has answered with an
  `n` on this surface.
- Older sides ignore `n` and the flag.

## The ARC's screen

Amendments 17 (#ARC-43). Every `display.refresh` carries the ARC's screen: `w`
and `h` in device px and `round` (a circle, then `w` = `h`; false = a
rectangle). StopWatch: 466, 466, true. Waveshare 368×448: 368, 448, false.

- **All or nothing:** one missing or of the wrong type, an edge outside
  128–1024, or `round` with `w` ≠ `h`, and the endpoint ignores all three. It
  still answers.
- No screen = the 466 × 466 round layout, byte for byte as before; 466/466/true
  gives the same bytes.
- The latest `display.refresh` counts. Another screen than before lays the same
  surface out again and sends a keyframe: same surface id, the next `frame`, a
  new input table. A tap on a frame from before it is stale.
- DISPLAY has no size field: a keyframe's patches tile the endpoint's canvas
  from (0, 0), and their extent is its size.

## Scan to connect

Amendments 11 (#ARC-18). Vectors:
`pairing.json`; `pairing::{QrLink, tag, proof, verify_proof, arc_name}`.

- **The QR** is a link: `https://agentremotecontrols.com/a#1` + unpadded
  base64url(`ed_pk[32] ‖ secret[16]`), 99 characters. `1` is the format
  version. `secret` is fresh per QR, single use, valid 3 minutes, at most 5
  failed attempts, never written to flash.
- **The advert** while the QR shows: flags + 128-bit service data (AD `0x21`)
  on the ARC service UUID = `tag = BLAKE2b-512(secret)[0..4]`. The UUID list
  and the name move to the scan response. The name is `ARC-` + uppercase hex
  of `ed_pk[0..2]`.
- **The session:** HELLO, LOCAL `time` and `endpoint` (the phone's own key; no
  `trust` needed while the QR shows), then Noise XX as above. The phone
  aborts unless the ARC's static is the X25519 form of the QR's `ed_pk`.
  Its first transport message is PAIR, `proof = BLAKE2b-keyed(key = secret,
  msg = h)` with a 32-byte output, `h` = the handshake hash; the ARC checks it
  in constant time. Then the phone certifies the ARC and sends LOCAL `cert`;
  the ARC answers `status {endpoint: phone, sealed: true}`. A failure is
  `status {sealed: false, reason: pair_proof | pair_expired | owned}`
  (`owned` may come after msg2 or after `cert`).
- **A forgotten ARC** scanned again is certified after its revocation, which
  brings it back on every device (`docs/registry.md`).

## Over eNet

When the phone is not the endpoint, it relays between the ARC and the
runner. The envelope is CBOR
`{1: ARC ed25519_pk (bstr 32), 2: link kind (2 HANDSHAKE | 3 SEALED | 5 LOCAL | 6 DISPLAY | 7 SEALED_AUDIO), 3: bytes, 4: screen (true, optional)}`,
where `bytes` is the reassembled link message body. SEALED_AUDIO goes from
the phone to the runner on eNet's `call` channel (datagrams); everything else
goes on `chat`, also the runner's SEALED_AUDIO (#ARC-128): neither the phone
nor the ARC puts speech back in order. A phone takes it on both. The
phone routes by link kind and never decrypts. `screen` (amendments 31) = the
SEALED bytes are a [SCREEN](#screens-in-the-session): the phone writes them on
the display characteristic. It means nothing with another kind, and any value but
`true` is as if left out.

Amendments 7 (#ARC-6): the endpoint also lays out what the ARC shows.
Envelope kinds 5 LOCAL and 6 DISPLAY are plain (unsealed) and go on `chat`
too, and the phone enforces their direction:

| kind | endpoint → ARC | phone → endpoint |
| --- | --- | --- |
| 6 DISPLAY | forwarded (eui-micro frames) | dropped |
| 5 LOCAL `display.clear` | forwarded | dropped |
| 5 LOCAL `display.refresh` | dropped | forwarded unchanged, every key included (the ARC asks for a keyframe) |
| 5 LOCAL `settings` | dropped | forwarded, and the app gets it too (amendments 13: the endpoint speaks in the ARC's `lang` and `voice`) |
| 5 LOCAL `battery` | dropped | forwarded, and the app gets it too (amendments 33: the computer shows how full the ARC is) |
| 5 LOCAL `apps`, `apps.list`, `app.*` | dropped | dropped (amendments 32: only the phone puts apps on an ARC) |
| any other LOCAL | dropped | dropped |

`relay::{Envelope, Channel, Direction, forwards, kind_forwards}`. Vectors:
`messages.json` `relay` (sealed kinds) and `relay_plain` (LOCAL/DISPLAY,
forwarded and dropped cases).

### The app's voices (amendments 14, #ARC-21)

In relay mode the phone can't read or write the ARC's sealed session, so
the app's voice list, rename, delete, sample and wizard talk to the runner
endpoint directly, on eNet `chat`:

- A message is `AV1` ‖ a sealed plaintext (type byte + body, as above), so
  COMMAND 0x10, EVENT 0x11, AUDIO 0x01 and AUDIO_END 0x02 code the same.
  Like the live feed's `AF1` it can't be taken for an envelope (a CBOR map)
  or a pairing message.
- No Noise layer: eNet authenticates the peer, and the endpoint's access
  list admits only the user's current devices.
- Phone → endpoint, COMMAND:
  - `voices.get {}` → `voices`;
  - `voice.rename {voice, name ≤ 40 B}` → copied to the user's other
    computers (the newer `meta.updated` wins); a fresh `voices` to this
    phone, every phone that asked, and every sealed ARC;
  - `voice.delete {voice}` → here and a tombstone everywhere; a fresh
    `voices` likewise;
  - `builtin` is never renamed or deleted;
  - the wizard, with amendments 13's fields: `voice.new {wizard, lang}`
    (`wizard` picked by the phone), `voice.rec.start`, AUDIO on stream
    0x01 (Opus 16 kHz / 20 ms, seq from 0) + AUDIO_END `{0x01, n}`,
    `voice.rec.end`, `voice.make`, `voice.cancel`. AUDIO rides `chat` (a
    take must arrive whole). One wizard per endpoint across ARCs and phones,
    else `voice.failed busy`; a phone that goes away loses its wizard;
  - `voice.preview {voice}` → `voice.sample`.
- Endpoint → phone, EVENT: `voices`, `voice.lines`, `voice.take`,
  `voice.making`, `voice.done`, `voice.failed` (amendments 13), and
  - `voice.sample {voice, wav: bstr}`: 16 kHz mono 16-bit WAV, ≤ 10 s
    (≤ 320 044 B, under eNet chat's 1 MiB), played on the phone;
  - `voice.error {op, voice, reason}`: `op` = `list` | `rename` | `delete`
    | `preview`, `reason` = `unknown` | `builtin` | `name` | `busy` |
    `unavailable`.
- "Use this voice" in the app is LOCAL `settings.set {voice}` to the ARC
  (amendments 12), like the watch's tap.
- The phone as the endpoint makes no voices (it speaks with the system
  voice): to the ARC it lists only `builtin` and answers `voice.new` with
  `voice.failed unavailable`.

`voice_wire`. Vectors: `voice_wire.json`.

### A computer that only listens (amendments 18, #ARC-61)

With the phone as the ARC's endpoint ("This phone", or an assistant behind
the bridge) one of the user's computers can turn speech into text for it.
The answer still comes from the phone's agent; only the words travel on.
The same `AV1` messages on eNet `chat`, ordered and whole:

- Phone → endpoint, COMMAND:
  - `listen.check {}` → `listen.info`;
  - `listen.start {listen: u32, lang}`: one turn; `listen` is picked by the
    phone and names it in every message that follows, `lang` is the ARC's
    setting (`auto` | `de` | `en`, a hint) → `listen.ready` or
    `listen.error`;
  - `listen.audio {listen, seq: u16, opus: [bytes]}`: the next packets
    (Opus 16 kHz / 20 ms, ≤ 400 B each, ≤ 50 of them), `seq` = the number of
    the first, from 0; only after `listen.ready`. Every chat message waits
    for its ack, so the phone puts all it has into the next one: a slow
    path makes bigger messages, never a growing queue;
  - `listen.end {listen}`: the audio is complete → the final `listen.text`;
  - `listen.cancel {listen}`: dropped, no answer.
- Endpoint → phone, EVENT:
  - `listen.info {state}`: `ready` | `loading` (the models still download or
    load; another `listen.info` follows once that ends) | `unavailable` (no
    speech recognition there, or it could not be downloaded or loaded; the
    endpoint keeps trying and says so when that changes). The first one comes
    at once;
  - `listen.ready {listen}`;
  - `listen.text {listen, text, final: bool}`: the words so far, ≤ 1000 B;
    `final: true` ends it, with an empty text when nothing was heard;
  - `listen.error {listen, reason}`: `busy` | `loading` | `unavailable` |
    `unknown` | `timeout` | `error`; the turn is over.
- `listen.audio` and `listen.end` with a `listen` the endpoint doesn't know
  are answered with `listen.error unknown`, never with silence. A
  `listen.cancel` of one has nothing left to drop and stays unanswered. After
  its own `listen.cancel` the phone ignores what still comes for that id.
- A turn with a piece missing, as [above](#transport) by `seq`, ends with
  `listen.error error`. The phone numbers the packets itself, so what it did
  not get from the ARC only the phone can tell.
- A turn that gets no `listen.audio` for 10 s before its `listen.end` is
  dropped with `listen.error timeout`.
- An endpoint hears one thing at a time: an ARC's own turn, a voice sample
  and a listened turn exclude each other. A `listen.start` meanwhile is
  `busy`; a `talk.start` of its own ARC ends a listened turn with `busy`. A
  new `listen.start` of the same phone replaces its old one.
- An endpoint before amendments 18 ignores `listen.*`. So the phone sends
  `voices.get` right behind `listen.check`: an answer to that one alone
  means "Update needed". No answer at all is offline.
- Who may: as for the voices, only the user's current devices (the access
  list). The phone in turn sends speech only to a current device of the user
  with the `runner` cap, and only after the person agreed to that computer.
- Nothing is kept: the endpoint holds the audio in memory until the turn
  ends, at most 2 minutes of it, and neither audio nor words go to a file,
  a log, the live feed or the agent there. A phone that goes away
  loses its turn.

### Who answers on a computer (amendments 21, #ARC-63; 24, #ARC-44)

The phone asks one of the user's computers who answers there and what is
still missing, and can choose. The same `AV1` messages on eNet `chat`, the
same device rule:

- Phone → endpoint, COMMAND: `agent.get {}`; `agent.use {who, account?,
  model?}`, `who` = `exponential` | `claude` | `codex`. `account` (the login's
  id in the computer's account store) and `model` (one of that CLI's models)
  count only with `claude` or `codex`; left out = as picked before.
- Endpoint → phone, EVENT: `agent.info {who, voice, progress?, options:
  [{who, state, code?}], account?, model?, key, keeps?}`, at once for both, and again when something
  changes while that phone is connected (≤ 8 options):
  - `who`: who answers now, empty when nobody is chosen;
  - `voice`: `ready` | `loading` | `unavailable`; `progress`: the percent of
    its download, only while `loading`, and not always then;
  - `state`: `ready` | `starting` (signed in, its service isn't up yet) |
    `sign_in` | `approve` (Exponential must approve this computer on a
    device the person already uses) | `agent_sign_in` (Exponential is
    ready, Claude's or Codex's sign-in is missing);
  - `code`: only with `approve`, what the person compares on both devices.
    The phone shows it only next to "Check that your computer shows the
    same code";
  - `account`, `model`: what is picked for `who`, missing when nothing is
    (the login last used there, the CLI's own model). A run may be on another
    login while the picked one is signed out or used up;
  - `key`: the public half of the computer's local device key (ed25519, 32
    bytes), always. The phone recognises the computer by it, also without an
    Exponential account, and finds its row there: it is the `publicKey` (in
    lowercase hex) the computer proves in `devices.register`;
  - `keeps` (amendments 27): `true` = the computer keeps the ARC's session
    while the phone is away. Missing means `false`. Information only: no side
    secures anything differently because of it.
- The choice is kept per computer and may come before the sign-ins; the last
  one wins, from the phone or on the computer (`arcd agent use`). An unknown
  `who`, `account` or `model` changes nothing at all and gets the current
  `agent.info`.
- An account's email may be sent only to the user's own paired phones over
  this channel, never to the ARC, a log or a crash report, and the phone shows
  it only where the person picks the account. `agent.*` needs none: it names a
  login by its id. No message carries a token.
- An endpoint before amendments 21 ignores `agent.*`; the phone tells by a
  `voices.get` right behind `agent.get`, as for `listen.check`. One before
  amendments 24 sends no `key` and ignores `account` and `model`: it switches
  to `who` only, and its `agent.info` names neither.

### The scan signs the computer in too (amendments 26, #ARC-44)

Right after pairing, the phone that scanned the computer's code can also sign
that computer in to Exponential. It is Exponential's normal device sign-in
(RFC 8628): the computer asks its server for a code and polls, the phone
approves the code with its own account. Only the code travels here. The same
`AV1` messages on eNet `chat`:

- Phone → endpoint, COMMAND: `agent.link {}`; `agent.link.cancel {}`.
- Endpoint → phone, EVENT: `agent.link.info {state, server?, code?}`:
  - `confirm`: approve `code` on `server` (its address, `https://…`); both
    come only with this state. A second `agent.link` gets the same one again;
  - `done`: the computer is signed in;
  - `already`: somebody is signed in there; nothing changes, whoever asked.
    Any current device of the user may hear it, as `agent.info` says it too;
  - `local`: this phone may not (any more): the person signs in at the
    computer;
  - `failed`: this attempt is over (cancelled, declined, expired, too long,
    no server). The computer stays signed out and usable, and the phone may
    ask again within its 10 minutes.
- A `state` the phone doesn't know counts as `failed`.
- The phone asks again every few seconds until the first answer: the program
  that paired and the endpoint have one address, and what still reaches the
  first is lost.

Who may, checked by the computer:

- Only a phone whose scan was proven in the pairing (`Scanned`, see
  device-registry). A pairing where people compared codes gets `local`.
- For 10 minutes from that pairing, on a clock that no one can set and that
  counts sleep. They belong to that phone's key and that pairing, and end
  early after one success, as soon as anybody is signed in there (also when
  they sign out again), when the phone is removed from the user's devices, or
  when the endpoint restarts.
- The pairing may run in another program than the endpoint, so it leaves the
  scan in a file: only the user can read or write it, it is written in one
  step, and it holds the phone's public key, the time since the computer
  started and when that was. On Windows the user's profile folder protects
  it. The endpoint deletes it when it starts, before it handles any message. A file that is broken, from the future, from before a reboot,
  older than 10 minutes or of a phone that isn't in the pairing counts as
  none; one that can't be deleted too.
- One attempt at a time per ARC on the computer (each ARC has its own
  endpoint), at most 2 minutes and never past the 10. It also ends when the
  phone is removed, cancels, or stays away for 15 s. The next one starts at
  the earliest 5 s later; asking meanwhile is fine and gets its `confirm`
  then.
- An account that signed in meanwhile stays; the computer never switches,
  however many sign-ins run on it. When it can't tell whether somebody is
  signed in, somebody is.

What the computer signs in with: a session with a device's normal rights,
under the computer's one device key (`key` in `agent.info`), and an API key
the computer's agents use. It appears in the account's device list. The
computer shows on its own screen which phone connected and which account it
is, on every setup screen after the scan and later in its settings, with
"Disconnect" beside the phone and "Sign out" beside the account. Only while it
waits for the phone to confirm are they one press away, behind "Manage
connected devices"; one phone is still named there. Pairing in a
terminal prints both there, never in a log. **"Sign out" at the computer ends the access**: it revokes the
keys and ends the session on the server. Without a server in reach it only
forgets them, and says so. Removing the computer from the account's device
list ends its sign-in too, with the keys that sign-in made and its installs;
it comes back only after a new sign-in there. A sign-in it shares with
another device that is still in use stays.

**"Disconnect" at the computer ends the whole pairing**, also with several
phones: its endpoint stops within about a second, with it the 10 minutes and
an attempt that runs (an approval that comes too late is signed out again),
and the computer deletes its identity, certificate and device list. It can't
send one phone away alone, because every approving phone holds the user key
and could certify itself again under another device key. It doesn't sign the
computer out by itself: "Also sign out of Exponential" is a box of its own
with the account below, never ticked already, also when that phone's scan had
signed the account in. A phone's name is untrusted text there too: cleaned and
shortened.

What the phone must do, because **it can't prove where a code came from**: a
dishonest computer can start a sign-in somewhere else and pass that code on,
and the phone would sign that one in. The person's tap on "Connect" is the
protection, so:

- it asks only a computer it has just scanned with the app's own scanner. A
  link opened from outside the app never leads straight to Connect: there,
  codes are compared first;
- before the tap, it says in plain words that the computer can then work in
  the person's Exponential account, and names the account and the server. The
  computer's name is untrusted text: cleaned and shortened;
- it approves only when `server` is the server of the account it showed;
  otherwise it sends `agent.link.cancel` and the person signs in at the
  computer.

Never in a message or a log: a token, the code the computer polls with, an
email address. `code` goes to that one phone and into no log.

The server takes 5 codes in 10 minutes from one internet address
(`/api/auth/device`, HTTP 429): the phone shows that as "didn't work" and
sends `agent.link.cancel`.

Known limit: a computer signs in to the cloud, or to the server in its
`EXP_INSTANCE`. The phone of someone with a server of their own sees another
`server` and falls back to signing in at the computer.

An endpoint before amendments 26 ignores `agent.link*`; the phone tells by a
`voices.get` right behind `agent.link`, as for `listen.check`. A phone before
amendments 26 never asks, and the computer offers its own sign-in as before.

### Claude's and Codex's sign-in (amendments 40, #ARC-3)

A computer without a Claude or Codex login can't answer as one. The phone starts
that program's own sign-in there, the person finishes it in the phone's browser.
It needs no Exponential account, on neither side. The same `AV1` messages on
eNet `chat`:

- Phone → endpoint, COMMAND:
  - `agent.sign_in {id, who, account?}`: `id` is random and made up by the phone
    (≤ 64 bytes); `who` is `claude` or `codex`; `account` is the login to renew, by
    its id in the computer's account store, left out for another one;
  - `agent.sign_in.code {id, code}`: what the page showed the person (Claude);
  - `agent.sign_in.cancel {id}`.
- Endpoint → phone, EVENT: `agent.sign_in.info {id, state, url?, code?, reason?}`,
  at once and after every change, only to the phone that started `id`:
  - `starting`: the program starts, which may take a download;
  - `page`: the person signs in at `url` (`https://`, ≤ 4000 bytes). With `code`
    (Codex) they type that there, and it goes on by itself. Without one (Claude)
    the page shows them a code for `agent.sign_in.code`;
  - `checking`: the code is being tried;
  - `done`: the login is stored on the computer;
  - `failed`, with `reason`: `refused` (the code was no good), `not_started` (the
    program is missing or wouldn't start), `cancelled`, `expired`, `busy` (another
    phone is signing the same program in), `account` (no such login there),
    `unknown` (the computer knows nothing of this `id`), `failed`.
- A `state` the phone doesn't know changes nothing, a `reason` it doesn't know is
  `failed`.

An attempt ends with exactly one `done` or `failed`:

- The same `id` again starts nothing and gets the current `agent.sign_in.info`,
  also after the end. The person leaves the app for the browser and the connection
  often breaks: the phone sends it again on each new one. A computer that started
  again in between begins anew for it, with a new page.
- A code that can't be one (empty, or with anything but visible ASCII) and one
  nobody waits for change nothing; the answer is the current state.
- It may take 10 minutes from the `page` on, and as long to get there, on a clock
  that counts sleep. Then it is `failed` with `expired`.
- One at a time per program and ARC on the computer. The same phone with another
  `id` starts over: the first one is `cancelled`.

Who may, checked by the computer:

- Only a phone in the user's device list, for every message. An ARC, a watch and
  another computer may not.
- An `id` belongs to the key of the phone that started it. For any other it is
  `unknown`.
- A phone that is removed ends its attempt at once. The computer asks once more
  right before it stores the login.

However somebody signs in on a computer, one login is stored at a time, under a
lock between its programs that is free again when its holder is gone.

Before it opens `url`, the phone checks that its host is exactly one of the
sign-in hosts it knows for that program; otherwise it opens nothing and sends
`agent.sign_in.cancel`.

Never in a log: `url`, `code`, an email address. No message carries a token or
says whose login it is.

An endpoint before amendments 40 ignores `agent.sign_in*`; the phone tells by a
`voices.get` right behind `agent.sign_in`, as for `listen.check`.

### The user's apps on a computer (amendments 23, #ARC-67)

The phone asks one of the user's computers which of the user's Exponential
apps it can show on an ARC, and has it show or stop one there. The same `AV1`
messages on eNet `chat`, the same device rule:

- Phone → endpoint, COMMAND: `apps.get {}`; `apps.show {id, arc}` and
  `apps.hide {id, arc}`, `arc` = the ARC's ed25519 key (32 bytes).
- Endpoint → phone, EVENT: `apps.info {signedIn, apps: [{id, name, about?,
  team, state, arc?}]}`, at once for each `apps.*`, and again when something
  changes while that phone is connected (≤ 32 apps):
  - `signedIn`: false = the computer has no Exponential sign-in; `apps` is
    empty then;
  - `about`: one line on what the app does, from the app;
  - `team`: the team the app belongs to, as the phone shows it;
  - `state`: `available` | `showing`; `arc`: the ARC it shows on, only
    while `showing`.
- The computer draws the app's screen and runs its actions with its own
  Exponential sign-in; the ARC gets it like any screen a host shows, and
  its taps go back the same way. No message carries the app's definition, its
  data, an account's name or a token.
- An endpoint before amendments 23 ignores `apps.*`; the phone tells by a
  `voices.get` right behind `apps.get`.

<a id="apps-in-the-arcs-list"></a>
### A computer's apps in the ARC's list (amendments 35, #ARC-67)

The person chooses on the phone which of a computer's apps an ARC lists, and
opens them on the ARC. The computer still runs them; the ARC gets names only.

| `t` | way | fields |
|---|---|---|
| `apps.choose` | phone → endpoint, `AV1` COMMAND | `arc` (bstr 32), `ids: [text]`, in order; empty = none |
| `apps.info` | endpoint → phone, `AV1` EVENT | new per app: `on: [bstr 32]`, the ARCs that list it |
| `apps.on` | endpoint → ARC, sealed EVENT | `apps: [{id, name}]`, in the order to show |
| `apps.open` | ARC → endpoint, sealed COMMAND | `id` |

- **Limits:** ≤ 16 apps, `id` ≤ 64 B, `name` ≤ 60 B. The computer shortens
  names; both sides check.
- **The choice** is the computer's, stored under the ARC's ed25519 key. It takes
  `apps.choose` under the same device rule as `apps.show`, and only for an ARC
  of the user that isn't removed. An ARC it doesn't know may have been paired while
  this phone was connected: it takes over that phone's device list first (2 s at
  most). An `id` it doesn't list is kept but not sent
  to the ARC. The choice goes when the ARC is removed, and isn't carried over to
  another Exponential account.
- **The phone** sends `apps.choose` when the person changes something, and again
  on a new connection only until an `apps.info` confirms it; then it follows
  `on`. It keeps an unconfirmed choice only while the app runs, and a phone that
  never chose sends nothing. So a phone that was away can't undo a newer choice.
- **`on` is always there**, empty for none. Missing = the computer needs an
  update. `apps.list` without `on: 1`, or no answer to `apps` = the ARC does.
- **`apps.on`** goes out after every new session and when the list changes. It is
  always the whole list; an empty one clears it. The ARC keeps it in memory only
  (its flash isn't encrypted) and drops it when another agent is picked, on
  "Start fresh" and on a restart. When only the connection drops, the names stay,
  shown as "Computer offline".
  After a break in the phone's connection the computer sends the list as soon as
  the phone says something, into the session it kept (amendments 27); the rest of
  what the ARC missed waits for the ARC's next message.
- **`apps.open`** counts only inside the session and names no ARC: the endpoint
  takes the one whose session it came through. It opens only an app chosen for
  that ARC and listed for the account signed in now; otherwise it sends `apps.on`
  again. The app's screen follows as for `apps.show`, at once with "loading"; no
  screen for 10 s = the computer can't be reached. Back is `display.close`. After
  another agent was picked, the ARC never sends an `id` of the old list.
- Older sides ignore all of this: the list stays empty, `apps.show` works on.

`Command::{AppsChoose, AppsOpen}`, `Event::{AppsOn, AppsInfo}`. Vectors:
`messages.json` `commands` and `events`, `voice_wire.json`.
