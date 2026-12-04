import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/audio-session.json" with { type: "json" }
import { AudioSession } from "./audio-session"

type Step = { play?: string; pause?: string; end?: string; remove?: string; playing: string | null; paused?: string[] }

describe(`FEED-346 fixtures/audio-session.json`, () => {
  for (const c of fixture.cases) {
    test(c.name, () => {
      // One session for the app: every surface's players join it.
      const session = new AudioSession<string>()
      for (const step of c.steps as Step[]) {
        if (step.play !== undefined) {
          const paused = session.play(step.play)
          if (step.paused) expect(paused === null ? [] : [paused]).toEqual(step.paused)
        } else session.stop((step.pause ?? step.end ?? step.remove)!)
        expect(session.playing).toBe(step.playing)
      }
    })
  }
})
