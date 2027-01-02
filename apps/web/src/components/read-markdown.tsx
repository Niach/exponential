import { boardForSlug } from "@exp/domain-contract/renames"
import { useCallback, useEffect, useMemo, useState, type ComponentType, type MouseEvent, type SVGProps } from "react"
import { ATTACHMENT_MEDIA_SCHEMES, AppMarkdown, ICON_COMPONENTS, ImagePreviewDialog, useAnnotateTarget, useAttachmentMedia, useIsMobile, useInk } from "@exp/ui"
import type { HostPlugin, IconComponent } from "@exponential_app/eui-react"
import type { MarkdownOptions, TextLinkSegment } from "@exponential_app/eui/web"
import type { IconName } from "@exp/icons"
import { ciJobStatus, ciRunStatus } from "@exp/domain-contract/ci-run"
import { ReadIssueRefHoverLayer } from "@/components/issue-editor/issue-ref-hover-layer"
import { useIssueRefs, type IssueRefContextValue } from "@/components/issue-ref-provider"
import { useMentions, type MentionContextValue } from "@/components/mention-provider"
import { useAppLinkClick } from "@/hooks/use-app-link-click"
import { expandTeamLink, teamSlugOfPath } from "@/lib/app-link"
import { inlineAppUrls, inlineRefSegments, type InlineChipTone, type InlineRefWorld } from "@/lib/inline-refs"
import { agentCollection, attachmentCollection, boardCollection, ciJobCollection, ciRunCollection, pullRequestCollection, repositoryCollection, sessionCollection, teamCollection } from "@/lib/collections"
import { exponentialUiIcons } from "@/lib/exponential-ui-icons"
import { attachmentIdFromSrc, stripQuery, widthParamFromSrc } from "@/lib/markdown-image"
import { isOwnAttachmentHref } from "@/lib/markdown-media"
import { isAudioContentType, isVideoContentType } from "@/lib/storage/issue-attachments"
import { ownPrivateHosts } from "@exponential_app/eui/web"
import { imageSource, imageSourceAllowed, unavailableText } from "@exp/domain-contract/image-actions"

// #VAPP-258: every read-only Markdown of the web app (descriptions, comments,
// chats, plans, results) is genUI's Markdown (`AppMarkdown`, @exp/ui) with
// the app as its host (catalog/host.json `markdown`): `#IDENT` refs (the
// status glyph), `@email` mentions and bare in-app links chip through
// `textLinks`; attachment pictures take their synced size and open THE
// lightbox; a lone video / audio link is a media block. Links route in-app
// through THE opener (EXP-1188), a capture handler on the root.

/** #EXP-2742 (inline-refs.json): the viewer's SYNCED rows as the tokenizer's
 *  world. Rows of the CHAT TEAMS (#EXP-2079, agent-settings.json
 *  `assistant.chatTeams` (7)), plus the viewer's own rows of a team they do
 *  not sync (their personal team); repositories, PRs and CI of the link's
 *  team. */
