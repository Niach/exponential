// EXP-2784: refreshes a provider package's asset entries (size + blake3 of
// the files beside package.json) and its content address. The package
// stays UNSIGNED: the signing seed never enters the repository (apps.md
// A14 step 5). eengine-provider's tests fail when an entry is stale.
// Run: bun samples/providers/pack.ts samples/providers/steam
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"

import { assetEntry, envelopeHash } from "../../packages/exponential-ui/src/host/envelope"

const dir = process.argv[2]
if (!dir) throw new Error(`usage: bun samples/providers/pack.ts <package dir>`)
const file = join(dir, `package.json`)
const env = JSON.parse(readFileSync(file, `utf8`))
env.assets = env.assets.map((a: { path: string; mime: string }) => assetEntry(a.path, a.mime, readFileSync(join(dir, a.path))))
delete env.hash
delete env.signature
env.hash = envelopeHash(env)
writeFileSync(file, `${JSON.stringify(env, null, 2)}\n`)
console.log(`${env.id} ${env.packageVersion} ${env.hash}`)
