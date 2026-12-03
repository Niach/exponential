import { useState, useEffect, useRef } from "react"
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router"
import { useSession } from "@/hooks/use-session"
import { trpc } from "@/lib/trpc-client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { TEAM_SETUP, TEAM_SETUP_COPY } from "@exp/domain-contract/team-setup"
import {
  Button,
  GlassCard,
  IconDisc,
  SkeletonRows,
} from "@exp/ui"
import { Users } from "lucide-react"
import { pageTitle } from "@/lib/page-title"
import {
  clearPendingInviteFor,
  readPendingInvite,
  rememberPendingInvite,
} from "@/lib/pending-invite"
import { fillPromptTemplate } from "@/lib/prompts"
import { OnboardingWizard, WizardFrame, type WizardTeam } from "@/components/onboarding/wizard"
import { SetupStepper } from "@/components/onboarding/setup-surface"
import { InvitePreviewCard } from "@/components/onboarding/join-step"

export const Route = createFileRoute(`/invite/$token`)({
  head: () => ({ meta: [{ title: pageTitle(`Team invite`) }] }),
  component: InviteAcceptPage,
  ssr: false,
})

function InviteAcceptPage() {
  const { token } = Route.useParams()
  const navigate = useNavigate()
  // EXP-1132: nothing renders until the session resolves — right after the
  // OAuth return a signed-in viewer used to see "Sign in or create account"
  // for a beat and be sent back to login.
  const { data: session, isPending: sessionPending } = useSession()
  const [accepting, setAccepting] = useState(false)
  // The invite itself could not be read (bad/expired link): the page's
  // "Invalid invite" state. A failed accept is a toast.
  const [error, setError] = useState<string | null>(null)
  // EXP-1169: the team this visit joined. Set on every successful accept;
  // `JoinedGate` then decides between the devices step and the team.
  const [joined, setJoined] = useState<JoinedTeam | null>(null)
  const success = joined !== null
  // EXP-630: a used invite may be the viewer's OWN placeholder invite — the
  // session hook stamps it accepted the moment they sign in through the
  // mailbox, before this page is reached. `getByToken` cannot tell (the
  // placeholder id is not public), so a signed-in viewer probes `accept`
  // once: it answers alreadyMember for the invitee and errors for anyone
  // else, who then sees the used-state as before. `null` = probing.
  const [usedForViewer, setUsedForViewer] = useState<boolean | null>(null)

  const [invite, setInvite] = useState<{
    teamName: string
    teamIconUrl: string | null
    inviterName: string | null
    memberCount: number
    members: Array<{ name: string; image: string | null }>
    role: string
    acceptedAt: Date | null
    expiresAt: Date
  } | null>(null)
  const [loading, setLoading] = useState(true)

  // Fetch invite details on mount
  useEffect(() => {
    trpc.teamInvites.getByToken
      .query({ token })
      .then(({ invite }) => {
        setInvite({
          ...invite,
          acceptedAt: invite.acceptedAt ? new Date(invite.acceptedAt) : null,
          expiresAt: new Date(invite.expiresAt),
        })
        setLoading(false)
      })
      .catch((err) => {
        clearPendingInviteFor(token)
        setError(err.message || `Invalid or expired invite link`)
        setLoading(false)
      })
  }, [token])

  const handleAccept = async () => {
    setAccepting(true)
    try {
      const { team } = await trpc.teamInvites.accept.mutate(
        { token },
        SKIP_ERROR_TOAST
      )
      clearPendingInviteFor(token)
      setJoined({ id: team.id, slug: team.slug, name: team.name })
    } catch (err: unknown) {
      // An accept is idempotent (a member answers alreadyMember): Retry.
      failedAction(`accept`, `the invite`, err, {
        retry: () => void handleAccept(),
      })
      setAccepting(false)
    }
  }

  const inviteUsed = !!invite?.acceptedAt
  const viewerLoggedIn = !!session?.user
  useEffect(() => {
    if (!inviteUsed || !viewerLoggedIn || usedForViewer !== null) return
    let cancelled = false
    trpc.teamInvites.accept
      .mutate({ token }, { context: { skipErrorToast: true } })
      .then(({ team }) => {
        if (cancelled) return
        clearPendingInviteFor(token)
        setUsedForViewer(false)
        setJoined({ id: team.id, slug: team.slug, name: team.name })
      })
      .catch(() => {
        if (cancelled) return
        clearPendingInviteFor(token)
        setUsedForViewer(true)
      })
    return () => {
      cancelled = true
    }
  }, [inviteUsed, viewerLoggedIn, usedForViewer, token])

  // EXP-1132: remember the invite across the sign-in detour; once the
  // visitor comes back signed in, finish what they started — the accept runs
  // by itself instead of asking for a second click. Anything that lands them
  // on onboarding instead resumes here from the remembered token.
  const inviteOpen =
    !!invite && !invite.acceptedAt && invite.expiresAt >= new Date()
  const autoAccepted = useRef(false)
  useEffect(() => {
    if (loading || sessionPending || !invite) return
    if (!inviteOpen) {
      if (!invite.acceptedAt) clearPendingInviteFor(token)
      return
    }
    if (!viewerLoggedIn) {
      rememberPendingInvite(token)
      return
    }
    if (autoAccepted.current || readPendingInvite() !== token) return
    autoAccepted.current = true
    // Consumed on the attempt: a failed accept (an expired link, ...) shows its
    // error here once and never bounces onboarding back to this page.
    clearPendingInviteFor(token)
    void handleAccept()
    // handleAccept is a fresh closure each render; the ref makes this once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loading, sessionPending, invite, inviteOpen, viewerLoggedIn, token])

  // The probe above decides whether a used invite is the viewer's own.
  const probing = inviteUsed && viewerLoggedIn && usedForViewer === null

  if (loading || sessionPending || (probing && !success)) {
    return (
      <div className="flex min-h-screen items-center justify-center p-4">
        <SkeletonRows dot={false} className="w-full max-w-md" />
      </div>
    )
  }

  // #EXP-2277 (team-setup.json JOIN): after the accept the flow goes on in
  // the same frame: devices (default unticked), then done.
  if (joined) return <OnboardingWizard entry="join" initialStep="devices" team={joined} />

  const isExpired = !!invite && invite.expiresAt < new Date()
  const isUsed = inviteUsed && (!viewerLoggedIn || usedForViewer === true)

  if (!invite) {
    return (
      <div className="flex min-h-screen items-center justify-center p-4">
        <GlassCard className="flex flex-col gap-6 py-6 backdrop-blur-md w-full max-w-md">
          <div className="grid gap-2 px-6 text-center">
            <IconDisc icon={Users} className="mx-auto mb-4" />
            <div className="leading-none font-semibold">Invalid invite</div>
            <div className="text-sm text-muted-foreground">{error}</div>
          </div>
          <div className="px-6">
            <Button
              variant="outline"
              className="w-full"
              onClick={() =>
                navigate({
                  to: `/t/$teamSlug`,
                  params: { teamSlug: `default` },
                })
              }
            >
              Go to your team
            </Button>
          </div>
        </GlassCard>
      </div>
    )
  }

  return (
    <WizardFrame top={<SetupStepper entry="join" step="join" />}>
      <InvitePreviewCard
        invite={invite}
        state={isExpired ? `expired` : isUsed ? `used` : `open`}
        action={
          viewerLoggedIn ? (
            <Button
              className="w-full"
              onClick={handleAccept}
              pending={accepting}
              data-testid={TEAM_SETUP.testIds.advance}
            >
              {fillPromptTemplate(TEAM_SETUP_COPY.join.accept, { team: invite.teamName })}
            </Button>
          ) : (
            /* Signup and login are one merged page (EXP-188), so a
               single button covers both. */
            <Button className="w-full" asChild>
              <Link to="/auth/login" search={{ redirect: `/invite/${token}` }}>
                Sign in or create account
              </Link>
            </Button>
          )
        }
      />
    </WizardFrame>
  )
}

type JoinedTeam = WizardTeam
