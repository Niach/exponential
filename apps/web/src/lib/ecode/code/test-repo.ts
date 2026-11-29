// #EXP-2226 tests: a real git repo with a small history (a branch merged
// with a merge commit, renames of lines in a 2,000-line file, an annotated
// tag) and its packs as a device's `git pack-objects` writes them.
import { execFileSync } from "node:child_process"
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"

export interface TestRepo {
  dir: string
  git(...args: string[]): string
  write(path: string, text: string): void
  commit(message: string, at: number): string
  cleanup(): void
}

export function emptyRepo(): TestRepo {
  const dir = mkdtempSync(join(tmpdir(), `ecode-code-`))
  const env = { ...process.env, GIT_CONFIG_NOSYSTEM: `1`, HOME: dir }
  const git = (...args: string[]) => execFileSync(`git`, args, { cwd: dir, env, maxBuffer: 1 << 28 }).toString()
  git(`init`, `-q`, `-b`, `main`)
  git(`config`, `user.name`, `Ada`)
  git(`config`, `user.email`, `ada@example.com`)
  git(`config`, `commit.gpgsign`, `false`)
  return {
    dir,
    git,
    write(path, text) {
      mkdirSync(dirname(join(dir, path)), { recursive: true })
      writeFileSync(join(dir, path), text)
    },
    commit(message, at) {
      git(`add`, `-A`)
      const date = `${at} +0000`
      execFileSync(`git`, [`commit`, `-q`, `--allow-empty`, `-m`, message], {
        cwd: dir,
        env: { ...env, GIT_AUTHOR_DATE: date, GIT_COMMITTER_DATE: date },
      })
      return git(`rev-parse`, `HEAD`).trim()
    },
    cleanup: () => rmSync(dir, { recursive: true, force: true }),
  }
}

export const bigLines = (n: number, tag = ``) => Array.from({ length: n }, (_, i) => `line ${i + 1}${tag}`)

/** main: init → add src → feature branch merged → edit big. */
export function makeRepo(): TestRepo {
  const repo = emptyRepo()
  repo.write(`README.md`, `# Demo\n`)
  repo.write(`big.txt`, bigLines(2000).join(`\n`) + `\n`)
  repo.commit(`init`, 1_700_000_000)
  repo.write(`src/lib/a.ts`, `export const a = 1\n`)
  repo.write(`src/b.ts`, `export const b = 1\n`)
  repo.commit(`add src`, 1_700_000_100)
  repo.git(`checkout`, `-q`, `-b`, `feature`)
  repo.write(`src/lib/a.ts`, `export const a = 2\n`)
  repo.commit(`feature: a`, 1_700_000_200)
  repo.git(`checkout`, `-q`, `main`)
  repo.write(`README.md`, `# Demo\n\nMore.\n`)
  repo.commit(`readme`, 1_700_000_300)
  execFileSync(`git`, [`merge`, `-q`, `--no-ff`, `-m`, `merge feature`, `feature`], {
    cwd: repo.dir,
    env: { ...process.env, HOME: repo.dir, GIT_AUTHOR_DATE: `1700000400 +0000`, GIT_COMMITTER_DATE: `1700000400 +0000` },
  })
  repo.git(`tag`, `-a`, `v1`, `-m`, `v1`)
  const lines = bigLines(2000)
  lines[9] = `line 10 changed`
  lines[1499] = `line 1500 changed`
  repo.write(`big.txt`, lines.join(`\n`) + `\n`)
  repo.git(`rm`, `-q`, `src/b.ts`)
  repo.commit(`edit big`, 1_700_000_500)
  return repo
}

/** A pack of `revs` as a device pushes it (never thin). */
export function packOf(dir: string, revs: string[], offsetDeltas: boolean): Buffer {
  const list = execFileSync(`git`, [`rev-parse`, ...revs], { cwd: dir }).toString()
  return execFileSync(
    `git`,
    [`pack-objects`, `--stdout`, `--revs`, `--quiet`, ...(offsetDeltas ? [`--delta-base-offset`] : [])],
    { cwd: dir, input: list, maxBuffer: 1 << 30 }
  )
}
