// A runner's light slots: a check of a few seconds stood in line behind cargo
// builds for up to two and a half hours (2026-12-31: median 115 min for the
// optional checks of a pull request, `skills-drift` runs 6 s). A runner may
// have `lightSlots` places beside its `slots` that only a light job takes:
// its repository names the check (`ci_config.lightChecks`) AND its last runs
// were all short, so a check that grows goes back to the full slots by itself.

/** The longest of a light check's last runs stays under this. */
export const LIGHT_JOB_MS = 2 * 60_000

/** The memory cap of a light job (MB), or the runner's own when smaller. */
export const LIGHT_JOB_MEMORY_MB = 4096

/** `longestMs` = the longest of the check's last finished runs; none yet =
 *  not light, its length is unknown. */
export function isLightJob(lightChecks: ReadonlySet<string>, check: string, longestMs: number | null | undefined): boolean {
  return lightChecks.has(check) && typeof longestMs === `number` && longestMs < LIGHT_JOB_MS
}

/** Whether a runner with `running` jobs, `light` of them light, takes one
 *  more. Light jobs fill the light slots first, so never more than `slots`
 *  jobs that are not light, and never more than both together. */
export function hasPlace(runner: { slots: number; lightSlots: number }, load: { running: number; light: number }, jobIsLight: boolean): boolean {
  if (load.running >= runner.slots + runner.lightSlots) return false
  return jobIsLight || load.running - Math.min(load.light, runner.lightSlots) < runner.slots
}
