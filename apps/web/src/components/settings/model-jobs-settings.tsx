import { useEffect, useMemo, useRef, useState } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { SkeletonRows, useColorMode } from "@exp/ui"
import {
  MODEL_JOBS_PICK,
  modelAnswered,
  modelJobsData,
  modelJobsFleet,
  modelJobsTree,
  modelJobsView,
  modelSaves,
  pickModel,
  shownModelJobs,
  type ModelJob,
  type ModelPick,
  type ModelSaves,
} from "@exp/domain-contract/model-jobs"
import { DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface, type HostPlugin } from "@exponential_app/eui-react"
import type { Device } from "@/db/schema"
import { useSession } from "@/hooks/use-session"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { deviceCollection } from "@/lib/collections"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"
import type { loadModelJobs } from "@/lib/personal-settings-loaders"
import { listedDevices } from "@/lib/steer-devices"
import { trpc } from "@/lib/trpc-client"

// #AOS-4 (settings-nav.json page `model-jobs`, model-jobs.json): the person's
// ONE model per job, picked from the logins and local models of their own
// computers. The document is the shared one; a pick is saved at once.
export function ModelJobsSettingsBody({ data }: { data: Awaited<ReturnType<typeof loadModelJobs>> }) {
  const me = useSession().data?.user?.id
  const { data: devices } = useLiveQuery(
    (query) => (me ? query.from({ d: deviceCollection }).where(({ d }) => eq(d.userId, me)) : undefined)
  )
  const [saves, setSaves] = useState(() => modelSaves(data.jobs))
  const jobs = useMemo(() => shownModelJobs(saves), [saves])
  const latest = useRef(saves)
  const fleet = useMemo(
    () =>
      devices
        ? modelJobsFleet(
            listedDevices(devices as Device[]).map((device) => ({
              agentAccounts: device.agentAccounts,
              models: data.models.find((entry) => entry.deviceId === device.deviceId),
            }))
          )
        : null,
    [devices, data.models]
  )
  const rows = useMemo(() => (fleet ? modelJobsView({ jobs, ...fleet, here: false }) : null), [jobs, fleet])

  const save = (job: ModelJob, pick: ModelPick) => {
    const change = (next: ModelSaves) => setSaves((latest.current = next))
    change(pickModel(latest.current, job, pick))
    const n = latest.current.last
    trpc.modelJobs.update.mutate({ jobs: { [job]: pick } }, SKIP_ERROR_TOAST).then(
      () => change(modelAnswered(latest.current, n, true)),
      (error: unknown) => {
        change(modelAnswered(latest.current, n, false))
        failedAction(`update`, `the model`, error, { retry: () => save(job, pick) })
      }
    )
  }

  if (!rows) return <SkeletonRows className="py-1" />
  return (
    <ModelJobsSurface
      tree={modelJobsTree(rows)}
      jobs={modelJobsData(rows).jobs}
      onPick={(job, key) => {
        const pick = rows.find((row) => row.job === job)?.options.find((option) => option.key === key)?.pick
        if (pick) save(job as ModelJob, pick)
      }}
    />
  )
}

function ModelJobsSurface({
  tree,
  jobs,
  onPick,
}: {
  tree: NestedNode
  jobs: Record<string, string>
  onPick: (job: string, key: string) => void
}) {
  const surface = useSurface({ surfaceId: `settings-model-jobs`, initial: tree, data: { jobs } })
  const { setNested, setData } = surface
  const treeKey = JSON.stringify(tree)
  const jobsKey = JSON.stringify(jobs)
  const painted = useRef(treeKey)
  useEffect(() => {
    if (painted.current !== treeKey) setNested(JSON.parse(treeKey) as NestedNode)
    painted.current = treeKey
    setData(`/jobs`, JSON.parse(jobsKey))
  }, [setNested, setData, treeKey, jobsKey])
  const pickRef = useRef(onPick)
  pickRef.current = onPick
  const host = useMemo<HostPlugin>(
    () => ({
      icons: exponentialUiIcons,
      onAction: (event) => {
        if (event.name !== MODEL_JOBS_PICK) return
        // The popup's open / close fires `change {open}` with no value.
        const value = (event.payload as { value?: unknown } | undefined)?.value
        const job = (event.context as { job?: unknown } | undefined)?.job
        if (typeof value === `string` && typeof job === `string`) pickRef.current(job, value)
      },
    }),
    []
  )
  return <ExponentialSurface surface={surface} host={host} theme={DEFAULT_THEME_ID} mode={useColorMode()} width="auto" />
}
