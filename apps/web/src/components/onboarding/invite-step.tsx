import { useEffect, useMemo, useRef, useState } from "react"
import type { NestedNode } from "@exponential_app/eui"
import type { SurfaceActionEvent, SurfaceState } from "@exponential_app/eui-react"
import {
  parseInviteEmails,
  peopleNav,
  TEAM_SETUP,
  TEAM_SETUP_COPY,
  type SetupEntry,
} from "@exp/domain-contract/team-setup"
import {
  Checkbox,
  conceptIcon,
  FieldError,
  GlassGroup,
  GlassSectionHeader,
  Label,
  Pill,
  UserAvatar,
} from "@exp/ui"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"
import type { SetupPerson } from "@/lib/team-setup-people"
import { CiSurface } from "@/components/ci/ci-surface"
import { StepBody, StepCard, StepNav } from "@/components/onboarding/step-card"

const LinkIcon = conceptIcon(`ui-link`)
const CopyIcon = conceptIcon(`ui-copy`)
const CheckIcon = conceptIcon(`ui-check`)
const COPY = TEAM_SETUP_COPY.people


/** The people step's drafts, kept by the wizard so Back keeps them. */
export type PeopleDraft = {
  emails: string[]
  /** userId → ticked (suggestions start UNTICKED). */
  ticked: string[]
  /** address → the server's refusal (the chip stays). */
  errors: Record<string, string>
  /** The invite link was copied in this run (sticky, #EXP-2973). */
  linkCopied: boolean
}

export const EMPTY_PEOPLE_DRAFT: PeopleDraft = { emails: [], ticked: [], errors: {}, linkCopied: false }

const EMAILS_PATH = `/emails`

/** The addresses the primary sends to: the chips plus the ticked people. */
export function inviteAddresses(draft: PeopleDraft, suggestions: readonly SetupPerson[]): string[] {
  const ticked = suggestions
    .filter((person) => draft.ticked.includes(person.userId))
    .map((person) => person.email.toLowerCase())
  return [...new Set([...draft.emails, ...ticked])]
}

