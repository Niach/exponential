import { useEffect, useMemo, useRef, useState } from "react"
import type { NestedNode } from "@exponential_app/eui"
import type { SurfaceActionEvent, SurfaceState } from "@exponential_app/eui-react"
import {
  DEVICE_SANDBOX,
  DEVICE_SANDBOX_COPY,
  SANDBOX_MAX_HOSTS,
  sandboxAvailable,
  sandboxBadge,
  sandboxDoctorState,
  validHost,
  type SandboxBadge as SandboxBadgeKind,
} from "@exp/domain-contract/device-sandbox"
import { cn, FieldError, GlassGroup, GlassToggleRow, ICON_COMPONENTS, Prompt, type PromptAction } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { deviceCollection } from "@/lib/collections"
import { fillPromptTemplate, PROMPT_FIXTURE } from "@/lib/prompts"
import { trpc } from "@/lib/trpc-client"

// #EXP-2231 (fixtures/device-sandbox.json, UI ×4): the sandbox for shared
// team devices on the web. THE badge on every card / row of a shared device,
// the Sandbox group of a server's Device settings (the toggle, the allowed
// hosts while on, the off confirm), the first-share confirm, a team owner's
// on switch and the session header's chip. Every string is the fixture's.

const COPY = DEVICE_SANDBOX_COPY
const ShieldCheckIcon = ICON_COMPONENTS[`shield-check`]

/** The prompts' Cancel: THE fixture's wording (prompts.json). */
const CANCEL_LABEL =
  PROMPT_FIXTURE[`remove-device`].actions.find((action) => action.role === `cancel`)?.label ?? ``

export const DEVICE_SANDBOX_TEST_IDS = {
  badge: `device-sandbox-badge`,
  toggle: `device-settings-sandbox`,
  hosts: `device-sandbox-hosts`,
  hostsError: `device-sandbox-hosts-error`,
  offConfirm: `device-sandbox-off-confirm`,
  shareConfirm: `device-sandbox-share-confirm`,
  chip: `session-sandbox-chip`,
} as const

/** What a device row carries for its badge (a SteerDevice or a synced row). */
export interface SandboxDeviceInput {
  sharedTeamIds?: readonly string[] | null
  /** Set on a teammate's row: a device the viewer sees through a team is
   *  shared by definition. */
  owner?: unknown
  sandbox?: boolean | null
  platform?: string | null
  doctor?: unknown
}

/** The device's sandbox switch as synced. */
export const deviceSandboxOn = (device: SandboxDeviceInput): boolean => Boolean(device.sandbox)

/** THE badge of a device row (`badgeCases`), null = none (unshared). */
export function deviceSandboxBadge(device: SandboxDeviceInput) {
  const shared = (device.sharedTeamIds?.length ?? 0) > 0 || Boolean(device.owner)
  return sandboxBadge({
    shared,
    sandbox: Boolean(device.sandbox),
    available: sandboxAvailable(device.platform, sandboxDoctorState(device.doctor)),
  })
}

/** THE tag, ONE size everywhere (the session chip and the card's `Shared`
 *  tag too): hairline, 20px high, the meta text's size; the fixture's tone;
 *  `sandboxed` leads with the shield. */
export const DEVICE_TAG_CLASS = `inline-flex h-5 shrink-0 items-center gap-1 whitespace-nowrap rounded-sm border px-1.5 text-xs leading-none`

/** THE badge (`badgeCases`): quiet when sandboxed, the warning tone else. */
export function SandboxBadge({
  badge,
  className,
}: {
  badge: { badge: SandboxBadgeKind; tone: `neutral` | `warning` } | null
  className?: string
}) {
  if (!badge) return null
  const warning = badge.tone === `warning`
  return (
    <span
      data-testid={DEVICE_SANDBOX_TEST_IDS.badge}
      data-badge={badge.badge}
      data-tone={badge.tone}
      className={cn(DEVICE_TAG_CLASS, warning ? `border-yellow-400/40 text-yellow-400` : `border-border/60 text-muted-foreground`, className)}
    >
      {badge.badge === `sandboxed` && <ShieldCheckIcon aria-hidden className="size-3" />}
      {COPY.badge[badge.badge]}
    </span>
  )
}

/** THE badge of one device row (nothing for an unshared device). */
export function DeviceSandboxBadge({ device, className }: { device: SandboxDeviceInput; className?: string }) {
  return <SandboxBadge badge={deviceSandboxBadge(device)} className={className} />
}

/** THE session's chip: the shield, then `copy.sessionChip` ({device}) in
 *  THE tag's look. Where the header is short (phones) only the shield
 *  shows, its text the label (screen readers, hover). */
