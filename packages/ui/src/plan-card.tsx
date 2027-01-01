import { createContext, useContext, useEffect, useMemo, useRef, type ReactNode } from "react"
import { EXPRESS_COPY } from "@exp/domain-contract/chat-express"
import { imageSource, imageSourceAllowed } from "@exp/domain-contract/image-actions"
import { CORE_CATALOG_ID, DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface, type HostPlugin, type IconMap } from "@exponential_app/eui-react"
import { SEMANTIC_ICONS, type IconConcept, type IconName } from "@exp/icons"
import {
  optionRows,
  PLAN_CARD_COPY,
  PLAN_CARD_GEOMETRY,
  PLAN_CARD_STEPPER,
  PLAN_CARD_TEST_IDS,
  PLAN_CARD_TILES,
  PLAN_CARD_UPLOAD_SCHEME,
  surfaceCaption,
  surfaceReadable,
  type CardDesignSystem,
  type CardSurface,
} from "@exp/domain-contract/plan-card"
import { ASK_DOCK_COPY, PLAN_OPTIONS, type PlanOption } from "@exp/domain-contract/ask-dock"
import { PLAN_PAGE_COPY } from "@exp/domain-contract/plan-page"
import type { ChatPlanQuestion, ChatQuestionOption } from "@exp/domain-contract/session-tree"
import { ASK_OPTION_PICKED_CLASS, ASK_OPTION_ROW_CLASS } from "./ask-card"
import { Button } from "./button"
import { ChoiceTiles } from "./choice-tiles"
import { CheckboxMark } from "./checkbox"
import { ATTACHMENT_MEDIA_SCHEMES, useAttachmentMedia } from "./attachment-media"
import { cn } from "./cn"
import { Composer } from "./composer"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "./dropdown-menu"
import { ICON_COMPONENTS, conceptIcon } from "./icons.generated"
import { Input } from "./input"
import { useCardTheme } from "./card-design-system"
import { Skeleton } from "./skeleton"
import { TranscriptMarker } from "./surface-card"
import { Textarea } from "./textarea"
import { useColorMode } from "./color-mode"

// EXP-1280 custom plan mode: THE rich plan / question card's form parts ×web
// (fixtures/plan-card.json; desktop `crates/ui/src/plan_card.rs`, iOS
// `PlanCardForm.swift`, Android `PlanCardView.kt`). The chat's cards
// (`session-chat-view.tsx` ChatPlanCard / ChatQuestionCard), THE ask
// dock and the session view's tool-posted cards paint through these:
//
//   PlanCardSurface       the agent's inline Exponential UI surface: the real
//                         renderer, a card host (no transport, `set` the only
//                         function, media = /api/attachments + https), its
//                         data model read back at answer time
//   PlanCardOptions       THE option rows (text only) or the picture tiles
//                         (`ChoiceTiles`, any option with a picture); closed =
//                         the picks highlighted, the rest inert
//   PlanCardQuestionBlock prompt (strong) + Choose one / Choose any + the
//                         options + the `custom` free-text row
//   PlanCardFooter        N-12: THE sheet's pinned footer: Back / Next (the
//                         pages, plan-card.json `stepper`) and on the last
//                         page THE decision: "No, keep planning" (secondary;
//                         picked = the feedback field above the footer,
//                         Cancel + the reject as the primary) and "Yes" (the
//                         primary, its menu holding "Yes, and start with a
//                         fresh context"); a question card's = Answer
//
// The pure helpers mirror the desktop's (`strip_pending_uploads`,
// `toggle_pick`, `question_answer`, `closed_picks`).
//
// Geometry = plan-card.json `card` (`PLAN_CARD_GEOMETRY`) and `tiles` (THE
// ChoiceTiles recipe). The surface frame and the tiles are PX (the fixture's
// numbers, never inflated by the desktop's 18.5px rem); the rhythm below is
// the Tailwind step equal to the number at the 16px rem, like the rest of
// the app: `blockGap` 12 = mt-3, `blockInnerGap` 2 = the caption's mt-0.5,
// `optionsGap` 6 = the options' mt-1.5 under it, `rowMinHeight` 32 = min-h-8
// / h-8, `rowRadius` 10 = rounded-md, `surfaceLabelGap` 6 = gap-1.5.

