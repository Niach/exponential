// #EXP-2366: where a cloud device's VM goes. FIRST-FIT: the hosts in name
// order, the first one with room takes it; room = under its VM cap, the RAM
// of its booted VMs plus this one within its RAM, then every placed disk
// plus this one within its disk (a suspended VM keeps its disk, not its
// RAM). Pure: the scheduler and `hostHasRoom` (the actions' capacity check)
// pass the fleet in.
import { CLOUD_TIERS, type CloudState, type CloudTier } from "@exp/domain-contract/cloud-device"

export type PlacementHost = {
  id: string
  name: string
  capacity: { vcpu: number; ramMb: number; diskGb: number } | null
  maxVms: number
}
export type PlacedVm = { hostId: string | null; tier: string; state: string }

/** States whose VM holds RAM on its host (booted or booting). */
export const LIVE_ON_HOST: CloudState[] = [`creating`, `running`, `resetting`]

const tierOf = (tier: string) => CLOUD_TIERS[tier as CloudTier] ?? CLOUD_TIERS.s

export function hostLoad(host: PlacementHost, placed: readonly PlacedVm[]): { vms: number; ramMb: number; diskGb: number } {
  let vms = 0
  let ramMb = 0
  let diskGb = 0
  for (const p of placed) {
    if (p.hostId !== host.id || p.state === `deleted`) continue
    const t = tierOf(p.tier)
    vms += 1
    diskGb += t.diskGb
    if (LIVE_ON_HOST.includes(p.state as CloudState)) ramMb += t.ramGb * 1024
  }
  return { vms, ramMb, diskGb }
}

export function fits(host: PlacementHost, placed: readonly PlacedVm[], tier: CloudTier): boolean {
  if (!host.capacity) return false
  const load = hostLoad(host, placed)
  const want = tierOf(tier)
  if (load.vms + 1 > host.maxVms) return false
  if (load.ramMb + want.ramGb * 1024 > host.capacity.ramMb) return false
  return load.diskGb + want.diskGb <= host.capacity.diskGb
}

/** The first host (by name) with room for one more VM of `tier`, or null. */
export function firstFit(hosts: readonly PlacementHost[], placed: readonly PlacedVm[], tier: CloudTier): PlacementHost | null {
  const ordered = [...hosts].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
  return ordered.find((host) => fits(host, placed, tier)) ?? null
}

/** Share of the fleet's RAM the booted VMs hold (the capacity alert). */
export function fleetRam(hosts: readonly PlacementHost[], placed: readonly PlacedVm[]): { usedMb: number; totalMb: number; fraction: number } {
  let usedMb = 0
  let totalMb = 0
  for (const host of hosts) {
    if (!host.capacity) continue
    totalMb += host.capacity.ramMb
    usedMb += hostLoad(host, placed).ramMb
  }
  return { usedMb, totalMb, fraction: totalMb === 0 ? 0 : usedMb / totalMb }
}

/** The capacity alert's threshold (plan: 80 % of the fleet's RAM). */
export const CAPACITY_ALERT_FRACTION = 0.8
