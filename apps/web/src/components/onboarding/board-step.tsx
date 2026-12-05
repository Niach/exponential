import { useEffect, useMemo, useRef, useState } from "react"
import type { NestedNode } from "@exponential_app/eui"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import { DEFAULT_ACCENT_COLOR, type BoardIcon } from "@exp/db-schema/domain"
import { slugPreview, TEAM_SETUP_COPY, type SetupEntry } from "@exp/domain-contract/team-setup"
import { Button, GlassGroup, Pill, conceptIcon } from "@exp/ui"
import { trpc } from "@/lib/trpc-client"
import { invalidateSessionCache } from "@/lib/auth/client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { useCreateBoard, type CreateBoardRepository } from "@/hooks/use-create-board"
import { BoardIdentityRow, BoardPrefixField } from "@/components/board-form-fields"
import {
  GithubRepoPicker,
  type PickerRepo,
  useGithubConnectShortcut,
} from "@/components/github-repo-picker"
import { derivePrefix } from "@/lib/board"
import { fillPromptTemplate } from "@/lib/prompts"
import { CiSurface } from "@/components/ci/ci-surface"
import { StepBody, StepCard, StepNav } from "@/components/onboarding/step-card"

const Github = conceptIcon(`ui-github`)
const X = conceptIcon(`ui-close`)

const COPY = TEAM_SETUP_COPY.board

type LinkedRepo = { id: string; fullName: string }
/** `use:<repositoryId>` | hosted | github | none. */
type RepoChoice = string

export type CreatedBoard = { prefix: string; repository: string | null }

/** The repositories teams.create linked from the source team (newTeam's
 *  copy-from): asked once over tRPC, the new team's shape may still be on
 *  its way. */
function useLinkedRepositories(teamId: string, expected: number): LinkedRepo[] {
  const [repos, setRepos] = useState<LinkedRepo[]>([])
  useEffect(() => {
    if (expected <= 0) return
    let active = true
    void trpc.repositories.list
      .query({ teamId })
      .then((rows) => {
        if (!active) return
        setRepos(
          rows
            .filter((row) => row.provider === `github`)
            .map((row) => ({ id: row.id, fullName: row.fullName }))
        )
      })
      .catch(() => {})
    return () => {
      active = false
    }
  }, [teamId, expected])
  return repos
}

