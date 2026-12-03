import {
  doneRows,
  TEAM_SETUP,
  TEAM_SETUP_COPY,
  type SetupEntry,
  type SetupResult,
} from "@exp/domain-contract/team-setup"
import {
  Button,
  conceptIcon,
  GettingStartedRow,
  GlassGroup,
  GlassSectionHeader,
  TeamAvatar,
  useIsMobile,
} from "@exp/ui"
import type { Team } from "@/db/schema"
import { useTeamById } from "@/hooks/use-team-data"
import { useGettingStartedProgress } from "@/hooks/use-getting-started-progress"
import { fillPromptTemplate } from "@/lib/prompts"

const DoneIcon = conceptIcon(`ui-success`)
const COPY = TEAM_SETUP_COPY.done

/** The next three NOT done Getting started rows (getting-started.json), once
 *  the team has synced in. */
function NextRows({ team, onOpen }: { team: Team; onOpen: () => void }) {
  const phone = useIsMobile()
  const { loading, entries } = useGettingStartedProgress(team)
  const next = loading ? [] : entries.filter((entry) => !entry.done).slice(0, 3)
  if (next.length === 0) return null
  return (
    <GlassGroup data-testid="team-setup-next">
      <GlassSectionHeader label={COPY.next} />
      {next.map((entry) => (
        <GettingStartedRow key={entry.key} entry={{ ...entry, next: false }} phone={phone} onSelect={onOpen} />
      ))}
    </GlassGroup>
  )
}

// The DONE step (team-setup.json): the team mark, `{team} is ready`, the
// `Set up` rows of what this run did (`doneRows`), the next three open
// Getting started rows, the full-width `Open {team}` (which stamps
// onboarding complete: a skipped board never did).
export function DoneStep({
  teamId,
  imageUrl,
  entry,
  result,
  opening,
  onOpen,
}: {
  teamId: string
  /** The image just uploaded: the mark until the team has synced in. */
  imageUrl: string | null
  entry: SetupEntry
  result: SetupResult
  opening: boolean
  onOpen: () => void
}) {
  const team = useTeamById(teamId)
  const rows = doneRows(entry, result)
  return (
    <div className="space-y-4" data-testid="onboarding-done-step">
      <div className="flex flex-col items-center gap-3 pt-6 text-center">
        <TeamAvatar iconUrl={team?.iconUrl ?? imageUrl} size={TEAM_SETUP.teamImage.markSize} />
        <h2 className="text-2xl font-semibold">{fillPromptTemplate(COPY.title, { team: result.team })}</h2>
      </div>
      {rows.length > 0 && (
        <GlassGroup data-testid="team-setup-done-rows">
          <GlassSectionHeader label={COPY.setUp} />
          {rows.map((row) => (
            <div key={row.title} className="flex items-center gap-3 px-4 py-2.5">
              <DoneIcon className="size-4 shrink-0 text-muted-foreground" />
              <div className="min-w-0 flex-1">
                <div className="truncate text-sm">{row.title}</div>
                {row.subtitle && <div className="truncate text-xs text-muted-foreground">{row.subtitle}</div>}
              </div>
            </div>
          ))}
        </GlassGroup>
      )}
      {team && <NextRows team={team} onOpen={onOpen} />}
      <Button
        className="w-full"
        pending={opening}
        onClick={onOpen}
        data-testid={TEAM_SETUP.testIds.advance}
      >
        {fillPromptTemplate(COPY.open, { team: result.team })}
      </Button>
    </div>
  )
}
