import type { ReactNode } from "react"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { dockRows, type DockSource } from "@exp/domain-contract/dock"
import { CollectedReviewButton, collectedDockRow, DecisionCard, foldedDecisionRow } from "./decision-card"
import { DockPile } from "./dock"
import planCardFixture from "@exp/domain-contract/fixtures-runtime/plan-card.json"
import type { CardSurface } from "@exp/domain-contract/plan-card"
import { stampTheme } from "@exp/domain-contract/design-system-pages"
import type { DesignSystemDocument } from "@exp/domain-contract/design-systems"
import { primeCardTheme } from "./card-design-system"

// #EXP-2293: THE decision card specimen (fixtures/decision-card.json ×4,
// the CANONICAL one: the IDE, iOS and Android specimens draw exactly these
// cards): a waiting plan open over the composer on its second page, the
// same plan on Review (answers, notes, Request changes · Approve), a
// question card, and the band with the plan folded to its one-row DockCard
// in the pile. The styleguide entry and the app's `?dev=ask-dock` capture
// render it.

export const SPECIMEN_PLAN_TEXT = [
  `# Lazy-load the markdown editor`,
  ``,
  `## Where we are`,
  ``,
  `Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.`,
  ``,
  `## The markdown editor`,
  ``,
  `It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.`,
].join(`\n`)

export const SPECIMEN_QUESTIONS = [
  {
    id: `q-lazy`,
    prompt: `Lazy-load the markdown editor in this PR?`,
    multi: false,
    custom: true,
    options: [
      { label: `Yes, in this PR`, description: null, attachmentId: null },
      { label: `Separate PR`, description: null, attachmentId: null },
    ],
  },
  {
    id: `q-devices`,
    prompt: `Which devices must pass before merge?`,
    multi: true,
    custom: false,
    options: [
      { label: `Pixel 6a`, description: `CI device`, attachmentId: null },
      { label: `Galaxy A54`, description: `Slowest we support`, attachmentId: null },
    ],
  },
]

const page = (title: string | null, text: string | null, questionId: string | null = null, surface: CardSurface | null = null) => ({
  title,
  text,
  pictures: [],
  surface,
  questionId,
})

// #EXP-2331 (plan-card.json `designSystem.specimen`): the waiting plan is
// pinned to a design system whose theme is primed here (no network), and
// the page the open card shows carries a view of its own.
const SPECIMEN = planCardFixture.designSystem.specimen
primeCardTheme(SPECIMEN.pin, {
  theme: stampTheme(SPECIMEN.document as unknown as DesignSystemDocument, SPECIMEN.pin.id, SPECIMEN.pin.name, SPECIMEN.pin.version),
  density: SPECIMEN.document.density,
})

const plan = (id: string): Extract<SessionChatRow, { type: `plan` }> => ({
  type: `plan`,
  id,
  sessionId: `a`,
  plan: SPECIMEN_PLAN_TEXT,
  questions: SPECIMEN_QUESTIONS as never,
  // #EXP-2296: the pages SPECIMEN_PLAN_TEXT + the questions read as.
  title: null,
  pages: [
    page(null, `# Lazy-load the markdown editor`),
    page(`Where we are`, SPECIMEN_PLAN_TEXT.split(`\n`)[4]!, null, SPECIMEN.pageSurface as CardSurface),
    page(`The markdown editor`, SPECIMEN_PLAN_TEXT.split(`\n`)[8]!),
    ...SPECIMEN_QUESTIONS.map((question) => page(null, null, question.id)),
  ],
  surface: null,
  decision: null,
  fresh: false,
  answers: null,
  feedback: null,
  surfaceData: null,
  designSystem: SPECIMEN.pin,
})

const QUESTION: Extract<SessionChatRow, { type: `question` }> = {
  type: `question`,
  id: `specimen-question`,
  sessionId: `a`,
  // #EXP-2326: a long question wraps in full on the open card.
  question: [
    `Cold start is at **740 ms** on the Pixel 6a, under the 800 ms target, and the Galaxy A54 run is still going (about two more minutes). Lazy-loading the markdown editor would save another ~90 ms, but it touches the editor entry point that #EXP-2283 also changes, so the diff gets bigger and the review slower.`,
    ``,
    `Open the PR now with what we have, or also lazy-load the editor first?`,
  ].join(`\n`),
  options: [
    { label: `Also lazy-load the editor`, description: `~90 ms more, touches the editor entry point`, attachmentId: null },
    { label: `Open the PR with what we have`, description: `Target is met; keep the diff small`, attachmentId: null },
  ],
  custom: false,
  multi: false,
  surface: null,
  answer: null,
  answers: null,
  surfaceData: null,
  answered: false,
}

const STATE: DockSource[] = [
  {
    kind: `tasks`,
    queue: {
      todo: {
        title: `3 to do`,
        items: [{ label: `Measuring on the Galaxy A54`, description: `2m 35s`, state: `running` }],
      },
      completed: { title: `2 completed` },
    },
  },
]

const text = (body: string) => (
  <div className="flex flex-col gap-1">
    {body.split(`\n\n`).map((para, index) => (
      <p key={index} dangerouslySetInnerHTML={{ __html: para.replace(/\*\*([^*]+)\*\*/g, `<strong>$1</strong>`) }} />
    ))}
  </div>
)
const noop = () => {}
const src = (id: string) => id

function Case({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <div className="text-xs text-muted-foreground">{label}</div>
      {children}
    </div>
  )
}

export function AskDockSpecimen() {
  const folded = plan(`specimen-plan-folded`)
  const pile = dockRows([
    ...STATE,
    { kind: `plan`, id: folded.id, text: folded.plan, sessionName: null, questions: 2, createdAt: 1 },
  ]).map((row) => (row.id === folded.id ? foldedDecisionRow(row, folded) : row))
  return (
    <div data-testid="ask-dock-specimen" className="flex max-w-2xl flex-col gap-6 text-sm">
      <Case label="Arrived while reading earlier messages: one row">
        <DockPile
          rows={[collectedDockRow([folded, QUESTION])!]}
          expanded
          single
          onExpandedChange={noop}
          onOpen={noop}
          renderAction={() => <CollectedReviewButton onReview={noop} />}
        />
      </Case>
      <Case label="A waiting plan over the composer: its second page">
        <DecisionCard
          row={plan(`specimen-plan-page`)}
          renderText={text}
          attachmentSrc={src}
          onDecide={noop}
          onOpenFull={noop}
          onFold={noop}
          initialDraft={{ step: 1, picks: { "q-lazy": [`Yes, in this PR`] } }}
        />
      </Case>
      <Case label="Review: the answers, notes, Request changes or Approve">
        <DecisionCard
          row={plan(`specimen-plan-review`)}
          renderText={text}
          attachmentSrc={src}
          onDecide={noop}
          onOpenFull={noop}
          onFold={noop}
          initialDraft={{ step: 99, picks: { "q-lazy": [`Yes, in this PR`], "q-devices": [`Pixel 6a`, `Galaxy A54`] } }}
        />
      </Case>
      <Case label="A question">
        <DecisionCard
          row={QUESTION}
          renderText={text}
          attachmentSrc={src}
          onAnswer={noop}
          onDismiss={noop}
          onFold={noop}
          initialDraft={{ picks: { question: [`Open the PR with what we have`] } }}
        />
      </Case>
      <Case label="Folded: the one-row card in the pile">
        <DockPile rows={pile} expanded onExpandedChange={noop} onOpen={noop} />
      </Case>
    </div>
  )
}
