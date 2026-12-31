import type { ReactNode } from "react"
import { DeviceCard } from "@/components/my-machines"
import { DeviceHeading } from "@/components/devices/device-page"
import { DeviceSignedOutAlert } from "@/components/devices/device-signed-out"
import { CloudResetButton } from "@/components/devices/cloud-device"
import { CLOUD_SPECIMEN } from "@exp/domain-contract/cloud-device"
import type { SteerDevice } from "@/lib/steer-devices"

// #EXP-2873 (devices-list.json `signedOut`): the specimen board of a device
// whose sign-in was ended: its page's top by kind, and its card.

const NOW = new Date(`2026-12-29T12:00:00Z`)
const device = (over: Partial<SteerDevice>): SteerDevice => ({
  deviceId: over.deviceLabel ?? ``,
  deviceLabel: ``,
  kind: `server`,
  agents: [`claude`],
  registered: true,
  online: false,
  signedOut: true,
  sandbox: true,
  agentAccounts: { claude: { profiles: [{ id: `a`, email: `anna@example.com`, active: true, health: `ok` }] } } as unknown as SteerDevice[`agentAccounts`],
  version: `0.14.226`,
  lastSeenAt: `2026-12-29T11:00:00Z`,
  ...over,
})
const SERVER = device({ deviceLabel: `Build server` })
const LAPTOP = device({ deviceLabel: `Laptop`, kind: `desktop` })
const TEAM = device({ deviceLabel: `Team server`, owner: { id: `other`, name: `Mia Berg` } })

/** DEV-ONLY `?dev=device-signed-out` (the view catalog's `device-signed-out`). */
export function DeviceSignedOutSpecimen() {
  const page = (of: SteerDevice, kind: string): ReactNode => (
    <div className="flex min-w-0 flex-col gap-4">
      <DeviceHeading device={of} latestVersions={null} cloud={kind === `cloud`} />
      <DeviceSignedOutAlert
        kind={kind}
        origin="https://app.exponential.at"
        action={kind === `cloud` ? <CloudResetButton view={CLOUD_SPECIMEN.page!} /> : undefined}
      />
    </div>
  )
  return (
    <div data-testid="device-signed-out-specimen" className="mx-auto flex max-w-3xl flex-col gap-10">
      {page(SERVER, `server`)}
      {page(LAPTOP, `desktop`)}
      {page(device({ deviceLabel: `Cloud device` }), `cloud`)}
      <div className="grid grid-cols-1 items-start gap-3 md:grid-cols-2">
        <DeviceCard device={SERVER} now={NOW} latestVersions={null} onSettings={() => {}} />
        <DeviceCard device={TEAM} now={NOW} latestVersions={null} readOnly />
      </div>
    </div>
  )
}
