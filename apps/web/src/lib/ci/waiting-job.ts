/** The one job of a run whose pipeline file waits to be read (#EXP-2942,
 *  pr-checks.json HELD): a hosted repository's file is read by a runner, so
 *  with none online the run waits as this job and is planned in place once
 *  one is back (`planWaitingRuns`). Never dispatched; no job key of a
 *  pipeline file may hold an `@`. */
export const WAITING_JOB_KEY = `@pipeline`
