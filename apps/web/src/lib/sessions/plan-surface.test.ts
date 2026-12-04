import { describe, expect, it } from "vitest"
import { isPrPictureCard } from "@exp/domain-contract/results-tab"
import { PLAN_CARD_COPY, planPages, type AskCardLike } from "@exp/domain-contract/plan-card"
import { buildPlanCard, buildQuestionCard, buildSurfaceCard, nextWithUploads } from "@/lib/sessions/plan"

// A surface card may carry screenshots and a result flag.
const surface = { version: `1.0`, root: { id: `t`, component: `Text`, props: { text: `Green` } } }

describe(`buildSurfaceCard (results)`, () => {
  it(`a plain surface carries neither pictures nor a flag, and is no result`, () => {
    const card = buildSurfaceCard({ surface })
    expect(card).toEqual({ kind: `surface`, surface: { version: `1.0`, root: surface.root, data: null }, title: null })
    expect(isPrPictureCard(card)).toBe(false)
  })

  it(`pictures are declared unresolved; the card is a result once one resolves`, () => {
    const card = buildSurfaceCard({ surface, pictures: [{ label: `web chats`, caption: ` Ring ` }] })
    expect(card.pictures).toEqual([
      { label: `web chats`, attachmentId: null, width: null, height: null, caption: `Ring` },
    ])
    expect(isPrPictureCard(card)).toBe(false)
    expect(isPrPictureCard({ ...card, pictures: [{ ...card.pictures![0], attachmentId: `a1` }] })).toBe(true)
  })

  it(`an explicit result flag wins`, () => {
    expect(isPrPictureCard(buildSurfaceCard({ surface, result: true }))).toBe(true)
  })

  // A2UI 1.0 (round 9 §5.1, §13): a node's checks sit at node level.
  it(`takes a nested node's @checks, refuses the bare key`, () => {
    const input = { id: `a`, component: `Input`, props: { label: `A`, name: `a`, value: { "@path": `/a` } } }
    const checks = [{ condition: { "@call": `required`, args: { value: { "@path": `/a` } } }, message: `Needed` }]
    const form = (field: Record<string, unknown>) => ({ version: `1.0`, root: { id: `f`, component: `Form`, props: { name: `f` }, children: [field] }, data: { a: `` } })
    expect(buildSurfaceCard({ surface: form({ ...input, "@checks": checks }) }).surface.root).toEqual(form({ ...input, "@checks": checks }).root)
    expect(() => buildSurfaceCard({ surface: form({ ...input, checks }) })).toThrow(/@checks/)
  })

  it(`a label declared twice is refused`, () => {
    expect(() => buildSurfaceCard({ surface, pictures: [{ label: `a` }, { label: `a` }] })).toThrow(/declared twice/)
  })
})

// EXP-1604: a Motion's animation is validated by the engine (WASM).
describe(`buildSurfaceCard (Motion)`, () => {
  const motion = (props: Record<string, unknown>) => ({ version: `1.0`, root: { id: `m`, component: `Motion`, props } })
  const spinner = {
    size: [48, 48],
    duration: 1000,
    layers: [{ type: `shape`, shapes: [{ type: `ellipse`, size: [36, 36] }, { type: `stroke`, color: `$color.primary`, width: 4 }] }],
  }

  it(`accepts an inline dialect animation`, () => {
    expect(buildSurfaceCard({ surface: motion(spinner) }).kind).toBe(`surface`)
  })

  it(`refuses a dialect error with its path`, () => {
    expect(() => buildSurfaceCard({ surface: motion({ ...spinner, layers: [{ type: `shape`, shapes: [{ type: `blob` }] }] }) })).toThrow(/invalid Motion: m: shape-type at \/layers\/0\/shapes\/0\/type/)
  })

  it(`refuses expressions in inline Lottie`, () => {
    const lottie = { v: `5.7.0`, fr: 30, ip: 0, op: 30, w: 10, h: 10, layers: [{ ty: 4, ind: 1, ip: 0, op: 30, st: 0, ks: { r: { a: 0, k: 0, x: `time` } }, shapes: [] }] }
    expect(() => buildSurfaceCard({ surface: motion({ lottie }) })).toThrow(/expression/)
  })

  it(`takes src only as an attachment`, () => {
    expect(() => buildSurfaceCard({ surface: motion({ src: `https://lottie.host/a.json` }) })).toThrow(/attachment/)
  })
})

