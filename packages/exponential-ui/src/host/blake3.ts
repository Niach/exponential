// VAPP-315: BLAKE3 (the reference algorithm, hash mode, 32-byte output) for
// the format 7 content address (`envelope.ts`) and its asset hashes. Pure TS
// so the SDK stays dependency-free; the Rust core uses the `blake3` crate and
// packages/eengine/fixtures/express-sign.json `blake3Cases` lock both.

const IV = Uint32Array.from([0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19])
const PERMUTATION = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8]
const CHUNK_START = 1
const CHUNK_END = 2
const PARENT = 4
const ROOT = 8
const BLOCK_LEN = 64
const CHUNK_LEN = 1024

const rotr = (x: number, n: number) => ((x >>> n) | (x << (32 - n))) >>> 0

function g(s: Uint32Array, a: number, b: number, c: number, d: number, x: number, y: number) {
  s[a] = (s[a] + s[b] + x) >>> 0
  s[d] = rotr(s[d] ^ s[a], 16)
  s[c] = (s[c] + s[d]) >>> 0
  s[b] = rotr(s[b] ^ s[c], 12)
  s[a] = (s[a] + s[b] + y) >>> 0
  s[d] = rotr(s[d] ^ s[a], 8)
  s[c] = (s[c] + s[d]) >>> 0
  s[b] = rotr(s[b] ^ s[c], 7)
}

function compress(cv: Uint32Array, block: Uint32Array, counter: number, blockLen: number, flags: number): Uint32Array {
  const s = new Uint32Array(16)
  s.set(cv, 0)
  s.set(IV.subarray(0, 4), 8)
  s[12] = counter >>> 0
  s[13] = Math.floor(counter / 0x100000000) >>> 0
  s[14] = blockLen
  s[15] = flags
  let m = Uint32Array.from(block)
  for (let round = 0; round < 7; round++) {
    g(s, 0, 4, 8, 12, m[0], m[1])
    g(s, 1, 5, 9, 13, m[2], m[3])
    g(s, 2, 6, 10, 14, m[4], m[5])
    g(s, 3, 7, 11, 15, m[6], m[7])
    g(s, 0, 5, 10, 15, m[8], m[9])
    g(s, 1, 6, 11, 12, m[10], m[11])
    g(s, 2, 7, 8, 13, m[12], m[13])
    g(s, 3, 4, 9, 14, m[14], m[15])
    if (round < 6) m = Uint32Array.from(PERMUTATION, (i) => m[i])
  }
  for (let i = 0; i < 8; i++) {
    s[i] ^= s[i + 8]
    s[i + 8] ^= cv[i]
  }
  return s
}

function words(bytes: Uint8Array, offset: number, len: number): Uint32Array {
  const block = new Uint8Array(BLOCK_LEN)
  block.set(bytes.subarray(offset, offset + len))
  const out = new Uint32Array(16)
  for (let i = 0; i < 16; i++) out[i] = (block[i * 4] | (block[i * 4 + 1] << 8) | (block[i * 4 + 2] << 16) | (block[i * 4 + 3] << 24)) >>> 0
  return out
}

interface Output {
  cv: Uint32Array
  block: Uint32Array
  counter: number
  blockLen: number
  flags: number
}

const chainingValue = (o: Output) => compress(o.cv, o.block, o.counter, o.blockLen, o.flags).subarray(0, 8)

/** A chunk (≤ 1024 bytes, `chunk` = its index) up to its last block, not yet compressed. */
function chunkOutput(bytes: Uint8Array, start: number, len: number, chunk: number): Output {
  let cv: Uint32Array = IV
  let at = 0
  let blocks = 0
  while (len - at > BLOCK_LEN) {
    cv = compress(cv, words(bytes, start + at, BLOCK_LEN), chunk, BLOCK_LEN, blocks === 0 ? CHUNK_START : 0).subarray(0, 8)
    at += BLOCK_LEN
    blocks++
  }
  return { cv, block: words(bytes, start + at, len - at), counter: chunk, blockLen: len - at, flags: (blocks === 0 ? CHUNK_START : 0) | CHUNK_END }
}

function parentOutput(left: Uint32Array, right: Uint32Array): Output {
  const block = new Uint32Array(16)
  block.set(left, 0)
  block.set(right, 8)
  return { cv: IV, block, counter: 0, blockLen: BLOCK_LEN, flags: PARENT }
}

/** BLAKE3 of `bytes`, the 32-byte digest. */
export function blake3(bytes: Uint8Array): Uint8Array {
  const chunks = Math.max(1, Math.ceil(bytes.length / CHUNK_LEN))
  const stack: Uint32Array[] = []
  for (let i = 0; i < chunks - 1; i++) {
    let cv = chainingValue(chunkOutput(bytes, i * CHUNK_LEN, CHUNK_LEN, i))
    let total = i + 1
    while ((total & 1) === 0) {
      cv = chainingValue(parentOutput(stack.pop()!, cv))
      total /= 2
    }
    stack.push(cv)
  }
  const last = (chunks - 1) * CHUNK_LEN
  let out = chunkOutput(bytes, last, bytes.length - last, chunks - 1)
  while (stack.length) out = parentOutput(stack.pop()!, chainingValue(out))
  const root = compress(out.cv, out.block, 0, out.blockLen, out.flags | ROOT)
  const digest = new Uint8Array(32)
  for (let i = 0; i < 8; i++) for (let b = 0; b < 4; b++) digest[i * 4 + b] = (root[i] >>> (8 * b)) & 0xff
  return digest
}

export const toHex = (bytes: Uint8Array): string => Array.from(bytes, (b) => b.toString(16).padStart(2, `0`)).join(``)

/** `blake3:<hex>` of the bytes (the format 7 hash form). */
export const blake3Hash = (bytes: Uint8Array): string => `blake3:${toHex(blake3(bytes))}`
