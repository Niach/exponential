import { Meter } from "@exp/ui"

// The Storage settings page's usage meter and its one size vocabulary.

// #EXP-2251: paid storage comes later; the meter's line says so (desktop
// `settings/storage.rs` prints the same sentence).
export const STORAGE_MORE_SOON = `Need more storage? Coming soon.`
export function formatStorage(mb: number): string {
  if (mb >= 1024) return `${(mb / 1024).toFixed(1).replace(/\.0$/, ``)} GB`
  return `${Math.round(mb)} MB`
}

export function UsageBar({
  label,
  current,
  max,
  formatValue,
}: {
  label: string
  current: number
  max: number
  formatValue?: (n: number) => string
}) {
  const percent = max === Infinity ? 0 : Math.round((current / max) * 100)
  const fmt = formatValue ?? ((n: number) => String(n))
  const display =
    max === Infinity ? `${fmt(current)} / unlimited` : `${fmt(current)} / ${fmt(max)}`

  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between text-sm">
        <span className="text-muted-foreground">{label}</span>
        <span className="font-medium">{display}</span>
      </div>
      {max !== Infinity && <Meter value={Math.min(percent, 100)} tone={percent >= 95 ? `danger` : percent >= 75 ? `warning` : `normal`} />}
    </div>
  )
}
