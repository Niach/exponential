// #EXP-2227: rewrite the outputs of packages/domain-contract/fixtures/code-view.json
// from web's builder (inputs kept). Review the diff: it is the spec change.
import { readFileSync, writeFileSync } from "node:fs"
import { replayCodeCase, replayCommitsCase, replayRules } from "../src/lib/code-view-replay"

const path = new URL(`../../../packages/domain-contract/fixtures/code-view.json`, import.meta.url)
const fixture = JSON.parse(readFileSync(path, `utf8`))
const json = (value: unknown) => JSON.parse(JSON.stringify(value))
Object.assign(fixture, json(replayRules()))
for (const c of fixture.cases) c.screen = json(replayCodeCase(c))
for (const c of fixture.commitsCases) c.tree = json(replayCommitsCase(c))
writeFileSync(path, `${JSON.stringify(fixture, null, 1)}\n`)
console.log(`blessed ${fixture.cases.length} + ${fixture.commitsCases.length} cases`)
