import { readFileSync } from "node:fs"
import { join } from "node:path"
import sharp from "sharp"
import { describe, expect, it } from "vitest"
import { PictureRefused } from "@/lib/storage/open-picture"
import { answerOf, openInOwnProcess, PicturesUnavailable } from "@/lib/storage/picture-process"

const inline = { do: `inline`, edge: 1280, maxBytes: 300 * 1024, qualities: [80] } as const
const picture = async (width: number, height: number) =>
  new Uint8Array(await sharp({ create: { width, height, channels: 3, background: `#a53` } }).webp().toBuffer())

describe(`openInOwnProcess`, () => {
  it(`answers with the new picture, whole`, async () => {
    const { data, ...head } = await openInOwnProcess(await picture(2000, 1000), inline)
    expect(head).toEqual({ width: 1280, height: 640 })
    expect(await sharp(data).metadata()).toMatchObject({ format: `webp`, width: 1280, height: 640 })
  })

  it(`sends a small one's size only`, async () => {
    const { data, ...head } = await openInOwnProcess(await picture(20, 10), inline)
    expect(head).toEqual({ width: 20, height: 10, same: true })
    expect(data.byteLength).toBe(0)
  })

  it(`passes on why a picture can't be read`, async () => {
    await expect(openInOwnProcess(new Uint8Array([1, 2, 3]), inline)).rejects.toThrow(`unsupported image format`)
  })

  // macOS has no limit of this kind.
  it.runIf(process.platform === `linux`)(`refuses what doesn't fit into its memory, and goes on`, { timeout: 30_000 }, async () => {
    const large = await picture(3000, 3000)
    // Too little even to start: it ends at once (too large), or hangs until it is ended (busy).
    await expect(openInOwnProcess(large, inline, 64 * 1024)).rejects.toBeInstanceOf(PictureRefused)
    expect((await openInOwnProcess(large, inline)).width).toBe(1280)
  })

  it.each([`Warning: something else`, `null`, `5`, ``])(`refuses an answer that isn't the worker's: %s`, (line) => {
    const all = Buffer.from(`${line}\nbytes`)
    expect(() => answerOf(all, all.indexOf(10))).toThrow(expect.objectContaining({ reason: `unreadable` }))
  })

  it(`tells a missing \`sharp\` from a picture it can't open`, () => {
    const answer = (head: object) => () => answerOf(Buffer.from(JSON.stringify(head)), JSON.stringify(head).length)
    expect(answer({ unavailable: `no module` })).toThrow(PicturesUnavailable)
    expect(answer({ error: `bad header` })).toThrow(new Error(`bad header`))
  })

  it(`has its worker in the image`, () => {
    expect(readFileSync(join(__dirname, `../../../../../Dockerfile`), `utf8`)).toContain(`COPY --from=builder /app/apps/web/pictures apps/web/pictures`)
  })
})
