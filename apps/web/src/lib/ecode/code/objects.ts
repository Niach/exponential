// #EXP-2226: git's commit, tree and tag objects parsed (pure). The byte
// formats: a tree = `<mode> <name>\0<20-byte sha>` repeated; a commit/tag =
// header lines, a blank line, the message.

export interface TreeItem {
  mode: string
  name: string
  sha: string
}

export function parseTree(data: Uint8Array): TreeItem[] {
  const items: TreeItem[] = []
  const buf = Buffer.from(data.buffer, data.byteOffset, data.byteLength)
  let i = 0
  while (i < buf.length) {
    const space = buf.indexOf(0x20, i)
    const nul = buf.indexOf(0, space)
    if (space < 0 || nul < 0 || nul + 21 > buf.length) throw new Error(`malformed tree`)
    items.push({
      mode: buf.toString(`latin1`, i, space).padStart(6, `0`),
      name: buf.toString(`utf8`, space + 1, nul),
      sha: buf.toString(`hex`, nul + 1, nul + 21),
    })
    i = nul + 21
  }
  return items
}

export const isTreeMode = (mode: string) => mode === `040000`
export const isGitlink = (mode: string) => mode === `160000`
export const isSymlink = (mode: string) => mode === `120000`

export interface Signature {
  name: string
  email: string
  /** Epoch seconds. */
  time: number
}

export interface Commit {
  tree: string
  parents: string[]
  author: Signature
  committer: Signature
  message: string
}

function parseSignature(value: string): Signature {
  const m = /^(.*?) <([^>]*)> (-?\d+)(?: [+-]\d{4})?$/.exec(value)
  if (!m) return { name: value, email: ``, time: 0 }
  return { name: m[1]!, email: m[2]!, time: Number(m[3]) }
}

function headers(data: Uint8Array): { fields: Array<[string, string]>; message: string } {
  const text = Buffer.from(data.buffer, data.byteOffset, data.byteLength).toString(`utf8`)
  const split = text.indexOf(`\n\n`)
  const head = split < 0 ? text : text.slice(0, split)
  const fields: Array<[string, string]> = []
  for (const line of head.split(`\n`)) {
    // Continuation lines (gpgsig) belong to the field before.
    if (line.startsWith(` `)) continue
    const sp = line.indexOf(` `)
    if (sp > 0) fields.push([line.slice(0, sp), line.slice(sp + 1)])
  }
  return { fields, message: split < 0 ? `` : text.slice(split + 2) }
}

export function parseCommit(data: Uint8Array): Commit {
  const { fields, message } = headers(data)
  const get = (key: string) => fields.find(([k]) => k === key)?.[1]
  const tree = get(`tree`)
  if (!tree) throw new Error(`malformed commit`)
  return {
    tree,
    parents: fields.filter(([k]) => k === `parent`).map(([, v]) => v),
    author: parseSignature(get(`author`) ?? ``),
    committer: parseSignature(get(`committer`) ?? get(`author`) ?? ``),
    message,
  }
}

/** An annotated tag: the object it points at. */
export function parseTag(data: Uint8Array): { object: string; type: string } {
  const { fields } = headers(data)
  return { object: fields.find(([k]) => k === `object`)?.[1] ?? ``, type: fields.find(([k]) => k === `type`)?.[1] ?? `` }
}

export const firstLine = (message: string) => message.split(`\n`, 1)[0]!.trim()
