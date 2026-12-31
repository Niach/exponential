// The device-setup block (EXP-1169): the ONE place the app says "get a
// device", byte-identical on its four hosts — the wizard's devices step, the
// join step an invited teammate with no machine gets, the Add device dialog
// and the readiness "Set up a server" fix (which opens that dialog).
//
// Two cards: the desktop download card, then the server card (#EXP-2369:
// after the cloud device card, once the seam has cloud devices). The caller's
// OWN machines are NOT part of it: the onboarding step lists them underneath
// (`OwnDevicesList`, the Skip/Continue signal), the Add device dialog opens
// over a page that already shows them. The server card is ONE command:
// the CLI one-liner carrying a freshly minted one-time `EXP_INSTALL_TOKEN`
// (EXP-1111: `devices.createInstallToken`, 15 minutes, reminted on expiry) so
// the new daemon signs itself in. Until the token lands, or when minting
// fails, the box holds the plain command: the CLI then prints a device code.
// Copying the command reveals the one field that approves such a code in
// place (the same claim + approve calls as /auth/device); before the copy
// the card is the command alone. A machine that registers shows up in the
// onboarding step's list by itself.
import { CloudPresenceBadge, useDevicePresence } from "@/components/devices/cloud-device"
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from "react"
import { useLiveQuery } from "@tanstack/react-db"
import { deviceSignedOutLine } from "@exp/domain-contract/devices-list"
import type { Device } from "@/db/schema"
import {
  Button,
  conceptIcon,
  getDeviceIcon,
  GlassGroup,
  GlassSectionHeader,
  Input,
  Label,
  LiveDot,
  Pill,
  EmptyState,
  FieldError,
  SkeletonRows,
} from "@exp/ui"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { authClient } from "@/lib/auth/client"
import {
  deviceErrorMessage,
  isCompleteUserCode,
  normalizeUserCode,
} from "@/lib/auth/device-code"
import { deviceCollection } from "@/lib/collections"
import { DEVICE_SETUP_COPY } from "@/lib/device-setup-copy"
import {
  DESKTOP_RELEASES_URL,
  desktopDownloadHref,
} from "@/lib/desktop-download"
import { compactRelativeTime } from "@/lib/relative-time"
import {
  composeDeviceList,
  deviceIsMine,
  deviceIsOnline,
  deviceUnauthedAgentIds,
  type SteerDevice,
} from "@/lib/steer-devices"
import { trpc } from "@/lib/trpc-client"
import { useNow } from "@/hooks/use-now"
import { useSession } from "@/hooks/use-session"
import { requestAgentLogin } from "@/components/agent-login-dialog"
import { DeviceReadinessBlock } from "@/components/device-readiness-notice"
import { DEVICE_CARD_COPY } from "@/components/getting-started/getting-started-copy"
import { ONBOARDING_COPY } from "@/components/onboarding/onboarding-copy"
import { RunnerOnboarding } from "@/components/ci/runner-section"
import { CloudDeviceSetupCard } from "@/components/devices/cloud-device"

const CopyIcon = conceptIcon(`ui-copy`)
const CheckIcon = conceptIcon(`ui-check`)
const DesktopIcon = conceptIcon(`ui-device`)
const ServerIcon = conceptIcon(`ui-server`)
const OfflineIcon = conceptIcon(`ui-device-offline`)
const DownloadIcon = conceptIcon(`ui-download`)
const SignInIcon = conceptIcon(`ui-sign-in`)

/** Below md the device card's two buttons share one row (EXP-1554). */
const PHONE_COMPACT_BUTTON = `max-md:h-7 max-md:px-2 max-md:text-xs max-md:has-[>svg]:px-2`

// The install script is served by the CLOUD marketing site for every
// instance — self-hosted deployments ship only the web app (no marketing
// pages), so the one-liner always names the target instance explicitly via
// EXP_INSTANCE and the script itself is identical everywhere. EXP-1111: a
// one-time install token rides along as EXP_INSTALL_TOKEN when there is one.
export function buildServerInstallSnippet(origin: string, token?: string): string {
  const tokenPart = token ? ` EXP_INSTALL_TOKEN=${token}` : ``
  return `curl -fsSL https://exponential.at/install.sh | EXP_INSTANCE=${origin}${tokenPart} sh`
}

/** The same command on two fixed lines (never a horizontal scroll). */
function displayedSnippet(origin: string, token?: string): string {
  const tokenPart = token ? ` \\\n  EXP_INSTALL_TOKEN=${token}` : ``
  return `curl -fsSL https://exponential.at/install.sh |\n  EXP_INSTANCE=${origin}${tokenPart} sh`
}

