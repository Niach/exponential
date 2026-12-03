import { useEffect, useMemo, useState } from "react"
import { and, eq, useLiveQuery } from "@tanstack/react-db"
import { TRPCClientError } from "@trpc/client"
import { teamImageUploadPath } from "@exp/domain-contract/team-image"
import {
  offersCopyFrom,
  slugPreview,
  TEAM_SETUP,
  TEAM_SETUP_COPY,
  type SetupEntry,
} from "@exp/domain-contract/team-setup"
import {
  conceptIcon,
  FieldError,
  Input,
  Label,
  Switch,
  TeamImageRow,
} from "@exp/ui"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { repositoryCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { useTeamById } from "@/hooks/use-team-data"
import { useOwnDevices } from "@/components/device-setup"
import { fillPromptTemplate } from "@/lib/prompts"
import { StepCard, StepNav } from "@/components/onboarding/step-card"

const TeamIcon = conceptIcon(`ui-team`)
const COPY = TEAM_SETUP_COPY.team

export type CreatedTeam = {
  team: { id: string; slug: string; name: string }
  /** GitHub repositories teams.create linked from the source team. */
  linkedRepositories: number
  /** The source team the devices step pre-ticks from (copy-from on). */
  copiedFrom: string | null
  /** The uploaded image as picked (an object URL), until the team syncs in. */
  imageUrl: string | null
}

/** newTeam's copy-from switch: shown only when the source team has a linked
 *  GitHub repository or one of the person's devices is shared with it
 *  (`offersCopyFrom`); `onOffered` tells the step whether it applies. */
function CopyFromRow({
  sourceTeamId,
  checked,
  disabled,
  onCheckedChange,
  onOffered,
}: {
  sourceTeamId: string
  checked: boolean
  disabled: boolean
  onCheckedChange: (checked: boolean) => void
  onOffered: (offered: boolean) => void
}) {
  const source = useTeamById(sourceTeamId)
  const { data: repos } = useLiveQuery((query) =>
    query
      .from({ r: repositoryCollection })
      .where(({ r }) => and(eq(r.teamId, sourceTeamId), eq(r.provider, `github`)))
  )
  const devices = useOwnDevices()
  const shared = (devices ?? []).filter((d) => d.sharedTeamIds?.includes(sourceTeamId)).length
  const offered = source !== null && offersCopyFrom({ linkedRepositories: repos?.length ?? 0, sharedDevices: shared })
  useEffect(() => {
    onOffered(offered)
  }, [offered, onOffered])
  if (!offered || !source) return null
  return (
    <div className="flex items-start gap-3">
      <div className="min-w-0 flex-1">
        <Label htmlFor="team-setup-copy-from" className="leading-snug">
          {fillPromptTemplate(COPY.copyFrom, { team: source.name })}
        </Label>
        <p className="mt-1 text-xs text-muted-foreground">{COPY.copyFromHint}</p>
      </div>
      <Switch
        id="team-setup-copy-from"
        data-testid="team-setup-copy-from"
        checked={checked}
        onCheckedChange={onCheckedChange}
        disabled={disabled}
      />
    </div>
  )
}

// The TEAM step (team-setup.json): the name, the muted URL it gets, the team
// image (uploaded right after teams.create: the upload path is owner-only),
// and on a New team the ONE copy-from switch. A refused name is inline; any
// other failure is the failed-action toast.
export function TeamStep({
  entry,
  sourceTeamId,
  onBack,
  onCreated,
}: {
  entry: SetupEntry
  sourceTeamId: string | null
  onBack?: () => void
  onCreated: (created: CreatedTeam) => void
}) {
  const [name, setName] = useState(``)
  const [image, setImage] = useState<File | null>(null)
  const [copyFrom, setCopyFrom] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [offered, setOffered] = useState(false)

  // The picked file's preview in the mark (revoked when replaced).
  const preview = useMemo(() => (image ? URL.createObjectURL(image) : null), [image])
  useEffect(() => () => {
    if (preview) URL.revokeObjectURL(preview)
  }, [preview])

  const origin = typeof window === `undefined` ? `` : window.location.origin
  const copiesFrom = entry === `newTeam` && offered && copyFrom ? sourceTeamId : null

  const handleCreate = async (e?: React.FormEvent) => {
    e?.preventDefault()
    const trimmed = name.trim()
    if (!trimmed || saving) return
    setSaving(true)
    setError(null)
    try {
      const { team, linkedRepositories } = await trpc.teams.create.mutate(
        { name: trimmed, ...(copiesFrom ? { copyFromTeamId: copiesFrom } : {}) },
        SKIP_ERROR_TOAST
      )
      let imageUrl: string | null = null
      if (image) {
        try {
          const body = new FormData()
          body.append(`file`, image)
          const response = await fetch(teamImageUploadPath(team.id), {
            method: `POST`,
            body,
            credentials: `same-origin`,
          })
          if (!response.ok) {
            const result = (await response.json().catch(() => null)) as { error?: string } | null
            throw new Error(result?.error ?? `Upload failed`)
          }
          imageUrl = URL.createObjectURL(image)
        } catch (uploadError) {
          // The flow goes on: the image can be set in Settings › General.
          failedAction(`upload`, `the team image`, uploadError)
        }
      }
      onCreated({
        team: { id: team.id, slug: team.slug, name: team.name },
        linkedRepositories,
        copiedFrom: copiesFrom,
        imageUrl,
      })
    } catch (err) {
      if (err instanceof TRPCClientError && err.data?.code === `BAD_REQUEST`) {
        setError(err.message)
      } else {
        failedAction(`create`, `the team`, err)
      }
      setSaving(false)
    }
  }

  return (
    <StepCard icon={TeamIcon} title={entry === `newTeam` ? COPY.newTitle : COPY.title} testId="onboarding-team-step">
      <form onSubmit={(e) => void handleCreate(e)} className="contents">
        <div className="space-y-4 p-6 max-md:p-4">
          <div className="space-y-2">
            <Label htmlFor="onb-team-name">{COPY.name}</Label>
            <Input
              id="onb-team-name"
              data-testid="team-setup-name"
              value={name}
              onChange={(e) => {
                setName(e.target.value)
                setError(null)
              }}
              placeholder={COPY.namePlaceholder}
              autoFocus
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? `onb-team-name-error` : undefined}
            />
            <FieldError id="onb-team-name-error">{error}</FieldError>
            <p className="truncate text-xs text-muted-foreground" data-testid="team-setup-slug">
              {`${origin}/t/${slugPreview(name)}`}
            </p>
          </div>
          <TeamImageRow
            iconUrl={preview}
            busy={saving}
            markSize={TEAM_SETUP.teamImage.markSize}
            className="px-0 py-0"
            onUpload={setImage}
            onRemove={() => setImage(null)}
          />
          {entry === `newTeam` && sourceTeamId && (
            <CopyFromRow
              sourceTeamId={sourceTeamId}
              checked={copyFrom}
              disabled={saving}
              onCheckedChange={setCopyFrom}
              onOffered={setOffered}
            />
          )}
        </div>
        <StepNav
          onBack={onBack}
          busy={saving}
          primary={{ label: COPY.create, submit: true, disabled: !name.trim() }}
        />
      </form>
    </StepCard>
  )
}
