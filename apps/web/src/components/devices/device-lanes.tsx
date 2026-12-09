import { useEffect, useMemo, useState } from "react"
import type { NestedNode } from "@exponential_app/eui"
import {
  DEVICE_LANES,
  deviceLaneRows,
  deviceSaturatedBadge,
  type DeviceLaneEntry,
} from "@exp/domain-contract/devices-list"
import { CiSurface } from "@/components/ci/ci-surface"
import { CatalogBadge } from "@/components/devices/device-sandbox"

// #EXP-2582 (fixtures/devices-list.json `saturated`, `lanes`): THE Saturated
// badge of a device card and THE Lanes section of a device's settings, both
// catalog components; the rows come from the fixture-locked reference.

type DoctorLike = { items?: Array<{ key?: string }>; lanes?: unknown } | null | undefined

function doctorKeys(doctor: DoctorLike): string[] {
  return (doctor?.items ?? []).flatMap((item) => (typeof item?.key === `string` ? [item.key] : []))
}

/** `doctor.lanes`, lenient: an unreadable entry is dropped; none = null. */
export function doctorLanes(doctor: DoctorLike): DeviceLaneEntry[] | null {
  if (!Array.isArray(doctor?.lanes)) return null
  return doctor.lanes.filter(
    (entry): entry is DeviceLaneEntry =>
      typeof entry === `object` && entry !== null && typeof entry.class === `string` && typeof entry.state === `string`
  )
}

export function DeviceSaturatedBadge({ online, doctor }: { online: boolean; doctor: unknown }) {
  const badge = deviceSaturatedBadge(online, doctorKeys(doctor as DoctorLike))
  if (!badge) return null
  return <CatalogBadge data-testid="device-saturated-badge" text={badge.text} icon={badge.icon} variant={badge.variant} />
}

/** The Lanes section's document (null = no section). */
export function deviceLanesTree(lanes: DeviceLaneEntry[] | null, now: number): NestedNode | null {
  if (!lanes) return null
  const { count, rows } = deviceLaneRows(lanes, now)
  return {
    id: `lanes`,
    component: `Section`,
    props: { title: DEVICE_LANES.copy.title, count },
    children: rows.map((row, index) => {
      const id = `lanes_row_${index}`
      return {
        id,
        component: `Row`,
        props: { title: row.title, subtitle: row.subtitle, icon: row.icon, ...(row.meta ? { meta: row.meta } : {}) },
        ...(row.badge
          ? { slots: { trailing: { id: `${id}_badge`, component: `Badge`, props: { text: row.badge.text, variant: row.badge.variant } } } }
          : {}),
      }
    }),
  }
}

/** How often the elapsed times move while the section shows. */
const TICK_MS = 10_000

export function DeviceLanesSection({ doctor }: { doctor: unknown }) {
  const lanes = useMemo(() => doctorLanes(doctor as DoctorLike), [doctor])
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!lanes) return
    const timer = setInterval(() => setNow(Date.now()), TICK_MS)
    return () => clearInterval(timer)
  }, [lanes])
  const tree = useMemo(() => deviceLanesTree(lanes, now), [lanes, now])
  if (!tree) return null
  return (
    <div data-testid="device-lanes-section" className="w-full min-w-0">
      <CiSurface surfaceId="device-lanes" tree={tree} />
    </div>
  )
}
