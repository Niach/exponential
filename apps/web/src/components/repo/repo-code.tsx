import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import { toast } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"
import {
  CODE_VIEW_COPY,
  CODE_VIEW_EVENTS,
  baseName,
  codeCommitsTree,
  codeHref,
  codeViewScreen,
  parentPath,
  parseCodeSplat,
  type CodeRoute,
  type CodeRouteKind,
  type CodeViewInput,
  type CodeViewScreen,
} from "@/lib/code-view"
import type { CodeBlame, CodeBlob, CodeFiles, CodeLastCommits, CodeLog, CodeRefs, CodeTree } from "@/lib/ecode/code-types"

// #EXP-2227 (fixtures/code-view.json): the repo page's Code and Commits
// tabs on the web. code-view.ts builds the trees; this file loads their data
// (tRPC `repositories.*` code reads), keeps the route in the URL (GitHub's
// `tree/…`, `blob/…#L…`, `blame/…`, `find/…`, `commits/…`) and maps the
// events and the keys (`t`, `y`, `b`, Esc).

export interface CodeRepo {
  id: string
  fullName: string
  provider: string | null
  defaultBranch: string
  remoteUrl?: string | null
}

/** The clone URL the Clone button copies. */
export function cloneUrlOf(repo: CodeRepo, teamSlug: string): string {
  if (repo.remoteUrl) return repo.remoteUrl
  if (repo.provider === `ecode`) return `exp://${teamSlug}/${baseName(repo.fullName)}`
  return `https://github.com/${repo.fullName}.git`
}

/** The repo's refs, loaded once per repo (null while loading). */
export function useCodeRefs(repositoryId: string | null): CodeRefs | null {
  const [refs, setRefs] = useState<{ id: string; refs: CodeRefs } | null>(null)
  useEffect(() => {
    if (!repositoryId) return
    let live = true
    trpc.repositories.refs
      .query({ repositoryId }, SKIP_ERROR_TOAST)
      .then((next) => live && setRefs({ id: repositoryId, refs: next }))
      .catch((err: unknown) => {
        if (!live) return
        setRefs({ id: repositoryId, refs: { defaultBranch: null, refs: [] } })
        failedAction(`load`, `the branches`, err)
      })
    return () => {
      live = false
    }
  }, [repositoryId])
  return refs && refs.id === repositoryId ? refs.refs : null
}

/** One read, keyed: the value for `key` once loaded, `undefined` while
 *  loading (a failed read = null + a toast). */
function useRead<T>(key: string | null, load: () => Promise<T | null>, thing: string): T | null | undefined {
  const [state, setState] = useState<{ key: string; value: T | null } | null>(null)
  const loadRef = useRef(load)
  loadRef.current = load
  useEffect(() => {
    if (key === null) return
    let live = true
    loadRef
      .current()
      .then((value) => live && setState({ key, value }))
      .catch((err: unknown) => {
        if (!live) return
        setState({ key, value: null })
        failedAction(`load`, thing, err)
      })
    return () => {
      live = false
    }
  }, [key, thing])
  if (key === null) return null
  return state && state.key === key ? state.value : undefined
}

/** The route a URL splat names, or the Code tab's root. */
export function codeRouteOf(kind: CodeRouteKind, splat: string | null, refs: CodeRefs | null, fallbackRef: string, hash: string, plain: boolean): CodeRoute {
  const names = refs?.refs.map((ref) => ref.name) ?? []
  const parsed = splat ? parseCodeSplat(splat, names) : { ref: ``, path: `` }
  const ref = parsed.ref || refs?.defaultBranch || refs?.refs[0]?.name || fallbackRef
  const selection = /^L\d+(-L\d+)?$/.test(hash) ? hash : null
  return { kind, ref, path: kind === `find` ? `` : parsed.path, selection, plain }
}