// The PEOPLE step (team-setup.json): the catalog ChipInput of addresses
// (`parseInviteEmails` cleans every change), on a New team the people of the
// person's other teams (teams.setupPeople, each UNTICKED), then the invite
// link row (minted on the first Copy). The primary sends one
// teamInvites.create {email} per address: a refused one keeps its chip with
// the error, the rest go. No seat or plan nudge (#EXP-2251).
//
// Nothing here reads the `team-invites` Electric shape: the team was created
// seconds ago, so every shape identity just rotated; tRPC is the truth.
export function PeopleStep({
  teamId,
  entry,
  draft,
  onDraft,
  onBack,
  onSkip,
  onSent,
}: {
  teamId: string
  entry: SetupEntry
  draft: PeopleDraft
  onDraft: (draft: PeopleDraft) => void
  onBack?: () => void
  onSkip: () => void
  /** `advance` = every address went (or none was asked). */
  onSent: (sent: number, advance: boolean) => void
}) {
  const [suggestions, setSuggestions] = useState<SetupPerson[]>([])
  const [inviteUrl, setInviteUrl] = useState<string | null>(null)
  const [minting, setMinting] = useState(false)
  const [copied, setCopied] = useState(false)
  const [sending, setSending] = useState(false)
  const surfaceRef = useRef<SurfaceState | null>(null)
  // The text still in the field: an address counts before it is a chip.
  const fieldRef = useRef<HTMLDivElement>(null)
  const [typed, setTyped] = useState(``)
  const [fieldRound, setFieldRound] = useState(0)
  const readTyped = () =>
    window.setTimeout(() => setTyped(fieldRef.current?.querySelector(`input`)?.value ?? ``), 0)

  useEffect(() => {
    if (entry !== `newTeam`) return
    let active = true
    void trpc.teams.setupPeople
      .query({ teamId })
      .then(({ people }) => {
        if (active) setSuggestions(people.slice(0, TEAM_SETUP.maxSuggestions))
      })
      .catch(() => {})
    return () => {
      active = false
    }
  }, [entry, teamId])

  const draftRef = useRef(draft)
  draftRef.current = draft
  const setEmails = (emails: string[]) => {
    const current = draftRef.current
    const errors = Object.fromEntries(Object.entries(current.errors).filter(([email]) => emails.includes(email)))
    onDraft({ ...current, emails, errors })
    surfaceRef.current?.setData(EMAILS_PATH, [...emails])
  }
  // Keep the field's bound list in step with the draft (a send drops the
  // chips that went).
  const emailsKey = draft.emails.join(`,`)
  useEffect(() => {
    surfaceRef.current?.setData(EMAILS_PATH, [...draft.emails])
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [emailsKey])

  const chipTree = useMemo<NestedNode>(
    () => ({
      id: `team-setup-emails`,
      component: `ChipInput`,
      props: {
        label: COPY.emails,
        name: `team-setup-emails`,
        values: { "@path": EMAILS_PATH },
        placeholder: COPY.emailsPlaceholder,
        disabled: sending,
      },
      on: { change: { event: { name: `team-setup-emails` } } },
    }),
    [sending]
  )
  const onChips = (event: SurfaceActionEvent) => {
    const values = event.payload?.values
    if (!Array.isArray(values)) return
    // A pasted run of addresses arrives as one entry: split and clean it.
    setEmails(parseInviteEmails(values.map(String).join(` `)))
    readTyped()
  }

  const addresses = inviteAddresses(
    { ...draft, emails: [...draft.emails, ...parseInviteEmails(typed, draft.emails)] },
    suggestions
  )
  const nav = peopleNav(addresses.length, draft.linkCopied)

  const handleCopy = async () => {
    let url = inviteUrl
    if (!url) {
      setMinting(true)
      try {
        const { token } = await trpc.teamInvites.create.mutate({ teamId }, SKIP_ERROR_TOAST)
        url = `${window.location.origin}/invite/${token}`
        setInviteUrl(url)
      } catch (err) {
        failedAction(`create`, `the invite link`, err)
        return
      } finally {
        setMinting(false)
      }
    }
    await navigator.clipboard?.writeText(url).catch(() => {})
    setCopied(true)
    onDraft({ ...draftRef.current, linkCopied: true })
    window.setTimeout(() => setCopied(false), 2_000)
  }

  const handleSend = async () => {
    if (addresses.length === 0) {
      onSent(0, true)
      return
    }
    setSending(true)
    const errors: Record<string, string> = {}
    let sent = 0
    for (const email of addresses) {
      try {
        await trpc.teamInvites.create.mutate({ teamId, email }, SKIP_ERROR_TOAST)
        sent += 1
      } catch (err) {
        errors[email] = err instanceof Error ? err.message : String(err)
      }
    }
    setSending(false)
    // The typed text went or became a chip: the field starts empty.
    setTyped(``)
    setFieldRound((round) => round + 1)
    if (Object.keys(errors).length === 0) {
      onDraft({ ...EMPTY_PEOPLE_DRAFT, linkCopied: draftRef.current.linkCopied })
      onSent(sent, true)
      return
    }
    // The refused ones stay as chips with their error; the rest went.
    const failed = Object.keys(errors)
    onDraft({
      emails: failed,
      ticked: draftRef.current.ticked.filter((id) =>
        suggestions.some((p) => p.userId === id && failed.includes(p.email.toLowerCase()))
      ),
      errors,
      linkCopied: draftRef.current.linkCopied,
    })
    onSent(sent, false)
  }

  return (
    <StepCard title={COPY.title} testId="onboarding-invite-step">
      <StepBody>
        <div ref={fieldRef} data-testid="team-setup-emails" onInput={readTyped} onKeyUp={readTyped}>
          <CiSurface
            key={fieldRound}
            surfaceId={`team-setup-emails-${teamId}`}
            tree={chipTree}
            data={{ emails: [...draft.emails] }}
            onAction={onChips}
            surfaceRef={surfaceRef}
          />
          {Object.entries(draft.errors).map(([email, message]) => (
            <FieldError key={email}>{`${email}: ${message}`}</FieldError>
          ))}
        </div>

        {suggestions.length > 0 && (
          // #EXP-2502: the step card's band over its rows (no group frame).
          <GlassGroup bare>
            <GlassSectionHeader label={COPY.suggestions} count={suggestions.length} />
            {suggestions.map((person) => {
              const checked = draft.ticked.includes(person.userId)
              const id = `team-setup-person-${person.userId}`
              return (
                <div key={person.userId} className="flex items-center gap-3 px-4 py-2.5" data-testid={id}>
                  <UserAvatar user={{ id: person.userId, name: person.name, email: person.email, image: person.image }} />
                  <Label htmlFor={id + `-box`} className="min-w-0 flex-1 cursor-pointer flex-col items-start gap-0.5">
                    <span className="truncate text-sm">{person.name}</span>
                    <span className="truncate text-xs font-normal text-muted-foreground">{person.teams.join(`, `)}</span>
                  </Label>
                  <Checkbox
                    id={id + `-box`}
                    checked={checked}
                    disabled={sending}
                    onCheckedChange={(next) => {
                      const ticked = next === true
                        ? [...draft.ticked, person.userId]
                        : draft.ticked.filter((t) => t !== person.userId)
                      onDraft({ ...draftRef.current, ticked })
                    }}
                  />
                </div>
              )
            })}
          </GlassGroup>
        )}

        <div className="flex items-center gap-3 border-t pt-4">
          <LinkIcon className="size-4 shrink-0 text-muted-foreground" />
          <div className="min-w-0 flex-1">
            <div className="text-sm">{COPY.link}</div>
            {inviteUrl && (
              <div className="truncate font-mono text-xs text-muted-foreground" data-testid="invite-url-input">
                {inviteUrl}
              </div>
            )}
          </div>
          <Pill
            type="button"
            mode="action"
            className="shrink-0"
            disabled={minting}
            onClick={() => void handleCopy()}
            data-testid="team-setup-copy-link"
          >
            {copied ? <CheckIcon /> : <CopyIcon />}
            {copied ? COPY.copied : COPY.copy}
          </Pill>
        </div>
      </StepBody>
      <StepNav
        onBack={onBack}
        onSkip={nav.skip ? onSkip : undefined}
        busy={sending}
        primary={nav.primary === null ? null : { label: nav.primary, onClick: () => void handleSend() }}
      />
    </StepCard>
  )
}