export function SandboxSessionChip({ device }: { device: string | null | undefined }) {
  const text = fillPromptTemplate(COPY.sessionChip, { device: device ?? `` })
  return (
    <span
      data-testid={DEVICE_SANDBOX_TEST_IDS.chip}
      title={text}
      aria-label={text}
      className={cn(DEVICE_TAG_CLASS, `border-border/60 text-muted-foreground max-md:border-transparent max-md:px-0`)}
    >
      <ShieldCheckIcon aria-hidden className="size-3" />
      <span aria-hidden className="max-md:hidden">{text}</span>
    </span>
  )
}

/** `devices.setShared` adding a team asks first while nobody ever decided
 *  the sandbox. `sandbox_decided_at` is server-only (never synced), so the
 *  client approximates "never decided" as: no team shared yet AND the
 *  sandbox off (a device the owner turned off after a share is decided and
 *  never asks again; a device whose last team left asks once more, which
 *  is harmless: the server keeps what was decided). */
export function shareNeedsSandboxConfirm(
  row: { sharedTeamIds?: readonly string[] | null; sandbox?: boolean | null } | null | undefined,
  shared: boolean
): boolean {
  if (!shared || !row) return false
  return (row.sharedTeamIds?.length ?? 0) === 0 && !row.sandbox
}

/** The first-share confirm (`copy.share*`, {team}). */
export function SandboxShareConfirm({
  team,
  open,
  onOpenChange,
  onConfirm,
  busy = false,
}: {
  team: string | null
  open: boolean
  onOpenChange: (open: boolean) => void
  onConfirm: () => unknown
  busy?: boolean
}) {
  const actions: PromptAction[] = [
    { label: CANCEL_LABEL, role: `cancel` },
    { label: COPY.shareConfirm, role: `primary`, autoFocus: true, busy, onSelect: onConfirm, testId: DEVICE_SANDBOX_TEST_IDS.shareConfirm },
  ]
  return (
    <Prompt
      open={open}
      onOpenChange={onOpenChange}
      busy={busy}
      title={fillPromptTemplate(COPY.shareTitle, { team: team ?? `` })}
      body={COPY.shareBody}
      actions={actions}
    />
  )
}

/** The allowed hosts as stored: each through `validHost`, duplicates
 *  dropped, at most `maxHosts`; `refused` = an entry `validHost` turned
 *  down (shown inline, never sent). */
export function sandboxHostsFrom(entries: readonly string[]): { hosts: string[]; refused: boolean } {
  const hosts: string[] = []
  let refused = false
  for (const entry of entries) {
    const host = validHost(entry)
    if (host === null) refused = true
    else if (!hosts.includes(host) && hosts.length < SANDBOX_MAX_HOSTS) hosts.push(host)
  }
  return { hosts, refused }
}

const HOSTS_PATH = `/hosts`
const HOSTS_EVENT = `sandbox-hosts`

/** THE ChipInput of `copy.hosts` (genUI's, painted by the core catalog like
 *  the CI runner's labels). The bound `values` are the stored hosts: a
 *  refused or normalised entry is rewritten in the field. */
function SandboxHostsField({
  hosts,
  disabled,
  refused: initialRefused = false,
  onChange,
}: {
  hosts: readonly string[]
  disabled: boolean
  /** The specimen's refused state; the field keeps its own after that. */
  refused?: boolean
  onChange: (hosts: string[]) => void
}) {
  const [refused, setRefused] = useState(initialRefused)
  const surfaceRef = useRef<SurfaceState | null>(null)
  const tree = useMemo<NestedNode>(
    () => ({
      id: DEVICE_SANDBOX_TEST_IDS.hosts,
      component: `ChipInput`,
      props: {
        label: COPY.hosts,
        name: DEVICE_SANDBOX_TEST_IDS.hosts,
        values: { "@path": HOSTS_PATH },
        placeholder: COPY.hostsPlaceholder,
        max: SANDBOX_MAX_HOSTS,
        disabled,
      },
      on: { change: { event: { name: HOSTS_EVENT } } },
    }),
    [disabled]
  )
  const key = hosts.join(`,`)
  useEffect(() => {
    surfaceRef.current?.setData(HOSTS_PATH, [...hosts])
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key])
  const onAction = (event: SurfaceActionEvent) => {
    if (event.name !== HOSTS_EVENT) return
    const values = (event.payload as { values?: unknown } | undefined)?.values
    if (!Array.isArray(values)) return
    const next = sandboxHostsFrom(values.map(String))
    setRefused(next.refused)
    // Written on the next tick: in the same tick it batches with the
    // field's own write and the bound list never changes (the refused chip
    // would stay).
    const stored = [...next.hosts]
    setTimeout(() => surfaceRef.current?.setData(HOSTS_PATH, stored), 0)
    const same = next.hosts.length === hosts.length && next.hosts.every((host, i) => host === hosts[i])
    if (!same) onChange(next.hosts)
  }
  // One row of the group (its divider above): the field, then the inline
  // refusal under it, like the name field's error.
  return (
    <div className="flex w-full min-w-0 flex-col gap-1 px-4 py-3">
      <CiSurface
        surfaceId="device-sandbox-hosts"
        tree={tree}
        data={{ hosts: [...hosts] }}
        onAction={onAction}
        surfaceRef={surfaceRef}
      />
      <FieldError id={DEVICE_SANDBOX_TEST_IDS.hostsError} data-testid={DEVICE_SANDBOX_TEST_IDS.hostsError}>
        {refused ? COPY.hostInvalid : null}
      </FieldError>
    </div>
  )
}

