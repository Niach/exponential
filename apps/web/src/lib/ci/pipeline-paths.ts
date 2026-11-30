import { PIPELINE_FILE } from "@exp/ecode"

// #EXP-2175: what `runs.ts` plans from, as paths: `.exponential/ci.json`, or
// a workflow directly in `.github/workflows`.
const WORKFLOW = /^\.github\/workflows\/[^/]+\.ya?ml$/

/** Whether a listing of every path at a commit holds a pipeline. */
export function holdsPipeline(paths: readonly string[]): boolean {
  return paths.some((path) => path === PIPELINE_FILE || WORKFLOW.test(path))
}
