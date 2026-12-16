# ARC voice

German and English speech in and out (#ARC-19) and the user's own voices
(#ARC-20). The code is `crates/arc-voice` (language, voice store, copying
between computers, the wizard's lines and takes) and `crates/backend-arc`
(`speech`, `hub`, `voices`, `voice_cli`).

## Models

Both run locally on the endpoint's GPU through etalk's pinned CrispASR
runtime (sha256-verified downloads, `etalk-crispasr`):

| what | model | licence |
| --- | --- | --- |
| speech to text | Parakeet TDT 0.6B v3, Q8_0 (25 European languages) | CC-BY-4.0 |
| text to speech | Qwen3-TTS 12 Hz 0.6B Base, F16, zero-shot cloning | Apache-2.0 |

One voice speaks both languages: the clip it was cloned from may be in
either (checked by `examples/cross_lang.rs`, below).

## Language

The ARC has one `lang` setting (amendments 12): `auto` (default) | `de` |
`en`. The ARC sends its settings to the phone, which forwards the snapshot
to a runner endpoint (the relay allowlist, `docs/proto.md`).

- `de` / `en`: replies are spoken in that language.
- `auto`: replies are spoken in the language of the user's turn.
  `arc_voice::detect` reads the transcript: function words and spelling
  cues of each language, no model, microseconds per turn. A turn too short
  or mixed to tell ("Ok", "CI?", a name) keeps the ARC's last language;
  before there is one, English.
- The recognizer hears both languages; it is told the ARC's fixed or last
  language as a hint.

Vectors: `fixtures/voice/lang.json`.

## Voices

A voice is a reference clip (3–30 s WAV) plus its exact words and a little
metadata (`arc_voice::store`):

```text
<data>/arc/<runner>/voices/       one user's voices on this computer
  <id>/voice.json                 {id, name, lang, text, created, updated, private, source, clip}
  <id>/ref.wav
  deleted.json                    tombstones: a deleted id never comes back
  default                         this computer's default voice
```

`builtin` ("Standard") is etalk's built-in synthetic voice of each language
and is always there. The ARC picks a voice with its `voice` setting; an id
this computer doesn't have falls back to its default.

### Copies on the user's other computers

Every voice is copied to the user's other computers, and deleting one
deletes it everywhere. It travels only inside the
user's device-registry space (`docs/registry.md`): only the user's
current devices are let in.

- Record `voice/<id>` = `{"v":1,"meta":{…},"blob":"<blake3>"}`, or a
  tombstone `{"v":1,"id":…,"deleted":<unix s>}`.
- The clip is an eNet blob, fetched from the computer that wrote the
  record (BLAKE3-verified, then checked against `meta.clip.sha256`).
- A tombstone wins and sticks; a stale live copy of a deleted voice is
  answered by writing the tombstone back. Between live copies the newer
  `meta.updated` wins (renames). A clip never changes under an id.
- arcd runs a round every 10 s (`backend_arc::voices`).

### Private voices

`--private` marks a real person's voice imported by hand. It stays on the
user's own devices like every voice, and it never goes into a repo,
fixture, test, film, site or demo, or becomes anyone else's default. Tests
and fixtures use synthetic voices only (tones, or etalk's built-in clips).

## arcd

```sh
arcd voice                                   # list (* = default)
arcd voice import ref.wav --text-file ref.txt --name "Studio" [--private] [--default]
arcd voice rename Studio "Studio 2"
arcd voice preview Studio --lang de [--out preview.wav]
arcd voice default Studio                    # or builtin
arcd voice delete Studio                     # here and on the other computers
```

## The wizard

`voice.new` → the endpoint sends six short lines in the chosen language
(`arc_voice::wizard::lines`); the ARC records each over the mic stream
`0x01`; the endpoint checks every take (`quiet`, `loud`, `short`, `long`,
`empty`) and keeps it in memory only; `voice.make` joins the good takes
(at least three, up to 20 s) into the reference clip, named "My voice"
("My voice 2", …), renamed later in the app. Messages: `docs/proto.md`.

## The cross-language check

```sh
cargo run -p arc-voice --features engine --release --example cross_lang -- \
  --talk ~/.local/share/exponential/talk --out /tmp/cross-lang
```

Two synthetic voices (etalk's built-in German clip, and its English clip
sped up 1.19× for another timbre) each speak two English and two German
lines. Each line goes back through Parakeet; it passes with a word error
rate ≤ 0.25 and the detector naming the target language. The report
(`report.json`) also has each clip's median pitch and the timings.