/** The Sandbox group as drawn: THE toggle row (`copy.toggle`, THE badge
 *  beside it only when `unavailable`, no subtitle), then while on the `copy.hosts`
 *  row. `owner` = the device's owner (the only one who turns it off and
 *  edits the hosts); a team owner gets the switch only while it is off. */
export function DeviceSandboxGroup({
  checked,
  owner,
  teamOwner = false,
  badge,
  hosts,
  busy = false,
  hostsRefused = false,
  onToggle,
  onHosts,
}: {
  checked: boolean
  owner: boolean
  teamOwner?: boolean
  badge: ReturnType<typeof deviceSandboxBadge>
  hosts: readonly string[]
  busy?: boolean
  /** The specimen: the hosts field opens on its inline refusal. */
  hostsRefused?: boolean
  /** The switch moved (turning off has already been confirmed by the host). */
  onToggle: (next: boolean) => void
  onHosts: (hosts: string[]) => void
}) {
  const mayToggle = owner || (teamOwner && !checked)
  return (
    <GlassGroup data-testid="device-sandbox">
      <GlassToggleRow
        id={DEVICE_SANDBOX_TEST_IDS.toggle}
        label={
          // The switch says on or off; the badge speaks only when the
          // sandbox cannot run here.
          <span className="flex min-w-0 items-center gap-2">
            <span>{COPY.toggle}</span>
            {badge?.badge === `unavailable` && <SandboxBadge badge={badge} />}
          </span>
        }
        checked={checked}
        onCheckedChange={onToggle}
        disabled={!mayToggle || busy}
      />
      {checked && owner && <SandboxHostsField hosts={hosts} disabled={busy} refused={hostsRefused} onChange={onHosts} />}
    </GlassGroup>
  )
}

/** Writes the switch and waits for it to sync home (the switch renders
 *  off the LIVE row). */
async function writeSandbox(deviceId: string, sandbox: boolean, rowId?: string): Promise<void> {
  const { txid } = await trpc.devices.setSandbox.mutate({ deviceId, sandbox, ...(rowId ? { id: rowId } : {}) }, SKIP_ERROR_TOAST)
  await deviceCollection.utils.awaitTxId(txid).catch(() => undefined)
}

/** The Sandbox section of a device's settings, wired: THE group, the off
 *  confirm (`copy.off*`, destructive), `devices.setSandbox` and
 *  `devices.setSandboxHosts`. */