const CheckIcon = conceptIcon(`ui-check`)
const ChevronDownIcon = conceptIcon(`ui-chevron-down`)

const PENDING_UPLOAD = new RegExp(
  `!\\[[^\\]\\n]*\\]\\(${PLAN_CARD_UPLOAD_SCHEME.replace(/[.*+?^${}()|[\]\\]/g, `\\$&`)}[^)\\n]*\\)`,
  `g`
)

/** Keep a visible marker when a picture upload did not land. */
export function stripPendingUploads(markdown: string): string {
  return markdown.replace(PENDING_UPLOAD, (match) => {
    const alt = /^!\[([^\]]*)\]/.exec(match)?.[1]?.trim()
    return `**${PLAN_PAGE_COPY.picturePending}: ${alt || `unnamed`}**`
  })
}

/** A press on `label`: single = picks it (again = unpicks), multi = toggles
 *  it, kept in OPTION order. */
export function togglePick(picked: readonly string[], label: string, multi: boolean, order: readonly string[]): string[] {
  if (!multi) return picked.includes(label) ? [] : [label]
  const next = picked.includes(label) ? picked.filter((pick) => pick !== label) : [...picked, label]
  const rank = (pick: string) => {
    const at = order.indexOf(pick)
    return at < 0 ? Number.MAX_SAFE_INTEGER : at
  }
  return next.sort((a, b) => rank(a) - rank(b))
}

/** A question's answer: the picks, then the free text (a single choice
 *  takes the free text INSTEAD of a pick). */
export function questionAnswer(picked: readonly string[], customText: string, multi: boolean): string[] {
  const text = customText.trim()
  if (!text) return [...picked]
  return multi ? [...picked, text] : [text]
}

/** A closed question card's picks: `answers`, else a legacy `answer` that
 *  names an option. */
export function closedPicks(
  options: readonly { label: string }[],
  answer: string | null,
  answers: readonly string[] | null
): string[] {
  if (answers) return [...answers]
  return answer && options.some((option) => option.label === answer) ? [answer] : []
}

/** The surface's icon names: a concept id or a raw registry name (the
 *  app host's map, `exponential-ui-icons.ts`). */
const CARD_ICONS: IconMap = (name: string) => {
  const concept = SEMANTIC_ICONS[name as IconConcept] as IconName | undefined
  return ICON_COMPONENTS[(concept ?? name) as IconName]
}

/** Whether a surface media `src` may load (#EXP-1945, image-actions.json
 *  `imageSource`): our attachment, a data image or a local source; another
 *  website's never loads (its Image is a link instead). */
export function cardMediaAllowed(src: string, origin: string = typeof window === `undefined` ? `http://localhost` : window.location.origin): boolean {
  return imageSourceAllowed(src, origin)
}

/** #EXP-1674: what the app gives a card: `~/x`'s base (the card's team), THE
 *  opener and the Row subtitle's `#IDENT` links. No provider (the styleguide,
 *  a specimen) = links open nothing, `~/x` paints as text. */
export interface CardLinks {
  linkBase?: string
  /** A link the URL policy allowed (plan-card.json `linkCases` still decides). */
  openUrl: (url: string) => void
  /** #EXP-2742: segments may carry a chip (inline-refs.json), painted by a
   *  card's Markdown; a Row subtitle paints it as its plain link. */
  textLinks: NonNullable<HostPlugin[`textLinks`]>
}

const CardLinksContext = createContext<CardLinks | null>(null)

export const CardLinksProvider = CardLinksContext.Provider

export function useCardLinks(): CardLinks | null {
  return useContext(CardLinksContext)
}

/** THE card host (the plan card's, and chat 58cb32df's `SurfaceCard`):
 *  `onAction` = the surface's action events (a surface card's `reply`). */
