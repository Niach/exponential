// #EXP-2785: what a team's storage is made of, and when its owners hear
// about it. Client-safe (no db import): `billing.ts` sums the parts and
// warns, Settings → Storage and the walls read the same words.

/** One repository's share: its live packs (plus uploads in flight) and its
 *  kept backup bundles (`git-store.ts` BUNDLES_KEPT), apart. */
export interface StorageRepoUsage {
  repositoryId: string
  fullName: string
  packBytes: number
  bundleBytes: number
  bundles: number
}

/** Everything `getTeamUsage` sums, by kind. */
export interface StorageBreakdown {
  attachmentsBytes: number
  ciLogsBytes: number
  /** Biggest first. */
  repos: StorageRepoUsage[]
}

/** The share of the budget at which owners are warned; 100 = refused. */
export const STORAGE_WARN_LEVELS = [80, 95] as const
export type StorageWarnLevel = 0 | 80 | 95 | 100

const MB = 1024 * 1024

export function storageBreakdownBytes(storage: StorageBreakdown): number {
  return storage.attachmentsBytes + storage.ciLogsBytes + storage.repos.reduce((sum, repo) => sum + repo.packBytes + repo.bundleBytes, 0)
}

/** The highest level `usedMb` of `limitMb` reached (never 100: that is the refusal's). */
export function storageWarningLevel(usedMb: number, limitMb: number): StorageWarnLevel {
  if (!Number.isFinite(limitMb) || limitMb <= 0) return 0
  const pct = (usedMb / limitMb) * 100
  return ([...STORAGE_WARN_LEVELS].reverse().find((level) => pct >= level) ?? 0) as StorageWarnLevel
}

/** What a new level does to the stored one (`teams.storage_warned_pct`):
 *  a higher level warns once and is kept; a lower one (files deleted, a
 *  bigger budget) is kept quietly, so the next crossing warns again. */
export function nextStorageWarning(previous: number, level: StorageWarnLevel): { store: StorageWarnLevel; notify: boolean } {
  if (level > previous) return { store: level, notify: true }
  return { store: level, notify: false }
}

export function formatStorageBytes(bytes: number): string {
  const mb = bytes / MB
  return mb >= 1024 ? `${Math.round((mb / 1024) * 10) / 10} GB` : `${Math.round(mb * 10) / 10} MB`
}

/** The parts, biggest first, named: "repositories 6 GB (backup bundles
 *  4.4 GB, packs 1.6 GB; biggest exponential/exponential 4.5 GB),
 *  attachments 3.7 GB, CI logs 983 MB". Empty parts are left out. */
export function storagePartsLine(storage: StorageBreakdown): string {
  const bundleBytes = storage.repos.reduce((sum, repo) => sum + repo.bundleBytes, 0)
  const packBytes = storage.repos.reduce((sum, repo) => sum + repo.packBytes, 0)
  const repoBytes = bundleBytes + packBytes
  const biggest = storage.repos
    .filter((repo) => repo.packBytes + repo.bundleBytes > 0)
    .slice(0, 2)
    .map((repo) => `${repo.fullName} ${formatStorageBytes(repo.packBytes + repo.bundleBytes)}`)
  const repoDetail = [
    [bundleBytes > 0 ? `backup bundles ${formatStorageBytes(bundleBytes)}` : ``, packBytes > 0 ? `packs ${formatStorageBytes(packBytes)}` : ``]
      .filter(Boolean)
      .join(`, `),
    biggest.length > 0 ? `biggest ${biggest.join(`, `)}` : ``,
  ]
    .filter(Boolean)
    .join(`; `)
  const parts: [number, string][] = [
    [repoBytes, `repositories ${formatStorageBytes(repoBytes)}${repoDetail ? ` (${repoDetail})` : ``}`],
    [storage.attachmentsBytes, `attachments ${formatStorageBytes(storage.attachmentsBytes)}`],
    [storage.ciLogsBytes, `CI logs ${formatStorageBytes(storage.ciLogsBytes)}`],
  ]
  return parts
    .filter(([bytes]) => bytes > 0)
    .sort((a, b) => b[0] - a[0])
    .map(([, text]) => text)
    .join(`, `)
}

/** The owners' notification at a level, and the line a session reads in
 *  its tool results (`pr open`). */
export function storageWarningText(args: {
  teamName: string
  level: Exclude<StorageWarnLevel, 0>
  usedMb: number
  limitMb: number
  storage: StorageBreakdown
}): { title: string; body: string } {
  const use = `${formatStorageBytes(args.usedMb * MB)} of ${formatStorageBytes(args.limitMb * MB)}`
  const parts = storagePartsLine(args.storage)
  const title =
    args.level === 100
      ? `${args.teamName} reached its storage limit (${use}): uploads, pushes and CI logs are refused`
      : `${args.teamName} uses ${Math.floor((args.usedMb / args.limitMb) * 100)}% of its storage (${use})`
  const body = [
    parts ? `Biggest parts: ${parts}.` : ``,
    args.level === 100 ? `` : `At the limit, uploads, git pushes and CI logs are refused.`,
    `An owner frees space in Settings → Storage.`,
  ]
    .filter(Boolean)
    .join(` `)
  return { title, body }
}