export function DeviceSandboxSection({
  deviceId,
  rowId,
  device,
  owner,
  teamOwner = false,
}: {
  deviceId: string
  /** A team owner's row of the machine (several accounts may share one
   *  machine id); the owner's own call needs none. */
  rowId?: string
  device: SandboxDeviceInput & { sandboxHosts?: readonly string[] | null }
  owner: boolean
  teamOwner?: boolean
}) {
  const [busy, setBusy] = useState(false)
  const [confirmOff, setConfirmOff] = useState(false)
  const checked = Boolean(device.sandbox)
  const set = async (sandbox: boolean): Promise<void> => {
    if (busy) return
    setBusy(true)
    try {
      await writeSandbox(deviceId, sandbox, teamOwner ? rowId : undefined)
      setConfirmOff(false)
    } catch (error) {
      failedAction(`update`, `the sandbox`, error, sandbox ? { retry: () => void set(sandbox) } : undefined)
    } finally {
      setBusy(false)
    }
  }
  const saveHosts = async (hosts: string[]): Promise<void> => {
    try {
      const { txid } = await trpc.devices.setSandboxHosts.mutate({ deviceId, hosts }, SKIP_ERROR_TOAST)
      await deviceCollection.utils.awaitTxId(txid).catch(() => undefined)
    } catch (error) {
      failedAction(`save`, `the allowed hosts`, error, { retry: () => void saveHosts(hosts) })
    }
  }
  const actions: PromptAction[] = [
    { label: CANCEL_LABEL, role: `cancel`, autoFocus: true },
    { label: COPY.offConfirm, role: `destructive`, busy, onSelect: () => set(false), testId: DEVICE_SANDBOX_TEST_IDS.offConfirm },
  ]
  return (
    <>
      <DeviceSandboxGroup
        checked={checked}
        owner={owner}
        teamOwner={teamOwner}
        badge={deviceSandboxBadge(device)}
        hosts={device.sandboxHosts ?? []}
        busy={busy}
        onToggle={(next) => (next ? void set(true) : setConfirmOff(true))}
        onHosts={(hosts) => void saveHosts(hosts)}
      />
      <Prompt
        open={confirmOff}
        onOpenChange={setConfirmOff}
        busy={busy}
        title={COPY.offTitle}
        body={COPY.offBody}
        actions={actions}
      />
    </>
  )
}

const SPECIMEN_HOSTS = [`registry.lan:5000`, `192.168.1.20:5432`]
const badgeOf = (shared: boolean, sandbox: boolean, available: boolean) => sandboxBadge({ shared, sandbox, available })

/** DEV-ONLY `?dev=device-sandbox` (the view catalog's `device-sandbox`): the
 *  fixture's states side by side. Live, the group sits under Sharing in a
 *  server's Device settings; the badge on the Devices page cards and the
 *  device pickers; the chip in the session header. Captions = the
 *  fixture's case names. */
export function DeviceSandboxSpecimen() {
  const [checked, setChecked] = useState(true)
  const [hosts, setHosts] = useState<string[]>(SPECIMEN_HOSTS)
  const cases = DEVICE_SANDBOX.badgeCases
  const caption = (text: string) => <p className="px-1 pb-1 text-xs text-muted-foreground">{text}</p>
  return (
    <div data-testid="device-sandbox-specimen" className="mx-auto grid max-w-5xl grid-cols-1 gap-6 md:grid-cols-2">
      <div className="flex min-w-0 flex-col gap-2">
        {caption(cases[1]!.name)}
        <DeviceSandboxGroup
          checked={checked}
          owner
          badge={badgeOf(true, checked, true)}
          hosts={hosts}
          onToggle={setChecked}
          onHosts={setHosts}
        />
        {caption(DEVICE_SANDBOX.hostCases.find((c) => !c.expected)?.name ?? ``)}
        <DeviceSandboxGroup checked owner badge={badgeOf(true, true, true)} hosts={[]} hostsRefused onToggle={() => {}} onHosts={() => {}} />
        {caption(cases[3]!.name)}
        <DeviceSandboxGroup checked owner badge={badgeOf(true, true, false)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
      </div>
      <div className="flex min-w-0 flex-col gap-2">
        {caption(cases[2]!.name)}
        <DeviceSandboxGroup checked={false} owner badge={badgeOf(true, false, true)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
        {caption(DEVICE_SANDBOX.toggleCases.find((c) => c.caller === `teamOwner` && c.expected)?.name ?? ``)}
        <DeviceSandboxGroup checked={false} owner={false} teamOwner badge={badgeOf(true, false, true)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
        {caption(DEVICE_SANDBOX.toggleCases.find((c) => c.caller === `member`)?.name ?? ``)}
        <DeviceSandboxGroup checked owner={false} badge={badgeOf(true, true, true)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
        {caption(cases.map((c) => c.name).slice(1, 4).join(` · `))}
        <GlassGroup>
          <div className="flex flex-wrap items-center gap-2 px-4 py-3">
            {cases.slice(1, 4).map((c) => (
              <SandboxBadge key={c.name} badge={badgeOf(c.shared, c.sandbox, c.available)} />
            ))}
          </div>
        </GlassGroup>
        {caption(DEVICE_SANDBOX.sandboxedCases[0]!.name)}
        <GlassGroup>
          <div className="flex min-w-0 items-center gap-2 px-4 py-3">
            <span className="min-w-0 truncate text-lg font-semibold tracking-tight">Sort today's widget reports</span>
            <SandboxSessionChip device="Acme build server" />
          </div>
        </GlassGroup>
      </div>
    </div>
  )
}
