import { useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import {
  isSkippable,
  setupSteps,
  stepperSteps,
  TEAM_SETUP,
  TEAM_SETUP_COPY,
  type SetupEntry,
  type SetupResult,
  type SetupStep,
} from "@exp/domain-contract/team-setup"
import type { NestedNode } from "@exponential_app/eui"
import { CiSurface } from "@/components/ci/ci-surface"
import { conceptIcon, BrandHeading, Button } from "@exp/ui"
import { trpc } from "@/lib/trpc-client"
import { invalidateSessionCache } from "@/lib/auth/client"
import { useSession } from "@/hooks/use-session"
import { useSignOut } from "@/hooks/use-sign-out"
import { SetupStepper } from "@/components/onboarding/setup-surface"
import { TeamStep, type CreatedTeam } from "@/components/onboarding/team-step"
import { BoardStep } from "@/components/onboarding/board-step"
import { EMPTY_PEOPLE_DRAFT, PeopleStep, type PeopleDraft } from "@/components/onboarding/invite-step"
import { DevicesStep } from "@/components/onboarding/devices-step"
import { DoneStep } from "@/components/onboarding/done-step"
import { JoinLinkStep } from "@/components/onboarding/join-step"

export { extractInviteToken } from "@/components/onboarding/join-step"

const CloseIcon = conceptIcon(`ui-close`)

// #EXP-2277 (fixtures/team-setup.json): THE team setup flow ×4, evolving the
// EXP-725 wizard. ONE full-page frame for the first sign-up (`first`: welcome
// → team → board → people → devices → done), a NEW TEAM (`newTeam`, the
// switchers' New team: team → … → done, with a Close) and JOINING (`join`:
// the invite page's preview → devices → done). The progress is the catalog
// Stepper; Back never goes into a created team or board; board, people and
// devices are skippable (Getting started keeps what was skipped). The
// welcome's Join leaves for the invite page with the pasted token.
export type WizardTeam = { id: string; slug: string; name: string }

export function OnboardingWizard({
  entry: initialEntry,
  initialStep,
  team: initialTeam = null,
  sourceTeamId = null,
  onClose,
}: {
  entry: SetupEntry
  /** Where it starts (the route's resume / capture step); default = the
   *  entry's first step. */
  initialStep?: SetupStep
  /** The team it sets up when it already exists (a resumed run, a join). */
  team?: WizardTeam | null
  /** newTeam: the team the person came from (copy-from). */
  sourceTeamId?: string | null
  /** newTeam's Close before the team exists (back where they came from). */
  onClose?: () => void
}) {
  const navigate = useNavigate()
  const [entry, setEntry] = useState<SetupEntry>(initialEntry)
  const [step, setStep] = useState<SetupStep>(initialStep ?? setupSteps(initialEntry)[0])
  const [team, setTeam] = useState<WizardTeam | null>(initialTeam)
  const [linkedRepositories, setLinkedRepositories] = useState(0)
  const [imageUrl, setImageUrl] = useState<string | null>(null)
  const [copiedFrom, setCopiedFrom] = useState<string | null>(null)
  const [boardCreated, setBoardCreated] = useState(false)
  const [people, setPeople] = useState<PeopleDraft>(EMPTY_PEOPLE_DRAFT)
  const [opening, setOpening] = useState(false)
  const [result, setResult] = useState<SetupResult>({
    team: initialTeam?.name ?? ``,
    board: null,
    invites: 0,
    devices: [],
  })

  const steps = setupSteps(entry)
  const index = steps.indexOf(step)
  const advance = () => {
    const next = steps[index + 1]
    if (next) setStep(next)
  }
  // Back: never into a created team, a created board or the join.
  const previous = index > 0 && step !== `done` ? steps[index - 1] : undefined
  const canGoBack =
    previous !== undefined &&
    !((previous === `team` || previous === `join`) && team !== null) &&
    !(previous === `board` && boardCreated) &&
    // The welcome is only reachable on the first run.
    !(previous === `welcome` && entry !== `first`)
  const back = canGoBack ? () => setStep(previous!) : undefined
  const skip = isSkippable(step) ? advance : undefined

  const openTeam = async (target: WizardTeam) => {
    setOpening(true)
    // A skipped board never stamped it; once per account server-side.
    await trpc.onboarding.complete.mutate().catch(() => {})
    // #EXP-2050: the cached session must not keep saying "not onboarded".
    invalidateSessionCache()
    void navigate({ to: `/t/$teamSlug`, params: { teamSlug: target.slug } })
  }

  const close =
    entry === `newTeam`
      ? () => {
          if (team) void navigate({ to: `/t/$teamSlug`, params: { teamSlug: team.slug } })
          else onClose?.()
        }
      : undefined

  const onTeamCreated = (created: CreatedTeam) => {
    setTeam(created.team)
    setLinkedRepositories(created.linkedRepositories)
    setCopiedFrom(created.copiedFrom)
    setImageUrl(created.imageUrl)
    setResult((r) => ({ ...r, team: created.team.name }))
    advance()
  }

  return (
    <WizardFrame
      top={
        (stepperSteps(entry).includes(step) || close) && (
        <>
          <SetupStepper entry={entry} step={step} />
          {close && (
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="ml-auto shrink-0"
              aria-label={TEAM_SETUP_COPY.close}
              title={TEAM_SETUP_COPY.close}
              data-testid={TEAM_SETUP.testIds.close}
              onClick={close}
            >
              <CloseIcon className="size-4" />
            </Button>
          )}
        </>
        )
      }
    >
      {step === `welcome` && (
        <ChoiceStep
          onCreate={() => setStep(`team`)}
          onJoin={() => {
            setEntry(`join`)
            setStep(`join`)
          }}
        />
      )}
      {step === `join` && (
        <JoinLinkStep
          onBack={() => {
            setEntry(`first`)
            setStep(`welcome`)
          }}
        />
      )}
      {step === `team` && (
        <TeamStep entry={entry} sourceTeamId={sourceTeamId} onBack={back} onCreated={onTeamCreated} />
      )}
      {step === `board` && team && (
        <BoardStep
          teamId={team.id}
          teamName={team.name}
          entry={entry}
          linkedRepositories={linkedRepositories}
          onBack={back}
          onSkip={advance}
          onCreated={(board) => {
            setBoardCreated(true)
            setResult((r) => ({ ...r, board }))
            advance()
          }}
        />
      )}
      {step === `people` && team && (
        <PeopleStep
          teamId={team.id}
          entry={entry}
          draft={people}
          onDraft={setPeople}
          onBack={back}
          onSkip={skip ?? advance}
          onSent={(sent, next) => {
            setResult((r) => ({ ...r, invites: r.invites + sent }))
            if (next) advance()
          }}
        />
      )}
      {step === `devices` && team && (
        <DevicesStep
          teamId={team.id}
          teamName={result.team || team.name}
          entry={entry}
          sourceTeamId={copiedFrom}
          onBack={back}
          onSkip={skip ?? advance}
          onDone={(shared) => {
            setResult((r) => ({ ...r, devices: [...r.devices, ...shared] }))
            advance()
          }}
        />
      )}
      {step === `done` && team && (
        <DoneStep
          teamId={team.id}
          imageUrl={imageUrl}
          entry={entry}
          result={{ ...result, team: result.team || team.name }}
          opening={opening}
          onOpen={() => void openTeam(team)}
        />
      )}
    </WizardFrame>
  )
}

/** The page chrome every step sits in: the centred column at most
 *  `frame.maxWidth` px (no sidebar), the progress row on top, the sign-out
 *  escape underneath. Shared with the invite page's join step. */
export function WizardFrame({ top, children }: { top?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="flex min-h-screen justify-center p-6 max-md:p-4" data-testid={TEAM_SETUP.testIds.frame}>
      <div className="flex w-full flex-col justify-center gap-4 max-md:justify-start" style={{ maxWidth: TEAM_SETUP.frame.maxWidth }}>
        {top && <div className="flex min-h-9 items-center gap-2">{top}</div>}
        {children}
        <SignedInFooter />
      </div>
    </div>
  )
}

// The wizard is the ONLY surface a team-less user can reach, and it has no
// sidebar (so no user menu). Without an escape, the wrong account (a second
// login in the same browser) strands them on "Welcome to Exponential" with
// create-or-join as the only options. Mirrors the phones' persistent
// sign-out (`OnboardingSignedInFooter`): shown under every step, muted,
// never inside a step's error state.
function SignedInFooter() {
  const { data: session } = useSession()
  const handleSignOut = useSignOut()
  const email = session?.user?.email
  // The GitHub install redirect can land a signed-out person in this frame
  // (routes/integrations/github.tsx): nobody to sign out, so no row.
  if (!email) return null
  return (
    <div className="flex items-center justify-center gap-1 text-xs text-muted-foreground">
      {/* ×4: muted "Signed in as {email} · Sign out". */}
      <span className="min-w-0 truncate" data-testid="onboarding-signed-in-as">
        {TEAM_SETUP_COPY.signedIn.replace(`{email}`, email)}
      </span>
      <span aria-hidden>·</span>
      <Button
        type="button"
        variant="link"
        size="sm"
        className="h-auto p-0 text-xs font-normal text-muted-foreground hover:text-foreground"
        onClick={() => void handleSignOut()}
      >
        {TEAM_SETUP_COPY.signOut}
      </Button>
    </div>
  )
}

const CHOICE_TREE: NestedNode = {
  id: `choice`,
  component: `Section`,
  props: {},
  children: [
    {
      id: `choice-create`,
      component: `Row`,
      props: { title: TEAM_SETUP_COPY.welcome.create, subtitle: TEAM_SETUP_COPY.welcome.createHint, icon: `ui-add`, chevron: `right`, pressable: true },
      on: { press: { event: { name: `create` } } },
    },
    {
      id: `choice-join`,
      component: `Row`,
      props: { title: TEAM_SETUP_COPY.welcome.join, subtitle: TEAM_SETUP_COPY.welcome.joinHint, icon: `ui-link`, chevron: `right`, pressable: true },
      on: { press: { event: { name: `join` } } },
    },
  ],
}

function ChoiceStep({ onCreate, onJoin }: { onCreate: () => void; onJoin: () => void }) {
  // EXP-1176: the same frame as the login page: the mark over the title; then
  // the two catalog rows every platform draws (#EXP-2277).
  const copy = TEAM_SETUP_COPY.welcome
  return (
    <div className="w-full space-y-6">
      <BrandHeading title={copy.title} />
      <div data-testid="team-setup-choice">
        <CiSurface
          surfaceId="team-setup-choice"
          tree={CHOICE_TREE}
          onAction={(event) => (event.name === `create` ? onCreate() : onJoin())}
        />
      </div>
    </div>
  )
}
