import type { CSSProperties } from "react"
import { ExponentialLogo, cn, useIsMobile, useKeyboardInset } from "@exp/ui"
import { composerPresentation } from "@exp/domain-contract/new-composer"
import { HOME_GEOMETRY } from "@exp/domain-contract/home-greeting"
import { HOME_TEST_IDS } from "@exp/domain-contract/home-greeting"
import { GettingStartedSection } from "@/components/getting-started/getting-started-section"
import type { LaunchComposerHome } from "@/hooks/use-launch-composer"
import { NewComposer } from "@/components/new-composer/new-composer"
import { PhoneComposerStage } from "@/components/new-composer/phone-composer-stage"
import { formFactorOf } from "@/components/new-composer/new-composer-model"
import { useNewComposer } from "@/components/new-composer/use-new-composer"
import { useEnsureAssistant } from "@/hooks/use-ensure-assistant"
import { useSession } from "@/hooks/use-session"
import { useTeamBoardsWithReady, useTeamUsers } from "@/hooks/use-team-data"
import type { Team } from "@/db/schema"
import type { SteerDevice } from "@/lib/steer-devices"
import type { HomeSeed } from "@/components/home/use-home-seed"

// EXP-1253 / #EXP-2027: THE home column (composer-home.json), shared by the
// team-less `/home` (web md+) and the phones' `/t/$teamSlug/agent`: the
// DAWN, the agent row + the composer (or the relay-less line), then, while
// the team has no board, Getting started. Nothing else.

/** The home column: the dawn + the composer (or the relay-less line), then
 *  Getting started while the team has no board; nothing else. */
export function HomeColumn({
  team,
  isMember,
  steerEnabled,
  devices,
  seed,
  onSeedConsumed,
  home = null,
}: {
  /** The page's team (Home: the default team, keying the draft). */
  team: Team
  isMember: boolean
  steerEnabled: boolean
  devices: SteerDevice[] | null
  /** @deprecated the composer reads the effective team's roster itself. */
  users?: unknown[]
  seed: HomeSeed | null
  onSeedConsumed: () => void
  /** #EXP-2027: the team-less Home (every member team). */
  home?: LaunchComposerHome | null
}) {
  const { boards, boardsReady } = useTeamBoardsWithReady(team.id)
  const isMobile = useIsMobile()
  const gettingStarted =
    isMember && boardsReady && boards.length === 0 ? (
      <GettingStartedSection team={team} teamSlug={team.slug} />
    ) : null
  return (
    <div className={isMobile ? `flex min-h-0 flex-1 flex-col` : `flex flex-col`}>
      {/* #EXP-2696: phones host the composer's sheet / full-screen page (no dawn). */}
      {!isMobile && <HomeDawn />}
      {steerEnabled ? (
        // Keyed by team: the composer's repo pick and seed latches are
        // one-shot per mount, so a /t/a/agent → /t/b/agent navigation
        // remounts it instead of carrying team A's repo into team B.
        <ComposerPane
          key={team.id}
          team={team}
          devices={devices}
          seed={seed}
          onSeedConsumed={onSeedConsumed}
          home={home}
        />
      ) : (
        <p className="text-center text-sm text-muted-foreground">
          Live steering is unavailable on this instance.
        </p>
      )}
      {/* EXP-1270: a board-less team's Getting started block (members only:
          meaningless before the viewer's own member row has synced). */}
      {/* md+: under the composer. Phones: ABOVE the dawn (the card is
          pinned low), the same gap under it. */}
      {gettingStarted && (
        <div
          className="max-md:order-first max-md:mb-[var(--home-gap)]"
          style={
            {
              marginTop: HOME_GEOMETRY.composerToGettingStarted,
              "--home-gap": `${HOME_GEOMETRY.composerToGettingStarted}px`,
            } as CSSProperties
          }
        >
          {gettingStarted}
        </div>
      )}
    </div>
  )
}

/** FEED-100: the DAWN, the big brand mark's top HALF rising over the
 *  composer (a21db0ce4): a clip of half the mark's height with the logo at
 *  its top, FADING toward the card it stands on (EXP-1314: solid for its top
 *  third, no gap). The IDE's `dawn` on every client: 440px at most, ~69% of
 *  the column (the IDE's mark-to-card ratio), 2.5% ink; phones = the natives'
 *  240pt mark (iOS `HomeDawn`, Android `DAWN_MARK`). Decoration only. */
export function HomeDawn() {
  return (
    <div
      aria-hidden
      data-testid={HOME_TEST_IDS.mark}
      className="pointer-events-none mx-auto aspect-[2/1] w-[min(440px,69%)] max-md:w-[240px] shrink-0 overflow-hidden text-foreground opacity-[0.025] [mask-image:linear-gradient(black_33%,transparent)] select-none"
    >
      <ExponentialLogo variant="light" size={440} className="h-auto w-full" />
    </div>
  )
}

/** Mounted only with steering on. #EXP-2696 (new-composer.json): md+ hosts
 *  THE New composer INLINE in place of the agent row + card (no close, no
 *  expand); phones (plan v4) dock it as a sheet on the page's bottom for a
 *  chat tab and grow it over the page for the Issue tab. */
export function ComposerPane({
  team,
  devices,
  seed,
  onSeedConsumed,
  home = null,
}: {
  team: Team
  devices: SteerDevice[] | null
  seed: HomeSeed | null
  onSeedConsumed: () => void
  home?: LaunchComposerHome | null
}) {
  const { data: authSession } = useSession()
  const me = authSession?.user?.id ?? null
  const isMobile = useIsMobile()
  const { inset: keyboard } = useKeyboardInset()
  // S-3: the viewer's Assistant exists before the tabs list it.
  // #EXP-2027: Home has no current team (an account-level ask).
  useEnsureAssistant(home ? null : team.id)
  const model = useNewComposer({
    team,
    me,
    devices,
    seed,
    onSeedConsumed,
    seedTeam: home?.seedTeam ?? null,
    formFactor: formFactorOf(isMobile),
  })
  // #EXP-2027: `@` lists the roster of the team the send lands in.
  const { users } = useTeamUsers(model.launch.teamId)
  const presentation = composerPresentation(formFactorOf(isMobile), false, `home`, model.target.kind)
  const composer = <NewComposer model={model} users={users} me={me} presentation={presentation} autoFocus={false} />
  if (presentation !== `sheet` && presentation !== `fullscreen`) return composer
  // The page's column pads its sides and (keyboard closed) its bottom: the
  // sheet docks edge to edge on the page's bottom instead.
  return (
    <PhoneComposerStage
      full={presentation === `fullscreen`}
      className={cn(`-mx-4`, keyboard === 0 && `-mb-[max(1.5rem,env(safe-area-inset-bottom))]`)}
    >
      <div
        className={cn(
          `flex min-h-0 flex-col px-3`,
          keyboard === 0 ? `pb-[max(0.75rem,env(safe-area-inset-bottom))]` : `pb-3`,
          presentation === `fullscreen` && `flex-1`
        )}
      >
        {composer}
      </div>
    </PhoneComposerStage>
  )
}