/** The icon-only copy control living INSIDE the install-snippet box
 * (EXP-697 — shared layout with the IDE's). */
export function CopyIconButton({
  text,
  onCopied,
}: {
  text: string
  onCopied?: () => void
}) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      variant="glass"
      size="icon-sm"
      className="absolute top-1.5 right-1.5"
      aria-label={DEVICE_SETUP_COPY.copyCommand}
      title={DEVICE_SETUP_COPY.copyCommand}
      onClick={() => {
        void navigator.clipboard.writeText(text)
        setCopied(true)
        onCopied?.()
        window.setTimeout(() => setCopied(false), 1_500)
      }}
    >
      {copied ? (
        <CheckIcon className="size-3.5" />
      ) : (
        <CopyIcon className="size-3.5" />
      )}
    </Button>
  )
}

// The row's second line (native `deviceStatusLine` parity): a live dot +
// "Online", or the last-seen caption for offline devices. EXP-862: it says
// nothing about sign-ins — the account chips own that.
export function DeviceStatusLine({
  online,
  lastSeenAt,
  deviceId,
  signedOut = false,
  mine = true,
}: {
  online: boolean
  /** #EXP-2873 (devices-list.json `signedOut`): wins over every other state. */
  signedOut?: boolean
  mine?: boolean
  lastSeenAt: string | null | undefined
  /** #EXP-2369 (cloud-device.json `devicePresence`): the device's logical
   *  id; a cloud device that is not running says its state instead. */
  deviceId?: string
}) {
  const presence = useDevicePresence()(deviceId ?? ``, online)
  const ended = deviceSignedOutLine(signedOut, mine)
  if (ended) return <div data-testid="device-signed-out" className="truncate text-xs text-yellow-400">{ended}</div>
  if (deviceId && presence.badge) return <CloudPresenceBadge badge={presence.badge} className="min-w-0" />
  if (!online) {
    return (
      <div className="truncate text-xs text-muted-foreground">
        {lastSeenAt ? `Last seen ${compactRelativeTime(lastSeenAt)}` : `Offline`}
      </div>
    )
  }
  return (
    <div className="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground">
      <LiveDot tone="live" className="size-1.5 shrink-0" />
      <span className="truncate">Online</span>
    </div>
  )
}

/**
 * The caller's OWN machines off the synced devices shape (user-scoped, so
 * they show regardless of the shape rotation a new membership just caused).
 * Never team-scoped: a server shared only with another team is exactly what
 * the team setup offers to share (#EXP-2277).
 * null while loading: `isReady` is the signal (the use-agents-data idiom), an
 * empty pre-snapshot array must not flash "No devices yet" at someone who has
 * a machine.
 */
export function useOwnDevices(): SteerDevice[] | null {
  const { data: session } = useSession()
  const currentUserId = session?.user?.id
  const { data: deviceRows, isReady } = useLiveQuery((query) =>
    query.from({ d: deviceCollection })
  )
  // 30s tick against the online window (the EXP-153 staleness idiom).
  const now = useNow(30_000)
  return useMemo<SteerDevice[] | null>(() => {
    if (!currentUserId || !isReady || deviceRows === undefined) return null
    return composeDeviceList(
      deviceRows as Device[],
      new Map(),
      now,
      currentUserId
    ).filter(deviceIsMine)
  }, [deviceRows, isReady, now, currentUserId])
}

interface MintedToken {
  token: string
  expiresAt: number
}