export function planCardHost(
  onAction?: (event: { name: string; context: Record<string, unknown> | undefined; userMessage?: string }) => void,
  links?: CardLinks | null,
  /** #EXP-2969: the encrypted attachments its content names (`useAttachmentMedia`). */
  sealedMedia?: (src: string) => string | null | undefined
): HostPlugin {
  const origin = typeof window === `undefined` ? `http://localhost` : window.location.origin
  return {
    // #EXP-2067: the event's resolved context (none = undefined) and userMessage.
    ...(onAction
      ? {
          onAction: (event) =>
            onAction({
              name: event.name,
              context: Object.keys(event.context).length > 0 ? event.context : undefined,
              ...(event.userMessage === undefined ? {} : { userMessage: event.userMessage }),
            }),
        }
      : {}),
    icons: CARD_ICONS,
    media: { baseUrl: origin, ...(sealedMedia ? { schemes: ATTACHMENT_MEDIA_SCHEMES } : {}) },
    // #EXP-1674: https, plus the instance's own scheme (a local http stack).
    urls: { baseUrl: origin, schemes: origin.startsWith(`http://`) ? [`https`, `http`] : [`https`], ...(links?.linkBase ? { linkBase: links.linkBase } : {}) },
    mediaRequest: (src) => {
      if (!cardMediaAllowed(src, origin)) return null
      const opened = sealedMedia?.(src)
      return opened === null ? null : { url: opened ?? new URL(src, origin).href, headers: {} }
    },
    // #EXP-1945: another website's picture is a link in its place.
    imageSource: (src, alt) => imageSource(src, alt, origin),
    // No transport: events reach nobody, every host function is denied
    // (`set` runs inside the renderer). Links go through the app's opener.
    onFunctionCall: () => undefined,
    openUrl: (url) => links?.openUrl(url),
    ...(links ? { textLinks: links.textLinks } : {}),
  }
}

/** The agent's inline surface in its labelled frame (`copy.surface`), the
 *  card's full content width. `dataRef` holds the live data model (the
 *  answer snapshots it); `disabled` = an answered card (read-only). A surface
 *  that is not A2UI 1.0 shows THE inline marker instead. */
export function PlanCardSurface(props: PlanCardSurfaceProps) {
  if (surfaceReadable(props.surface)) return <PlanCardLiveSurface {...props} />
  return <TranscriptMarker label={EXPRESS_COPY.blockFailed} className="mt-3" />
}

interface PlanCardSurfaceProps {
  surface: CardSurface
  /** The data model to show (an answered card's stored `surfaceData`). */
  data?: Record<string, unknown> | null
  disabled?: boolean
  dataRef?: { current: Record<string, unknown> | null }
  testKey: string
  /** The `copy.surface` caption above the frame (#NEW-146: an elicitation's
   *  form has none: it IS the question). */
  caption?: boolean
  /** #NEW-146: every change of the data model (an elicitation's Submit
   *  waits for its required fields). */
  onData?: (data: Record<string, unknown>) => void
  /** #EXP-2331 (plan-card.json `designSystem`): the card's pinned version. */
  designSystem?: CardDesignSystem | null
}

const DENSITIES = [`compact`, `default`, `comfortable`] as const
type Density = (typeof DENSITIES)[number]

/** #EXP-2331: the card's pinned design system paints its surfaces; THE
 *  skeleton while the version loads. */
function PlanCardLiveSurface(props: PlanCardSurfaceProps) {
  const pinned = useCardTheme(props.designSystem)
  const caption = props.caption ?? true
  if (pinned.loading) {
    return (
      <div data-testid={PLAN_CARD_TEST_IDS.surface} className="mt-3 flex flex-col gap-1.5">
        {caption && <div className="text-caption font-medium text-muted-foreground">{surfaceCaption(props.designSystem)}</div>}
        <Skeleton className="h-24 w-full" />
      </div>
    )
  }
  return <PlanCardThemedSurface {...props} theme={pinned.theme?.theme ?? null} density={pinned.theme?.density ?? null} />
}

