---
title: Your voice
description: "Make a reference clip for your Exponential voice: pick 8 to 15 seconds of calm speech, cut it to a WAV, write the transcript, enter both."
---

## How it works

Voice speaks in a voice cloned from one short clip, in English and in German. Cloning needs no training and runs on your voice device. A clip you pick for an agent in the settings is uploaded to your Exponential server with its transcript, so the voice device can fetch it; it is not end-to-end encrypted.

Without a clip, each language uses its built-in clip. Cloning, like all speech out, runs only on a GPU.

For an agent: [the same guide as a skill file](/talk/skills/voice-reference-clip/SKILL.md).

## Consent first

Use your own voice, or a voice whose owner agreed. Do not clone anyone without consent.

## Pick the take

- 8 to 15 seconds of one speaker, speaking calmly in the language you picked.
- Clean speech: no music, no background noise.

## Cut it to a WAV

With ffmpeg (start and length in seconds):

```sh
mkdir -p ~/voice
ffmpeg -ss 12.5 -t 10 -i recording.m4a -ac 1 -ar 24000 -c:a pcm_s16le ~/voice/ref.wav
```

- Mono, 24 kHz, 16-bit PCM, like the built-in clips.
- Listen to it once, all the way through.

## Write the transcript

Type exactly what the clip says, word for word, with normal punctuation.

## Enter it

In Settings → Assistant → Voice, with your desktop as the voice device:

![Settings → Assistant on the web](/shots/settings-assistant/web.webp)

| Row | Value |
|---|---|
| **Language** | English or Deutsch |
| **Voice** | press it and pick the WAV: it's uploaded |
| **Transcript** | the text from the step before |

:::note[What a clip can be]
A `.wav` of at most 5 MB, with a transcript. Remove clip brings the built-in voice back.
:::
