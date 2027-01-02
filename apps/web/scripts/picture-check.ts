// The built image opens pictures: through the server's own code, with the
// image's Bun and `sharp` and the memory limit of a production build
// (build-web.yml bundles this file and runs it in the image).
import sharp from "sharp"
import { inlineImageForContext } from "../src/lib/emcp/inline-image"

const make = (width: number, height: number) => sharp({ create: { width, height, channels: 3, background: `#a53` } })
const open = async (name: string, picture: Promise<Buffer>, type: string) => {
  const bytes = new Uint8Array(await picture)
  const started = performance.now()
  const got = await inlineImageForContext(bytes, type)
  const text = `notShown` in got ? got.notShown : `${got.width} x ${got.height}`
  console.log(`${name}: ${text} (${Math.round(performance.now() - started)} ms)`)
  return text
}
const expect = (what: string, got: string, wanted: string) => {
  if (got !== wanted) throw new Error(`${what}: ${got}, expected ${wanted}`)
}

if (!import.meta.env.PROD) throw new Error(`build this with import.meta.env.PROD = true`)
expect(`a small picture`, await open(`small PNG`, make(1600, 800).png().toBuffer(), `image/png`), `1280 x 640`)
expect(`a phone's photo`, await open(`108 MP JPEG`, make(12000, 9000).jpeg().toBuffer(), `image/jpeg`), `1280 x 960`)
// Opened or refused, whichever the memory limit allows: the server goes on.
await open(`100 MP WebP`, make(10000, 10000).webp({ effort: 0 }).toBuffer(), `image/webp`)
expect(`the picture after it`, await open(`small PNG`, make(1600, 800).png().toBuffer(), `image/png`), `1280 x 640`)
