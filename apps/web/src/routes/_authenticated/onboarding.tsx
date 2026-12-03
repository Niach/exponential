import { useEffect, useMemo, useState } from "react"
import { createFileRoute, useNavigate, useRouter } from "@tanstack/react-router"
import { and, eq, isNull, useLiveQuery } from "@tanstack/react-db"
import { useSession } from "@/hooks/use-session"
import { hasCompletedOnboarding } from "@/lib/auth/app-user"
import { trpc } from "@/lib/trpc-client"
import { OnboardingWizard, type WizardTeam } from "@/components/onboarding/wizard"
import {
  onboardingStart,
  parseOnboardingSearch,
  type OnboardingSearch,
  type OnboardingStart,
  type ResumeSignals,
} from "@/components/onboarding/team-setup-entry"
import {
  boardCollection,
  deviceCollection,
  teamInviteCollection,
  teamMemberCollection,
} from "@/lib/collections"
import { listedDevices } from "@/lib/steer-devices"
import type { Device } from "@/db/schema"
import { pageTitle } from "@/lib/page-title"
import { readPendingInvite } from "@/lib/pending-invite"

// #EXP-2277 (team-setup.json ENTRIES): `/onboarding` runs THE team setup
// flow. `?entry=new&from=<teamId>` = a New team (the switchers' New team
// row); else the entry is derived (`setupEntry`): a pending invite = the
// invite page, no team = first (welcome), a team not onboarded yet = a
// resumed first (owner) or a join (a claimed email invite), onboarded = the
// team. `?step=invite|people|devices` is the shots pipeline's capture hook
// (the seeded starter owns a board-less team and must never create one).
export const Route = createFileRoute(`/_authenticated/onboarding`)({
  head: () => ({ meta: [{ title: pageTitle(`Get started`) }] }),
  ssr: false,
  validateSearch: (search: Record<string, unknown>): OnboardingSearch => parseOnboardingSearch(search),
  component: OnboardingPage,
})

/** The resume signals of the default team, off the synced shapes (null
 *  until every one answered). */
function useResumeSignals(teamId: string | null, userId: string | undefined): ResumeSignals | null {
  const { data: members, isReady: membersReady } = useLiveQuery(
    (query) =>
      teamId ? query.from({ m: teamMemberCollection }).where(({ m }) => eq(m.teamId, teamId)) : undefined
  )
  const { data: boards, isReady: boardsReady } = useLiveQuery(
    (query) =>
      teamId ? query.from({ b: boardCollection }).where(({ b }) => eq(b.teamId, teamId)) : undefined
  )
  const { data: invites, isReady: invitesReady } = useLiveQuery(
    (query) =>
      teamId
        ? query.from({ i: teamInviteCollection }).where(({ i }) => and(eq(i.teamId, teamId), isNull(i.acceptedAt)))
        : undefined
  )
  const { data: devices, isReady: devicesReady } = useLiveQuery(
    (query) => (userId ? query.from({ d: deviceCollection }).where(({ d }) => eq(d.userId, userId)) : undefined)
  )
  return useMemo(() => {
    if (!teamId || !userId || !membersReady || !boardsReady || !invitesReady || !devicesReady) return null
    const mine = listedDevices((devices ?? []) as Device[])
    return {
      ownsTeam: (members ?? []).some((m) => m.userId === userId && m.role === `owner`),
      hasBoard: (boards ?? []).some((b) => !b.deletedAt),
      hasPeople: (invites ?? []).length > 0 || (members ?? []).some((m) => m.userId !== userId),
      sharedDevice: mine.some((d) => (d.sharedTeamIds ?? []).includes(teamId)),
      ownsDevice: mine.length > 0,
    }
  }, [teamId, userId, members, boards, invites, devices, membersReady, boardsReady, invitesReady, devicesReady])
}

const RESUME_WAIT_MS = 4_000
const FALLBACK_SIGNALS: ResumeSignals = {
  ownsTeam: true,
  hasBoard: false,
  hasPeople: false,
  sharedDevice: false,
  ownsDevice: false,
}

// We decide from TEAM EXISTENCE (teams.getDefault — never creates), not
// from the onboarding flag alone: the session cookie's flag can be up to 5
// minutes stale, and a completed user who deleted their last team must land
// back on the welcome, not bounce forever.
function OnboardingPage() {
  const navigate = useNavigate()
  const router = useRouter()
  const search = Route.useSearch()
  const { data: session } = useSession()
  const userId = session?.user?.id
  const newTeam = search.entry === `new`
  // undefined = not asked yet; null = no team.
  const [team, setTeam] = useState<WizardTeam | null | undefined>(undefined)
  const [pendingInvite] = useState(() => readPendingInvite())

  useEffect(() => {
    if (!userId || newTeam || pendingInvite) return
    let active = true
    void trpc.teams.getDefault.query().then(({ team: found }) => {
      if (active) setTeam(found ? { id: found.id, slug: found.slug, name: found.name } : null)
    })
    return () => {
      active = false
    }
  }, [userId, newTeam, pendingInvite])

  const synced = useResumeSignals(team?.id ?? null, userId)
  // A shape that never answers must not strand the page: after a beat the
  // resumed run starts as before #EXP-2277 (an owner at the board step).
  const [waited, setWaited] = useState(false)
  useEffect(() => {
    if (!team) return
    const timer = window.setTimeout(() => setWaited(true), RESUME_WAIT_MS)
    return () => window.clearTimeout(timer)
  }, [team])
  const signals = synced ?? (waited ? FALLBACK_SIGNALS : null)
  const onboarded = hasCompletedOnboarding(session?.user)

  // Decided ONCE: a share or a board made mid-run must not restart it.
  const [start, setStart] = useState<OnboardingStart | null>(null)
  useEffect(() => {
    if (start || !session?.user) return
    if (newTeam) {
      setStart(onboardingStart({ search, pendingInvite: null, onboarded, team: null, signals: null }))
      return
    }
    // EXP-1132: an invite opened before signing in whose redirect got lost
    // on the way: join that team instead of offering create-or-join. The
    // invite page clears the token on every outcome, so this resumes once.
    if (pendingInvite) {
      setStart(onboardingStart({ search, pendingInvite, onboarded, team: null, signals: null }))
      return
    }
    if (team === undefined) return
    // A team the person is not onboarded on waits for its signals; a
    // completed one or none needs none.
    if (team && !onboarded && signals === null) return
    setStart(onboardingStart({ search, pendingInvite: null, onboarded, team, signals }))
  }, [start, session, newTeam, pendingInvite, team, signals, onboarded, search])

  useEffect(() => {
    if (start?.kind === `invite`) {
      void navigate({ to: `/invite/$token`, params: { token: start.token }, replace: true })
    } else if (start?.kind === `team`) {
      void navigate({ to: `/t/$teamSlug`, params: { teamSlug: start.slug } })
    }
  }, [start, navigate])

  if (start?.kind !== `wizard`) return null

  return (
    <OnboardingWizard
      entry={start.entry}
      initialStep={start.step}
      team={start.entry === `newTeam` ? null : (team ?? null)}
      sourceTeamId={newTeam ? (search.from ?? null) : null}
      onClose={
        newTeam
          ? () => {
              if (window.history.length > 1) router.history.back()
              else void navigate({ to: `/` })
            }
          : undefined
      }
    />
  )
}
