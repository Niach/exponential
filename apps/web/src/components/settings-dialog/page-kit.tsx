import { useEffect, useState } from "react"
import { useSession } from "@/hooks/use-session"
import { useTeamBySlug, useTeamUsers } from "@/hooks/use-team-data"
import { useTeamPermissions } from "@/hooks/use-team-permissions"
import { getRuntimeConfig, type RuntimeConfig } from "@/lib/runtime-config"

// #EXP-2549 (settings-nav.json `dialog`): what every page of the settings
// dialog takes and reads. A page renders inside the dialog's pane (or, while
// searching, inside its result band in filter mode).

export interface SettingsPageProps {
  /** The switcher's team (a team page's scope). */
  teamSlug: string
  /** The page's own sub-page (a board, prompt, skill, `new`, `activity`…). */
  sub?: string | null
  /** The opening URL's search params (one-shot: a provider link return, an
   *  MCP server request). */
  search?: Record<string, unknown>
}

// Everything a settings section page needs. `resolved` flips true only once
// the current user's own member row has synced — permissions are transiently
// all-false while shapes load, so guards must treat !resolved as loading,
// never as denied.
export function useSettingsPage(teamSlug: string) {
  const { data: session } = useSession()
  const team = useTeamBySlug(teamSlug)
  const { members, userMap } = useTeamUsers(team?.id)
  const permissions = useTeamPermissions(team)
  const [config, setConfig] = useState<RuntimeConfig | null>(null)

  useEffect(() => {
    void getRuntimeConfig().then(setConfig)
  }, [])

  const currentUserId = session?.user?.id
  const resolved = Boolean(
    team &&
    currentUserId &&
    members.some((member) => member.userId === currentUserId)
  )

  return {
    session,
    team,
    members,
    userMap,
    permissions,
    config,
    resolved,
  }
}

// Access guard for owner-gated section pages reached by direct URL. A notice
// beats a redirect: no bounce loops, and transient loading renders nothing.
export function SettingsSectionGuard({
  resolved,
  allowed,
  children,
}: {
  resolved: boolean
  allowed: boolean
  children: React.ReactNode
}) {
  if (!resolved) return null
  if (!allowed) {
    return (
      <p className="text-sm text-muted-foreground">
        Only the team owner can manage this section.
      </p>
    )
  }
  return <>{children}</>
}
