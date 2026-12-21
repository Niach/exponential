import { useState } from "react"
import {
  DEVICE_TEAMS_COPY,
  DEVICE_TEAMS_TEST_IDS,
  deviceTeamRows,
  deviceTeamsChange,
  deviceTeamsConfirm,
  deviceTeamsRowCopy,
  deviceTeamsSection,
  deviceTeamsSelect,
  type DeviceTeam,
  type DeviceTeamsConfirm,
  type DeviceTeamsRowId,
} from "@exp/domain-contract/device-sharing"
import { GlassGroup, GlassSectionHeader, Prompt } from "@exp/ui"
import { GenuiSelect } from "@/components/genui-select"
import { SandboxShareConfirm } from "@/components/devices/device-sandbox"
import { optInRow } from "@/components/devices/member-spaces"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { memberSpaceOptInPrompt, promptActions, unshareDevicePrompt } from "@/lib/prompts"
import { trpc } from "@/lib/trpc-client"
import type { Device } from "@/db/schema"

// #EXP-2305 (device-sharing.json): THE Teams section of a device's settings:
// Sessions, CI and Members' Assistants, each a multiple genUI Select, asking
// the fixture's confirms before its writes. Rendered off the synced row (no
// optimistic state).

type Team = { id: string; name: string; iconUrl?: string | null }
type Pending = { row: DeviceTeamsRowId; next: string[]; asks: DeviceTeamsConfirm[] }

export function DeviceTeamsSection({
  device,
  teams: teamRows,
  mine,
}: {
  device: Pick<Device, `deviceId` | `kind` | `platform` | `doctor` | `sandbox` | `sharedTeamIds` | `runnerTeamIds` | `assistantTeamIds`>
  teams: readonly Team[]
  mine: boolean
}) {
  const [busy, setBusy] = useState(false)
  const [pending, setPending] = useState<Pending | null>(null)
  const teams: DeviceTeam[] = teamRows.map((team) => ({ id: team.id, name: team.name, image: team.iconUrl ?? null }))
  const section = deviceTeamsSection({ mine, teams: teams.length })
  if (section === `hidden`) return null

  const sets: Record<DeviceTeamsRowId, string[]> = {
    sessions: device.sharedTeamIds ?? [],
    ci: device.runnerTeamIds ?? [],
    assistants: device.assistantTeamIds ?? [],
  }
  const optIn = optInRow({ checked: false, kind: device.kind, doctor: device.doctor })
  const rows = deviceTeamRows({
    kind: device.kind,
    platform: device.platform,
    sharedTeamIds: sets.sessions,
    runnerTeamIds: sets.ci,
    assistantsDisabled: optIn.disabled ? (optIn.detail ?? ``) : null,
    teamIds: teams.map((team) => team.id),
  })

  const write = async (row: DeviceTeamsRowId, next: string[]) => {
    const prev = sets[row]
    const added = next.filter((id) => !prev.includes(id))
    const removed = prev.filter((id) => !next.includes(id))
    setBusy(true)
    try {
      if (row === `ci`) {
        await trpc.ci.setRunnerTeams.mutate({ deviceId: device.deviceId, teamIds: next }, SKIP_ERROR_TOAST)
      } else {
        for (const teamId of [...removed, ...added]) {
          const on = added.includes(teamId)
          if (row === `sessions`) {
            await trpc.devices.setShared.mutate({ deviceId: device.deviceId, teamId, shared: on }, SKIP_ERROR_TOAST)
          } else {
            await trpc.devices.setAssistantTeam.mutate({ deviceId: device.deviceId, teamId, allowed: on }, SKIP_ERROR_TOAST)
          }
        }
      }
    } catch (error) {
      failedAction(`update`, `the device's teams`, error, { retry: () => void write(row, next) })
    } finally {
      setBusy(false)
    }
  }

  const change = (row: DeviceTeamsRowId, options: readonly DeviceTeam[], value: string | string[]) => {
    const next = deviceTeamsChange({ teams: options, value })
    const asks = deviceTeamsConfirm({ row, prev: sets[row], next, sharedTeamIds: sets.sessions, sandbox: device.sandbox ?? false, teams })
    if (asks.length > 0) setPending({ row, next, asks })
    else void write(row, next)
  }
  // One confirm at a time (removal first); the last one writes.
  const answer = async () => {
    if (!pending) return
    const [, ...rest] = pending.asks
    if (rest.length > 0) return setPending({ ...pending, asks: rest })
    setPending(null)
    await write(pending.row, pending.next)
  }
  const ask = pending?.asks[0] ?? null
  const unshareCopy = unshareDevicePrompt(ask?.kind === `unshare` ? ask.team : ``)
  const optInCopy = memberSpaceOptInPrompt()
  const dismiss = (open: boolean) => {
    if (!open) setPending(null)
  }

  return (
    <div className="contents" data-testid={DEVICE_TEAMS_TEST_IDS.section}>
      <GlassSectionHeader label={DEVICE_TEAMS_COPY.section} />
      {section === `noTeams` ? (
        <p className="px-1 text-xs text-muted-foreground">{DEVICE_TEAMS_COPY.noTeams}</p>
      ) : (
        <GlassGroup>
          {rows.map((row) => {
            const copy = deviceTeamsRowCopy(row.id)
            const options = row.options ? teams.filter((team) => row.options!.includes(team.id)) : teams
            return (
              <div key={row.id} data-testid={DEVICE_TEAMS_TEST_IDS[row.id]} className="flex items-center gap-3 px-4 py-3">
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="text-sm font-normal">{copy.label}</span>
                  <span className="text-xs text-foreground/50">{row.description ?? copy.description}</span>
                </span>
                <GenuiSelect
                  surfaceId={`device-teams-${row.id}`}
                  props={
                    deviceTeamsSelect({ row: row.id, teams, teamIds: sets[row.id], options: row.options, disabled: row.disabled }) as unknown as Record<
                      string,
                      unknown
                    >
                  }
                  disabled={row.disabled || busy}
                  onChange={(value) => change(row.id, options, value)}
                  className="max-w-40 md:max-w-56"
                />
              </div>
            )
          })}
        </GlassGroup>
      )}
      <SandboxShareConfirm team={ask?.kind === `share` ? ask.team : null} open={ask?.kind === `share`} onOpenChange={dismiss} busy={busy} onConfirm={answer} />
      <Prompt
        open={ask?.kind === `unshare`}
        onOpenChange={dismiss}
        busy={busy}
        title={unshareCopy.title}
        body={unshareCopy.body}
        actions={promptActions(unshareCopy, { unshare: { busy, onSelect: answer } })}
      />
      <Prompt
        open={ask?.kind === `optIn`}
        onOpenChange={dismiss}
        busy={busy}
        title={optInCopy.title}
        body={optInCopy.body}
        actions={promptActions(optInCopy, { allow: { busy, onSelect: answer, testId: `member-space-allow` } })}
      />
    </div>
  )
}
