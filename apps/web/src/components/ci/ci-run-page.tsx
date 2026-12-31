import { useEffect, useMemo, useRef, useState } from "react"
import runViewFixture from "@exp/domain-contract/fixtures-runtime/ci-run-view.json"
import { pullRequestCollection } from "@/lib/collections"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import { CI_RUN_SPECIMEN, CI_RUN_TEST_IDS, ciDefaultJob, ciLineAnchor } from "@exp/domain-contract/ci-run"
import { useIsMobile } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { useNow } from "@/hooks/use-now"
import { CI_RUN_EVENTS, ciRunTree, type CiRunBusy, type CiRunModel } from "@/lib/ci-run-view"

// #EXP-1617 / #EXP-1804 (fixtures/ci-run.json): THE CI run page's body over
// a run model; the route (`/t/$teamSlug/ci/$runId`) owns the data, the
// selection (`?job=`) and the mutations, the `?dev=ci-run` specimen the
// fixture's `specimen`.

export function CiRunView({
  model,
  requestedJob,
  log,
  now,
  busy = null,
  jobOpen = false,
  onSelectJob,
  onRerun,
  onRerunAll,
  onCancel,
  onFirst,
  onOpenExternal,
}: {
  model: CiRunModel
  /** The `job` query param. */
  requestedJob: string | null | undefined
  /** The selected job's log as read so far (null = none yet). */
  log: string | null
  now: Date | string
  busy?: CiRunBusy
  /** Phones: drilled into the selected job (`?open=1`). */
  jobOpen?: boolean
  /** A job row's press (phones drill into it). */
  onSelectJob: (jobId: string) => void
  onRerun: () => void
  onRerunAll: () => void
  onCancel: () => void
  /** #EXP-2994: put its pull request first, or stop that. */
  onFirst: (first: boolean) => void
  onOpenExternal: () => void
}) {
  const phone = useIsMobile()
  const selected = ciDefaultJob(model.jobs, requestedJob)
  // #EXP-2439: the jobs filter field's text.
  const [filter, setFilter] = useState(``)
  // #EXP-2997: the log line asked for, of one job.
  const [asked, setAsked] = useState<{ job: string; anchor: string } | null>(null)
  const anchor = asked && asked.job === selected ? asked.anchor : null
  const root = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!anchor || !selected) return
    root.current?.querySelector(`[data-xui-id="${CI_RUN_TEST_IDS.log}.${selected}"]`)?.scrollIntoView({ block: `nearest` })
  }, [anchor, selected])
  const tree = useMemo(
    () => ciRunTree(model, { selected, log, now, phone, busy, jobOpen: phone && jobOpen, filter, anchor }),
    [model, selected, log, now, phone, busy, jobOpen, filter, anchor]
  )
  const pick = (job: string) => {
    setAsked(null)
    onSelectJob(job)
  }
  const onAction = (event: SurfaceActionEvent) => {
    if (event.name === CI_RUN_EVENTS.filter) {
      const value = event.payload?.value
      setFilter(typeof value === `string` ? value : ``)
    } else if (event.name === CI_RUN_EVENTS.graph) {
      // #EXP-2665: a JobGraph node picks its job.
      const job = event.payload?.id
      if (typeof job === `string` && (phone || job !== selected)) pick(job)
    } else if (event.name === CI_RUN_EVENTS.goToLine) {
      const { job, line } = event.context
      if (typeof job !== `string` || typeof line !== `number`) return
      setAsked({ job, anchor: ciLineAnchor(line, anchor) })
      if (phone) onSelectJob(job)
    } else if (event.name === CI_RUN_EVENTS.select) {
      const job = event.context.job
      if (typeof job === `string` && (phone || job !== selected)) pick(job)
    } else if (event.name === CI_RUN_EVENTS.menu) {
      const value = event.payload?.value
      if (value === `rerunAll`) onRerunAll()
      else if (value === `runFirst` || value === `stopFirst`) onFirst(value === `runFirst`)
      else if (value === `openExternal`) onOpenExternal()
    } else if (event.name === CI_RUN_EVENTS.rerun) onRerun()
    else if (event.name === CI_RUN_EVENTS.rerunAll) onRerunAll()
    else if (event.name === CI_RUN_EVENTS.cancel) onCancel()
    else if (event.name === CI_RUN_EVENTS.openExternal) onOpenExternal()
    else if (event.name === CI_RUN_EVENTS.openPr) {
      // #EXP-2214: a What happened row opens its pull request on the forge.
      const pr = typeof event.context.pr === `string` ? pullRequestCollection.get(event.context.pr) : undefined
      if (pr?.url) window.open(pr.url, `_blank`, `noopener`)
    }
  }
  return (
    <div ref={root} data-testid={CI_RUN_TEST_IDS.page} className="w-full min-w-0">
      <CiSurface surfaceId={`ci-run-${model.run.id}`} tree={tree} onAction={onAction} />
    </div>
  )
}

/** The specimen's run as a model (ci-run.json `specimen`). */
export function ciRunSpecimenModel(): CiRunModel {
  const s = CI_RUN_SPECIMEN
  return {
    run: { ...s.run },
    repository: s.repository,
    pullRequest: s.pullRequest,
    author: s.author,
    jobs: s.jobs.map((job) => ({ ...job, steps: job.steps.map((step) => ({ ...step })) })),
  }
}

/** DEV-ONLY `?dev=ci-run`: the page over the fixture's specimen, no server. */
export function CiRunSpecimen() {
  const model = useMemo(ciRunSpecimenModel, [])
  const [job, setJob] = useState<string>(CI_RUN_SPECIMEN.selected)
  return (
    <CiRunView
      model={model}
      requestedJob={job}
      log={job === CI_RUN_SPECIMEN.selected ? CI_RUN_SPECIMEN.log : null}
      now={CI_RUN_SPECIMEN.now}
      onSelectJob={setJob}
      onRerun={() => undefined}
      onRerunAll={() => undefined}
      onCancel={() => undefined}
      onFirst={() => undefined}
      onOpenExternal={() => undefined}
    />
  )
}

/** DEV-ONLY `?dev=ci-run-queue` (#EXP-2214): a merge queue run, its batch
 *  and What happened, over ci-run-view.json's `queueSpecimen`. */
export function CiRunQueueSpecimen() {
  const c = runViewFixture.queueSpecimen
  const model = c.model as unknown as CiRunModel
  const [job, setJob] = useState<string>(c.selected as string)
  return (
    <CiRunView
      model={model}
      requestedJob={job}
      log={job === c.selected ? (c.log as string) : null}
      now={c.now as string}
      onSelectJob={setJob}
      onRerun={() => undefined}
      onRerunAll={() => undefined}
      onCancel={() => undefined}
      onFirst={() => undefined}
      onOpenExternal={() => undefined}
    />
  )
}

/** A live clock for running runs (durations tick), still for finished ones. */
export function useRunClock(model: CiRunModel | null): Date {
  const now = useNow(model?.run.state === `pending` ? 1_000 : 60_000)
  return now
}
