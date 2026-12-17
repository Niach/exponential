// #EXP-1153: the ZIP OpenAI's plugin portal takes (platform.openai.com/plugins).
//
//   bun scripts/pack-chatgpt-plugin.ts [out-dir]
//
// Copies integrations/chatgpt's plugin.json, mcp.json, skills/ and assets/
// into <out-dir>/exponential/ and zips that folder's CONTENTS to
// <out-dir>/exponential-<version>.zip: the archive root is the plugin root.
// <out-dir> defaults to ~/.cache/exp-chatgpt-plugin (outside the checkout).
import { cpSync, mkdirSync, readFileSync, rmSync } from "node:fs"
import { homedir } from "node:os"
import { join, resolve } from "node:path"

export const PACKED = [`plugin.json`, `mcp.json`, `skills`, `assets`] as const

const root = resolve(import.meta.dir, `..`, `integrations`, `chatgpt`)
const { name, version } = JSON.parse(readFileSync(join(root, `plugin.json`), `utf8`)) as { name: string; version: string }
const dist = resolve(process.argv[2] ?? join(homedir(), `.cache`, `exp-chatgpt-plugin`))
const stage = join(dist, name)
const zip = join(dist, `${name}-${version}.zip`)

rmSync(stage, { recursive: true, force: true })
rmSync(zip, { force: true })
mkdirSync(stage, { recursive: true })
for (const entry of PACKED) cpSync(join(root, entry), join(stage, entry), { recursive: true })

// -X: no extended attributes; -D: no directory entries.
const proc = Bun.spawnSync([`zip`, `-r`, `-X`, `-D`, `-q`, zip, `.`], { cwd: stage, stdout: `inherit`, stderr: `inherit` })
if (proc.exitCode !== 0) throw new Error(`zip exited with ${proc.exitCode}`)
console.log(`wrote ${zip}`)
