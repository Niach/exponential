import { useMemo, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import type { NestedNode } from "@exponential_app/eui"
import { TEAM_SETUP, TEAM_SETUP_COPY } from "@exp/domain-contract/team-setup"
import { conceptIcon, FieldError, GlassCard, Input, Label, TeamAvatar } from "@exp/ui"
import { fillPromptTemplate } from "@/lib/prompts"
import { CiSurface } from "@/components/ci/ci-surface"
import { StepCard, StepNav } from "@/components/onboarding/step-card"

const LinkIcon = conceptIcon(`ui-link`)
const WarningIcon = conceptIcon(`ui-warning`)
const COPY = TEAM_SETUP_COPY.join

// Accepts a full invite link (…/invite/<token>) or a bare 64-hex token —
// the form teamInvites.create mints (randomBytes(32).toString("hex")).
export function extractInviteToken(input: string): string | null {
  const trimmed = input.trim()
  if (!trimmed) return null
  const linkMatch = /\/invite\/([A-Za-z0-9]+)/.exec(trimmed)
  if (linkMatch) return linkMatch[1]
  if (/^[0-9a-fA-F]{64}$/.test(trimmed)) return trimmed
  return null
}

/** The welcome's `Join a team`: paste a link, the invite page takes over
 *  (its preview, the accept, then devices and done). */
export function JoinLinkStep({ onBack }: { onBack?: () => void }) {
  const navigate = useNavigate()
  const [link, setLink] = useState(``)
  const [error, setError] = useState<string | null>(null)

  const handleContinue = (e: React.FormEvent) => {
    e.preventDefault()
    const token = extractInviteToken(link)
    if (!token) {
      setError(
        `That doesn't look like an invite link. It should look like ` +
          `${window.location.origin}/invite/…`
      )
      return
    }
    void navigate({ to: `/invite/$token`, params: { token } })
  }

  return (
    <StepCard icon={LinkIcon} title={TEAM_SETUP_COPY.welcome.join} testId="onboarding-join-step">
      <form onSubmit={handleContinue} className="contents">
        <div className="space-y-2 p-6 max-md:p-4">
          <Label htmlFor="onb-invite-link">{COPY.link}</Label>
          <Input
            id="onb-invite-link"
            data-testid="team-setup-join-link"
            value={link}
            onChange={(e) => {
              setLink(e.target.value)
              setError(null)
            }}
            placeholder={COPY.linkPlaceholder}
            autoFocus
            aria-invalid={error ? true : undefined}
            aria-describedby={error ? `onb-invite-link-error` : undefined}
          />
          <FieldError id="onb-invite-link-error">{error}</FieldError>
        </div>
        <StepNav
          onBack={onBack}
          primary={{ label: TEAM_SETUP_COPY.continue, submit: true, disabled: !link.trim() }}
        />
      </form>
    </StepCard>
  )
}

export type InvitePreview = {
  teamName: string
  teamIconUrl: string | null
  inviterName: string | null
  memberCount: number
  members: Array<{ name: string; image: string | null }>
}

/** The JOIN step's invite preview: the team mark, `Join {team}`, who
 *  invited, the members' AvatarGroup; expired / used say so and the caller
 *  shows no accept. `action` = the accept (or sign-in) under it. */
export function InvitePreviewCard({
  invite,
  state,
  action,
}: {
  invite: InvitePreview
  state: `open` | `expired` | `used`
  action?: React.ReactNode
}) {
  const people = useMemo(
    () => [
      ...invite.members.map((m) => ({ name: m.name, ...(m.image ? { src: m.image } : {}) })),
      // Only the first five come along; the rest count toward `+N`.
      ...Array.from({ length: Math.max(0, invite.memberCount - invite.members.length) }, (_, i) => ({ name: `+${i}` })),
    ],
    [invite]
  )
  const tree = useMemo<NestedNode>(
    () => ({
      id: `invite-members`,
      component: `Stack`,
      props: { direction: `horizontal`, justify: `center` },
      children: [{ id: `invite-members-group`, component: `AvatarGroup`, props: { people, max: 5 } }],
    }),
    [people]
  )
  return (
    <GlassCard className="flex flex-col items-center gap-3 px-6 py-6 text-center" data-testid="invite-accept-card">
      <TeamAvatar iconUrl={invite.teamIconUrl} size={TEAM_SETUP.teamImage.markSize} />
      <h2 className="text-xl font-semibold">{fillPromptTemplate(COPY.title, { team: invite.teamName })}</h2>
      {invite.inviterName && (
        <p className="text-sm text-muted-foreground">{fillPromptTemplate(COPY.invitedBy, { inviter: invite.inviterName })}</p>
      )}
      {people.length > 0 && (
        <div className="w-full">
          <CiSurface surfaceId="invite-members" tree={tree} />
        </div>
      )}
      {state !== `open` && (
        <div className="flex items-center gap-2 text-sm text-muted-foreground" data-testid="invite-state">
          <WarningIcon className="size-4" />
          {state === `expired` ? COPY.expired : COPY.used}
        </div>
      )}
      {state === `open` && action && <div className="w-full pt-2">{action}</div>}
    </GlassCard>
  )
}
