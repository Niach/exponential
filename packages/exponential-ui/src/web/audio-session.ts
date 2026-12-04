// FEED-346 (fixtures/audio-session.json): the page's ONE audio session.
// Every AudioPlayer of the app (React or Solid, any surface, a Markdown
// audio) joins it; an <audio> that starts pauses the one playing. Kept on
// globalThis so two bundled copies of this module still share it.

import { AudioSession } from "../audio-session"

const KEY = Symbol.for(`exponential.eui.audioSession`)

/** The app's audio session. */
export function audioSession(): AudioSession<HTMLMediaElement> {
  const g = globalThis as { [KEY]?: AudioSession<HTMLMediaElement> }
  return (g[KEY] ??= new AudioSession<HTMLMediaElement>())
}

/** An AudioPlayer's <audio> fired `play`: the other one pauses. */
export function audioStarted(el: HTMLMediaElement): void {
  audioSession().play(el)?.pause()
}

/** It paused, ended or left the screen. */
export function audioStopped(el: HTMLMediaElement): void {
  audioSession().stop(el)
}