export function DeviceSetup({
  origin,
  active = true,
}: {
  origin: string
  /** False while the host is closed (a dialog): nothing mints or waits. */
  active?: boolean
}) {
  const userAgent = typeof navigator === `undefined` ? `` : navigator.userAgent
  const touchPoints =
    typeof navigator === `undefined` ? undefined : navigator.maxTouchPoints

  // The one-time install token. A close (or a newer mint) orphans an
  // in-flight one. The mint runs on open and on expiry, so a failure is
  // quiet (FEED-79): the plain command stays in the box.
  const [minted, setMinted] = useState<MintedToken | null>(null)
  const generation = useRef(0)
  const mint = useCallback(async (): Promise<void> => {
    const mine = ++generation.current
    try {
      const result = await trpc.devices.createInstallToken.mutate(undefined, SKIP_ERROR_TOAST)
      if (mine !== generation.current) return
      setMinted({ token: result.token, expiresAt: Date.parse(result.expiresAt) })
    } catch {
      if (mine !== generation.current) return
      setMinted(null)
    }
  }, [])
  useEffect(() => {
    if (!active) {
      generation.current++
      setMinted(null)
      return
    }
    void mint()
  }, [active, mint])
  // Remint once the token lapses, so the box never shows a dead command.
  useEffect(() => {
    if (!active || !minted) return
    const timer = window.setTimeout(
      () => void mint(),
      Math.max(0, minted.expiresAt - Date.now())
    )
    return () => window.clearTimeout(timer)
  }, [active, minted, mint])

  // Approving the CLI's device code here. The field only exists once the
  // command was copied: that is the moment a code can turn up.
  const [copied, setCopied] = useState(false)
  const [code, setCode] = useState(``)
  const [codeBusy, setCodeBusy] = useState(false)
  const [codeError, setCodeError] = useState(``)
  const [approved, setApproved] = useState(false)
  useEffect(() => {
    if (active) return
    setCopied(false)
    setCode(``)
    setCodeError(``)
    setApproved(false)
  }, [active])

  const approve = async (event?: FormEvent) => {
    event?.preventDefault()
    if (codeBusy || !isCompleteUserCode(code)) return
    setCodeBusy(true)
    setCodeError(``)
    try {
      // GET /api/auth/device claims the code for this session — approve
      // refuses codes nobody claimed (the /auth/device page's two calls).
      const claimed = await authClient.device({ query: { user_code: code } })
      if (claimed.error) {
        setCodeError(deviceErrorMessage(claimed.error))
        return
      }
      const status = claimed.data?.status
      if (status === `approved` || status === `denied`) {
        setCodeError(DEVICE_SETUP_COPY.codeUsed)
        return
      }
      const result = await authClient.device.approve({ userCode: code })
      if (result.error) {
        setCodeError(deviceErrorMessage(result.error))
        return
      }
      setApproved(true)
    } catch (error) {
      // Not the code: the request itself failed (FEED-79). Approving the
      // same code again is safe.
      failedAction(`approve`, `the code`, error, { retry: () => void approve() })
    } finally {
      setCodeBusy(false)
    }
  }

  return (
    <div className="flex flex-col gap-4" data-testid="device-setup">
      {/* #EXP-2369: the cloud device card leads the block (seam-fed). */}
      <CloudDeviceSetupCard />
      {/* #EXP-2502 (one card level): every block is a plain section of its
          host's card (the step card, the Add device dialog), never a card of
          its own. */}
      <section className="flex flex-col gap-3">
        <div className="flex items-center gap-2 text-sm font-medium">
          <DesktopIcon className="size-4 shrink-0" />
          {DEVICE_CARD_COPY.desktop.title}
        </div>
        <p className="text-sm text-muted-foreground">
          {DEVICE_CARD_COPY.desktop.description}
        </p>
        {/* EXP-1554: 'All platforms' sits BESIDE Download at every width,
            never truncated (the natives' row): phones take the compact
            12px buttons so both fit a 390px screen. */}
        <div className="flex flex-wrap items-center gap-2 max-md:flex-nowrap">
          <Button size="sm" className={PHONE_COMPACT_BUTTON} asChild>
            <a
              href={desktopDownloadHref(userAgent, touchPoints)}
              target="_blank"
              rel="noreferrer"
            >
              <DownloadIcon className="mr-1.5 size-4 max-md:mr-1 max-md:size-3.5" />
              {DEVICE_CARD_COPY.desktop.action}
            </a>
          </Button>
          <Button size="sm" variant="outline" className={PHONE_COMPACT_BUTTON} asChild>
            <a href={DESKTOP_RELEASES_URL} target="_blank" rel="noreferrer">
              All platforms
            </a>
          </Button>
        </div>
      </section>

      <section className="flex flex-col gap-3">
        <div className="flex items-center gap-2 text-sm font-medium">
          <ServerIcon className="size-4 shrink-0" />
          {DEVICE_CARD_COPY.server.title}
        </div>
        <p className="text-sm text-muted-foreground">
          {DEVICE_CARD_COPY.server.description}
        </p>
        <div className="relative">
          {/* The command: plain mono lines, the copy control trailing (no box). */}
          <pre
            className="py-1.5 pr-10 text-left text-xs break-all whitespace-pre-wrap"
            data-testid="install-snippet"
          >
            {displayedSnippet(origin, minted?.token)}
          </pre>
          <CopyIconButton
            text={buildServerInstallSnippet(origin, minted?.token)}
            onCopied={() => setCopied(true)}
          />
        </div>
        {approved ? (
          <p className="text-sm" data-testid="device-code-approved">
            {DEVICE_SETUP_COPY.approved}
          </p>
        ) : (
          copied && (
            <form
              onSubmit={(event) => void approve(event)}
              className="flex flex-col gap-2"
            >
              <Label htmlFor="add-device-code">
                {DEVICE_SETUP_COPY.codeLabel}
              </Label>
              <div className="flex gap-2">
                <Input
                  id="add-device-code"
                  value={code}
                  onChange={(event) => {
                    setCode(normalizeUserCode(event.target.value))
                    if (codeError) setCodeError(``)
                  }}
                  placeholder={DEVICE_SETUP_COPY.codePlaceholder}
                  maxLength={9}
                  autoComplete="off"
                  spellCheck={false}
                  aria-invalid={codeError ? true : undefined}
                  aria-describedby={codeError ? `add-device-code-error` : undefined}
                  className="font-mono tracking-widest"
                />
                <Button
                  type="submit"
                  disabled={!isCompleteUserCode(code)}
                  pending={codeBusy}
                >
                  {DEVICE_SETUP_COPY.approve}
                </Button>
              </div>
              <FieldError id="add-device-code-error">{codeError}</FieldError>
            </form>
          )
        )}
      </section>

      {/* #EXP-2175 (runner-settings.json `onboarding`): Run CI on this
          computer, per own desktop or server device. */}
      <RunnerOnboarding />
    </div>
  )
}

