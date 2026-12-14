// Device settings (EXP-481) — the per-device view the row's settings gear
// opens. Name, the EXP-622 default-device toggle and sharing are registry
// writes (work offline); agent defaults edit the SERVER-AUTHORITATIVE devices
// row (an offline device converges on its next heartbeat). Owner-only: the
// gear only exists on "My devices" rows.
//
// EXP-862: NO accounts here. Signing in, picking the default login and
// removing one all live on the account chips (the device row's and the
// Accounts section's) — one surface for a device's logins, not two.
//
// EXP-909 follow-up: a device row carries ONE control, the gear — so Update
// and Remove live HERE, as the last two sections, with the predicates and the
// confirm copy they had on the row.
//
// EXP-1020: ONE layout on the four clients. No worktrees — a machine's
// worktrees are a LOCAL surface, the IDE's Settings → Worktrees, and the
// remote command queue that drove them from here is gone with them.
// #EXP-2519: "Remove device" is the page's Danger zone (devices-list.json
// `dangerZone`), the same band + row as team General's Delete team.
import { Fragment, useEffect, useMemo, useRef, useState } from "react"
import { promptActions, removeDevicePrompt, WEB_PROMPTS } from "@/lib/prompts"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { contract } from "@exp/domain-contract"
import { DEVICE_DANGER_ZONE } from "@exp/domain-contract/devices-list"
import {
  WORK_SCREEN_COPY,
  WORK_SCREEN_TEST_IDS,
  workScreenPickedId,
  workScreenPickerKey,
} from "@exp/domain-contract/work-screen"
import type { DeviceIcon } from "@exp/db-schema/domain"
import type { Device } from "@/db/schema"
import {
  conceptIcon,
  Button,
  ModelPicker,
  DeviceReadiness,
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  BARE_FIELD_CLASS,
  DEVICE_ICON_OPTIONS,
  getDeviceIcon,
  getDeviceIconName,
  GlassGroup,
  GlassRow,
  IconPicker,
  Input,
  Picker,
  GlassSectionHeader,
  GlassToggleRow,
  Pill,
  Prompt,
  FieldError,
  Spinner,
  SubShellHost,
} from "@exp/ui"
import { actionErrorDescription, failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"
import { trpcErrorCode } from "@/lib/trpc-error"
import { useNow } from "@/hooks/use-now"
import { deviceCollection, teamCollection } from "@/lib/collections"
import {
  agentSeed,
  agentSupportsAccountRotation,
  type AgentLaunchDefaults,
} from "@/lib/coding-launch-prefs"
import {
  deviceRowIsOnline,
  deviceUpdateAvailable,
  showDeviceUpdateButton,
  type SteerDevice,
  deviceLatestVersion,
} from "@/lib/steer-devices"
import {
  AgentOptionsFields,
  CLI_DEFAULT_EFFORT,
  modelChoices,
} from "@/components/launch-dialog/launch-options-pane"
import { requestAgentLogin } from "@/components/agent-login-dialog"
import { MemberSpaceMembers, MemberSpaceOptInRow } from "@/components/devices/member-spaces"
import { RunnerSection } from "@/components/ci/runner-section"
import { DeviceModelsSection, useOwnerModels } from "@/components/devices/device-models-section"
import { useSession } from "@/hooks/use-session"
import { GenuiModelSection, genuiSavePayload } from "@/components/devices/genui-model-section"
import { DeviceLanesSection } from "@/components/devices/device-lanes"
import {
  claudeSignedIn,
  GENUI_FALLBACK_DEFAULT,
  GENUI_MODEL_CAP,
  GENUI_MODEL_OFF,
  genuiFallbackValue,
  genuiModelValue,
  genuiModelView,
} from "@exp/domain-contract/genui-model"
import {
  DeviceSandboxSection,
  SandboxShareConfirm,
  shareNeedsSandboxConfirm,
} from "@/components/devices/device-sandbox"
import { workScreenPickerItems } from "@/lib/work-screen-picker"
import { useCloudDeviceSource } from "@/components/devices/cloud-device"

const CloudGlyph = conceptIcon(`ui-cloud`)
const PhoneGlyph = getDeviceIcon({ kind: `phone` })

const RemoveIcon = conceptIcon(`ui-delete`)
const OfflineIcon = conceptIcon(`ui-device-offline`)
const UpdateIcon = conceptIcon(`ui-update`)

/** FEED-36: the tooltip on a queued Update button — the daemon's own rules
 * for getting there (EXP-1489: the next pause between turns, at most 10 minutes). */
/** The tracked-command key of an agent CLI update row (`update claude`) —
 * shared with the desktop dialog's slot naming. */
const agentUpdateKey = (agent: string) => `update ${agent}`
const isAgentUpdateKey = (key: string) => key.startsWith(`update `)

export const QUEUED_UPDATE_TOOLTIP = `Live sessions hold this update for at most 10 minutes — the device then restarts itself and every session continues.`

// EXP-490 autosave cadence. Defaults debounce longer than the name: every
// setLaunchDefaults call nudges the device over the relay, so coalescing a
// burst of toggles into ONE write matters more than instant persistence.
const NAME_DEBOUNCE_MS = 800
const DEFAULTS_DEBOUNCE_MS = 1_000
/** NEW-59: the Work screen picker's value for Auto (stored as null). */

interface AgentDraft {
  model: string
  effort: string
  /** EXP-1005: claude only; absent on the row = ON (the device default). */
  autoRotateAccounts: boolean
}

/** The dialog's draft for `agent`: the launch seed plus the device-only
 * toggles the launch composer never shows. */
function draftSeed(
  agent: string,
  defaults: AgentLaunchDefaults | null | undefined
): AgentDraft {
  return {
    ...agentSeed(agent, defaults ?? null),
    autoRotateAccounts:
      agentSupportsAccountRotation(agent) &&
      (defaults?.autoRotateAccounts ?? true),
  }
}

/** One queued/in-flight command the dialog is watching. `key` anchors the
 * progress note to its row (`update <agent>`). */
interface TrackedCommand {
  id: string
  key: string
}

/** EXP-1236: a stored or picked computer-use model, clamped to THE model
 * vocabulary (`codingModel`); anything else (absent, null, version skew) =
 * the default. */
function clampComputerUseModel(value: string | null | undefined): string {
  return value && contract.codingModel.values.includes(value)
    ? value
    : contract.deviceComputerUseDefaults.model
}

/** #EXP-2027: the dialog's frame (phones, the old Devices page) around THE
 *  body; md+ renders the same body as the device's settings PAGE
 *  (`/devices/$deviceId/settings`). */
export function DeviceSettingsDialog({
  device,
  open,
  onOpenChange,
  latestVersions,
  onChanged,
}: {
  /** The row being edited (must be one of the caller's own machines). */
  device: SteerDevice | null
  open: boolean
  onOpenChange: (open: boolean) => void
  /** EXP-420: what the Update section compares the device's version against. */
  latestVersions?: { desktop: string | null; cli: string | null } | null
  /** Refresh the caller's device list after an update request or a remove. */
  onChanged?: () => void
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {/* EXP-686: no description — the machine's name is already the row you
          opened this from, and repeating it pushed the settings down a line
          on every client. `aria-describedby={undefined}` keeps Radix from
          pointing at a description that no longer exists. */}
      <DialogContent
        mobile="sheet-full"
        // EXP-862: height = CONTENT, capped. Losing the account block left a
        // fixed 46rem sheet half empty; the columns still scroll on their own
        // once the cap bites.
        className="gap-4 sm:max-h-[min(90dvh,46rem)] sm:max-w-3xl"
        aria-describedby={undefined}
        // EXP-698: Radix autofocuses the first field and SELECTS its text, so
        // the Name row opened as a white selection block filling the row (and
        // the phone keyboard shot up over the sheet). The sheet is a list of
        // settings, not a form to type into — focus stays on the panel until
        // the field is tapped.
        onOpenAutoFocus={(event) => event.preventDefault()}
      >
        <DialogHeader>
          <DialogTitle>Device settings</DialogTitle>
        </DialogHeader>
        <DeviceSettingsBody
          device={device}
          active={open}
          latestVersions={latestVersions}
          onChanged={onChanged}
          // The row is gone — so is the thing this dialog edits.
          onRemoved={() => onOpenChange(false)}
        />
      </DialogContent>
    </Dialog>
  )
}

/** The device settings themselves: the dialog's body and the settings
 *  page. Drafts seed while `active` and flush when it ends (or on unmount). */
export function DeviceSettingsBody({
  device,
  active: open = true,
  latestVersions,
  onChanged,
  onRemoved,
  className,
}: {
  /** The row being edited (must be one of the caller's own machines). */
  device: SteerDevice | null
  /** The host is showing it (the dialog is open); a page = always. */
  active?: boolean
  /** EXP-420: what the Update section compares the device's version against. */
  latestVersions?: { desktop: string | null; cli: string | null } | null
  /** Refresh the caller's device list after an update request or a remove. */
  onChanged?: () => void
  /** The device was removed: the host leaves (closes, navigates away). */
  onRemoved?: () => void
  /** The scroller's classes (the dialog's default fills its panel). */
  className?: string
}) {
  const rowId = device?.rowId
  const deviceId = device?.deviceId

  // The LIVE synced row — renames/share/defaults applied elsewhere stream in;
  // the drafts below latch once per open so sync never stomps typing.
  const { data: liveRows } = useLiveQuery(
    (query) =>
      open && rowId
        ? query.from({ d: deviceCollection }).where(({ d }) => eq(d.id, rowId))
        : undefined
  )
  const row = (liveRows?.[0] as Device | undefined) ?? null

  const { data: teamRows } = useLiveQuery(
    (query) => (open ? query.from({ t: teamCollection }) : undefined)
  )
  const teams = useMemo(
    () =>
      [...(teamRows ?? [])].sort((a, b) => a.name.localeCompare(b.name)) as {
        id: string
        name: string
      }[],
    [teamRows]
  )

  const now = useNow(30_000)
  const online = row ? deviceRowIsOnline(row.lastSeenAt, now) : false
  const kind = row?.kind ?? device?.kind
  // #EXP-2746 (phone-runner.json): a phone runs its on-device model: no
  // coding agents, logins, computer use, genUI, lanes, CI runner or member
  // spaces here; its Models block is read-only (the phone downloads).
  const phone = kind === `phone`
  const label = row?.label ?? device?.deviceLabel ?? ``

  // ── Drafts, seeded from the live row (EXP-437's seededDeviceRef pattern) ─
  // Since EXP-490 they also RESEED whenever the server-authoritative row
  // changes underneath us — but never on top of an unsaved edit, an in-flight
  // save, or (for the name) a focused input.
  const seededRef = useRef<string | null>(null)
  const [nameDraft, setNameDraft] = useState(``)
  const [agentTab, setAgentTab] = useState<string>(
    contract.codingAgent.values[0]
  )
  const [drafts, setDrafts] = useState<Record<string, AgentDraft>>({})
  // EXP-1196: the device-level switch; absent on the row = off.
  const [computerUse, setComputerUse] = useState(false)
  // EXP-1236: the model the run's screen-driving subagents run on; absent or
  // unknown on the row = the contract default (haiku).
  const [computerUseModel, setComputerUseModel] = useState<string>(
    contract.deviceComputerUseDefaults.model
  )
  // NEW-59 / #FEED-161: the work screen, the display's stable id; null = Auto.
  const [computerUseDisplayId, setComputerUseDisplayId] = useState<
    string | null
  >(null)
  // #EXP-2524 (genui-model.json): the genUI model (`off` = Off, never
  // stored) and its fallback; absent on the row = Off / the default.
  const [genuiModel, setGenuiModel] = useState<string>(GENUI_MODEL_OFF)
  const [genuiFallback, setGenuiFallback] = useState<string>(GENUI_FALLBACK_DEFAULT)

  // ── Autosave state (EXP-490 — no Save buttons) ───────────────────────────
  // `*Pending` = edited but not yet written; `saving*` = a write is in flight.
  const [namePending, setNamePending] = useState(false)
  const [defaultsPending, setDefaultsPending] = useState(false)
  const [savingName, setSavingName] = useState(false)
  const [savingDefaults, setSavingDefaults] = useState(false)

  // The defaults editor covers every agent the machine knows about — runnable
  // ∪ signed-out ∪ already-configured; an offline/quiet machine falls back to
  // the full contract set so its defaults stay editable.
  const editorAgents = useMemo(() => {
    const union = [
      ...(row?.agents ?? []),
      ...(row?.unauthedAgents ?? []),
      ...Object.keys(row?.launchDefaults?.agents ?? {}),
      // EXP-688: an agent the device only reported an ACCOUNT or usage for
      // still gets a tab — its defaults are editable either way.
      ...Object.keys(row?.agentAccounts ?? {}),
      ...Object.keys(row?.agentUsage ?? {}),
    ].filter((agent) => contract.codingAgent.values.includes(agent))
    const unique = [...new Set(union)]
    return unique.length > 0 ? unique : [...contract.codingAgent.values]
  }, [
    row?.agents,
    row?.unauthedAgents,
    row?.launchDefaults,
    row?.agentAccounts,
    row?.agentUsage,
  ])


  // The value we last wrote, so our OWN write doesn't reseed the drafts back
  // to the pre-write row in the window before it syncs home.
  const sentNameRef = useRef<string | null>(null)
  const sentDefaultsStampRef = useRef(0)

  /** Applies a row's launch defaults to the drafts; returns the last used
   *  agent. */
  const seedDefaultsFrom = (source: Device, agents: string[]) => {
    const seeded: Record<string, AgentDraft> = {}
    for (const agent of agents) {
      seeded[agent] = draftSeed(
        agent,
        source.launchDefaults?.agents?.[agent] ?? null
      )
    }
    setDrafts(seeded)
    setComputerUse(source.launchDefaults?.computerUse ?? false)
    setComputerUseModel(
      clampComputerUseModel(source.launchDefaults?.computerUseModel)
    )
    setComputerUseDisplayId(source.launchDefaults?.computerUseDisplayId ?? null)
    setGenuiModel(genuiModelValue(source.launchDefaults ?? {}))
    setGenuiFallback(genuiFallbackValue(source.launchDefaults ?? {}))
    const stored = source.launchDefaults?.defaultAgent
    const agent =
      stored && agents.includes(stored)
        ? stored
        : (agents[0] ?? contract.codingAgent.values[0])
    return agent
  }

  useEffect(() => {
    if (!open || !row) return
    if (seededRef.current === row.id) return
    seededRef.current = row.id
    setNameDraft(row.label)
    setAgentTab(seedDefaultsFrom(row, editorAgents))
    setNamePending(false)
    setDefaultsPending(false)
    sentNameRef.current = null
    sentDefaultsStampRef.current = 0
    setNameError(``)
    setTracked([])
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, row?.id])
  useEffect(() => {
    if (!open) seededRef.current = null
  }, [open])

  // ── Reseed from the live row (EXP-490) ───────────────────────────────────
  // The devices row is server-authoritative: defaults edited on the machine
  // itself or in another client stream in and must win — unless the user has
  // an unsaved edit here, in which case theirs is the newer write.
  const defaultsVersion = useMemo(
    () =>
      `${row?.launchDefaultsUpdatedAt?.getTime() ?? 0}:${JSON.stringify(
        row?.launchDefaults ?? null
      )}`,
    [row?.launchDefaultsUpdatedAt, row?.launchDefaults]
  )
  useEffect(() => {
    if (!open || !row || seededRef.current !== row.id) return
    if (defaultsPending || savingDefaults) return
    // Our own write hasn't come back through Electric yet — keep the drafts.
    if (
      (row.launchDefaultsUpdatedAt?.getTime() ?? 0) < sentDefaultsStampRef.current
    ) {
      return
    }
    seedDefaultsFrom(row, editorAgents)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, row?.id, defaultsVersion, defaultsPending, savingDefaults])

  const nameFocusedRef = useRef(false)
  useEffect(() => {
    if (!open || !row || seededRef.current !== row.id) return
    if (namePending || savingName || nameFocusedRef.current) return
    if (sentNameRef.current !== null) {
      if (row.label !== sentNameRef.current) return
      sentNameRef.current = null
    }
    setNameDraft(row.label)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, row?.id, row?.label, namePending, savingName])

  // ── Icon (EXP-924) ───────────────────────────────────────────────────────
  // Mutates on pick. The pick shows at once and yields to the synced row as
  // soon as it changes (our own write landing, or a pick made elsewhere).
  const [iconPick, setIconPick] = useState<DeviceIcon | null>(null)
  useEffect(() => setIconPick(null), [row?.id, row?.icon])
  const iconName = iconPick ?? getDeviceIconName(row ?? {})
  // #EXP-2369 (cloud-device.json `kindCases`): a cloud device (its
  // cloud_devices row names this row) wears the `cloud` glyph, never a pick.
  const cloud = useCloudDeviceSource().view(row?.id ?? ``) !== null
  const pickIcon = (next: DeviceIcon) => {
    if (!deviceId || next === iconName) return
    setIconPick(next)
    void trpc.devices.setIcon
      .mutate({ deviceId, icon: next }, SKIP_ERROR_TOAST)
      .catch((error) => {
        setIconPick(null)
        failedAction(`save`, `the icon`, error, { retry: () => pickIcon(next) })
      })
  }

  const draft = drafts[agentTab] ?? draftSeed(agentTab, null)

  // ── Section busy state ───────────────────────────────────────────────────
  // FEED-79: a failed write is a toast (named, Retry re-sends the same
  // write); only an invalid NAME stays inline, under the field.
  const [busySection, setBusySection] = useState<string | null>(null)
  const [nameError, setNameError] = useState(``)
  // A finished command's device-reported SUCCESS message, per key — the
  // per-agent Update rows show theirs ("Claude Code updated: …"); a worktree
  // removal shows nothing (its row simply vanishes).
  const [sectionNotes, setSectionNotes] = useState<Record<string, string>>({})
  const runSection = async (
    section: string,
    failure: { verb: string; thing: string },
    work: () => Promise<void>
  ): Promise<void> => {
    if (busySection) return
    setBusySection(section)
    try {
      await work()
    } catch (error) {
      failedAction(failure.verb, failure.thing, error, {
        retry: () => void runSection(section, failure, work),
      })
    } finally {
      setBusySection(null)
    }
  }

  // FEED-33: one switch per team, written straight through like the default
  // toggle (the switches render off the LIVE row, so the server's sorted set
  // streams back on its own). Each write moves ONE team in or out.
  const setShared = (teamId: string, shared: boolean) =>
    runSection(`sharing`, { verb: `update`, thing: `sharing` }, async () => {
      if (!deviceId) return
      await trpc.devices.setShared.mutate({ deviceId, teamId, shared }, SKIP_ERROR_TOAST)
    })
  // #EXP-2231 (device-sandbox.json): the first share turns the sandbox on,
  // so it asks first (`copy.share*`); see `shareNeedsSandboxConfirm`.
  const [shareConfirm, setShareConfirm] = useState<{ id: string; name: string } | null>(null)
  const toggleShared = (team: { id: string; name: string }, shared: boolean) => {
    if (shareNeedsSandboxConfirm(row, shared)) setShareConfirm(team)
    else void setShared(team.id, shared)
  }

  // EXP-622: a single toggle — written straight through, no debounce. The
  // switch renders off the LIVE row, so the server clearing the previous
  // default streams back on its own.
  const setDefault = (isDefault: boolean) =>
    runSection(`default`, { verb: `update`, thing: `the default device` }, async () => {
      if (!deviceId) return
      await trpc.devices.setDefault.mutate({ deviceId, isDefault }, SKIP_ERROR_TOAST)
    })

  // ── Autosave (EXP-490) ───────────────────────────────────────────────────
  // Edits schedule a debounced write; blur and dialog close flush it. Timers
  // fire outside render, so the payload is built from this mirror of the
  // newest drafts rather than a stale closure. Pending clears BEFORE the
  // request goes out and comes back only on failure — last write wins, so an
  // edit made mid-flight is never mistaken for saved.
  const latest = useRef({
    deviceId,
    label,
    nameDraft,
    drafts,
    computerUse,
    computerUseModel,
    computerUseDisplayId,
    genuiModel,
    genuiFallback,
    namePending,
    defaultsPending,
  })
  latest.current = {
    deviceId,
    label,
    nameDraft,
    drafts,
    computerUse,
    computerUseModel,
    computerUseDisplayId,
    genuiModel,
    genuiFallback,
    namePending,
    defaultsPending,
  }

  const nameTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const defaultsTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const flushName = () => {
    if (nameTimerRef.current) {
      clearTimeout(nameTimerRef.current)
      nameTimerRef.current = null
    }
    const snapshot = latest.current
    if (!snapshot.namePending) return
    const nextLabel = snapshot.nameDraft.trim()
    latest.current.namePending = false
    setNamePending(false)
    // Blank or unchanged never writes — the reseed effect restores the row's
    // name once the field loses focus.
    if (!snapshot.deviceId || !nextLabel || nextLabel === snapshot.label) return
    sentNameRef.current = nextLabel
    setSavingName(true)
    setNameError(``)
    void trpc.devices.rename
      .mutate({ deviceId: snapshot.deviceId, label: nextLabel }, SKIP_ERROR_TOAST)
      .catch((error) => {
        sentNameRef.current = null
        latest.current.namePending = true
        setNamePending(true)
        // A name the server refused is the field's own line; anything else
        // is a failed save (Retry flushes the still-pending name again).
        if (trpcErrorCode(error) === `BAD_REQUEST`) {
          setNameError(actionErrorDescription(error) ?? `That name can't be used.`)
        } else {
          failedAction(`rename`, `the device`, error, { retry: flushName })
        }
      })
      .finally(() => setSavingName(false))
  }

  const flushDefaults = () => {
    if (defaultsTimerRef.current) {
      clearTimeout(defaultsTimerRef.current)
      defaultsTimerRef.current = null
    }
    const snapshot = latest.current
    if (!snapshot.defaultsPending) return
    latest.current.defaultsPending = false
    setDefaultsPending(false)
    if (!snapshot.deviceId) return
    const agents: Record<
      string,
      {
        model?: string
        effort?: string
        autoRotateAccounts?: boolean
      }
    > = {}
    for (const [agent, value] of Object.entries(snapshot.drafts)) {
      agents[agent] = {
        model: value.model,
        effort: value.effort,
        // S-3: no per-device plan default (a save drops a stored one).
        // EXP-1005: claude only.
        ...(agentSupportsAccountRotation(agent)
          ? { autoRotateAccounts: value.autoRotateAccounts }
          : {}),
      }
    }
    setSavingDefaults(true)
    void trpc.devices.setLaunchDefaults
      .mutate({
        deviceId: snapshot.deviceId,
        // EXP-1158: no `defaultAgent` — the device writes the last used
        // agent and the server carries it forward past this save.
        // EXP-1236: the model rides beside the switch and is sent even while
        // the switch is off, so the pick survives toggling.
        launchDefaults: {
          computerUse: snapshot.computerUse,
          computerUseModel: snapshot.computerUseModel,
          // NEW-59: null = Auto (an explicit clear); sent like the model.
          computerUseDisplayId: snapshot.computerUseDisplayId,
          // #EXP-2524: both keys on every save, the fallback even while Off.
          ...genuiSavePayload(snapshot.genuiModel, snapshot.genuiFallback),
          agents,
        },
      }, SKIP_ERROR_TOAST)
      .then((result) => {
        const stamp = result.launchDefaultsUpdatedAt
        const parsed = stamp ? Date.parse(stamp) : Number.NaN
        if (!Number.isNaN(parsed)) sentDefaultsStampRef.current = parsed
      })
      .catch((error) => {
        latest.current.defaultsPending = true
        setDefaultsPending(true)
        // Retry flushes the still-pending defaults again.
        failedAction(`save`, `the agent defaults`, error, { retry: flushDefaults })
      })
      .finally(() => setSavingDefaults(false))
  }

  const scheduleName = () => {
    latest.current.namePending = true
    setNamePending(true)
    if (nameTimerRef.current) clearTimeout(nameTimerRef.current)
    nameTimerRef.current = setTimeout(() => flushName(), NAME_DEBOUNCE_MS)
  }

  const scheduleDefaults = () => {
    latest.current.defaultsPending = true
    setDefaultsPending(true)
    if (defaultsTimerRef.current) clearTimeout(defaultsTimerRef.current)
    defaultsTimerRef.current = setTimeout(
      () => flushDefaults(),
      DEFAULTS_DEBOUNCE_MS
    )
  }

  const patchDraft = (patch: Partial<AgentDraft>) => {
    setDrafts((current) => ({
      ...current,
      [agentTab]: {
        ...(current[agentTab] ?? draftSeed(agentTab, null)),
        ...patch,
      },
    }))
    scheduleDefaults()
  }

  // Closing (or unmounting) writes whatever is still pending — the tRPC
  // promise outlives the component, so fire-and-forget is enough.
  useEffect(() => {
    if (!open) return
    return () => {
      flushName()
      flushDefaults()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open])

  // ── Agent CLI updates (durable queue + poll while open) ──────────────────
  // EXP-1020: worktree_remove / worktree_prune left with the worktrees
  // section — the only command this dialog still queues is an agent update.
  const [tracked, setTracked] = useState<TrackedCommand[]>([])

  const queueCommand = async (
    key: string,
    input: { kind: `agent_update`; agent: string }
  ) => {
    if (!deviceId) return
    setSectionNotes((current) => ({ ...current, [key]: `` }))
    try {
      const { id } = await trpc.devices.createCommand.mutate(
        {
          deviceId,
          ...input,
        },
        // This section names the failure itself — no second toast from the
        // global link.
        SKIP_ERROR_TOAST
      )
      setTracked((current) => [...current, { id, key }])
    } catch (error) {
      // Queuing the same update again is safe.
      failedAction(`queue`, `the update`, error, {
        retry: () => void queueCommand(key, input),
      })
    }
  }

  // Poll queued commands until terminal — the material outcome (a worktree
  // vanishing) additionally streams in via sync when the device re-reports.
  // Offline devices keep their commands queued server-side; poll slowly.
  useEffect(() => {
    if (!open || tracked.length === 0) return
    let cancelled = false
    const tick = async () => {
      for (const command of tracked) {
        try {
          const result = await trpc.devices.getCommand.query({
            commandId: command.id,
          })
          if (cancelled || result.status === `pending`) continue
          setTracked((current) => current.filter((c) => c.id !== command.id))
          if (result.status === `failed`) {
            failedAction(`update`, `the agent`, result.result ?? `The device reported a failure.`)
          } else if (isAgentUpdateKey(command.key) && result.result) {
            // The version move is the outcome — the row's version line
            // follows on the next heartbeat; the message says it now.
            const note = result.result
            setSectionNotes((current) => ({ ...current, [command.key]: note }))
          }
        } catch {
          // Transient — keep polling.
        }
      }
    }
    // Leading tick (EXP-490): with the relay nudge an online machine finishes
    // a remove in ~1-2s — a trailing-only interval added a guaranteed 2s.
    void tick()
    const interval = setInterval(() => void tick(), online ? 2_000 : 8_000)
    return () => {
      cancelled = true
      clearInterval(interval)
    }
  }, [open, tracked, online])

  // ── Update + Remove (EXP-909 follow-up) ──────────────────────────────────
  // The controls the device row used to carry, predicates and confirm copy
  // unchanged. `device` re-resolves from the live list on every render, so
  // these read the same synced state the row did.
  const [requestingUpdate, setRequestingUpdate] = useState(false)
  const [updateNowOpen, setUpdateNowOpen] = useState(false)
  const [removeOpen, setRemoveOpen] = useState(false)
  const [deviceBusy, setDeviceBusy] = useState(false)

  const latestVersion = deviceLatestVersion(kind, latestVersions)
  const version = row?.version ?? device?.version ?? null
  const outdated = deviceUpdateAvailable(version, latestVersion)
  // FEED-36: a queued update parked behind live sessions says so, and a
  // capable daemon offers to end them now.
  const updateQueued = Boolean(device?.updateRequested && device?.updateBlocked)
  const showUpdateButton =
    (device ? showDeviceUpdateButton(device, latestVersion) : false) ||
    requestingUpdate
  // The agent CLI rows: one per agent the machine reports an install for
  // (its heartbeat account row), version off that row. The "Update" control
  // queues `agent_update` (the CLI's own self-updater, run on the machine).
  // No cap: every build at the version floors runs it.
  const agentUpdateRows = contract.codingAgent.values.flatMap((agent) => {
    const account = row?.agentAccounts?.[agent]
    return account ? [{ agent, version: account.version ?? null }] : []
  })
  // EXP-1196: the agent CLIs update from the readiness block's Update pill.
  const showUpdateSection = kind === `server`

  const toggleComputerUse = (checked: boolean) => {
    setComputerUse(checked)
    scheduleDefaults()
  }
  // EXP-1236: same debounced launch-defaults save as the switch.
  const pickComputerUseModel = (value: string) => {
    setComputerUseModel(clampComputerUseModel(value))
    scheduleDefaults()
  }
  // NEW-59: the work screen rides the same save. Picker values are the
  // contract's keys (#FEED-164: Auto's key, else `id:` + the display's
  // stable id); the stored value stays the bare id (#FEED-161). #EXP-1514:
  // the agent space options follow the doctor's `agent_space` row.
  const workScreenItems = workScreenPickerItems(row?.doctor, computerUseDisplayId)
  const pickWorkScreen = (value: string) => {
    setComputerUseDisplayId(workScreenPickedId(value))
    scheduleDefaults()
  }
  // #EXP-2302: the owner's private `ui` models put back into this device's
  // report, and the owner's other devices as peers (a teammate's: neither).
  const { data: authSession } = useSession()
  const viewerId = authSession?.user?.id
  const modelsDevice = useMemo(
    () => (row ? { deviceId: row.deviceId, userId: row.userId, models: row.models ?? null } : null),
    [row?.deviceId, row?.userId, row?.models]
  )
  const ownerModels = useOwnerModels({ active: open, device: modelsDevice, viewerId })
  // Owner as the rest of the dialog reads it (a SteerDevice's `owner` = a
  // teammate's); never once the session says the row is someone else's.
  const modelsOwner = !!row && !device?.owner && (!viewerId || row.userId === viewerId)
  // #EXP-2524: the genUI block (the web is never the device; this dialog
  // only opens on the viewer's own devices).
  const genuiView = row && !phone
    ? genuiModelView({
        settings: { genuiModel, genuiFallback },
        models: ownerModels.models,
        peers: modelsOwner ? ownerModels.peers : null,
        claudeSignedIn: claudeSignedIn(row.agentAccounts),
        local: false,
        owner: modelsOwner,
        online,
        capable: (row.caps ?? []).includes(GENUI_MODEL_CAP),
        device: label,
      })
    : null
  const pickGenuiModel = (value: string) => {
    setGenuiModel(value)
    scheduleDefaults()
  }
  const pickGenuiFallback = (value: string) => {
    setGenuiFallback(value)
    scheduleDefaults()
  }


  const requestUpdate = async () => {
    if (!deviceId || requestingUpdate) return
    setRequestingUpdate(true)
    try {
      await trpc.devices.requestUpdate.mutate({ deviceId }, SKIP_ERROR_TOAST)
      onChanged?.()
    } catch (error) {
      failedAction(`update`, `the device`, error, { retry: () => void requestUpdate() })
    } finally {
      setRequestingUpdate(false)
    }
  }

  const updateNow = async () => {
    if (!deviceId || deviceBusy) return
    setDeviceBusy(true)
    try {
      await trpc.devices.requestUpdate.mutate({ deviceId, endSessions: true }, SKIP_ERROR_TOAST)
      setUpdateNowOpen(false)
      onChanged?.()
    } catch (error) {
      // It ends live sessions, so no Retry: the prompt stays open.
      failedAction(`update`, `the device`, error)
    } finally {
      setDeviceBusy(false)
    }
  }

  const removeDevice = async () => {
    if (!deviceId || deviceBusy) return
    setDeviceBusy(true)
    try {
      await trpc.devices.remove.mutate({ deviceId }, SKIP_ERROR_TOAST)
      setRemoveOpen(false)
      onChanged?.()
      onRemoved?.()
    } catch (error) {
      failedAction(`remove`, `the device`, error)
    } finally {
      setDeviceBusy(false)
    }
  }

  const promptName = label || deviceId || `this device`
  const updateCopy = WEB_PROMPTS.updateDevice(promptName)
  const removeCopy = removeDevicePrompt(promptName)

  return (
    <>
        {/* EXP-694: one inset-grouped card stack — the same rows, in the same
            order, as the iOS/Android device sheets. 8px between groups. ONE
            column on every width since EXP-1020 took the worktrees away: the
            landscape split (EXP-798) existed to park them beside the
            settings, and a single column is what the phone sheet and the
            three native clients show. */}
        <SubShellHost className={className ?? `min-h-0 flex-1 gap-2 overflow-y-auto`}>
          <div className="flex flex-col gap-2 *:shrink-0">
            {/* ── Name ─────────────────────────────────────────────────── */}
            {/* EXP-924: the identity row every form shares (board, action):
                the icon picker, then the bare name field. */}
            <GlassGroup>
              <div className="flex items-center gap-2 px-4 py-3">
                {cloud || phone ? (
                  <Button
                    asChild
                    variant="outline"
                    className="pointer-events-none h-9 w-9 shrink-0 rounded-md p-0"
                  >
                    {cloud ? (
                      <span id="device-settings-icon" aria-label="Icon: cloud" data-testid="device-settings-cloud-icon">
                        <CloudGlyph className="h-4 w-4" />
                      </span>
                    ) : (
                      // #EXP-2746: a phone wears `smartphone`, never a pick.
                      <span id="device-settings-icon" aria-label="Icon: phone" data-testid="device-settings-phone-icon">
                        <PhoneGlyph className="h-4 w-4" />
                      </span>
                    )}
                  </Button>
                ) : (
                  <IconPicker
                    id="device-settings-icon"
                    value={iconName}
                    options={DEVICE_ICON_OPTIONS}
                    onChange={(next) => next && pickIcon(next)}
                    disabled={!row}
                  />
                )}
                <Input
                  id="device-settings-name"
                  aria-label="Name"
                  placeholder="Name"
                  className={BARE_FIELD_CLASS}
                  value={nameDraft}
                  maxLength={255}
                  aria-invalid={nameError ? true : undefined}
                  aria-describedby={nameError ? `device-settings-name-error` : undefined}
                  onChange={(event) => {
                    setNameDraft(event.target.value)
                    if (nameError) setNameError(``)
                    scheduleName()
                  }}
                  onFocus={() => {
                    nameFocusedRef.current = true
                  }}
                  onBlur={() => {
                    nameFocusedRef.current = false
                    // A rename that arrived while the field was focused was
                    // deliberately skipped — catch up unless an edit is owed.
                    const hadPending = latest.current.namePending
                    flushName()
                    if (!hadPending && row) setNameDraft(row.label)
                  }}
                  onKeyDown={(event) => {
                    if (event.key === `Enter`) flushName()
                  }}
                />
                {savingName && <Spinner label="Saving" />}
              </div>
            </GlassGroup>
            <FieldError id="device-settings-name-error" className="px-1">
              {nameError}
            </FieldError>

            {/* ── Default device (EXP-622) ─────────────────────────────── */}
            <GlassGroup>
              <GlassToggleRow
                id="device-settings-default"
                label="Default device"
                checked={row?.isDefault ?? false}
                onCheckedChange={(checked) => void setDefault(checked)}
                disabled={busySection !== null}
              />
            </GlassGroup>

            {/* ── Sharing (EXP-432/FEED-33; #EXP-2305: desktop apps too) ── */}
            {kind && (
              <>
                <GlassSectionHeader label="Sharing" />
                {teams.length > 0 ? (
                  /* EXP-939: a long roster scrolls INSIDE the group instead of
                     pushing the agent card off the column. */
                  <GlassGroup scroll className="max-h-56 *:shrink-0">
                    {teams.map((team) => (
                      <Fragment key={team.id}>
                        <GlassToggleRow
                          id={`device-settings-share-${team.id}`}
                          label={team.name}
                          checked={row?.sharedTeamIds?.includes(team.id) ?? false}
                          onCheckedChange={(checked) => toggleShared(team, checked)}
                          disabled={busySection !== null}
                        />
                        {/* #EXP-2161: members' Assistants, per shared team. */}
                        {deviceId && !phone && row?.sharedTeamIds?.includes(team.id) && (
                          <MemberSpaceOptInRow
                            deviceId={deviceId}
                            teamId={team.id}
                            kind={row.kind}
                            doctor={row.doctor}
                            checked={row.assistantTeamIds?.includes(team.id) ?? false}
                          />
                        )}
                      </Fragment>
                    ))}
                  </GlassGroup>
                ) : (
                  <p className="px-1 text-xs text-muted-foreground">
                    Join a team to share this device.
                  </p>
                )}
                <p className="px-1 text-xs text-muted-foreground">
                  Teammates of a shared team can start coding sessions on this
                  device.
                </p>
                {/* #EXP-2231: the Sandbox group, right under Sharing. */}
                {deviceId && row && !phone && (
                  <DeviceSandboxSection
                    deviceId={deviceId}
                    device={row}
                    owner={!device?.owner}
                  />
                )}
                {open && !phone && (
                  <MemberSpaceMembers
                    rowId={row?.id}
                    version={(row?.assistantTeamIds ?? []).join(`,`)}
                  />
                )}
              </>
            )}

            {/* ── Agent defaults (server-authoritative, EXP-481) ────────── */}
            {!phone && (!online || savingDefaults) && (
              <div className="flex items-center justify-between px-1">
                {!online ? (
                  <span className="flex items-center gap-1 text-xs text-muted-foreground">
                    <OfflineIcon className="size-3" />
                    Applies when the device comes online.
                  </span>
                ) : (
                  <span />
                )}
                {savingDefaults && <Spinner label="Saving" />}
              </div>
            )}
            {/* ── Readiness (EXP-1196/1218): THE block, device-doctor.json.
                The computer-use switch lives in its Computer use group and
                rides the same debounced launch-defaults save; Update queues
                `agent_update`, Sign in opens the shared remote login. No
                doctor report yet = the bare switch. */}
            {row?.doctor ? (
              <DeviceReadiness
                doctor={row.doctor}
                remote
                busy={tracked.some((command) => isAgentUpdateKey(command.key))}
                computerUse={{ checked: computerUse, onCheckedChange: toggleComputerUse }}
                onAction={(itemKey, action) => {
                  if (action === `update`) {
                    void queueCommand(agentUpdateKey(itemKey), {
                      kind: `agent_update`,
                      agent: itemKey,
                    })
                  } else if (action === `sign_in` && device) {
                    requestAgentLogin({ device, agent: itemKey })
                  }
                }}
              />
            ) : phone ? null : (
              <GlassGroup>
                <GlassToggleRow
                  id="device-settings-computer-use"
                  label="Computer use"
                  checked={computerUse}
                  onCheckedChange={toggleComputerUse}
                />
              </GlassGroup>
            )}
            {/* EXP-1236: the model the run's screen-driving subagents run on,
                directly under the readiness block and only while computer use
                is on (off = the setting has nothing to drive). */}
            {computerUse && !phone && (
              <GlassGroup>
                <ModelPicker
                  triggerVariant="row"
                  width="md"
                  mobileTitle="Computer use model"
                  value={computerUseModel}
                  onChange={pickComputerUseModel}
                  models={modelChoices(`claude`)}
                />
                {/* NEW-59: the display agents drive (work-screen.json). */}
                <Picker
                  mode="single"
                  triggerVariant="row"
                  width="md"
                  mobileTitle={WORK_SCREEN_COPY.row}
                  data-testid={WORK_SCREEN_TEST_IDS.row}
                  value={workScreenPickerKey(computerUseDisplayId)}
                  items={workScreenItems}
                  onChange={pickWorkScreen}
                />
              </GlassGroup>
            )}
            {/* #EXP-2524: the genUI model, directly after Computer use. */}
            {genuiView && (
              <GenuiModelSection
                view={genuiView}
                onModelChange={pickGenuiModel}
                onFallbackChange={pickGenuiFallback}
              />
            )}
            {/* #EXP-2582 (devices-list.json `lanes`): the job queue. */}
            {!phone && <DeviceLanesSection doctor={row?.doctor} />}
            {agentUpdateRows.map(({ agent }) => {
              const key = agentUpdateKey(agent)
              const text = sectionNotes[key]
              return text ? (
                <p key={key} className="px-1 text-xs text-muted-foreground">
                  {text}
                </p>
              ) : null
            })}
            {!phone && (
            <AgentOptionsFields
              idPrefix="device-settings"
              agent={agentTab}
              availableAgents={editorAgents}
              onAgentChange={setAgentTab}
              model={draft.model}
              onModelChange={(value) => patchDraft({ model: value })}
              effortValue={
                draft.effort === `` ? CLI_DEFAULT_EFFORT : draft.effort
              }
              onEffortChange={(value) =>
                patchDraft({
                  effort: value === CLI_DEFAULT_EFFORT ? `` : value,
                })
              }
              autoRotateAccounts={draft.autoRotateAccounts}
              onAutoRotateAccountsChange={(value) =>
                patchDraft({ autoRotateAccounts: value })
              }
            />
            )}
            {/* ── CI runner (#EXP-1617, runner-settings.json): the switch,
                labels, parallel jobs, timeout, memory and pause; this
                dialog only opens on the viewer's own devices. */}
            {row && !phone && (
              <RunnerSection
                device={{ id: row.id, deviceId: row.deviceId, kind: row.kind ?? null, platform: row.platform ?? null, caps: row.caps ?? null, runner: row.runner ?? null }}
                owner
              />
            )}
            {/* ── Models (#EXP-2248, device-models.json): what the machine's
                models report says; actions queue device commands. Nothing
                while it never reported. */}
            {row && (
              <DeviceModelsSection
                device={{ deviceId: row.deviceId, label, caps: row.caps ?? null, models: ownerModels.models }}
                // #EXP-2746: a phone's block is read-only here (download
                // and consent happen on the phone).
                owner={modelsOwner && !phone}
                online={online}
                peers={modelsOwner && !phone ? ownerModels.peers : undefined}
              />
            )}
            {/* ── Update: the daemon row (server devices only — desktop apps
                update themselves, EXP-420/FEED-36) plus one row per agent CLI
                the machine reports, each with its own remote self-update. */}
            {showUpdateSection && (
              <>
                <GlassSectionHeader label="Update" />
                <GlassGroup>
                  {kind === `server` && (
                    <div className="flex items-center gap-3 px-4 py-3">
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-sm text-foreground">
                          {version ? `v${version}` : `Version unknown`}
                        </div>
                        {outdated && (
                          <div className="truncate text-xs text-yellow-400">
                            Update available: v{latestVersion}
                          </div>
                        )}
                      </div>
                      <div className="flex shrink-0 items-center gap-1">
                        {showUpdateButton && (
                          <Button
                            variant="ghost"
                            size="sm"
                            className={
                              outdated ? `text-yellow-400` : `text-muted-foreground`
                            }
                            disabled={updateQueued}
                            pending={
                              !updateQueued &&
                              Boolean(device?.updateRequested || requestingUpdate)
                            }
                            pendingLabel="Updating"
                            title={
                              updateQueued
                                ? QUEUED_UPDATE_TOOLTIP
                                : `Ask the daemon to self-update (it restarts when idle)`
                            }
                            onClick={() => void requestUpdate()}
                          >
                            {updateQueued ? (
                              // EXP-411: parked behind live sessions — say so
                              // instead of spinning until the last one closes.
                              <>
                                <UpdateIcon />
                                Queued
                              </>
                            ) : (
                              <>
                                <UpdateIcon />
                                Update
                              </>
                            )}
                          </Button>
                        )}
                        {updateQueued && device && (
                          <Pill
                            mode="action"
                            onClick={() => setUpdateNowOpen(true)}
                            title={`End this device's live sessions and restart it on the new version now.`}
                          >
                            <UpdateIcon className="size-3" />
                            Update now…
                          </Pill>
                        )}
                      </div>
                    </div>
                  )}
                </GlassGroup>
                {updateQueued && (
                  <p className="px-1 text-xs text-yellow-400">
                    {QUEUED_UPDATE_TOOLTIP}
                  </p>
                )}
              </>
            )}

            {/* ── Danger zone (#EXP-2519, devices-list.json `dangerZone`):
                the danger band over ONE row, the muted sentence + THE small
                destructive button trailing (team General's Delete team) ── */}
            <div>
              <GlassSectionHeader
                label={DEVICE_DANGER_ZONE.band}
                className="[&>span]:text-destructive"
              />
              <GlassRow className="justify-between gap-3">
                <span className="min-w-0 text-sm text-muted-foreground">
                  {DEVICE_DANGER_ZONE.text}
                </span>
                <Button
                  variant="destructive"
                  size="xs"
                  className="shrink-0"
                  disabled={deviceBusy}
                  onClick={() => setRemoveOpen(true)}
                  data-testid="device-remove"
                >
                  <RemoveIcon />
                  {DEVICE_DANGER_ZONE.button}
                </Button>
              </GlassRow>
            </div>
          </div>
        </SubShellHost>

        {/* FEED-36: Update now — the daemon restarts on the queued version at
            once; confirmed, since it interrupts work (EXP-1489: every run it
            cuts mid-turn continues on the new version by itself). */}
        <Prompt
          open={updateNowOpen}
          onOpenChange={setUpdateNowOpen}
          busy={deviceBusy}
          title={updateCopy.title}
          body={updateCopy.body}
          actions={promptActions(updateCopy, {
            update: { busy: deviceBusy, onSelect: () => updateNow() },
          })}
        />

        <SandboxShareConfirm
          team={shareConfirm?.name ?? null}
          open={shareConfirm !== null}
          onOpenChange={(next) => {
            if (!next) setShareConfirm(null)
          }}
          busy={busySection === `sharing`}
          onConfirm={async () => {
            if (!shareConfirm) return
            await setShared(shareConfirm.id, true)
            setShareConfirm(null)
          }}
        />

        <Prompt
          open={removeOpen}
          onOpenChange={setRemoveOpen}
          busy={deviceBusy}
          title={removeCopy.title}
          body={removeCopy.body}
          actions={promptActions(removeCopy, {
            remove: { busy: deviceBusy, onSelect: () => removeDevice() },
          })}
        />
    </>
  )
}
