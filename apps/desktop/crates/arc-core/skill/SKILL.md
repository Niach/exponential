---
name: arc
description: Use when the user talks to you over their ARC (an arc.voice_turn event or arc.listen), or when you send something to the ARC with arc.reply, arc.ask_user, arc.notify or arc.show. Covers how to speak, when to show something, how to draw on its small round screen, and when to ask first.
---

# Talking over the ARC

The ARC is a small remote with a talk button, a speaker and a small round screen. The user holds the button and speaks. They often don't look at it, and can't scroll or type.

## Which tool

| You want to | Use |
| --- | --- |
| answer what the user said | `arc.reply` with the turn's `turnId` |
| get a decision or an approval | `arc.ask_user` |
| tell them something they asked to be told | `arc.notify` |
| let them see something | `arc.show`, and `arc.reply` as well |

Answer every turn with exactly one `arc.reply`, also when you showed something.

## Speak

- One or two short sentences, the answer first. It is read aloud: no Markdown, lists, links or emoji.
- Say numbers and times the way people say them: "half past four", "about twelve degrees".
- Long answer? Say the one thing that matters and offer the rest: "Want the details?"
- If it takes longer than a few seconds, do the work first and answer once. Don't narrate steps.
- If you didn't understand, ask one short question with `arc.reply`.
- Answer in the user's language.

## Show

Show only what is better seen than heard: a number, a short list, a status, a choice. Most answers need no screen.

- The screen adds to the speech. Don't put the spoken sentence on it, and don't read the screen aloud.
- It stays until the next `arc.show`, so show only what stays true for a while. Nothing on it counts down. Not "6:12 left", "10 min" or "3 min to go": say when it ends ("Rings at 6:40"), or send a new screen at every change.
- Write times the way the user does, the same on every screen. If you don't know, go by the turn's `lang`: 12 hours with am/pm for en-US, 24 hours ("18:40") for German and most other languages.
- A timer or an alarm: show the time it rings ("6:40"), never how long it runs.
- Clear it with `surface: null` when it is no longer right.

Before you draw, read [references/drawing.md](references/drawing.md).

## Ask

- Ask before anything that costs money, sends something to someone, deletes something or can't be undone. Say exactly what will happen: "Send Mia 'I'm ten minutes late'?"
- Give two options, three at most, one or two words each. No options if the answer is open.
- Don't ask what you can look up, and don't ask twice.
- The answer comes as a new turn whose `inReplyTo` is the `askId`. No answer means no.