const go = (navigate: ReturnType<typeof useNavigate>, teamSlug: string, name: string, href: string, replace = false) => {
  const [tail, hash] = href.split(`#`)
  void navigate({ href: `/t/${teamSlug}/repos/${name}/${tail}${hash ? `#${hash}` : ``}`, replace })
}

async function copyText(text: string, done: string) {
  try {
    await navigator.clipboard.writeText(text)
    toast.success(done)
  } catch (err) {
    failedAction(`copy`, `to the clipboard`, err)
  }
}

/** The Code tab: the screen for `route` (the chrome reported to the page). */
export function RepoCodeTab({
  repo,
  teamSlug,
  name,
  refs,
  route,
  phone,
  onChrome,
}: {
  repo: CodeRepo
  teamSlug: string
  name: string
  refs: CodeRefs | null
  route: CodeRoute
  phone: boolean
  onChrome: (chrome: { title: string; tabs: boolean; back: (() => void) | null }) => void
}) {
  const navigate = useNavigate()
  const repositoryId = repo.id
  const at = `${repositoryId}@${route.ref}`
  const file = route.kind === `blob` || route.kind === `blame`
  const folderPath = route.kind === `tree` ? route.path : file ? parentPath(route.path) : ``
  const refsReady = refs !== null && refs.refs.length > 0

  const folder = useRead<CodeTree>(
    refsReady && route.kind === `tree` ? `${at}:${route.path}` : null,
    () => trpc.repositories.tree.query({ repositoryId, ref: route.ref, path: route.path }, SKIP_ERROR_TOAST),
    `the folder`
  )
  const lastCommits = useRead<CodeLastCommits>(
    refsReady && route.kind !== `find` ? `${at}:${folderPath}` : null,
    () => trpc.repositories.lastCommits.query({ repositoryId, ref: route.ref, path: folderPath }, SKIP_ERROR_TOAST),
    `the last commits`
  )
  const readmePath = folder?.entries.find((entry) => entry.kind === `file` && entry.name.toLowerCase() === `readme.md`)?.path ?? null
  const readme = useRead<CodeBlob>(
    refsReady && readmePath !== null ? `${at}:${readmePath}` : null,
    () => trpc.repositories.blob.query({ repositoryId, ref: route.ref, path: readmePath ?? `` }, SKIP_ERROR_TOAST),
    `the README`
  )
  const blob = useRead<CodeBlob>(
    refsReady && file ? `${at}:${route.path}` : null,
    () => trpc.repositories.blob.query({ repositoryId, ref: route.ref, path: route.path }, SKIP_ERROR_TOAST),
    `the file`
  )
  const blame = useRead<CodeBlame>(
    refsReady && route.kind === `blame` ? `${at}:${route.path}` : null,
    () => trpc.repositories.blame.query({ repositoryId, ref: route.ref, path: route.path }, SKIP_ERROR_TOAST),
    `the blame`
  )
  // Go to file and the wide left pane read every path.
  const wantsFiles = refsReady && (route.kind === `find` || (!phone && route.path !== ``))
  const files = useRead<CodeFiles>(wantsFiles ? at : null, () => trpc.repositories.files.query({ repositoryId, ref: route.ref }, SKIP_ERROR_TOAST), `the files`)

  const [expanded, setExpanded] = useState<string[]>([])
  // Go to file's query: the host ranks the paths (code-goto-search).
  const [query, setQuery] = useState(``)
  useEffect(() => {
    if (route.kind !== `find`) setQuery(``)
  }, [route.kind])
  const now = useMemo(() => new Date().toISOString(), [blame])

  const pending: string[] = []
  if (refs === null) pending.push(`refs`)
  if (folder === undefined) pending.push(`folder`)
  if (lastCommits === undefined) pending.push(`lastCommits`)
  if (readme === undefined) pending.push(`readme`)
  if (blob === undefined) pending.push(`blob`)
  if (blame === undefined) pending.push(`blame`)
  if (files === undefined) pending.push(`files`)

  const cloneUrl = cloneUrlOf(repo, teamSlug)
  const pendingKey = pending.join(`,`)
  // The surface repaints when the tree changes: build it only when an input does.
  const screen: CodeViewScreen = useMemo(() => {
  const input: CodeViewInput = {
    repo: { fullName: repo.fullName, cloneUrl },
    route,
    phone,
    now,
    refs,
    folder: folder ?? null,
    lastCommits: lastCommits ?? null,
    readme: readme ?? null,
    blob: blob ?? null,
    blame: blame ?? null,
    files: files ?? null,
    expanded,
    query,
    commitCount: lastCommits?.count ?? null,
    pending: pendingKey ? pendingKey.split(`,`) : [],
  }
  return codeViewScreen(input)
  }, [repo.fullName, cloneUrl, route.kind, route.ref, route.path, route.selection, route.plain, phone, now, refs, folder, lastCommits, readme, blob, blame, files, expanded, query, pendingKey])

  const open = useCallback((kind: CodeRouteKind, ref: string, path: string, selection: string | null = null, replace = false) => go(navigate, teamSlug, name, codeHref(kind, ref, path, selection), replace), [navigate, teamSlug, name])
  const back = useCallback(() => {
    if (route.kind === `find`) {
      if (window.history.length > 1) window.history.back()
      else open(`tree`, route.ref, ``)
      return
    }
    const up = file ? parentPath(route.path) : parentPath(route.path)
    open(`tree`, route.ref, up)
  }, [route.kind, route.ref, route.path, file, open])

  useEffect(() => {
    onChrome({ title: screen.title, tabs: screen.tabs, back: screen.tabs ? null : back })
  }, [onChrome, screen.title, screen.tabs, back])

  const commitSha = blob?.commit ?? folder?.commit ?? files?.commit ?? null
  const fileAction = (action: string) => {
    if (!blob) return
    switch (action) {
      case `raw`:
        window.open(blob.rawUrl, `_blank`, `noopener`)
        return
      case `download`:
        window.location.assign(blob.downloadUrl)
        return
      case `copy`:
        if (blob.kind === `text`) void copyText(blob.text, CODE_VIEW_COPY.copiedFile)
        return
      case `link`: {
        const href = codeHref(`blob`, commitSha ?? route.ref, route.path, route.selection)
        void copyText(`${window.location.origin}/t/${teamSlug}/repos/${name}/${href}`, CODE_VIEW_COPY.copiedLink)
        return
      }
      case `history`:
        go(navigate, teamSlug, name, codeHref(`commits`, route.ref, route.path))
    }
  }

  // Keys (wide; never while typing): t Go to file, y permalink, b blame, Esc.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return
      const target = event.target as HTMLElement | null
      const typing = target && (target.isContentEditable || [`INPUT`, `TEXTAREA`, `SELECT`].includes(target.tagName))
      if (event.key === `Escape` && route.kind === `find`) {
        event.preventDefault()
        back()
        return
      }
      // #EXP-2235: Go to file open: its letters are a query, never `y` / `b`.
      if (typing || route.kind === `find`) return
      if (event.key === `t`) {
        event.preventDefault()
        open(`find`, route.ref, ``)
      } else if (event.key === `y` && commitSha && route.ref !== commitSha) {
        event.preventDefault()
        open(route.kind, commitSha, route.path, route.selection, true)
      } else if (event.key === `b` && route.kind === `blob`) {
        event.preventDefault()
        open(`blame`, route.ref, route.path, route.selection)
      }
    }
    // Capture: the SearchList's field keeps Esc to itself otherwise.
    window.addEventListener(`keydown`, onKey, true)
    return () => window.removeEventListener(`keydown`, onKey, true)
  }, [route, commitSha, open, back])

  // #EXP-2235: Go to file opens with its field focused (`t`, the button, the
  // left pane's field), once the SearchList is painted.
  const rootRef = useRef<HTMLDivElement>(null)
  const findReady = route.kind === `find` && files !== undefined
  useEffect(() => {
    if (!findReady) return
    let frame = 0
    let tries = 0
    const focus = () => {
      const field = rootRef.current?.querySelector<HTMLInputElement>(`input[role="combobox"]`)
      if (field) {
        if (document.activeElement !== field) field.focus()
        return
      }
      if (++tries < 60) frame = requestAnimationFrame(focus)
    }
    focus()
    return () => cancelAnimationFrame(frame)
  }, [findReady])

  const onAction = (event: SurfaceActionEvent) => {
    const context = (key: string) => (typeof event.context[key] === `string` ? (event.context[key] as string) : null)
    // A press carries its value in the context, a pick in the payload.
    const value = typeof event.payload?.value === `string` ? event.payload.value : context(`value`)
    switch (event.name) {
      case CODE_VIEW_EVENTS.ref:
        if (value && value !== route.ref) open(route.kind === `find` ? `find` : route.kind, value, route.path)
        return
      case CODE_VIEW_EVENTS.open: {
        const path = context(`path`) ?? value
        const kind = context(`kind`)
        if (path === null || kind === `submodule`) return
        open(kind === `dir` ? `tree` : `blob`, route.ref, path)
        return
      }
      case CODE_VIEW_EVENTS.treeSelect: {
        const id = context(`id`) ?? value
        if (id) open(`blob`, route.ref, id)
        return
      }
      case CODE_VIEW_EVENTS.treeToggle: {
        const id = context(`id`)
        if (!id) return
        const openIt = event.context.open !== false
        setExpanded((now) => (openIt ? [...new Set([...now, id])] : now.filter((x) => x !== id && !x.startsWith(`${id}/`))))
        return
      }
      case CODE_VIEW_EVENTS.goto:
        if (route.kind !== `find`) open(`find`, route.ref, ``)
        return
      case CODE_VIEW_EVENTS.clone:
        void copyText(cloneUrl, CODE_VIEW_COPY.copiedClone)
        return
      case CODE_VIEW_EVENTS.branches:
        void navigate({ to: `/t/$teamSlug/repos/$name`, params: { teamSlug, name }, search: { tab: `branches` } })
        return
      case CODE_VIEW_EVENTS.history:
        go(navigate, teamSlug, name, codeHref(`commits`, route.ref, context(`path`) ?? ``))
        return
      case CODE_VIEW_EVENTS.mode:
        if (value === `blame`) open(`blame`, route.ref, route.path, route.selection)
        else if (value === `preview`) open(`blob`, route.ref, route.path, route.selection)
        else if (value === `code`) go(navigate, teamSlug, name, `${codeHref(`blob`, route.ref, route.path)}${/\.(md|markdown|mdx)$/i.test(route.path) ? `?plain=1` : ``}${route.selection ? `#${route.selection}` : ``}`)
        return
      case CODE_VIEW_EVENTS.file:
        fileAction(context(`action`) ?? value ?? ``)
        return
      case CODE_VIEW_EVENTS.copyPath:
        void copyText(context(`path`) ?? route.path, CODE_VIEW_COPY.copiedPath)
        return
      case CODE_VIEW_EVENTS.select: {
        const anchor = typeof event.payload?.anchor === `string` ? event.payload.anchor : context(`anchor`)
        if (anchor && anchor !== route.selection) open(route.kind, route.ref, route.path, anchor, true)
        return
      }
      case CODE_VIEW_EVENTS.gotoSearch:
        if (typeof event.payload?.query === `string`) setQuery(event.payload.query)
        return
      case CODE_VIEW_EVENTS.commit: {
        const sha = context(`sha`)
        if (sha) open(`tree`, sha, ``)
        return
      }
    }
  }

  return (
    <div ref={rootRef} data-testid={`repo-code`} className="w-full min-w-0">
      <CiSurface surfaceId={`repo-code-${repositoryId}`} tree={screen.tree} onAction={onAction} />
    </div>
  )
}