export function inlineRefWorld(
  issueRefs: Pick<IssueRefContextValue, `resolve`> | null,
  mentions: Pick<MentionContextValue, `resolve`> | null,
  teamIds: readonly string[],
  linkTeam: string | null
): InlineRefWorld {
  const inScope = (teamId: string) => teamIds.includes(teamId) || !teamCollection.has(teamId)
  const linkTeamId = () => (linkTeam ? teamCollection.toArray.find((team) => team.slug.toLowerCase() === linkTeam.toLowerCase())?.id : undefined)
  return {
    issue: (identifier) => issueRefs?.resolve(identifier),
    member: (email) => mentions?.resolve(email),
    session: (id) => {
      const session = sessionCollection.get(id)
      return session && inScope(session.teamId) ? { title: session.title } : null
    },
    // #EXP-2767: a board's previous slug names it too (renames.json).
    board: (slug) => boardForSlug(slug, boardCollection.toArray.filter((board) => teamIds.includes(board.teamId))),
    agent: (id) => {
      const agent = agentCollection.get(id)
      return agent && inScope(agent.teamId) ? agent : null
    },
    repos: () => {
      const teamId = linkTeamId()
      return teamId ? repositoryCollection.toArray.filter((repo) => repo.teamId === teamId) : []
    },
    pull: (repo, number) => pullRequestCollection.toArray.find((pr) => pr.repositoryId === repo.id && pr.number === number),
    ciRun: (id) => {
      const run = ciRunCollection.get(id)
      if (!run || run.teamId !== linkTeamId()) return null
      const jobs = ciJobCollection.toArray.filter((job) => job.runId === id)
      return { name: run.name, number: run.number, status: ciRunStatus(run.state, jobs, run.conclusion).status }
    },
    ciJob: (id) => {
      const job = ciJobCollection.get(id)
      return job ? { runId: job.runId, name: job.check, status: ciJobStatus(job) } : null
    },
  }
}

/** #EXP-2742: a counter that moves when the repositories, PRs or CI rows
 *  sync or change (one bump per frame), so a link's chip appears once its
 *  row arrives. `active` = the text could hold a link (`~/`, `://`). */
export function useInlineRefRows(active: boolean): number {
  const [version, setVersion] = useState(0)
  useEffect(() => {
    if (!active || typeof window === `undefined`) return
    let frame = 0
    const bump = () => {
      if (frame) return
      frame = window.requestAnimationFrame(() => {
        frame = 0
        setVersion((n) => n + 1)
      })
    }
    for (const collection of [repositoryCollection, pullRequestCollection, ciRunCollection, ciJobCollection]) void collection.preload().catch(() => undefined)
    const subs = [
      repositoryCollection.subscribeChanges(bump),
      pullRequestCollection.subscribeChanges(bump),
      ciRunCollection.subscribeChanges(bump),
      ciJobCollection.subscribeChanges(bump),
    ]
    return () => {
      if (frame) window.cancelAnimationFrame(frame)
      for (const sub of subs) sub.unsubscribe()
    }
  }, [active])
  return version
}

/** #EXP-2742 (inline-refs.json `proseCases`): read-only Markdown with its
 *  bare app URLs that chip rewritten to their `~/` form, which the text
 *  links then chip. Display text only. */
export function useInlineAppUrls(text: string): string {
  const issueRefs = useIssueRefs()
  const mentions = useMentions()
  if (typeof window === `undefined` || !text.includes(`://`)) return text
  const team = linkTeamSlug(issueRefs)
  return inlineAppUrls(text, window.location.origin, team, inlineRefWorld(issueRefs, mentions, refTeamIds(issueRefs), team))
}

/** The teams the refs of this surface resolve in (a chat's scope: its chat
 *  teams, else the page's team). */
function refTeamIds(issueRefs: IssueRefContextValue | null): readonly string[] {
  return issueRefs?.teamIds ?? (issueRefs?.teamId ? [issueRefs.teamId] : [])
}

/** The team a team-less in-app link opens through: inside a chat's own scope
 *  its first chat team, else the team on screen, else the refs' team. */
function linkTeamSlug(issueRefs: IssueRefContextValue | null): string | null {
  const scoped = issueRefs?.scopeKey ? issueRefs.teamIds?.[0] : undefined
  const onScreen = typeof window === `undefined` ? null : teamSlugOfPath(window.location.pathname)
  const refs = issueRefs?.teamId ? teamCollection.get(issueRefs.teamId)?.slug : undefined
  return (scoped ? teamCollection.get(scoped)?.slug : undefined) ?? onScreen ?? refs ?? null
}

export type ReadMarkdownSurface = `document` | `chat`

