// #EXP-2227 (code-view.json, views repo-code / repo-file / repo-blame /
// repo-goto / repo-commits): the seeded `acme/engine` gets a REAL history
// in the bucket, pushed the way `git-remote-exp` does (one pack, then the
// refs by CAS), and indexed like a push, so the Code tab, the file view,
// blame, Go to file and Commits read real objects. Ages are relative to the
// seed's clock (`2 hours ago` stays `2 hours ago`). Needs `git` on PATH.
import { execFileSync } from "node:child_process"
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { repoRefs } from "@/db/schema"

const README = `# engine

Pack reader, mirror and merge-train helpers for Exponential's hosted git (\`exp://\`).

## Getting started

\`\`\`bash
git clone exp://acme/engine
cargo test --workspace
\`\`\`

## Layout

| Folder | What lives there |
| --- | --- |
| \`crates/\` | The Rust pack reader and the mirror |
| \`src/\` | The TypeScript twin the web server runs |
| \`docs/\` | Hosting, mirrors and the merge train |

- Every object is hash-checked on read.
- Mirrors push on every ref change.
`

const READER = `import { createHash } from "node:crypto"
import type { PackIndex } from "./index-v2"
import { applyDelta } from "./delta"

/** One pack, read in ranges: never the whole file. */
export interface PackReader {
  readonly id: string
  object(oid: string): Promise<GitObject | undefined>
}

export type GitObject = { type: "commit" | "tree" | "blob" | "tag"; data: Uint8Array }

const HEADER = 12
const CHUNK = 64 * 1024

export async function openPack(id: string, index: PackIndex, range: RangeRead): Promise<PackReader> {
  const header = await range(0, HEADER)
  if (new TextDecoder().decode(header.subarray(0, 4)) !== "PACK") {
    throw new Error(\`pack \${id}: not a pack file\`)
  }
  const version = new DataView(header.buffer).getUint32(4)
  if (version !== 2 && version !== 3) throw new Error(\`pack \${id}: version \${version}\`)
  return {
    id,
    async object(oid) {
      const offset = index.offset(oid)
      if (offset === undefined) return undefined
      const object = await readAt(range, offset)
      const hash = createHash("sha1").update(object.data).digest("hex")
      if (hash !== oid) throw new Error(\`pack \${id}: \${oid} failed its hash check\`)
      return object
    },
  }
}

async function readAt(range: RangeRead, offset: number): Promise<GitObject> {
  const head = await range(offset, CHUNK)
  const { type, size, skip } = parseHeader(head)
  if (type === "ofs-delta") return applyDelta(await readAt(range, offset - skip), head, size)
  return { type, data: await inflate(range, offset + skip, size) }
}
`

