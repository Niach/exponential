import sharp from "sharp"
import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/auth/resolve-bearer`, () => ({ resolveSession: vi.fn() }))
vi.mock(`@/lib/team-membership`, () => ({ assertTeamOwner: vi.fn() }))
vi.mock(`@/lib/storage/session-attachment-upload`, () => ({}))

const { normalizeTeamImage } = await import(`@/lib/storage/team-icon-upload`)

const SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect width="20" height="10" fill="#f00"/></svg>`

describe(`normalizeTeamImage`, () => {
  it(`turns an SVG into a square transparent PNG, nothing cropped`, async () => {
    const png = await normalizeTeamImage(new TextEncoder().encode(SVG))
    const { data, info } = await sharp(png).raw().toBuffer({ resolveWithObject: true })
    expect(info.format).toBe(`raw`)
    expect([info.width, info.height, info.channels]).toEqual([512, 512, 4])
    // Corner = transparent, centre = the drawing.
    expect(data[3]).toBe(0)
    const centre = (256 * 512 + 256) * 4
    expect([data[centre], data[centre + 3]]).toEqual([255, 255])
  })

  it(`takes an SVG with a large drawing area`, async () => {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="2500"><rect width="5000" height="2500" fill="#f00"/></svg>`
    const { data, info } = await sharp(await normalizeTeamImage(new TextEncoder().encode(svg))).raw().toBuffer({ resolveWithObject: true })
    expect([info.width, info.height]).toEqual([512, 512])
    expect(data[3]).toBe(0)
    expect(data[(256 * 512 + 256) * 4]).toBe(255)
  })

  it(`refuses a picture with too many pixels`, { timeout: 30_000 }, async () => {
    const large = await sharp({ create: { width: 12000, height: 10100, channels: 3, background: `#a53` } }).png().toBuffer()
    await expect(normalizeTeamImage(new Uint8Array(large))).rejects.toThrow(`too large`)
  })

  it(`refuses an SVG with a picture embedded in it`, async () => {
    const small = await sharp({ create: { width: 4, height: 4, channels: 3, background: `#a53` } }).png().toBuffer()
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><image width="4" height="4" href="data:image/png;base64,${small.toString(`base64`)}"/></svg>`
    await expect(normalizeTeamImage(new TextEncoder().encode(svg))).rejects.toThrow(`embedded`)
  })

  it(`names the limit for an SVG that is too large`, async () => {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">${` `.repeat(1024 * 1024)}</svg>`
    await expect(normalizeTeamImage(new TextEncoder().encode(svg))).rejects.toThrow(`at most 1 MB`)
  })

  it(`refuses bytes that are no image`, async () => {
    await expect(normalizeTeamImage(new TextEncoder().encode(`nope`))).rejects.toThrow(`could not be read`)
  })
})