function PlanCardThemedSurface({
  surface,
  data,
  disabled = false,
  dataRef,
  testKey,
  caption = true,
  onData,
  designSystem,
  theme,
  density,
}: PlanCardSurfaceProps & { theme: Record<string, unknown> | null; density: string | null }) {
  const state = useSurface({
    surfaceId: `card-${testKey}`,
    catalogId: CORE_CATALOG_ID,
    initial: surface.root as NestedNode,
    data: { ...(surface.data ?? {}), ...(data ?? {}) },
  })
  if (dataRef) dataRef.current = state.data as Record<string, unknown>
  const latestOnData = useRef(onData)
  latestOnData.current = onData
  useEffect(() => {
    latestOnData.current?.(state.data as Record<string, unknown>)
  }, [state.data])
  const links = useCardLinks()
  const sealedMedia = useAttachmentMedia(useMemo(() => JSON.stringify([surface, data]), [surface, data]))
  const host = useMemo(() => planCardHost(undefined, links, sealedMedia), [links, sealedMedia])
  // The renderer resolves a theme per object: one object per distinct theme.
  const themeJson = theme ? JSON.stringify(theme) : null
  const stableTheme = useMemo(() => (themeJson ? (JSON.parse(themeJson) as Record<string, unknown>) : null), [themeJson])
  const picked: Density = (DENSITIES as readonly string[]).includes(density ?? ``) ? (density as Density) : `default`
  return (
    <div
      data-testid={PLAN_CARD_TEST_IDS.surface}
      data-disabled={disabled || undefined}
      className="mt-3 flex flex-col gap-1.5"
    >
      {caption && <div className="text-caption font-medium text-muted-foreground">{surfaceCaption(designSystem)}</div>}
      <div
        // `inert`: an answered card's surface takes no input at all.
        inert={disabled || undefined}
        aria-disabled={disabled || undefined}
        // #EXP-2440 (one card level): the surface sits IN its card, no frame of its own.
        className={cn(`min-w-0`, disabled && `opacity-80`)}
      >
        <ExponentialSurface
          surface={state}
          host={host}
          theme={(stableTheme ?? DEFAULT_THEME_ID) as never}
          mode={useColorMode()}
          density={picked}
        />
      </div>
    </div>
  )
}

/** One question's options: THE option rows (every option text only) or
 *  the picture tiles. `onPick` absent = closed: the picks highlighted, the
 *  rest inert. */
export function PlanCardOptions({
  options,
  multi,
  picked,
  onPick,
  attachmentSrc,
  label,
}: {
  options: readonly ChatQuestionOption[]
  multi: boolean
  picked: readonly string[]
  onPick?: (next: string[]) => void
  attachmentSrc: (attachmentId: string) => string
  /** The question (the tiles' accessible name). */
  label: string
}) {
  const order = useMemo(() => options.map((option) => option.label), [options])
  if (options.length === 0) return null
  if (optionRows(options) === `tiles`) {
    return (
      <ChoiceTiles
        className="mt-1.5"
        data-testid={PLAN_CARD_TEST_IDS.tile}
        aria-label={label}
        columns={PLAN_CARD_TILES.columns}
        multiple={multi}
        value={multi ? picked : (picked[0] ?? null)}
        options={options.map((option) => ({
          value: option.label,
          label: option.label,
          description: option.description,
          image: option.attachmentId ? attachmentSrc(option.attachmentId) : null,
          // Closed: the picks keep their ring, the rest go inert.
          disabled: onPick ? false : !picked.includes(option.label),
        }))}
        onChange={(value) => {
          if (!onPick) return
          onPick(Array.isArray(value) ? value : value ? [value] : [])
        }}
      />
    )
  }
  return (
    <div className="mt-1.5 flex flex-col items-stretch gap-1">
      {options.map((option) => {
        const selected = picked.includes(option.label)
        if (!onPick) {
          return (
            <div
              key={option.label}
              data-testid={PLAN_CARD_TEST_IDS.option}
              data-picked={selected || undefined}
              className={cn(
                `flex min-h-8 items-center gap-1.5 rounded-md border border-transparent px-3 py-1.5 text-xs`,
                selected ? cn(ASK_OPTION_PICKED_CLASS, `text-foreground`) : `text-muted-foreground`
              )}
              style={selected ? undefined : { opacity: PLAN_CARD_GEOMETRY.inertOpacity }}
            >
              <span className="flex size-3.5 shrink-0 items-center justify-center">
                {selected && <CheckIcon className="size-3.5 text-emerald-500" />}
              </span>
              <span className="min-w-0 flex-1">{option.label}</span>
            </div>
          )
        }
        return (
          <Button
            key={option.label}
            type="button"
            variant="outline"
            size="sm"
            data-testid={PLAN_CARD_TEST_IDS.option}
            aria-pressed={selected}
            className={cn(ASK_OPTION_ROW_CLASS, selected && ASK_OPTION_PICKED_CLASS)}
            onClick={() => onPick(togglePick(picked, option.label, multi, order))}
          >
            {multi ? <CheckboxMark checked={selected} /> : null}
            <span className="flex min-w-0 flex-1 flex-col items-start gap-0.5">
              <span>{option.label}</span>
              {option.description && (
                <span className="text-caption font-normal text-muted-foreground">{option.description}</span>
              )}
            </span>
            {!multi && selected && <CheckIcon className="ml-auto size-3.5 shrink-0 text-foreground" />}
          </Button>
        )
      })}
    </div>
  )
}

