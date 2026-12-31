import { useCallback, useEffect, useState } from "react"
import { SkeletonRows } from "@exp/ui"
import {
  AccountSettingsBody,
  AssistantSettingsBody,
  NotificationSettingsBody,
  SecuritySettingsBody,
} from "@/components/settings/personal-settings"
import { ModelJobsSettingsBody } from "@/components/settings/model-jobs-settings"
import {
  loadAccountSettings,
  loadModelJobs,
  loadNotificationSettings,
  loadSecuritySettings,
  parseAccountSearch,
} from "@/lib/personal-settings-loaders"
import { failedAction } from "@/lib/action-error"
import { personalSettingsPath } from "@/lib/app-paths"
import { clearSettingsSearch } from "@/lib/settings-dialog-state"
import type { SettingsPageProps } from "@/components/settings-dialog/page-kit"

// #EXP-2549: the Personal pages of the settings dialog (settings-nav.json
// `dialog` group `personal`): the bodies the team-less routes drew, each
// loading what its route's loader loaded.

/** A page's one-shot load (its old route loader), and a reload. */
function useLoaded<T>(load: () => Promise<T>): { data: T | null; reload: () => void } {
  const [data, setData] = useState<T | null>(null)
  const [epoch, setEpoch] = useState(0)
  useEffect(() => {
    let live = true
    load()
      .then((value) => {
        if (live) setData(value)
      })
      .catch((error: unknown) => failedAction(`load`, `the settings`, error))
    return () => {
      live = false
    }
  }, [load, epoch])
  const reload = useCallback(() => setEpoch((value) => value + 1), [])
  return { data, reload }
}

export function AccountPage({ search }: SettingsPageProps) {
  const { data, reload } = useLoaded(loadAccountSettings)
  if (!data) return <SkeletonRows className="py-1" />
  return (
    <AccountSettingsBody
      data={data}
      search={parseAccountSearch(search ?? {})}
      accountPath={personalSettingsPath(`account`)}
      onLinkReturnConsumed={clearSettingsSearch}
      onChanged={reload}
    />
  )
}

export function AssistantPage() {
  return <AssistantSettingsBody />
}

export function ModelJobsPage() {
  const { data } = useLoaded(loadModelJobs)
  if (!data) return <SkeletonRows className="py-1" />
  return <ModelJobsSettingsBody data={data} />
}

export function NotificationsPage() {
  const { data } = useLoaded(loadNotificationSettings)
  if (!data) return <SkeletonRows className="py-1" />
  return <NotificationSettingsBody data={data} />
}

export function SecurityPage() {
  const { data } = useLoaded(loadSecuritySettings)
  if (!data) return <SkeletonRows className="py-1" />
  return <SecuritySettingsBody data={data} />
}
