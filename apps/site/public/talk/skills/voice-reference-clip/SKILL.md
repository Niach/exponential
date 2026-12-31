---
name: voice-reference-clip
description: >
  Make a reference clip for an Exponential custom voice: pick 8-15 seconds of
  calm, clean speech, cut it to a mono WAV, write its exact transcript, and
  enter both in Settings → Voice. Use when a member wants Exponential's
  spoken replies (English or German) in their own voice (or one they have
  consent to use).
---

# A reference clip for your Exponential voice

Exponential speaks replies in English and German, both cloned from ONE short
clip, without training. A clip you pick in the settings is uploaded to your
Exponential server with its transcript, and the voice device fetches it from
there. Without a clip, each language uses its built-in one.

Speech out runs on the voice device's GPU only (a graphics card with at least
6 GB, or a Mac with Apple silicon). Without one, replies are shown, not spoken,
in either language.

Human version: https://exponential.at/docs/sdk/voice/guides/your-voice/

## Consent first

Use your own voice, or a voice whose owner agreed to this use. Do not clone
anyone without consent.

## 1. Pick the take

- 8 to 15 seconds of ONE speaker, speaking calmly in the language picked in
  Settings → Voice.
- Clean speech: no music, no background noise.

## 2. Cut it to a WAV

With ffmpeg (start time and duration in seconds):

```bash
mkdir -p ~/voice
ffmpeg -ss 12.5 -t 10 -i recording.m4a -ac 1 -ar 24000 -c:a pcm_s16le ~/voice/ref.wav
```

- Mono, 24 kHz, 16-bit PCM (the built-in clips' format).
- Start and end on silence, not mid-word.
- Listen to the result once, all the way through.

## 3. Write the transcript

Type exactly what the clip says, word for word, with normal punctuation. Leave
out filler you can't hear clearly.

## 4. Enter it in Exponential

In Settings → Voice, pick your desktop as the voice device. Then:

- **Language:** English or Deutsch.
- **Voice:** press it and pick the WAV; it's uploaded.
- **Transcript:** the text from step 3.

A clip is a `.wav` of at most 5 MB, with a transcript. Remove clip brings the
built-in voice back.
