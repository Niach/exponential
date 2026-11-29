// #EXP-2225: GitHub's half of the code reads (forge.ts `refs`, `tree`,
// `blob`, `lastCommits`, `log`, `blame`, `listPaths`), via the App's
// installation token. Spread into `githubForge`.
import { ForgeError, type Forge } from "@/lib/ecode/forge"

type CodeReads = Pick<Forge, `refs` | `resolveRef` | `tree` | `listPaths` | `blob` | `lastCommits` | `log` | `blame`>

const pending = (): never => {
  throw new ForgeError(501, `not implemented yet`)
}

export const githubCodeReads: CodeReads = {
  refs: async () => pending(),
  resolveRef: async () => pending(),
  tree: async () => pending(),
  listPaths: async () => pending(),
  blob: async () => pending(),
  lastCommits: async () => pending(),
  log: async () => pending(),
  blame: async () => pending(),
}
