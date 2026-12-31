import { useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import { AddAccountDialog } from "@/components/add-account-dialog"
import { conceptIcon, DeviceReadiness, getDeviceIcon, HeaderAction, HeaderBack, Separator, SkeletonRows } from "@exp/ui"
import type { DeviceModels } from "@exp/domain-contract/device-models"
import { DeviceModelsSection } from "@/components/devices/device-models-section"
import { SIDEBAR_TREE_COPY } from "@exp/domain-contract/sidebar-tree"
import { DEVICES_LIST_COPY, deviceSignedOutLine } from "@exp/domain-contract/devices-list"
import { deviceIsPhone, deviceLatestVersion, deviceIsMine, deviceIsOnline, deviceUpdateAvailable, type SteerDevice } from "@/lib/steer-devices"
import { useNow } from "@/hooks/use-now"
import { usePageTitle, pageTitle } from "@/lib/page-title"
import { DeviceStatusLine } from "@/components/device-setup"
import { DeviceSignedOutAlert } from "@/components/devices/device-signed-out"
import { DeviceSettingsBody } from "@/components/device-settings-dialog"
import { Empty } from "@/components/empty"
import { PageHeading, pageFrameClass } from "@/components/page-frame"
import { DeviceAccountsSection } from "@/components/devices/device-accounts-section"
import { DeviceRunningSection } from "@/components/devices/device-running-section"
import { TeamOwnerSpaces } from "@/components/devices/member-spaces"
import { DeviceSandboxBadge, DeviceSandboxSection, deviceSandboxOn } from "@/components/devices/device-sandbox"
import { DeviceSaturatedBadge } from "@/components/devices/device-lanes"
import { useTeamMemberships } from "@/hooks/use-team-data"
import { useDevicePage } from "@/components/devices/use-device-page"
import {
  CloudDeviceBadges,
  CloudDeviceMenu,
  CloudDeviceUsage,
  CloudLimitAlert,
  CloudResetButton,
  useCloudDeviceSource,
} from "@/components/devices/cloud-device"

// #EXP-2027 (sidebar-tree.json DEVICES): a device row opens its DETAIL page
// (the header, the logins with their limits, the sessions running on it
// across the viewer's teams); its gear opens the SETTINGS page (the Device
// settings dialog's body as a page). Team-less pages of web md+.

const SettingsIcon = conceptIcon(`nav-settings`)

const PAGE_FRAME = pageFrameClass()

/** The device's label (the id when it never named itself). */
const deviceName = (device: SteerDevice) => device.deviceLabel || device.deviceId

export function DeviceHeading({
  device,
  latestVersions,
  leading,
  trailing,
  badges,
  cloud = false,
}: {
  device: SteerDevice
  /** A cloud device (its cloud_devices row names this devices row). */
  cloud?: boolean
  latestVersions: { desktop: string | null; cli: string | null } | null
  leading?: React.ReactNode
  trailing?: React.ReactNode
  /** #EXP-2369: a cloud device's tier + state badges (they replace the
   *  online line: a cloud device is Suspended, never Offline). */
  badges?: React.ReactNode
}) {
  const DeviceIcon = getDeviceIcon({ icon: device.icon, kind: cloud ? `cloud` : device.kind })
  const latest = deviceLatestVersion(device.kind, latestVersions)
  const outdated = deviceIsMine(device) && deviceUpdateAvailable(device.version, latest)
  return (
    <PageHeading
      icon={DeviceIcon}
      title={deviceName(device)}
      leading={leading}
      meta={
        <>
          {badges}
          {device.version && (
            <span
              className={`shrink-0 text-xs ${outdated ? `text-yellow-400` : `text-muted-foreground`}`}
              title={outdated && latest ? `Update available: ${latest}` : undefined}
            >
              v{device.version}
            </span>
          )}
          {!badges && (
            <div className="shrink-0">
              <DeviceStatusLine online={deviceIsOnline(device)} lastSeenAt={device.lastSeenAt} signedOut={device.signedOut} mine={deviceIsMine(device)} />
            </div>
          )}
          {/* #EXP-2231: THE sandbox badge of a shared device. */}
          {!device.signedOut && <DeviceSandboxBadge device={device} />}
          {/* #EXP-2582: THE Saturated badge (devices-list.json `saturated`):
              md+ has no device cards, this header stands for one. */}
          <DeviceSaturatedBadge online={deviceIsOnline(device)} doctor={device.doctor} />
        </>
      }
      trailing={trailing}
    />
  )
}

/** `/devices/$deviceId`: the device's detail page. */
export function DeviceDetailPage({ deviceId, userId }: { deviceId: string; userId: string }) {
  const navigate = useNavigate()
  const page = useDevicePage(deviceId, userId)
  const { memberships } = useTeamMemberships(userId)
  const owned = new Set(memberships.filter((row) => row.role === `owner`).map((row) => row.teamId))
  const now = useNow(30_000)
  const cloudSource = useCloudDeviceSource()
  // #EXP-2369: the limit Alert's `Use own account` = the add-account flow.
  const [addingAccount, setAddingAccount] = useState(false)
  const device = page.device
  usePageTitle(device ? pageTitle(deviceName(device)) : undefined)
  if (!device) return <DeviceMissing ready={page.ready} />
  // #EXP-2369: a cloud device's view through THE seam: THE source of truth
  // is the cloud_devices row naming this devices row (`device_row_id`).
  const cloud = device.rowId ? cloudSource.view(device.rowId) : null
  const openSettings = () => void navigate({ to: `/devices/$deviceId/settings`, params: { deviceId } })
  return (
    <div className={PAGE_FRAME} data-testid="device-page">
      <DeviceHeading
        device={device}
        latestVersions={page.latestVersions}
        cloud={cloud !== null}
        badges={cloud ? <CloudDeviceBadges view={cloud} signedOut={deviceSignedOutLine(device.signedOut === true, page.mine)} /> : undefined}
        trailing={
          cloud && page.mine ? (
            <CloudDeviceMenu view={cloud} onSettings={openSettings} />
          ) : page.mine && device.registered ? (
            <HeaderAction
              aria-label={SIDEBAR_TREE_COPY.deviceSettings}
              title={SIDEBAR_TREE_COPY.deviceSettings}
              onClick={() => void navigate({ to: `/devices/$deviceId/settings`, params: { deviceId } })}
              data-testid="device-page-settings"
            >
              <SettingsIcon />
            </HeaderAction>
          ) : undefined
        }
      />
      {page.mine && device.signedOut && <DeviceSignedOutAlert kind={cloud ? `cloud` : (device.kind ?? `desktop`)} action={cloud ? <CloudResetButton view={cloud} /> : undefined} />}
      {cloud && <CloudLimitAlert view={cloud} onOwnAccount={page.mine ? () => setAddingAccount(true) : undefined} />}
      {cloud && <CloudDeviceUsage view={cloud} />}
      {/* A teammate's shared server shows its logins read-only, as the old
          Team devices card did. #EXP-2746 (phone-runner.json): a phone has
          no logins; its doctor item (This phone) and its Models block,
          read-only (the phone downloads), stand in. */}
      {deviceIsPhone(device) ? (
        <>
          <DeviceReadiness doctor={device.doctor ?? null} remote onAction={() => {}} />
          <DeviceModelsSection
            device={{ deviceId: device.deviceId, label: deviceName(device), caps: device.caps ?? null, models: (device.models ?? null) as DeviceModels | null }}
            owner={false}
            online={deviceIsOnline(device)}
          />
        </>
      ) : (
        <DeviceAccountsSection device={device} now={now} latestVersions={page.latestVersions} />
      )}
      {/* #EXP-2161: a team owner's off switch on a device they do not own. */}
      {!page.mine && <TeamOwnerSpaces device={device} ownedTeams={page.teams.filter((team) => owned.has(team.id))} />}
      {/* #EXP-2231 (device-sandbox.json toggleCases): an owner of a team the
          device is shared with may turn the sandbox ON, never off. */}
      {!page.mine && !deviceSandboxOn(device) && (device.sharedTeamIds ?? []).some((id) => owned.has(id)) && (
        <DeviceSandboxSection deviceId={device.deviceId} rowId={device.rowId} device={device} owner={false} teamOwner />
      )}
      <DeviceRunningSection deviceId={device.deviceId} teams={page.teams} />
      {cloud && <AddAccountDialog open={addingAccount} onOpenChange={setAddingAccount} device={device} />}
    </div>
  )
}

/** `/devices/$deviceId/settings`: the Device settings dialog's body as a
 *  page, the viewer's own machines only. */
export function DeviceSettingsPage({ deviceId, userId }: { deviceId: string; userId: string }) {
  const navigate = useNavigate()
  const page = useDevicePage(deviceId, userId)
  const device = page.device
  usePageTitle(device ? pageTitle(DEVICES_LIST_COPY.settings, deviceName(device)) : undefined)
  if (!device || !page.mine) return <DeviceMissing ready={page.ready} />
  const back = () => void navigate({ to: `/devices/$deviceId`, params: { deviceId } })
  return (
    <div className={PAGE_FRAME} data-testid="device-settings-page">
      <DeviceHeading
        device={device}
        latestVersions={page.latestVersions}
        leading={
          <HeaderBack label={deviceName(device)} onClick={back} data-testid="device-settings-back" />
        }
      />
      <Separator />
      <DeviceSettingsBody
        device={device}
        latestVersions={page.latestVersions}
        onChanged={page.refresh}
        // The device is gone: so are its pages.
        onRemoved={() => void navigate({ to: `/home`, replace: true })}
        className="flex flex-col gap-2"
      />
    </div>
  )
}

/** Loading = the header + rows skeleton; a device the viewer cannot see =
 *  the devices empty state. */
function DeviceMissing({ ready }: { ready: boolean }) {
  return (
    <div className={PAGE_FRAME}>
      {ready ? <Empty id="devices" size="page" /> : <SkeletonRows rowHeight={52} />}
    </div>
  )
}

/** #EXP-2549 (settings-nav.json `dialog`, group `devices`): one of the
 *  viewer's own devices as a page of the settings dialog: the device
 *  settings body under the dialog's head (the device's name). */
export function DeviceSettingsPane({ deviceId, userId, onRemoved }: { deviceId: string; userId: string; onRemoved: () => void }) {
  const page = useDevicePage(deviceId, userId)
  const device = page.device
  if (!device || !page.mine) return page.ready ? <Empty id="devices" size="list" /> : <SkeletonRows rowHeight={52} />
  return (
    <div data-testid="device-settings-page">
      <DeviceSettingsBody
        device={device}
        latestVersions={page.latestVersions}
        onChanged={page.refresh}
        onRemoved={onRemoved}
        className="flex flex-col gap-2"
      />
    </div>
  )
}
