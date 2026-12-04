// FEED-346 (fixtures/audio-session.json): AudioPlayer plays one at a time
// per app. Every player is painted on its OWN surface (the rule crosses
// surfaces); jsdom has no media playback, so play/pause are stubbed to flip
// `paused` and fire the events a browser fires.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { act, cleanup, fireEvent, render } from "@testing-library/react"
import { CORE_CATALOG_ID, reduceNested } from "@exponential_app/eui"
import fixture from "@exponential_app/eui/fixtures/audio-session.json"
import { ExponentialSurface } from "./surface"

const paused = new WeakMap<HTMLMediaElement, boolean>()

beforeEach(() => {
  vi.spyOn(HTMLMediaElement.prototype, `paused`, `get`).mockImplementation(function (this: HTMLMediaElement) {
    return paused.get(this) ?? true
  })
  vi.spyOn(HTMLMediaElement.prototype, `play`).mockImplementation(function (this: HTMLMediaElement) {
    paused.set(this, false)
    this.dispatchEvent(new Event(`play`))
    return Promise.resolve()
  })
  vi.spyOn(HTMLMediaElement.prototype, `pause`).mockImplementation(function (this: HTMLMediaElement) {
    if (paused.get(this) === false) {
      paused.set(this, true)
      this.dispatchEvent(new Event(`pause`))
    }
  })
  vi.spyOn(HTMLMediaElement.prototype, `load`).mockImplementation(() => {})
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

type Step = { play?: string; pause?: string; end?: string; remove?: string; playing: string | null }

function player(id: string) {
  const root = reduceNested({ id, component: `AudioPlayer`, props: { src: `https://example.com/${id}.mp3`, title: id } }, { catalogId: CORE_CATALOG_ID }).root
  const r = render(<ExponentialSurface root={root} theme="neutral" id={`s-${id}`} />)
  return { ...r, audio: r.container.querySelector(`audio`)!, button: r.container.querySelector(`button.xui-media-play`) as HTMLButtonElement }
}

describe(`FEED-346 fixtures/audio-session.json (React)`, () => {
  for (const c of fixture.cases) {
    it(c.name, async () => {
      const players = Object.fromEntries(c.players.map((p) => [p.id, player(p.id)]))
      const removed = new Set<string>()
      for (const step of c.steps as Step[]) {
        await act(async () => {
          if (step.play !== undefined) {
            const p = players[step.play]!
            // A press plays a paused player; the one playing is pressed only to pause.
            if (p.audio.paused) fireEvent.click(p.button)
          } else if (step.pause !== undefined) {
            const p = players[step.pause]!
            if (!p.audio.paused) fireEvent.click(p.button)
          } else if (step.end !== undefined) {
            const p = players[step.end]!
            if (!p.audio.paused) {
              paused.set(p.audio, true)
              p.audio.dispatchEvent(new Event(`ended`))
            }
          } else if (step.remove !== undefined) {
            players[step.remove]!.unmount()
            removed.add(step.remove)
          }
        })
        for (const [id, p] of Object.entries(players)) {
          if (removed.has(id)) continue
          expect(p.audio.paused, `${id} after ${JSON.stringify(step)}`).toBe(id !== step.playing)
          expect(p.button.getAttribute(`aria-label`), id).toBe(id === step.playing ? `Pause` : `Play`)
        }
      }
    })
  }
})
