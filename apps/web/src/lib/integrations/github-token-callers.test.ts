import { readdirSync, readFileSync, statSync } from "node:fs"
import { join, relative } from "node:path"
import { describe, expect, it } from "vitest"

// #EXP-2863: an App token for a repository NAME is minted only where the
// answer is held to the entry's own installation: `sameInstallation` in
// the call, or a check of the minted token's installation right after it
// (the places listed below). A new caller that mints by bare name fails
// here until it does either.

const SRC = join(__dirname, `..`, `..`)

function sources(): string[] {
  const out: string[] = []
  const walk = (at: string) => {
    for (const name of readdirSync(at)) {
      const path = join(at, name)
      if (statSync(path).isDirectory()) walk(path)
      else if (/\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name)) out.push(relative(SRC, path))
    }
  }
  for (const dir of [`lib`, `routes`, `components`, `server`]) {
    try {
      walk(join(SRC, dir))
    } catch {
      // A directory this tree does not have.
    }
  }
  return out.sort()
}

/** The argument text of every call of `name(` in `text`. */
function callArguments(text: string, name: RegExp): string[] {
  const out: string[] = []
  for (const match of text.matchAll(name)) {
    let depth = 0
    let at = match.index! + match[0].length - 1
    const start = at
    for (; at < text.length; at++) {
      if (text[at] === `(`) depth++
      else if (text[at] === `)` && --depth === 0) break
    }
    out.push(text.slice(start + 1, at))
  }
  return out
}

/** Callers that check the minted token's installation themselves, with
 *  how many such calls each has. */
const CHECKED_AFTER_MINT: Record<string, number> = {
  // The connected installations of the team (and a job token of another is ended).
  "lib/ecode/sync.ts": 1,
  // resolveGatedRepoToken and mintRepoCredentials: installationDrifted.
  "lib/trpc/repositories.ts": 2,
  // resolveRepoDefaultBranch without an installation: a pull request's
  // repository no entry names (the merge guard's default branch, metadata).
  "lib/integrations/github-app.ts": 1,
}

describe(`#EXP-2863: App tokens by repository name`, () => {
  it(`every mint is held to the entry's installation`, () => {
    const found: Record<string, number> = {}
    const unbound: string[] = []
    for (const file of sources()) {
      const text = readFileSync(join(SRC, file), `utf8`)
      for (const args of callArguments(text, /\bresolveRepoInstallationToken(?:Info)?\(/g)) {
        // The definitions' own parameter lists.
        if (/^\s*repo: string/.test(args)) continue
        // The wrapper hands its caller's options through.
        if (args.trim() === `repo, opts`) continue
        if (args.includes(`sameInstallation: true`)) {
          // ... and by GitHub's id, once the entry has one.
          if (!/repositoryId|byId\(/.test(args)) unbound.push(file)
          continue
        }
        found[file] = (found[file] ?? 0) + 1
      }
    }
    expect(found).toEqual(CHECKED_AFTER_MINT)
    expect(unbound).toEqual([])
  })

  it(`the server's GITHUB_TOKEN is read in one place`, () => {
    const readers = sources().filter((file) => /process\.env\.GITHUB_TOKEN\b/.test(readFileSync(join(SRC, file), `utf8`)))
    expect(readers).toEqual([`lib/integrations/github-app.ts`])
  })
})