export interface ReadMarkdownProps {
  text: string
  /** `document` (descriptions, previews) or `chat` (comments, messages, plans). */
  surface?: ReadMarkdownSurface
  ariaLabel?: string
  /** Chat text is line-broken by hand: every newline is a break. */
  hardBreaks?: boolean
  /** Agent prose: bare identifiers chip too (EXP-760) and bare URLs link. */
  agentProse?: boolean
  /** The text is a growing prefix (a reply mid-stream). */
  streaming?: boolean
  className?: string
  /** #EDE-129: genUI's search marks (find in chat). */
  highlight?: unknown
}

/** A chat picture's height cap (px); a document has none. */
export const CHAT_IMAGE_MAX_HEIGHT = 240

const BARE_URL = /(?<![\w[<(/])https?:\/\/[^\s<>()[\]`"']+/gi
const TRAILING = /[.,;:!?*_~]+$/
const STATUS_ICON = `exp-status|`

/** Agent prose's bare URLs as links (EXP-440 `linkify`): outside fences and
 *  code spans, never one already inside a link. */
export function linkBareUrls(text: string): string {
  const lowered = text.toLowerCase()
  if (!lowered.includes(`http://`) && !lowered.includes(`https://`)) return text
  let fence: string | null = null
  return text
    .split(`\n`)
    .map((line) => {
      const trimmed = line.trimStart()
      if (trimmed.startsWith("```") || trimmed.startsWith(`~~~`)) {
        const mark = trimmed.slice(0, 3)
        if (fence === null) fence = mark
        else if (fence === mark) fence = null
        return line
      }
      if (fence !== null) return line
      return line
        .split(/(`+[^`]*`+)/)
        .map((part, i) =>
          i % 2 === 1
            ? part
            : part.replace(BARE_URL, (raw) => {
                const tail = raw.match(TRAILING)?.[0] ?? ``
                const url = raw.slice(0, raw.length - tail.length)
                return url ? `[${url.replace(/[\\[\]*_`~]/g, (c) => `\\${c}`)}](${url})${tail}` : raw
              })
        )
        .join(``)
    })
    .join(`\n`)
}

/** #EXP-2742: a chip tone's colour (the PR pill's, the CI status's). */
const TONE_COLOR: Record<InlineChipTone, string> = {
  green: `var(--color-emerald-500, oklch(69.6% 0.17 162.48))`,
  violet: `var(--color-violet-400, oklch(70.2% 0.183 293.541))`,
  red: `var(--color-red-500, oklch(63.7% 0.237 25.331))`,
  blue: `var(--color-blue-500, oklch(62.3% 0.214 259.815))`,
  muted: `var(--muted-foreground)`,
}

export interface ProseContext {
  origin: string
  /** The surface's team (`~/` expands against it). */
  team: string | null
  /** Bare identifiers chip too (agent prose, EXP-760). */
  bare: boolean
  world: InlineRefWorld
  issueRefs: Pick<IssueRefContextValue, `resolve`> | null
}

/** catalog/host.json `textLinks` over one text piece: THE tokenizer
 *  (inline-refs.json) and its chips: `#IDENT` (the status glyph, the mono
 *  identifier, the title), `@email` (the member's name), `~/…` and app URLs
 *  (repo, PR, branch, commit, CI, session, board, agent), plain links. */
export function proseSegments(piece: string, context: ProseContext): TextLinkSegment[] | null {
  const segments = inlineRefSegments(piece, { origin: context.origin, team: context.team, bare: context.bare }, context.world)
  if (segments.every((segment) => typeof segment === `string`)) return null
  return segments.map((segment): TextLinkSegment => {
    if (typeof segment === `string`) return { text: segment }
    if (!(`chip` in segment)) return segment
    const { chip } = segment
    if (chip.kind === `issue`) {
      const resolved = context.issueRefs?.resolve(chip.ident ?? chip.label)
      if (!resolved) return { text: segment.text, href: segment.href }
      // #EXP-2664: a `#IDENT` opens through the ISSUE's team; `~/` = the
      // surface's (an Assistant chat's first chat team), which may not hold it.
      const href = segment.text.startsWith(`~/`) || segment.text.includes(`://`) ? segment.href! : (expandTeamLink(`~/issues/${resolved.identifier}`, resolved.teamSlug) ?? segment.href!)
      return { text: segment.text, href, chip: { kind: `issue`, label: chip.label, ...(chip.ident ? { ident: chip.ident } : {}), icon: `${STATUS_ICON}${resolved.statusIcon}|${resolved.statusColor}` } }
    }
    if (chip.kind === `mention`) return { text: segment.text, href: `mailto:${segment.text.slice(1)}`, chip: { kind: `mention`, label: chip.label } }
    const icon = chip.tone ? `${STATUS_ICON}${chip.icon}|${TONE_COLOR[chip.tone]}` : chip.icon
    return { text: segment.text, href: segment.href, chip: { kind: `entity`, label: chip.label, ...(chip.ident ? { ident: chip.ident } : {}), ...(icon ? { icon } : {}) } }
  })
}

/** A synced attachment's display size: its probed pixels, scaled to the
 *  `?w=` display width when the src carries one (EXP-52). */
export function attachmentImageSize(src: string, row: { width?: number | null; height?: number | null } | undefined): { width: number; height: number } | null {
  if (!row || typeof row.width !== `number` || typeof row.height !== `number` || row.width <= 0 || row.height <= 0) return null
  const w = widthParamFromSrc(src)
  return w ? { width: w, height: (row.height * w) / row.width } : { width: row.width, height: row.height }
}

const statusIcons = new Map<string, IconComponent>()
/** `exp-status|<icon>|<css colour>` → the status glyph in that colour. */
function statusIcon(name: string): IconComponent | undefined {
  if (!name.startsWith(STATUS_ICON)) return undefined
  let hit = statusIcons.get(name)
  if (!hit) {
    const [, icon, color] = name.split(`|`)
    const Glyph = ((ICON_COMPONENTS[icon as IconName] as IconComponent | undefined) ?? appIcon(icon!)) as ComponentType<SVGProps<SVGSVGElement>> | undefined
    if (!Glyph) return undefined
    hit = function StatusInkGlyph(props) {
      const ink = useInk()
      return <Glyph {...props} style={{ ...props.style, color: ink(color) }} />
    }
    statusIcons.set(name, hit)
  }
  return hit
}
const appIcon = exponentialUiIcons as (name: string) => IconComponent | undefined
const appIcons = (name: string) => statusIcon(name) ?? appIcon(name)

/** The app as genUI's Markdown host for one surface. */
export function useReadMarkdownHost(options: MarkdownOptions, agentProse: boolean, onImagePress?: (src: string) => void, rows = 0, sealedMedia?: (src: string) => string | null | undefined): HostPlugin {
  const issueRefs = useIssueRefs()
  const mentions = useMentions()
  const { breaks, density, streaming, imageMaxHeight, selectable } = options
  const origin = typeof window === `undefined` ? `http://localhost` : window.location.origin
  // `~/x` = the team on screen, else the team the refs resolve in.
  const team = linkTeamSlug(issueRefs)
  return useMemo(() => {
    const allowPrivate = ownPrivateHosts()
    return {
      icons: appIcons,
      markdownOptions: { breaks, density, streaming, imageMaxHeight, selectable },
      media: { baseUrl: origin, allowPrivate, ...(sealedMedia ? { schemes: ATTACHMENT_MEDIA_SCHEMES } : {}) },
      // #EXP-1945 (image-actions.json `imageSource`): only our attachments,
      // data and local pictures load; another website's is a link in the
      // picture's place (the app's link path), anything else its alt.
      mediaRequest: (src) => {
        if (!imageSourceAllowed(src, origin)) return null
        // #EXP-2969: an encrypted picture shows from its opened address.
        const opened = sealedMedia?.(src)
        return opened === null ? null : { url: opened ?? new URL(src, origin).href, headers: {} }
      },
      imageSource: (src, alt) => imageSource(src, alt, origin),
      imageFailed: (_src, alt) => ({ text: unavailableText(alt), icon: `editor-image` }),
      urls: { baseUrl: origin, allowPrivate, ...(team ? { linkBase: `/t/${encodeURIComponent(team)}` } : {}) },
      imageSize: (src) => {
        const id = attachmentIdFromSrc(src)
        return id ? attachmentImageSize(src, attachmentCollection.get(id)) : null
      },
      onImagePress,
      attachment: (href) => {
        if (!isOwnAttachmentHref(href, origin)) return null
        const row = attachmentCollection.get(attachmentIdFromSrc(href)!)
        if (!row) return null
        const kind = isVideoContentType(row.contentType) ? `video` : isAudioContentType(row.contentType) ? `audio` : null
        return kind ? { kind, name: row.filename } : null
      },
      textLinks: (piece) => proseSegments(piece, { origin, team, bare: agentProse, world: inlineRefWorld(issueRefs, mentions, refTeamIds(issueRefs), team), issueRefs }),
    } satisfies HostPlugin
    // `rows`: the synced rows a link chips from changed (useInlineRefRows).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [origin, team, breaks, density, streaming, imageMaxHeight, selectable, onImagePress, issueRefs, mentions, agentProse, rows, sealedMedia])
}

/** THE read-only Markdown of the app. */
export function ReadMarkdown({ text, surface = `chat`, ariaLabel, hardBreaks, agentProse = false, streaming, className, highlight }: ReadMarkdownProps) {
  const onLinkClick = useAppLinkClick()
  const [preview, setPreview] = useState<string | null>(null)
  // #EXP-2740: a picture of a waiting card takes Annotate (its card's host).
  const annotate = useAnnotateTarget(preview)
  const rows = useInlineRefRows(text.includes(`~/`) || text.includes(`://`))
  const chipped = useInlineAppUrls(text)
  const shown = agentProse ? linkBareUrls(chipped) : chipped
  const host = useReadMarkdownHost(
    {
      breaks: hardBreaks ? `hard` : undefined,
      density: surface,
      streaming: streaming || undefined,
      imageMaxHeight: surface === `document` ? null : CHAT_IMAGE_MAX_HEIGHT,
    },
    agentProse,
    setPreview,
    rows,
    useAttachmentMedia(text)
  )
  const onClickCapture = useCallback(
    (event: MouseEvent<HTMLElement>) => {
      // A mention chip names a member; it opens nothing.
      if ((event.target as Element | null)?.closest?.(`a[data-chip="mention"]`)) return void event.preventDefault()
      onLinkClick(event)
    },
    [onLinkClick]
  )
  const row = preview ? attachmentCollection.get(attachmentIdFromSrc(preview) ?? ``) : undefined
  // #EXP-2246: the `#IDENT` chips' hover preview (EXP-760): pointer devices
  // only, and only where the refs resolve (the chips' own condition).
  const isMobile = useIsMobile()
  const hoverable = useIssueRefs() !== null && !isMobile
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  return (
    <div ref={setRoot} onClickCapture={onClickCapture}>
      <AppMarkdown text={shown} host={host} ariaLabel={ariaLabel} className={className} highlight={highlight} />
      {hoverable ? <ReadIssueRefHoverLayer root={root} /> : null}
      {preview ? (
        <ImagePreviewDialog
          open
          onOpenChange={(open) => !open && setPreview(null)}
          src={attachmentIdFromSrc(preview) ? stripQuery(preview) : preview}
          alt={row?.filename ?? ``}
          label={row?.filename ?? `Image`}
          naturalSize={row && typeof row.width === `number` && typeof row.height === `number` ? { width: row.width, height: row.height } : null}
          annotate={annotate}
        />
      ) : null}
    </div>
  )
}
