import type { CiKindFilter, CiRunsStatus } from "./ci-page"

// #EXP-2422: the CI page's search values on their own: the `/ci` route's
// `validateSearch` stays in the app's entry chunk, and `./ci-page` carries
// the whole page model with its fixtures.

/** #EXP-2665: the Event picker (`all` = every kind). */
export const CI_KIND_FILTERS: readonly CiKindFilter[] = [`all`, `pull_request`, `train`, `release`, `branch`]
export const CI_RUNS_STATUSES: readonly CiRunsStatus[] = [`all`, `running`, `queued`, `passed`, `failed`, `cancelled`]
