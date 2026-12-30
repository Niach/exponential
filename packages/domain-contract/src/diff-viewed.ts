// #EXP-2975: a person's private viewed marks on a pull request's files. The
// spec is `fixtures/diff/viewed.json`; mirrors: desktop `domain::diff_viewed`,
// iOS `DiffViewed.swift`, Android `DiffViewed.kt`.

import contractJson from "../contract.json" with { type: "json" }

const copy = (
  contractJson as unknown as {
    diffUi: Record<`viewed` | `viewedNext` | `viewedProgress` | `viewedCount` | `filePosition`, string>
  }
).diffUi

export interface ViewedFile {
  /** `viewKey` of `pullRequests.files`; null = it can't be marked. */
  key: string | null
  viewed: boolean
}

/** Each file's state: the reader's mark still on its way, else the row's. */
export function resolveViewed(
  files: readonly ViewedFile[],
  overrides: Readonly<Record<string, boolean>>
): boolean[] {
  return files.map((file) => file.key !== null && (overrides[file.key] ?? file.viewed))
}

const countOf = (viewed: readonly boolean[]) => viewed.filter(Boolean).length

export function viewedLabel(viewed: readonly boolean[], complete: boolean): string {
  return (complete ? copy.viewedProgress : copy.viewedCount)
    .replace(`{n}`, String(countOf(viewed)))
    .replace(`{total}`, String(viewed.length))
}

export function allViewed(viewed: readonly boolean[], complete: boolean): boolean {
  return complete && viewed.length > 0 && countOf(viewed) === viewed.length
}

/** The first unread file after `from`, wrapping round, never `from` itself. */
export function nextUnread(viewed: readonly boolean[], from: number | null): number | null {
  const start = from === null ? 0 : from + 1
  for (let step = 0; step < viewed.length; step++) {
    const index = (start + step) % viewed.length
    if (index !== from && !viewed[index]) return index
  }
  return null
}

/** The button under the file `from`. */
export function viewedAction(viewed: readonly boolean[], from: number | null): string {
  return nextUnread(viewed, from) === null ? copy.viewed : copy.viewedNext
}

/** Where the page opens: the first unread file once some file is viewed. */
export function resumeFile(viewed: readonly boolean[]): number | null {
  return viewed.includes(true) ? nextUnread(viewed, null) : null
}

/** `2 of 3`: a card's place in the list. */
export function filePosition(index: number, total: number): string {
  return copy.filePosition.replace(`{n}`, String(index + 1)).replace(`{total}`, String(total))
}