// The BOARD step (team-setup.json): the EXP-862 board form (identity row +
// prefix, defaulting from the team name) and the Code choice (the catalog
// Radio): newTeam's linked repositories first (`Use {repository}`), then a
// new hosted repository (the default when none is linked), a GitHub one,
// none. A repository is never required. Creating the board stamps
// onboarding complete on the first run.
export function BoardStep({
  teamId,
  teamName,
  entry,
  linkedRepositories,
  onBack,
  onSkip,
  onCreated,
}: {
  teamId: string
  teamName: string
  entry: SetupEntry
  linkedRepositories: number
  onBack?: () => void
  onSkip: () => void
  onCreated: (board: CreatedBoard) => void
}) {
  const { createBoard } = useCreateBoard()
  const [name, setName] = useState(teamName)
  const [prefix, setPrefix] = useState(derivePrefix(teamName))
  const [color, setColor] = useState(DEFAULT_ACCENT_COLOR)
  const [icon, setIcon] = useState<BoardIcon>(`code`)
  const [repo, setRepo] = useState<PickerRepo | null>(null)
  const [showPicker, setShowPicker] = useState(false)
  const [saving, setSaving] = useState(false)
  const connectShortcut = useGithubConnectShortcut(teamId)
  const linked = useLinkedRepositories(teamId, linkedRepositories)
  const [choice, setChoice] = useState<RepoChoice | null>(null)
  // The default: the first linked repository, else a new hosted one.
  const picked: RepoChoice = choice ?? (linked[0] ? `use:${linked[0].id}` : `hosted`)
  // A hosted repository created by a try whose board then failed: reused.
  const hostedRef = useRef<{ name: string; id: string } | null>(null)

  const handleNameChange = (value: string) => {
    setName(value)
    setPrefix(derivePrefix(value))
  }

  const canCreate = !!name.trim() && !!prefix.trim() && (picked !== `github` || repo !== null)

  const handleCreate = async () => {
    if (!canCreate || saving) return
    setSaving(true)
    let repository: CreateBoardRepository | undefined
    let repositoryName: string | null = null
    if (picked.startsWith(`use:`)) {
      const id = picked.slice(4)
      repository = { repositoryId: id }
      repositoryName = linked.find((r) => r.id === id)?.fullName ?? null
    } else if (picked === `hosted`) {
      const repoName = slugPreview(name)
      try {
        if (hostedRef.current?.name !== repoName) {
          const { repository: created } = await trpc.repositories.create.mutate(
            { teamId, name: repoName, defaultBranch: `main` },
            SKIP_ERROR_TOAST
          )
          hostedRef.current = { name: repoName, id: created.id }
        }
        repository = { repositoryId: hostedRef.current!.id }
        repositoryName = repoName
      } catch (err) {
        failedAction(`create`, `the repository`, err)
        setSaving(false)
        return
      }
    } else if (picked === `github` && repo) {
      repository = { fullName: repo.fullName, defaultBranch: repo.defaultBranch, private: repo.private }
      repositoryName = repo.fullName
    }
    const result = await createBoard({ teamId, name, prefix, color, icon, repository })
    if (!result.ok) {
      failedAction(`create`, `the board`, result.error.message)
      setSaving(false)
      return
    }
    if (entry === `first`) {
      // The account is onboarded the moment a board exists.
      await trpc.onboarding.complete.mutate().catch(() => {})
      // #EXP-2050: the cached session must not keep saying "not onboarded".
      invalidateSessionCache()
    }
    onCreated({ prefix: prefix.trim(), repository: repositoryName })
  }

  const radioTree = useMemo<NestedNode>(
    () => ({
      id: `team-setup-repo`,
      component: `Radio`,
      props: {
        label: COPY.repo,
        name: `team-setup-repo`,
        value: picked,
        options: [
          ...linked.map((r) => ({ label: fillPromptTemplate(COPY.repoUse, { repository: r.fullName }), value: `use:${r.id}` })),
          { label: COPY.repoHosted, value: `hosted` },
          { label: COPY.repoGithub, value: `github` },
          { label: COPY.repoNone, value: `none` },
        ],
      },
      on: { change: { event: { name: `team-setup-repo` } } },
    }),
    [linked, picked]
  )
  const onRadio = (event: SurfaceActionEvent) => {
    const value = event.payload?.value
    if (typeof value !== `string`) return
    setChoice(value)
    if (value === `github` && !repo) {
      // One-step connect (EXP-390): open the GitHub popup directly when no
      // account is linked; the picker is the return surface either way.
      connectShortcut()
      setShowPicker(true)
    }
  }

  return (
    <StepCard title={COPY.title} testId="onboarding-board-step">
      <StepBody>
        {/* EXP-862: the board form is ONE group on every client — identity
            (icon, colour, name) in one row, then the prefix. #EXP-2502: in
            the step card its rows are the card's, hairline-divided (no
            group frame of their own). */}
        <GlassGroup bare>
          <BoardIdentityRow
            name={name}
            onNameChange={handleNameChange}
            autoFocus
            icon={icon}
            onIconChange={setIcon}
            color={color}
            onColorChange={setColor}
          />
          <BoardPrefixField value={prefix} onChange={setPrefix} />
        </GlassGroup>

        <div data-testid="team-setup-repo">
          <CiSurface surfaceId={`team-setup-repo-${teamId}`} tree={radioTree} onAction={onRadio} />
        </div>

        {picked === `github` &&
          (repo ? (
            <div className="flex items-center gap-2 rounded-md border px-3 py-2 text-sm">
              <Github className="h-4 w-4 shrink-0 text-muted-foreground" />
              <span className="min-w-0 flex-1 truncate">{repo.fullName}</span>
              <Pill type="button" mode="action" onClick={() => setRepo(null)}>
                <X />
                Change
              </Pill>
            </div>
          ) : showPicker ? (
            <GithubRepoPicker teamId={teamId} onSelect={setRepo} />
          ) : (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="w-full justify-start text-muted-foreground"
              onClick={() => {
                connectShortcut()
                setShowPicker(true)
              }}
            >
              <Github className="mr-2 h-4 w-4" />
              {COPY.repoGithub}
            </Button>
          ))}
      </StepBody>
      <StepNav
        onBack={onBack}
        onSkip={onSkip}
        busy={saving}
        primary={{ label: COPY.create, onClick: () => void handleCreate(), disabled: !canCreate }}
      />
    </StepCard>
  )
}
