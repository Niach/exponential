import { useMemo, type ReactNode } from "react"
import { useNavigate } from "@tanstack/react-router"
import { CardLinksProvider, type CardLinks } from "@exp/ui"
import { useIssueRefs } from "@/components/issue-ref-provider"
import { useMentions } from "@/components/mention-provider"
import { inlineRefWorld, proseSegments, useInlineRefRows } from "@/components/read-markdown"
import { appLinkPath, cardLinkOpens, classifyAppLink, isRoutedAppPath } from "@/lib/app-link"

/** #EXP-1674 (plan-card.json): a chat card's links go through THE classifier;
 *  `~/x` = the team on screen (`linkBase`). #EXP-2742 (inline-refs.json): a
 *  card's text chips like any Markdown (`#IDENT` through its issue's team,
 *  #EXP-2664; `@email`, `~/…` and app URLs); a Row subtitle paints them as
 *  plain links. */
export function CardLinksHost({ teamSlug, children }: { teamSlug: string; children: ReactNode }) {
  const navigate = useNavigate()
  const issueRefs = useIssueRefs()
  const mentions = useMentions()
  const rows = useInlineRefRows(true)
  const links = useMemo<CardLinks>(
    () => ({
      linkBase: `/t/${encodeURIComponent(teamSlug)}`,
      openUrl: (url) => {
        const origin = window.location.origin
        if (!cardLinkOpens(url, origin, teamSlug)) return
        const link = classifyAppLink(url, origin, teamSlug)
        const path = appLinkPath(link)
        if (path && (link.kind !== `app` || isRoutedAppPath(link.path))) void navigate({ href: path })
        else window.open(link.kind === `external` ? link.url : url, `_blank`, `noopener,noreferrer`)
      },
      textLinks: (text) =>
        proseSegments(text, {
          origin: window.location.origin,
          team: teamSlug,
          bare: false,
          world: inlineRefWorld(issueRefs, mentions, issueRefs?.teamIds ?? (issueRefs?.teamId ? [issueRefs.teamId] : []), teamSlug),
          issueRefs,
        }),
    }),
    // `rows`: a link's chip appears once its row syncs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [navigate, issueRefs, mentions, teamSlug, rows]
  )
  return <CardLinksProvider value={links}>{children}</CardLinksProvider>
}