/** The `custom` free-text row (`copy.custom`). */
export function PlanCardCustomField({
  value,
  onChange,
  label,
}: {
  value: string
  onChange: (text: string) => void
  label: string
}) {
  return (
    <Input
      value={value}
      onChange={(event) => onChange(event.target.value)}
      placeholder={PLAN_CARD_COPY.custom}
      aria-label={`${label}: ${PLAN_CARD_COPY.custom}`}
      data-testid={PLAN_CARD_TEST_IDS.custom}
      className="mt-1 h-8 text-xs md:text-xs"
    />
  )
}

/** The choose caption under a prompt. */
export function PlanCardCaption({ children }: { children: ReactNode }) {
  return <div className="text-caption text-muted-foreground">{children}</div>
}

/** One plan question: the prompt (strong), Choose one / Choose any, the
 *  options, the free-text row; closed = the picks + a free answer's line. */
export function PlanCardQuestionBlock({
  question,
  picked,
  customText,
  onPick,
  onCustom,
  customRow,
  attachmentSrc,
  closedFree,
  className,
}: {
  question: ChatPlanQuestion
  picked: readonly string[]
  customText: string
  /** Absent = closed. */
  onPick?: (next: string[]) => void
  onCustom?: (text: string) => void
  /** #EXP-2550: the free-text row the host draws instead of a field (THE
   *  in-card answer field typing the card's draft). */
  customRow?: ReactNode
  attachmentSrc: (attachmentId: string) => string
  /** A closed card's free answer (not an option), shown as a line. */
  closedFree?: ReactNode
  /** Overrides the block's top gap (a stepped question sits under its step line). */
  className?: string
}) {
  return (
    <div
      data-testid={PLAN_CARD_TEST_IDS.question}
      data-question={question.id}
      className={cn(`mt-3 flex flex-col`, className)}
    >
      <div className="text-xs font-semibold text-foreground">{question.prompt}</div>
      <div className="mt-0.5">
        <PlanCardCaption>{question.multi ? PLAN_CARD_COPY.chooseAny : PLAN_CARD_COPY.chooseOne}</PlanCardCaption>
      </div>
      <PlanCardOptions
        options={question.options}
        multi={question.multi}
        picked={picked}
        onPick={onPick}
        attachmentSrc={attachmentSrc}
        label={question.prompt}
      />
      {onPick && question.custom && (customRow ?? (onCustom && <PlanCardCustomField value={customText} onChange={onCustom} label={question.prompt} />))}
      {!onPick && closedFree}
    </div>
  )
}

/** The card's surface data ref (the answer snapshots it). */
export function useSurfaceDataRef() {
  return useRef<Record<string, unknown> | null>(null)
}

/** N-12: THE sheet's pinned footer (plan-card.json `stepper`): `onBack` /
 *  `onNext` as small secondary buttons (`buttonGap` apart, right-aligned;
 *  Back leads the row); the last page carries THE decision instead of
 *  Next: the reject option as a small secondary button, the approve option
 *  as the small primary button with a trailing menu holding the fresh
 *  option; approving is disabled while `approveIssue` names a missing
 *  answer (the issue line under the row); picking the reject button shows
 *  the feedback field above the row and the row reads Cancel + the reject
 *  as the primary. `decision` absent = a plain pager. */
