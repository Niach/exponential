import sharp from "sharp"
import { describe, expect, it } from "vitest"
import { asRefusal, openPicture, pictureKind, pictureQueue, PictureRefused, svgIsPlain } from "@/lib/storage/open-picture"

const bytes = (text: string) => new TextEncoder().encode(text)

function gate() {
  let open = () => {}
  const opened = new Promise<void>((resolve) => (open = resolve))
  return { open, opened }
}

describe(`pictureQueue`, () => {
  it(`opens one at a time, in order`, async () => {
    const run = pictureQueue({ waiting: 8, waitMs: 5_000 })
    let now = 0
    let most = 0
    const done: number[] = []
    await Promise.all(
      [1, 2, 3, 4].map((n) =>
        run(async () => {
          most = Math.max(most, ++now)
          await new Promise((resolve) => setTimeout(resolve, 1))
          now--
          done.push(n)
        })
      )
    )
    expect(most).toBe(1)
    expect(done).toEqual([1, 2, 3, 4])
  })

  it(`refuses at once when the queue is full, and goes on after it`, async () => {
    const run = pictureQueue({ waiting: 1, waitMs: 5_000 })
    const first = gate()
    const a = run(() => first.opened)
    const b = run(async () => `b`)
    await expect(run(async () => `c`)).rejects.toEqual(new PictureRefused(`busy`))
    first.open()
    await a
    expect(await b).toBe(`b`)
    expect(await run(async () => `d`)).toBe(`d`)
  })

  it(`refuses one that waited too long, without losing its place to the next`, async () => {
    const run = pictureQueue({ waiting: 2, waitMs: 20 })
    const first = gate()
    const a = run(() => first.opened)
    let ran = false
    await expect(run(async () => void (ran = true))).rejects.toMatchObject({ reason: `busy` })
    first.open()
    await a
    expect(await run(async () => `next`)).toBe(`next`)
    expect(ran).toBe(false)
  })

  it(`goes on after a job that failed`, async () => {
    await expect(openPicture(async () => Promise.reject(new Error(`no`)))).rejects.toThrow(`no`)
    expect(await openPicture(async () => 1)).toBe(1)
  })
})

describe(`pictureKind`, () => {
  it(`knows every format we accept`, async () => {
    const picture = sharp({ create: { width: 8, height: 8, channels: 3, background: `#a53` } })
    for (const format of [`png`, `jpeg`, `webp`, `gif`, `avif`] as const) {
      expect(pictureKind(new Uint8Array(await picture.clone().toFormat(format).toBuffer())), format).toBe(`raster`)
    }
    expect(pictureKind(new Uint8Array(await picture.clone().tiff().toBuffer()))).toBeNull()
    expect(pictureKind(bytes(`\ufeff<?xml version="1.0"?><svg/>`))).toBe(`svg`)
    expect(pictureKind(bytes(`nope`))).toBeNull()
  })
})

it(`asRefusal names a pipeline that took too long or too much memory`, () => {
  expect(asRefusal(new Error(`timeout: 20% complete`)).reason).toBe(`busy`)
  expect(asRefusal(new Error(`vips_tracked: out of memory -- size == 411MB`)).reason).toBe(`too-large`)
})

describe(`svgIsPlain`, () => {
  const svg = (inner: string, before = ``) => bytes(`${before}<svg xmlns="http://www.w3.org/2000/svg">${inner}</svg>`)

  it(`takes what drawing programs write`, () => {
    for (const plain of [
      svg(`<rect fill="url(#a)"/><use href="#b"/><text>Metadata: 5</text>`),
      svg(`<style type="text/css">.a{fill:#f00}</style><path class="a"/>`),
      svg(`<style>\n<![CDATA[ .a{fill:#f00} ]]></style><style/>`),
      svg(``, `<?xml version="1.0" encoding="utf-8"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "x.dtd" [<!ENTITY ns_svg "http://www.w3.org/2000/svg">]>`),
    ]) {
      expect(svgIsPlain(plain), Buffer.from(plain).toString()).toBe(true)
    }
  })

  it(`finds an embedded file`, () => {
    expect(svgIsPlain(svg(`<image href="data:image/png;base64,AA"/>`))).toBe(false)
  })

  it(`checks large files quickly`, () => {
    for (const part of [`<style `, `<style>`, ` `, `<style a="`, `<path d="M0 0"/>`]) {
      const started = performance.now()
      svgIsPlain(svg(`<style>` + part.repeat(Math.ceil(1_000_000 / part.length))))
      expect(performance.now() - started, part).toBeLessThan(1_000)
    }
  })
})
