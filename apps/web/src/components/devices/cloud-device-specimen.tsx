import { conceptIcon, GlassCard, HeaderAction, MenuPanel } from "@exp/ui"
import { CLOUD_DEVICE_COPY as COPY, CLOUD_SPECIMEN, type CloudDeviceView } from "@exp/domain-contract/cloud-device"
import cloudDeviceFixture from "@exp/domain-contract/fixtures/cloud-device.json" with { type: "json" }
import { SIDEBAR_TREE_COPY } from "@exp/domain-contract/sidebar-tree"
import {
  CloudDeviceBadges,
  CloudDeviceCard,
  CloudDeviceSourceProvider,
  CloudDeviceUsage,
  CloudLimitAlert,
  cloudMenuEntries,
  type CloudDeviceSource,
} from "@/components/devices/cloud-device"

// The cloud device specimen board: its own module, it reads the fixture's
// case names; the cloud device UI reads only the runtime slice (#EXP-2422).

const CloudIcon = conceptIcon(`ui-cloud`)
const SettingsIcon = conceptIcon(`nav-settings`)

// ── the specimen ────────────────────────────────────────────────────────

const SPECIMEN_SOURCE: CloudDeviceSource = {
  mine: null,
  view: (id) => (id === `starterRemote` ? null : (CLOUD_SPECIMEN[id as Exclude<keyof typeof CLOUD_SPECIMEN, `starterRemote`>] ?? null)),
  machine: (id) => (id === `starterRemote` ? null : (CLOUD_SPECIMEN[id as Exclude<keyof typeof CLOUD_SPECIMEN, `starterRemote`>] ?? null)),
  enabled: true,
  act: async () => {
    throw new Error(COPY.title)
  },
}

/** The device page's top for a view: the heading, the Alert, Usage. */
function SpecimenPage({ view, menuOpen }: { view: CloudDeviceView; menuOpen?: boolean }) {
  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div className="flex min-w-0 items-center gap-3">
        <CloudIcon aria-hidden className="size-6 shrink-0 text-muted-foreground" />
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1">
          <h1 className="min-w-0 truncate text-2xl font-bold">{COPY.title}</h1>
          <CloudDeviceBadges view={view} />
          <span className="shrink-0 text-xs text-muted-foreground">v0.14.22</span>
        </div>
        <HeaderAction aria-label={SIDEBAR_TREE_COPY.deviceSettings}>
          <SettingsIcon />
        </HeaderAction>
      </div>
      {menuOpen && (
        <div className="flex justify-end">
          <MenuPanel className="w-[14rem]" entries={cloudMenuEntries(view, () => {}, () => {})} />
        </div>
      )}
      <CloudLimitAlert view={view} />
      <CloudDeviceUsage view={view} />
    </div>
  )
}

/** DEV-ONLY `?dev=cloud-device` (the view catalog's `cloud-device`): the
 *  fixture's `specimen` views through the seam — the create, progress and
 *  queued cards, the device page with its menu, the limit. */
export function CloudDeviceSpecimen() {
  const s = CLOUD_SPECIMEN
  const caption = (text: string) => <p className="px-1 pb-1 text-xs text-muted-foreground">{text}</p>
  // #EXP-2502: the cloud section has no frame of its own; here each sits in
  // the card that hosts it (the onboarding step card, the Add device dialog).
  const host = (node: React.ReactNode) => <GlassCard className="p-4">{node}</GlassCard>
  return (
    <CloudDeviceSourceProvider source={SPECIMEN_SOURCE}>
      <div
        data-testid="cloud-device-specimen"
        className="mx-auto grid max-w-7xl grid-cols-1 gap-6 md:grid-cols-2 xl:grid-cols-[1fr_1fr_1.4fr]"
      >
        <div className="flex min-w-0 flex-col gap-2">
          {caption(cloudDeviceFixture.cardCases[0]!.name)}
          {host(<CloudDeviceCard view={s.create} />)}
          {/* #EXP-2372: the first prompt once the starter repository cloned. */}
          {caption(cloudDeviceFixture.cardCases.find((c) => c.expected === `firstPrompt`)?.name ?? ``)}
          {host(<CloudDeviceCard view={s.firstPrompt} starter={{ remote: s.starterRemote }} />)}
        </div>
        <div className="flex min-w-0 flex-col gap-2">
          {caption(cloudDeviceFixture.progressCases.find((c) => c.queued)?.name ?? ``)}
          {host(<CloudDeviceCard view={s.queued} />)}
          {caption(cloudDeviceFixture.progressCases.find((c) => c.step === s.progress?.step && !c.queued)?.name ?? ``)}
          {host(<CloudDeviceCard view={s.progress} />)}
          {caption(
            cloudDeviceFixture.progressCases.find((c) => c.state === `running` && c.step === s.cloning?.step)?.name ?? ``
          )}
          {host(<CloudDeviceCard view={s.cloning} />)}
        </div>
        <div className="flex min-w-0 flex-col gap-6 md:col-span-2 xl:col-span-1">
          {s.page && <SpecimenPage view={s.page} menuOpen />}
          {s.limit && <SpecimenPage view={s.limit} />}
          {s.limit && (
            <div className="flex min-w-0 flex-col gap-2" data-testid="cloud-device-specimen-session">
              {caption(cloudDeviceFixture.sessionAlertCases.find((c) => c.expected.alert === `cloud`)?.name ?? ``)}
              <CloudLimitAlert view={s.limit} session={null} />
            </div>
          )}
        </div>
      </div>
    </CloudDeviceSourceProvider>
  )
}
