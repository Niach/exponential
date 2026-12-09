// #EXP-1804: what packages/domain-contract/fixtures/ci-run-view.json pins,
// computed by the web reference from each case's inputs. Its test replays
// the fixture; `scripts/bless-ci-run-view.ts` rewrites the outputs after a
// deliberate change.
import type { RunnerClient } from "@exp/domain-contract/ci-run"
import { ciRunTree, runnerSectionTree, runnerSettingsAfter, type CiRunBusy, type CiRunModel, type RunnerSettings } from "@/lib/ci-run-view"

type Json = Record<string, unknown>

/** `legacy` = the pre-#EXP-2665 job (the `ciRun` cases the natives still
 *  replay); the `detailCases` draw the JobGraph and the LogView. */
export function replayCiRun(c: Json, legacy = true): unknown {
  return ciRunTree(c.model as CiRunModel, {
    selected: (c.selected as string | null) ?? null,
    log: (c.log as string | null) ?? null,
    now: c.now as string,
    phone: c.phone === true,
    busy: (c.busy as CiRunBusy) ?? null,
    jobOpen: c.jobOpen === true,
    filter: (c.filter as string | undefined) ?? null,
    legacy,
  })
}

export function replayRunner(c: Json): unknown {
  return runnerSectionTree({
    client: c.client as RunnerClient,
    caps: c.caps as string[],
    kind: (c.kind as string | null) ?? `desktop`,
    platform: (c.platform as string | null) ?? null,
    settings: c.settings as RunnerSettings,
    owner: c.owner === true,
    refused: c.refused === true,
  })
}

export function replayAfter(c: Json): { settings: RunnerSettings | null; refused: boolean } {
  return runnerSettingsAfter(c.current as RunnerSettings, c.event as string, c.payload as Record<string, unknown>)
}
