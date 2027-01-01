// Opens ONE picture and ends: the web server never opens a foreign picture in
// its own process (src/lib/storage/picture-process.ts starts this one, with a
// memory limit of its own). The job is argv[2] (JSON), the picture is stdin;
// stdout is one line of JSON, then the new picture's bytes, if there are any.
// Runs unbundled, beside the server bundle in the image. No imports from `@/`.

const job = JSON.parse(process.argv[2])

async function read() {
  const parts = []
  for await (const part of process.stdin) parts.push(part)
  return Buffer.concat(parts)
}

function answer(head, data) {
  const line = Buffer.from(`${JSON.stringify(head)}\n`)
  process.stdout.write(data ? Buffer.concat([line, data]) : line, () => process.exit(0))
}

/** For an agent's context: as it is when small, else a WebP inside `edge`. */
async function inline(sharp, input, { edge, maxBytes, qualities }) {
  const { width, height } = await sharp(input, job.input).metadata()
  const longest = Math.max(width ?? 0, height ?? 0)
  if (longest > 0 && longest <= edge && input.byteLength <= maxBytes) return [{ width, height, same: true }]
  let best
  for (const quality of qualities) {
    const { data, info } = await sharp(input, job.input)
      // EXIF orientation first, so the resize sees the real edges.
      .rotate()
      .resize({ width: edge, height: edge, fit: `inside`, withoutEnlargement: true })
      .webp({ quality })
      .timeout(job.timeout)
      .toBuffer({ resolveWithObject: true })
    best = [{ width: info.width, height: info.height }, data]
    if (data.byteLength <= maxBytes) break
  }
  return best
}

/** A square transparent PNG, nothing cropped. */
async function square(sharp, input, { side, svg }) {
  const options = { ...job.input }
  if (svg) {
    // Enough dots per inch for a small drawing; a large one is drawn at most 4x our side.
    const { width, height } = await sharp(input, job.input).metadata()
    const fits = Math.floor((svg.baseDensity * 4 * side) / Math.max(width, height, 1))
    options.density = Math.min(svg.density, Math.max(1, fits))
  }
  const data = await sharp(input, options)
    .resize(side, side, { fit: `contain`, background: { r: 0, g: 0, b: 0, alpha: 0 } })
    .png()
    .timeout(job.timeout)
    .toBuffer()
  return [{}, data]
}

// Before the picture is read: "unavailable" then means `sharp` itself, never a
// picture that left no memory for it.
let sharp
try {
  sharp = (await import(`sharp`)).default
  sharp.cache(false)
  sharp.concurrency(1)
} catch (error) {
  answer({ unavailable: String(error?.message ?? error) })
}
if (sharp) {
  try {
    const input = await read()
    answer(...(await (job.do === `square` ? square : inline)(sharp, input, job)))
  } catch (error) {
    answer({ error: String(error?.message ?? error) })
  }
}