/**
 * The caller's OWN machines under the onboarding step (EXP-725): the rows
 * the Devices page renders, each offering a "Sign in" pill while an installed
 * agent is signed out there (EXP-862: the shared login dialog is the ONE
 * place a sign-in renders). A machine that registers while the step is open
 * shows up here by itself and turns "Skip for now" into "Continue".
 */
export function OwnDevicesList({
  devices,
}: {
  /** The caller's OWN devices (synced shape); null while loading. */
  devices: readonly SteerDevice[] | null
}) {
  return (
    <div>
      <GlassSectionHeader label={ONBOARDING_COPY.devices.yours} />
      {devices === null ? (
        <SkeletonRows rowHeight={56} dot={false} />
      ) : devices.length === 0 ? (
        // The ×4 onboarding copy (it teaches the first step), drawn as the
        // shared list-size empty state.
        <EmptyState
          size="list"
          icon={OfflineIcon}
          title={ONBOARDING_COPY.devices.none}
        />
      ) : (
        // #EXP-2502: the rows of the host's card, divided by hairlines (no
        // card per device).
        <GlassGroup bare>
          {devices.map((device) => {
            const online = deviceIsOnline(device)
            // The first signed-out agent is what the pill signs in; a
            // device with every agent signed in (or none installed)
            // offers nothing here.
            const signInAgent = deviceUnauthedAgentIds(device)[0]
            const KindIcon = getDeviceIcon(device)
            // EXP-1196: a device that reports a doctor shows its readiness
            // block collapsed to the rows that need something (each with its
            // one action) instead of the bare Sign in pill.
            const hasDoctor = Boolean(device.doctor)
            return (
              <div
                key={device.deviceId}
                className={hasDoctor ? `flex flex-col items-stretch gap-1 py-3` : `flex items-center gap-3 py-3`}
              >
                <div className="flex min-w-0 items-center gap-3">
                  <KindIcon className="size-4 shrink-0 text-foreground/70" />
                  <div className="min-w-0 flex-1">
                    <div className="min-w-0 truncate text-sm font-medium">
                      {device.deviceLabel || device.deviceId}
                    </div>
                    <DeviceStatusLine
                      online={online}
                      lastSeenAt={device.lastSeenAt}
                      deviceId={device.deviceId}
                      signedOut={device.signedOut}
                    />
                  </div>
                  {!hasDoctor && signInAgent && (
                    <Pill
                      mode="action"
                      onClick={() =>
                        requestAgentLogin({ device, agent: signInAgent })
                      }
                    >
                      <SignInIcon className="size-3" />
                      Sign in
                    </Pill>
                  )}
                </div>
                {hasDoctor && (
                  <DeviceReadinessBlock device={device} problemsOnly className="-mb-3" />
                )}
              </div>
            )
          })}
        </GlassGroup>
      )}
    </div>
  )
}