/** The reader as it was before the range reads (blame shows the change). */
const READER_V1 = READER.replace(
  /export async function openPack[\s\S]*?\n {2}return \{/,
  `export async function openPack(id: string, index: PackIndex, file: Uint8Array): Promise<PackReader> {
  const range: RangeRead = async (at, n) => file.subarray(at, at + n)
  return {`
)

const AUTHORS = {
  alex: [`Alex Chen`, `alex@acme.dev`],
  maya: [`Maya Lopez`, `maya@acme.dev`],
  jordan: [`Jordan Blake`, `jordan@acme.dev`],
} as const

/** Builds the history; returns the repo dir and its refs (name → sha). */
export function buildEngineHistory(now = Date.now()): { dir: string; refs: Record<string, string>; cleanup(): void } {
  const dir = mkdtempSync(join(tmpdir(), `seed-engine-`))
  const env = { ...process.env, GIT_CONFIG_NOSYSTEM: `1`, HOME: dir }
  const git = (...args: string[]) => execFileSync(`git`, args, { cwd: dir, env, maxBuffer: 1 << 28 }).toString().trim()
  const write = (path: string, data: string | Uint8Array) => {
    mkdirSync(dirname(join(dir, path)), { recursive: true })
    writeFileSync(join(dir, path), data)
  }
  const ago = (ms: number) => Math.floor((now - ms) / 1000)
  const H = 3_600_000
  const D = 24 * H
  const commit = (who: keyof typeof AUTHORS, message: string, at: number) => {
    git(`add`, `-A`)
    const [name, email] = AUTHORS[who]
    const date = `${at} +0000`
    execFileSync(`git`, [`commit`, `-q`, `--allow-empty`, `-m`, message], {
      cwd: dir,
      env: { ...env, GIT_AUTHOR_NAME: name, GIT_AUTHOR_EMAIL: email, GIT_COMMITTER_NAME: name, GIT_COMMITTER_EMAIL: email, GIT_AUTHOR_DATE: date, GIT_COMMITTER_DATE: date },
    })
    return git(`rev-parse`, `HEAD`)
  }
  git(`init`, `-q`, `-b`, `main`)
  git(`config`, `commit.gpgsign`, `false`)
  git(`config`, `user.name`, AUTHORS.maya[0])
  git(`config`, `user.email`, AUTHORS.maya[1])
  git(`config`, `tag.gpgsign`, `false`)

  write(`.gitignore`, `target/\nnode_modules/\n`)
  write(`LICENSE`, `MIT License\n\nCopyright (c) 2026 Acme\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software, to deal in the Software without restriction.\n`)
  write(`Cargo.toml`, `[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n\n[workspace.dependencies]\ngix = "0.71"\n`)
  write(`Cargo.lock`, `# This file is automatically @generated by Cargo.\nversion = 4\n\n[[package]]\nname = "gix"\nversion = "0.71.0"\n`)
  commit(`jordan`, `Initial import`, ago(245 * D))

  write(`src/pack/delta.ts`, `/** Applies an ofs-delta to its base. */\nexport function applyDelta(base: GitObject, head: Uint8Array, size: number): GitObject {\n  return { type: base.type, data: head.subarray(0, size) }\n}\n`)
  write(`src/pack/index-v2.ts`, `/** A v2 pack index: fanout, names, offsets (64-bit table past 2 GiB). */\nexport interface PackIndex {\n  offset(oid: string): number | undefined\n}\n`)
  write(`src/pack/reader.ts`, READER_V1)
  commit(`jordan`, `Apply ofs-delta chains iteratively`, ago(40 * D))

  write(`src/pack/index.ts`, `export * from "./reader"\nexport * from "./index-v2"\n`)
  write(`src/pack/reader.ts`, READER_V1.replace(`import { applyDelta } from "./delta"`, `import { applyDelta } from "./delta"\n`).replace(`\n\n\n`, `\n\n`))
  write(`src/main.ts`, `import { openPack } from "./pack"\n\nexport { openPack }\n`)
  commit(`maya`, `Split the pack module`, ago(21 * D))

  write(`scripts/release.sh`, `#!/bin/sh\nset -eu\ncargo build --release\ngpg --detach-sign target/release/engine.tar.gz\n`)
  const tagged = commit(`maya`, `Release script signs the tarball`, ago(8 * D))
  git(`tag`, `-a`, `v0.4.0`, `-m`, `v0.4.0`)

  write(`Cargo.toml`, `[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n\n[workspace.dependencies]\ngix = "0.72"\n`)
  write(`Cargo.lock`, `# This file is automatically @generated by Cargo.\nversion = 4\n\n[[package]]\nname = "gix"\nversion = "0.72.0"\n`)
  const bump = commit(`alex`, `Bump gix to 0.72`, ago(5 * D))

  write(`README.md`, README)
  commit(`maya`, `README: hosting and mirrors`, ago(4 * D))

  write(`.github/workflows/ci.yml`, `name: ci\non: [push]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/cache@v4\n        with:\n          path: ~/.cargo/registry\n          key: cargo-\${{ hashFiles('Cargo.lock') }}\n      - run: cargo test --workspace\n`)
  commit(`maya`, `CI: cache the cargo registry`, ago(3 * D))

  const png = readFileSync(join(import.meta.dirname, `../public/icon-192.png`))
  write(`docs/hosting.md`, `# Hosting\n\nRepositories live on the team bucket as packs; refs move by compare-and-swap.\n`)
  write(`docs/pack-reader.md`, `# The pack reader\n\nReads a pack in ranges and checks every object against its hash.\n`)
  write(`docs/logo.png`, png)
  const wasm = new Uint8Array(96 * 1024)
  for (let i = 0; i < wasm.length; i += 1) wasm[i] = (i * 7919) % 251
  wasm.set([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00], 0)
  write(`docs/engine.wasm`, wasm)
  write(`docs/demo.mp4`, `version https://git-lfs.github.com/spec/v1\noid sha256:${`9f`.repeat(32)}\nsize 48234496\n`)
  const rows: string[] = []
  for (let i = 0; rows.join(`\n`).length < 1_200_000; i += 1) rows.push(`INSERT INTO events (id, kind, at) VALUES (${i}, 'push', '2026-11-${String((i % 28) + 1).padStart(2, `0`)}');`)
  write(`docs/dump.sql`, `${rows.join(`\n`)}\n`)
  commit(`jordan`, `Document exp:// remotes`, ago(26 * H))

  write(`src/pack/reader.ts`, READER)
  write(`src/pack/reader.test.ts`, `import { expect, test } from "vitest"\nimport { openPack } from "./reader"\n\ntest("rejects a file that is not a pack", async () => {\n  await expect(openPack("x", { offset: () => 0 }, async () => new Uint8Array(12))).rejects.toThrow("not a pack")\n})\n`)
  write(`crates/pack/Cargo.toml`, `[package]\nname = "pack"\nversion = "0.4.0"\nedition = "2024"\n\n[dependencies]\ngix.workspace = true\n`)
  write(`crates/pack/src/lib.rs`, `//! The pack reader.\npub mod reader;\n`)
  write(`crates/pack/src/reader.rs`, `/// Reads one object of a pack in ranges.\npub fn read_at(offset: u64) -> Option<Vec<u8>> {\n    let _ = offset;\n    None\n}\n`)
  write(`crates/pack/tests/reader.rs`, `#[test]\nfn reads_nothing_past_the_end() {\n    assert!(pack::reader::read_at(u64::MAX).is_none());\n}\n`)
  write(`src/mirror/push.ts`, `/** Mirrors push on every ref change. */\nexport async function mirror(refs: string[]): Promise<void> {\n  void refs\n}\n`)
  write(`src/mirror/ref-reader.ts`, `export const readRefs = async (): Promise<string[]> => []\n`)
  write(`src/train/queue.ts`, `/** The merge train's queue, oldest first. */\nexport const queue: string[] = []\n`)
  const head = commit(`alex`, `Pack reader: range reads over the cache`, ago(2 * H))

  // The PR branches (repo page Pull requests / Branches tabs).
  const branch = (name: string, from: string, who: keyof typeof AUTHORS, message: string, path: string, at: number) => {
    git(`checkout`, `-q`, `-b`, name, from)
    write(path, `// ${message}\n`)
    const sha = commit(who, message, at)
    git(`checkout`, `-q`, `main`)
    return sha
  }
  const refs: Record<string, string> = {
    "refs/heads/main": head,
    "refs/heads/exp/APP-31": branch(`exp/APP-31`, head, `alex`, `Range reads: retry a short read once`, `src/pack/retry.ts`, ago(H)),
    "refs/heads/exp/APP-32": branch(`exp/APP-32`, head, `maya`, `Mirror: skip unchanged refs`, `src/mirror/skip.ts`, ago(90 * 60_000)),
    "refs/heads/exp/APP-33": branch(`exp/APP-33`, bump, `jordan`, `Train: hold on a red base`, `src/train/hold.ts`, ago(3 * H)),
    "refs/heads/exp/docs": branch(`exp/docs`, tagged, `maya`, `Docs: the merge train`, `docs/train.md`, ago(6 * H)),
    "refs/tags/v0.4.0": git(`rev-parse`, `refs/tags/v0.4.0`),
  }
  return { dir, refs, cleanup: () => rmSync(dir, { recursive: true, force: true }) }
}

/** Pushes the history into `repositoryId`'s bucket (replacing its seeded
 *  row-only refs) and indexes it like a push. */
export async function seedCodeRepository(teamId: string, repositoryId: string): Promise<void> {
  const { recordPush, recordUpload, repoObjectPrefix } = await import(`@/lib/ecode/git-store`)
  const { uploadObject } = await import(`@/lib/storage`)
  const { indexAfterPush } = await import(`@/lib/ecode/code/object-store`)
  const history = buildEngineHistory()
  try {
    const pack = execFileSync(`git`, [`pack-objects`, `--all`, `--stdout`, `--delta-base-offset`], {
      cwd: history.dir,
      input: ``,
      maxBuffer: 1 << 28,
    })
    const key = `${repoObjectPrefix(teamId, repositoryId)}packs/${crypto.randomUUID()}.pack`
    await uploadObject({ key, body: new Uint8Array(pack), contentLength: pack.length, contentType: `application/x-git-packed-objects` })
    await recordUpload({ teamId, repositoryId, key, bytes: pack.length })
    // The seed's row-only refs point at no object: the real ones replace them.
    await db.delete(repoRefs).where(eq(repoRefs.repositoryId, repositoryId))
    const pushed = await recordPush({
      teamId,
      repositoryId,
      pack: { key, bytes: pack.length },
      updates: Object.entries(history.refs).map(([ref, sha]) => ({ ref, old: null, new: sha })),
    })
    if (!pushed.ok) throw new Error(`seed push rejected: ${`rejected` in pushed ? pushed.rejected : `protected`}`)
    await indexAfterPush(repositoryId)
  } finally {
    history.cleanup()
  }
}
