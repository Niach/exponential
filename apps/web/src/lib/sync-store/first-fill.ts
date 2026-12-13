// #EXP-2422: THE FIRST FILL (account.ts) syncs every chrome collection over
// the network, all at once and sharing the link. With a big team the
// sessions and pull requests alone are ~20 MB decoded (#EXP-2744), so a
// page that shows neither waited for them: on a phone (slow 4G, CPU ×4) a
// board's issues came in last, beside them, ~3 s later than with one
// bundle; a chat's transcript waited for the issues and pull requests. A
// first fill on such a page starts the bulky collections it does not show
// once its own are ready (or `maxMs` at most); a restore from disk and every
// other page start everything at once, as before.

type Startable = { preload: () => Promise<void> }

const start = (collection: Startable) => void collection.preload().catch(() => undefined)

/** Starts `all` but `held`; `held` once every one of `first` is ready, or
 *  after `maxMs`, whichever comes first. */
export function startFirstFill(all: readonly Startable[], held: readonly Startable[], first: readonly Startable[], maxMs: number): void {
  const later = new Set(held)
  for (const collection of all) if (!later.has(collection)) start(collection)
  if (later.size === 0) return
  let started = false
  const startHeld = () => {
    if (started) return
    started = true
    for (const collection of held) start(collection)
  }
  void Promise.all(first.map((collection) => collection.preload())).then(startHeld, startHeld)
  setTimeout(startHeld, maxMs)
}

/** A board or one of its issues: the page shows issues, not sessions or pull
 *  requests. */
export function isBoardPath(pathname: string): boolean {
  return /^\/t\/[^/]+\/boards\/[^/]+(?:\/|$)/.test(pathname)
}

/** A chat: the page shows its session, not issues or pull requests. */
export function isChatPath(pathname: string): boolean {
  return /^\/t\/[^/]+\/sessions\/[^/]+(?:\/|$)/.test(pathname)
}
