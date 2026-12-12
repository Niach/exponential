import { render } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"
import { FeedText } from "@/components/feed-text"
import { attachmentImageSize, linkBareUrls, proseSegments } from "@/components/read-markdown"
import type { InlineRefWorld } from "@/lib/inline-refs"

// #VAPP-258: a chat's text is genUI's Markdown with the app as its host: a
// resolved `@<email>` is a mention chip (chat e4a04d22), a resolved
// `#IDENT` (and, in agent prose, a bare one) an issue chip, a bare URL a link.

const issues: Record<string, { identifier: string; title: string; statusIcon: string; statusColor: string; teamSlug?: string }> = {
  "EXP-7": { identifier: `EXP-7`, title: `Fix login`, statusIcon: `status-todo`, statusColor: `#888` },
  "EXP-2653": { identifier: `EXP-2653`, title: `Main thread blocked`, statusIcon: `status-todo`, statusColor: `#888`, teamSlug: `exponential` },
}
const refs = { resolve: (id: string) => (issues[id.toUpperCase()] as never) ?? null }
vi.mock(`@/components/issue-ref-provider`, () => ({ useIssueRefs: () => refs }))
vi.mock(`@/hooks/use-app-link-click`, () => ({ useAppLinkClick: () => () => {} }))
const members: Record<string, string> = { "ada@exp.dev": `Ada Lovelace` }
const mentions = { resolve: (email: string) => (members[email.toLowerCase()] ? { name: members[email.toLowerCase()]! } : null) }
vi.mock(`@/components/mention-provider`, () => ({ useMentions: () => mentions }))

describe(`FeedText`, () => {
  it(`chips a member's mention and leaves an unknown email as text`, () => {
    const { container } = render(<FeedText text="ask @ada@exp.dev or @x@y.com" ariaLabel="message" />)
    const chips = container.querySelectorAll(`a[data-chip="mention"]`)
    expect(chips).toHaveLength(1)
    expect(chips[0]!.textContent).toBe(`@Ada Lovelace`)
    expect(container.textContent).toBe(`ask @Ada Lovelace or @x@y.com`)
  })
  it(`chips bare and #-identifiers in agent prose, links bare URLs, breaks hard`, () => {
    window.history.pushState({}, ``, `/t/acme/inbox`)
    const { container } = render(<FeedText text={"landed EXP-7 and #EXP-7\nsee https://example.dev/x."} ariaLabel="message" hardBreaks />)
    expect(container.querySelectorAll(`a[data-chip="issue"]`)).toHaveLength(2)
    expect(container.querySelector(`a[data-chip="issue"]`)!.textContent).toBe(`EXP-7Fix login`)
    expect(container.querySelector(`a[data-chip="issue"] .xui-Markdown-chipIdent`)!.textContent).toBe(`EXP-7`)
    expect(container.querySelector(`a[href="https://example.dev/x"]`)).toBeTruthy()
    expect(container.querySelector(`br`)).toBeTruthy()
    expect(container.querySelector(`[data-r-density="chat"]`)).toBeTruthy()
    expect(container.querySelector(`a[data-chip="issue"]`)!.getAttribute(`href`)).toBe(`${window.location.origin}/t/acme/issues/EXP-7`)
  })
  // #EXP-2664: the Assistant's chat reads several teams; a chip opens its
  // issue's OWN team, never the surface's (the first chat team).
  it(`links another team's issue chip through that team`, () => {
    window.history.pushState({}, ``, `/t/erechnung/sessions/s1`)
    const { container } = render(<FeedText text="see #EXP-2653" ariaLabel="message" />)
    expect(container.querySelector(`a[data-chip="issue"]`)!.getAttribute(`href`)).toBe(`${window.location.origin}/t/exponential/issues/EXP-2653`)
  })
})

describe(`read-markdown helpers`, () => {
  it(`links bare URLs outside code, never inside a link`, () => {
    expect(linkBareUrls(`go https://a.dev/x.`)).toBe(`go [https://a.dev/x](https://a.dev/x).`)
    expect(linkBareUrls("`https://a.dev` [d](https://a.dev)")).toBe("`https://a.dev` [d](https://a.dev)")
    expect(linkBareUrls("```\nhttps://a.dev\n```")).toBe("```\nhttps://a.dev\n```")
  })
  // #EXP-2742 (inline-refs.json): a PR link chips with its state's glyph in
  // its colour, a commit with its short sha, an unsynced CI run stays a link.
  it(`chips repo links through the tokenizer`, () => {
    const none = () => null
    const world: InlineRefWorld = {
      issue: none,
      member: none,
      session: none,
      board: none,
      agent: none,
      repos: () => [{ id: `r1`, slug: `tools`, fullName: `acme/tools`, provider: `ecode` }],
      pull: (repo, number) => (repo.id === `r1` && number === 7 ? { title: `Old work`, state: `merged` } : null),
      ciRun: none,
      ciJob: none,
    }
    expect(proseSegments(`see ~/repos/tools/pulls/7 at ~/repos/tools/commits/9C72E28C6F, ~/ci/x`, { origin: `https://app.dev`, team: `acme`, bare: false, world, issueRefs: null })).toEqual([
      { text: `see ` },
      { text: `~/repos/tools/pulls/7`, href: `~/repos/tools/pulls/7`, chip: { kind: `entity`, ident: `#7`, label: `Old work`, icon: `exp-status|pr-merged|var(--color-violet-400, oklch(70.2% 0.183 293.541))` } },
      { text: ` at ` },
      { text: `~/repos/tools/commits/9C72E28C6F`, href: `~/repos/tools/commits/9C72E28C6F`, chip: { kind: `entity`, label: `9c72e28`, icon: `ui-commit` } },
      { text: `, ` },
      { text: `~/ci/x`, href: `~/ci/x` },
    ])
    expect(proseSegments(`nothing`, { origin: `https://app.dev`, team: `acme`, bare: false, world, issueRefs: null })).toBeNull()
  })
  it(`sizes a picture from its row, scaled to the ?w= width`, () => {
    expect(attachmentImageSize(`/api/attachments/a`, { width: 800, height: 400 })).toEqual({ width: 800, height: 400 })
    expect(attachmentImageSize(`/api/attachments/a?w=400`, { width: 800, height: 400 })).toEqual({ width: 400, height: 200 })
    expect(attachmentImageSize(`/api/attachments/a`, undefined)).toBeNull()
  })

  // #EXP-1945 (image-actions.json `imageSource`): another website's picture
  // is never fetched: THE link in its place (alt, else `Image: <host>`).
  it(`an external picture is a link with no <img>; our attachment loads`, () => {
    const { container } = render(<FeedText text={"![A cat](https://example.com/cat.png)\n\n![](http://evil.test/x.png)\n\n![shot](/api/attachments/0b6c1a52-3e1f-4d7a-9c55-2f8e4a1b7c90)"} ariaLabel="message" />)
    const imgs = [...container.querySelectorAll(`img`)].map((img) => img.getAttribute(`src`))
    expect(imgs).toEqual([`${window.location.origin}/api/attachments/0b6c1a52-3e1f-4d7a-9c55-2f8e4a1b7c90`])
    const links = [...container.querySelectorAll(`a`)].map((a) => [a.getAttribute(`href`), a.textContent])
    expect(links).toEqual([
      [`https://example.com/cat.png`, `A cat`],
      [`http://evil.test/x.png`, `Image: evil.test`],
    ])
  })
})