export function PlanCardFooter({
  onBack,
  onNext,
  decision,
}: {
  onBack?: () => void
  onNext?: () => void
  decision?: {
    /** Why approving waits (`copy.answerIssues`), else null. */
    approveIssue: keyof typeof PLAN_CARD_COPY.answerIssues | null
    /** The reject button was picked: the feedback field shows. */
    rejecting: boolean
    onRejecting: (rejecting: boolean) => void
    feedback: string
    onFeedback: (text: string) => void
    onDecide: (option: PlanOption) => void
    /** The answer is on its way (the buttons go inert). */
    busy?: boolean
  }
}) {
  const approve = PLAN_OPTIONS.find((o) => o.key === `approve`) ?? null
  const fresh = PLAN_OPTIONS.find((o) => o.key === `approve-fresh`) ?? null
  const reject = PLAN_OPTIONS.find((o) => o.key === `reject`) ?? null
  const blocked = decision?.approveIssue ?? null
  return (
    <>
      {decision?.rejecting && (
        <Composer>
          <Textarea
            value={decision.feedback}
            onChange={(event) => decision.onFeedback(event.target.value)}
            placeholder={ASK_DOCK_COPY.feedbackPlaceholder}
            aria-label={PLAN_CARD_COPY.feedback}
            rows={1}
            autoFocus
            data-testid={PLAN_CARD_TEST_IDS.feedback}
            className="max-h-32 border-none bg-transparent px-3 pb-1 pt-3 text-sm shadow-none focus-visible:border-transparent"
            style={{ minHeight: PLAN_CARD_GEOMETRY.fieldMinHeight }}
          />
        </Composer>
      )}
      <div className="flex items-center" style={{ gap: PLAN_CARD_STEPPER.buttonGap }}>
        {onBack && (
          <Button type="button" variant="secondary" size="sm" data-testid={PLAN_CARD_TEST_IDS.stepBack} onClick={onBack}>
            {PLAN_CARD_COPY.back}
          </Button>
        )}
        <span className="ml-auto flex items-center" style={{ gap: PLAN_CARD_STEPPER.buttonGap }}>
          {onNext ? (
            <Button type="button" variant="secondary" size="sm" data-testid={PLAN_CARD_TEST_IDS.stepNext} onClick={onNext}>
              {PLAN_CARD_COPY.next}
            </Button>
          ) : decision && reject && approve ? (
            decision.rejecting ? (
              <>
                <Button type="button" variant="secondary" size="sm" onClick={() => decision.onRejecting(false)}>
                  {PLAN_CARD_COPY.cancel}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  data-slot="plan-card-decide"
                  data-decision="rejected"
                  disabled={decision.busy}
                  onClick={() => decision.onDecide(reject)}
                >
                  {reject.label}
                </Button>
              </>
            ) : (
              <>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  data-slot="plan-card-reject"
                  disabled={decision.busy}
                  onClick={() => decision.onRejecting(true)}
                >
                  {reject.label}
                </Button>
                <span className="inline-flex" data-testid={PLAN_CARD_TEST_IDS.decision}>
                  <Button
                    type="button"
                    size="sm"
                    className="rounded-r-none"
                    data-slot="plan-card-decide"
                    data-decision="approved"
                    disabled={blocked !== null || decision.busy}
                    onClick={() => decision.onDecide(approve)}
                  >
                    {approve.label}
                  </Button>
                  {fresh && (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          size="sm"
                          className="-ml-px rounded-l-none border-l border-primary-foreground/20 px-1.5"
                          aria-label={fresh.label}
                          disabled={blocked !== null || decision.busy}
                        >
                          <ChevronDownIcon className="size-3.5" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        <DropdownMenuItem data-slot="plan-card-decide-fresh" onSelect={() => decision.onDecide(fresh)}>
                          {fresh.label}
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </span>
              </>
            )
          ) : null}
        </span>
      </div>
      {decision && !decision.rejecting && blocked && (
        <div data-testid={PLAN_CARD_TEST_IDS.issue} className="text-caption text-yellow-400">
          {PLAN_CARD_COPY.answerIssues[blocked]}
        </div>
      )}
    </>
  )
}
