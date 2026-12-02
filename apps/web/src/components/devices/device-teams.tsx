import { useState } from "react"
import {
  DEVICE_TEAMS_COPY,
  DEVICE_TEAMS_TEST_IDS,
  deviceTeamOrder,
  deviceTeamRows,
  deviceTeamsConfirm,
  deviceTeamsSection,
  type DeviceTeamsConfirm,
  type DeviceTeamsRowId,
} from "@exp/domain-contract/device-sharing"
import { MEMBER_SPACE_COPY } from "@exp/domain-contract/member-space"
import { GlassGroup, GlassSectionHeader, Prompt } from "@exp/ui"
import { ScopePicker } from "@/components/scope-picker"
import { SandboxShareConfirm } from "@/components/devices/device-sandbox"
import { optInRow } from "@/components/devices/member-spaces"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { memberSpaceOptInPrompt, promptActions, unshareDevicePrompt } from "@/lib/prompts"
import { trpc } from "@/lib/trpc-client"
import type { Device } from "@/db/schema"

// #EXP-2305 (device-sharing.json): THE Teams section of a device's settings:
// Sessions, CI and Members' Assistants, each a compact team picker (the
// scope picker's `devicePick` arm), asking device-sharing.json's confirms
// before its writes. Rendered off the synced row (no optimistic state).

type Team = { id: string; name: string; iconUrl?: string | null }
type Pending = { row: DeviceTeamsRowId; next: string[]; asks: DeviceTeamsConfirm[] }

const ROW_COPY: Record<DeviceTeamsRowId, { label: string; description: string }> = {
  sessions: DEVICE_TEAMS_COPY.sessions,
  ci: DEVICE_TEAMS_COPY.ci,
  assistants: { label: MEMBER_SPACE_COPY.optIn, description: DEVICE_TEAMS_COPY.assistants.description },
}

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
  const teams = deviceTeamOrder(teamRows)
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

  const change = (row: DeviceTeamsRowId, next: string[]) => {
    const asks = deviceTeamsConfirm({
      row,
      prev: sets[row],
      next,
      sharedTeamIds: sets.sessions,
      sandbox: device.sandbox ?? false,
      teams,
    })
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

  return (
    <div className="contents" data-testid={DEVICE_TEAMS_TEST_IDS.section}>
      <GlassSectionHeader label={DEVICE_TEAMS_COPY.section} />
      {section === `noTeams` ? (
        <p className="px-1 text-xs text-muted-foreground">{DEVICE_TEAMS_COPY.noTeams}</p>
      ) : (
        <GlassGroup>
          {rows.map((row) => {
            const copy = ROW_COPY[row.id]
            const options = row.options ? teams.filter((team) => row.options!.includes(team.id)) : teams
            return (
              <div
                key={row.id}
                data-testid={DEVICE_TEAMS_TEST_IDS[row.id]}
                className="flex items-center gap-3 px-4 py-3"
              >
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="text-sm font-normal">{copy.label}</span>
                  <span className="text-xs text-foreground/50">{row.description ?? copy.description}</span>
                </span>
                <ScopePicker
                  mode="team"
                  device
                  teams={options}
                  value={{ teamId: null, boardId: null, teamIds: sets[row.id].filter((id) => options.some((team) => team.id === id)) }}
                  onToggle={(next) => change(row.id, next ?? [])}
                  title={copy.label}
                  testId={`${DEVICE_TEAMS_TEST_IDS[row.id]}-pill`}
                  disabled={row.disabled || busy}
                  className="max-w-40 md:max-w-56"
                />
              </div>
            )
          })}
        </GlassGroup>
      )}
      <SandboxShareConfirm
        team={ask?.kind === `share` ? ask.team : null}
        open={ask?.kind === `share`}
        onOpenChange={(open) => {
          if (!open) setPending(null)
        }}
        busy={busy}
        onConfirm={answer}
      />
      <Prompt
        open={ask?.kind === `unshare`}
        onOpenChange={(open) => {
          if (!open) setPending(null)
        }}
        busy={busy}
        title={unshareCopy.title}
        body={unshareCopy.body}
        actions={promptActions(unshareCopy, { unshare: { busy, onSelect: answer } })}
      />
      <Prompt
        open={ask?.kind === `optIn`}
        onOpenChange={(open) => {
          if (!open) setPending(null)
        }}
        busy={busy}
        title={optInCopy.title}
        body={optInCopy.body}
        actions={promptActions(optInCopy, { allow: { busy, onSelect: answer, testId: `member-space-allow` } })}
      />
    </div>
  )
}
