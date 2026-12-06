#!/usr/bin/env bun
/**
 * `bun run shots:readme` — derive the README's pictures (`docs/readme/*.webp`)
 * from the COMMITTED shot store, so the README follows the product after a
 * shots refresh instead of keeping a hand-made picture (EXP-770, EXP-2521).
 *
 * Each picture is one view on one platform, resized to the width the README
 * shows it at (2x for a retina screen) and re-encoded as webp. Refresh the
 * views first (`bun run shots -- --views <ids>`), then run this.
 */
import { mkdirSync } from "node:fs"
import { join } from "node:path"
import sharp from "sharp"

const ROOT = join(import.meta.dirname, `..`, `..`, `..`)
const OUT = join(ROOT, `docs`, `readme`)

/** README picture → the shot it comes from and its width in pixels. */
export const README_IMAGES = [
  { out: `desktop.webp`, view: `session`, platform: `desktop`, width: 1600 },
  { out: `web.webp`, view: `board`, platform: `web`, width: 1600 },
  { out: `ios.webp`, view: `session`, platform: `ios`, width: 600 },
  { out: `android.webp`, view: `chats`, platform: `android`, width: 600 },
  { out: `ci.webp`, view: `ci-run`, platform: `desktop`, width: 1600 },
  { out: `app.webp`, view: `app`, platform: `web`, width: 1600 },
  { out: `ede.webp`, view: `ede-agent-spaces`, platform: `ede`, width: 1280 },
] as const

async function main(): Promise<void> {
  mkdirSync(OUT, { recursive: true })
  for (const image of README_IMAGES) {
    const src = join(ROOT, `shots`, image.view, `${image.platform}.webp`)
    const dest = join(OUT, image.out)
    const info = await sharp(src)
      .resize({ width: image.width, withoutEnlargement: true })
      .webp({ quality: 82, effort: 6, smartSubsample: true })
      .toFile(dest)
    console.log(`${image.out} ← shots/${image.view}/${image.platform}.webp (${info.width}x${info.height}, ${Math.round(info.size / 1024)} KB)`)
  }
}

await main()
