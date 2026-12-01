import { useState } from "react"
import { conceptIcon, Button, Input } from "@exp/ui"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"
import { ONBOARDING_COPY } from "@/components/onboarding/onboarding-copy"
import { StepCard, stepAdvanceLabel } from "@/components/onboarding/step-card"

const InviteIcon = conceptIcon(`ui-invite`)
const LinkIcon = conceptIcon(`editor-link`)
const CopyIcon = conceptIcon(`ui-copy`)
const CheckIcon = conceptIcon(`ui-check`)

// Step 3 of the first-run wizard (EXP-725): mint an invite link right after
// the first board, or skip. LINK-ONLY on every client (email invites stay in
// team settings), so the four steps read the same everywhere.
//
// Nothing here reads the `team-invites` Electric shape: the team was created
// seconds ago, so every shape identity just rotated and the old long-poll
// lags; tRPC is the truth for this screen.
export function InviteStep({
  teamId,
  onNext,
}: {
  teamId: string
  onNext: () => void
}) {
  const [inviteUrl, setInviteUrl] = useState<string | null>(null)
  const [generating, setGenerating] = useState(false)
  const [copied, setCopied] = useState(false)

  const handleGenerate = async () => {
    setGenerating(true)
    try {
      const { token } = await trpc.teamInvites.create.mutate(
        { teamId },
        // A failure is this site's own toast: the global mutation-error
        // toast would double it.
        SKIP_ERROR_TOAST
      )
      setInviteUrl(`${window.location.origin}/invite/${token}`)
      setCopied(false)
    } catch (err) {
      failedAction(`create`, `the invite`, err)
    } finally {
      setGenerating(false)
    }
  }

  const handleCopy = async () => {
    if (!inviteUrl) return
    await navigator.clipboard.writeText(inviteUrl)
    setCopied(true)
    window.setTimeout(() => setCopied(false), 2_000)
  }

  return (
    <StepCard
      icon={InviteIcon}
      title={ONBOARDING_COPY.invite.title}
    >
      <div className="space-y-4 p-6">
        {inviteUrl && (
          <div className="flex items-center gap-2">
            <Input
              value={inviteUrl}
              readOnly
              className="text-xs font-mono"
              data-testid="invite-url-input"
            />
            <Button
              variant="outline"
              size="icon"
              onClick={() => void handleCopy()}
              className="shrink-0"
              aria-label={ONBOARDING_COPY.invite.copy}
              title={
                copied ? ONBOARDING_COPY.invite.copied : ONBOARDING_COPY.invite.copy
              }
            >
              {copied ? (
                <CheckIcon className="h-4 w-4" />
              ) : (
                <CopyIcon className="h-4 w-4" />
              )}
            </Button>
          </div>
        )}

        <Button
          variant="outline"
          onClick={() => void handleGenerate()}
          pending={generating}
          data-testid="invite-generate"
        >
          <LinkIcon className="mr-2 h-4 w-4" />
          {ONBOARDING_COPY.invite.generate}
        </Button>

        <div className="flex justify-end">
          <Button
            variant={inviteUrl ? `default` : `outline`}
            onClick={onNext}
            data-testid="onboarding-advance"
          >
            {stepAdvanceLabel(inviteUrl !== null, ONBOARDING_COPY.nav)}
          </Button>
        </div>
      </div>
    </StepCard>
  )
}