// #EXP-2294 (plan-card.json `pages`): a paged plan is stored as its pages AND
// the legacy `plan` + `questions` join, so old clients still render it.
describe(`buildPlanCard (pages)`, () => {
  const question = { id: `q`, prompt: `Pick?`, options: [{ label: `A` }] }
  const normalized = { id: `q`, prompt: `Pick?`, multi: false, custom: true, options: [{ label: `A`, description: null, picture: null }] }

  it(`stores the pages and writes the legacy join`, () => {
    const card = buildPlanCard({
      title: ` Paged `,
      pages: [{ title: `Layout`, text: ` The card. `, pictures: [`web-a`] }, { question }],
      pictures: [{ label: `web-a` }],
    })
    expect(card.title).toBe(`Paged`)
    expect(card.plan).toBe(`## Layout\n\nThe card.\n\n![web-a](upload:web-a)`)
    expect(card.questions).toEqual([normalized])
    expect(card.pages).toEqual([
      { title: `Layout`, text: `The card.`, pictures: [`web-a`], question: null },
      { title: null, text: null, pictures: [], question: normalized },
    ])
    // #EXP-2374: read back, every page spells out its (absent) view.
    expect(planPages(card as AskCardLike)).toEqual(card.pages!.map((page) => ({ ...page, surface: null })))
  })

  // #EXP-2374: a page's own genUI view, stored on the page only when set.
  it(`stores a page's surface (validated, errors named by page) and keeps a surface-only page`, () => {
    const view = { version: `1.0` as const, root: { id: `s`, component: `Stack`, children: [{ id: `t`, component: `Text`, props: { text: `Draft` } }] } }
    const card = buildPlanCard({ pages: [{ title: `Layout`, text: `The card.`, surface: view }, { surface: view }] })
    expect(card.pages![0]!.surface?.root).toEqual(view.root)
    expect(card.pages![1]).toMatchObject({ title: null, text: null, pictures: [], question: null })
    expect(card.pages![1]!.surface?.root).toEqual(view.root)
    expect(card.plan).toBe(`## Layout\n\nThe card.`)
    expect(card.surface).toBeNull()
    expect(planPages(card as AskCardLike).map((page) => page.surface?.root ?? null)).toEqual([view.root, view.root])
    expect(() => buildPlanCard({ pages: [{ text: `x`, surface: { version: `1.0`, root: { id: `s` } } as never }] })).toThrow(`plan.pages[0].surface`)
  })

  it(`refuses mixed forms, empty pages, undeclared pictures and duplicate ids`, () => {
    expect(() => buildPlanCard({ plan: `p`, pages: [{ text: `x` }] })).toThrow(`not both`)
    expect(() => buildPlanCard({ pages: [] })).toThrow(`at least one page`)
    expect(() => buildPlanCard({ pages: [{ title: `Only a title` }] })).toThrow(`plan.pages[0] is empty`)
    expect(() => buildPlanCard({ pages: [{ pictures: [`web-b`] }] })).toThrow(`"web-b"`)
    expect(() => buildPlanCard({ pages: [{ question }, { question }] })).toThrow(`the id "q" is used twice`)
  })

  it(`a legacy plan keeps its shape (no pages)`, () => {
    const card = buildPlanCard({ plan: `## One\n\nText.`, questions: [question] })
    expect(card.pages).toBeUndefined()
    expect(card.questions).toEqual([normalized])
  })

  it(`an ask carries its text and pictures`, () => {
    const card = buildQuestionCard({
      question: `Which?`,
      options: [{ label: `A` }],
      text: ` Two drafts. `,
      textPictures: [`web-a`],
      pictures: [{ label: `web-a` }],
    })
    expect(card.text).toBe(`Two drafts.`)
    expect(card.textPictures).toEqual([`web-a`])
    expect(() => buildQuestionCard({ question: `Q`, options: [], textPictures: [`nope`] })).toThrow(`"nope"`)
  })
})

// #EXP-2322: pending pictures put their curls BEFORE "end your turn".
describe(`nextWithUploads`, () => {
  const upload = (label: string) => ({ label, uploadUrl: `https://x.test/${label}`, curl: `curl ${label}` })
  it(`no uploads = the plain next step`, () => {
    expect(nextWithUploads([], PLAN_CARD_COPY.proposeNext)).toBe(PLAN_CARD_COPY.proposeNext)
    expect(nextWithUploads([])).toBeUndefined()
  })
  it(`pending uploads lead, naming every label, then the next step`, () => {
    const next = nextWithUploads([upload(`web-a`), upload(`ios-b`)], PLAN_CARD_COPY.proposeNext)!
    expect(next.startsWith(`Posted, but 2 picture(s) are NOT uploaded yet (web-a, ios-b)`)).toBe(true)
    expect(next.endsWith(`Then: End your turn now: the answer arrives as your next message.`)).toBe(true)
    expect(nextWithUploads([upload(`web-a`)])).toContain(`(web-a)`)
  })
})
