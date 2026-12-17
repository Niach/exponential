import { checkNameAsData } from "@exp/domain-contract/check-name"
import { isFailingCheck, type PrCheckLike } from "@exp/domain-contract/pr-checks"

/** #EXP-2857: the `github …` checks a GitHub mirror reports onto a hosted
 *  PR. Their workflow comes from the pushed commit, so the PR's author
 *  controls the result: an early warning that never gates. */
export const MIRROR_CHECK_PREFIX = `github `

export function isMirrorCheck(name: string): boolean {
  return name.startsWith(MIRROR_CHECK_PREFIX)
}

/** The rows that gate: `github …` rows only when named required. */
export function gatingRows<T extends { name: string; required?: boolean | null }>(rows: readonly T[], required: Iterable<string> = []): T[] {
  const named = new Set(required)
  return rows.filter((row) => !isMirrorCheck(row.name) || row.required === true || named.has(row.name))
}

/** A CI wake's warning line for the red `github …` checks that do not gate
 *  (empty when none): heard, but never "CI failed". Names only, at most 5,
 *  quoted as data; no URL (a workflow with `checks: write` picks any). */
export function mirrorWarning(
  rows: ReadonlyArray<Pick<PrCheckLike, `status` | `conclusion`> & { name: string; required?: boolean | null }>,
  required: Iterable<string> = []
): string {
  const gating = new Set(gatingRows(rows, required))
  const red = rows.filter((row) => !gating.has(row) && isFailingCheck(row) && row.conclusion !== `cancelled`)
  if (red.length === 0) return ``
  const named = red.slice(0, 5).map((row) => checkNameAsData(row.name))
  const more = red.length > 5 ? ` +${red.length - 5} more` : ``
  return ` Warning only, not a gate: checks named ${named.join(`, `)}${more} failed on GitHub's mirror (names from the branch's workflow).`
}
