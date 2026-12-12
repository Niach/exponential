import type { ReactNode } from "react"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { askInput } from "@exp/domain-contract/transcript-grouping"
import { DecisionCard } from "./decision-card"
import { MessageBubble, RelayName } from "./user-message-bubble"
import { TooltipProvider } from "./tooltip"

// #EXP-2741 (transcript-grouping.json ASK INPUTS): an agent chat's feed where
// a child's forwarded plan is THE decision card under the relay's name line
// (answered on the child), then a relay with no synced origin that reads
// its text without the agent-only lines. The app's `?dev=relay-ask` capture.

const page = (title: string | null, text: string | null, questionId: string | null = null) => ({ title, text, pictures: [], surface: null, questionId })

const PLAN: Extract<SessionChatRow, { type: `plan` }> = {
  type: `plan`,
  id: `relay-ask-plan`,
  sessionId: `c1`,
  plan: `## Selects below the box\n\nThe value Selects move out of the text box into a quiet row under it.`,
  questions: [
    {
      id: `go`,
      prompt: `Build it on all four platforms?`,
      multi: false,
      custom: true,
      options: [
        { label: `Approve`, description: null, attachmentId: null },
        { label: `Changes needed`, description: null, attachmentId: null },
      ],
    },
  ] as never,
  title: `New composer v4`,
  pages: [
    page(`Selects below the box`, `The value Selects (team › board, status, device, account, model) move **out of the text box** into a quiet row under it. Only \`+\` and Send stay in the box.`),
    page(null, null, `go`),
  ],
  surface: null,
  decision: null,
  fresh: true,
  answers: null,
  feedback: null,
  surfaceData: null,
}

const FALLBACK = askInput(`Asks: Which branch should the release cut from?\nOptions: main | release/0.14\nAnswer with exponential_sessions_send({sessionId: "c2", answer: {…}}) where answer = {answers: ["<option>"]} or {answer: "<text>"} if you know it; otherwise end your turn, a person answers in the card.`)!

const paragraph = (text: string): ReactNode => <p className="whitespace-pre-wrap">{text}</p>

export function RelayAskSpecimen() {
  return (
    <TooltipProvider>
      <div data-testid="relay-ask-specimen" className="flex w-[42rem] max-w-full flex-col gap-3">
        <MessageBubble side="in" author="Assistant" text="I started a session for the composer. Its plan is below." renderText={paragraph} time="17:49" tail />
        <div className="flex min-w-0 flex-col gap-1">
          <RelayName name="New composer" onPress={() => {}} />
          <DecisionCard row={PLAN} renderText={paragraph} attachmentSrc={() => ``} onDecide={() => {}} onAnswer={() => {}} onOpenFull={() => {}} />
        </div>
        <div className="flex min-w-0 flex-col gap-1">
          <RelayName name="Release cut" onPress={() => {}} />
          <MessageBubble side="in" text={FALLBACK.text} renderText={paragraph} time="17:51" tail />
        </div>
      </div>
    </TooltipProvider>
  )
}