/** The Commits tab (History of `path` at `ref`). */
export function RepoCommitsTab({
  repo,
  teamSlug,
  name,
  refs,
  ref,
  path,
  phone,
}: {
  repo: CodeRepo
  teamSlug: string
  name: string
  refs: CodeRefs | null
  ref: string
  path: string
  phone: boolean
}) {
  const navigate = useNavigate()
  const [pages, setPages] = useState<{ key: string; log: CodeLog } | null>(null)
  const [loadingMore, setLoadingMore] = useState(false)
  const key = `${repo.id}@${ref}:${path}`
  const ready = refs !== null && ref !== ``
  useEffect(() => {
    if (!ready) return
    let live = true
    trpc.repositories.log
      .query({ repositoryId: repo.id, ref, path, limit: 30 }, SKIP_ERROR_TOAST)
      .then((log) => live && setPages({ key, log }))
      .catch((err: unknown) => {
        if (!live) return
        setPages({ key, log: { commits: [], next: null, count: null } })
        failedAction(`load`, `the commits`, err)
      })
    return () => {
      live = false
    }
  }, [ready, key, repo.id, ref, path])
  const log = pages && pages.key === key ? pages.log : null
  const more = () => {
    if (!log?.next || loadingMore) return
    setLoadingMore(true)
    trpc.repositories.log
      .query({ repositoryId: repo.id, ref, path, cursor: log.next, limit: 30 }, SKIP_ERROR_TOAST)
      .then((next) => setPages((now) => (now && now.key === key ? { key, log: { commits: [...now.log.commits, ...next.commits], next: next.next, count: next.count ?? now.log.count } } : now)))
      .catch((err: unknown) => failedAction(`load`, `more commits`, err))
      .finally(() => setLoadingMore(false))
  }
  const utcOffsetMinutes = -new Date().getTimezoneOffset()
  const tree = useMemo(() => codeCommitsTree({
    repo: { fullName: repo.fullName, cloneUrl: cloneUrlOf(repo, teamSlug) },
    ref,
    path,
    phone,
    utcOffsetMinutes,
    refs,
    log,
    loadingMore,
    pending: [...(refs === null ? [`refs`] : []), ...(log === null ? [`log`] : [])],
  }), [repo, teamSlug, ref, path, phone, utcOffsetMinutes, refs, log, loadingMore])
  const onAction = (event: SurfaceActionEvent) => {
    const value = typeof event.payload?.value === `string` ? event.payload.value : null
    if (event.name === CODE_VIEW_EVENTS.ref && value) go(navigate, teamSlug, name, codeHref(`commits`, value, path))
    else if (event.name === CODE_VIEW_EVENTS.commit && typeof event.context.sha === `string`) go(navigate, teamSlug, name, codeHref(`tree`, event.context.sha, ``))
    else if (event.name === `code-more`) more()
  }
  return (
    <div data-testid={`repo-commits`} className="w-full min-w-0">
      <CiSurface surfaceId={`repo-commits-${repo.id}`} tree={tree} onAction={onAction} />
    </div>
  )
}
