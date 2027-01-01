import { useRef, useState } from "react"
import { trpc } from "@/lib/trpc-client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { DELETE_ACCOUNT_CHATS, deleteAccountPrompt, promptActions } from "@/lib/prompts"
import { invalidateSessionCache, authClient } from "@/lib/auth/client"
import { isStepUpRefusal, useStepUp } from "@/lib/step-up"
import { StepUpDialog } from "@/components/account/step-up-dialog"
import { signOutSealedFiles } from "@/lib/enet/sealed-files"
import { useSession } from "@/hooks/use-session"
import {
  Button,
  conceptIcon,
  GlassRow,
  GlassSectionHeader,
  Input,
  Label,
  Prompt,
} from "@exp/ui"

const UiDeleteIcon = conceptIcon(`ui-delete`)

// Self-service account deletion (store policy: users must be able to delete
// their account without emailing support; the native apps expose the same
// users.deleteAccount mutation). Type-your-email confirm mirrors the
// team-delete danger zone.
const deleteCopy = deleteAccountPrompt()

export function DeleteAccountSection() {
  const { data: session } = useSession()
  const email = session?.user?.email ?? ``
  const [showDialog, setShowDialog] = useState(false)
  const [confirmation, setConfirmation] = useState(``)
  const [deleting, setDeleting] = useState(false)
  const deleted = useRef(false)

  // "Confirm it's you" (fixtures/step-up.json) when the server asks for a
  // fresh sign-in: over this dialog, then the deletion goes on by itself.
  const stepUp = useStepUp((message) => {
    failedAction(`delete`, `your account`, undefined, { description: message })
    setDeleting(false)
  })

  const deleteOnce = async (): Promise<`not-fresh` | void> => {
    setDeleting(true)
    try {
      await trpc.users.deleteAccount.mutate({ confirm: true }, SKIP_ERROR_TOAST)
      deleted.current = true
      // The users-row delete already cascaded the server session; this just
      // clears the local cookie before landing on the login page.
      await authClient.signOut().catch(() => {})
      await signOutSealedFiles().catch(() => {})
      invalidateSessionCache()
      window.location.href = `/auth/login`
    } catch (err) {
      if (isStepUpRefusal(err)) return `not-fresh`
      failedAction(`delete`, `your account`, err)
      setDeleting(false)
    }
  }

  const handleDelete = async () => {
    if (confirmation !== email || deleting) return
    await stepUp.run(deleteOnce)
    // Waiting for the sheet: the dialog under it stays as it was typed.
    if (!deleted.current) setDeleting(false)
  }

  const closeDialog = () => {
    setShowDialog(false)
    setConfirmation(``)
  }

  return (
    <>
      <div>
        <GlassSectionHeader
          label="Danger zone"
          className="[&>span]:text-destructive"
        />
        <GlassRow className="justify-between gap-3">
          <span className="min-w-0 text-sm text-muted-foreground">
            Permanently delete your account and every team where nobody
            else has joined.
          </span>
          <Button
            variant="destructive"
            size="xs"
            className="shrink-0"
            onClick={() => setShowDialog(true)}
          >
            <UiDeleteIcon />
            Delete account
          </Button>
        </GlassRow>
      </div>

      <Prompt
        open={showDialog}
        onOpenChange={(open) => {
          if (!open) closeDialog()
        }}
        busy={deleting}
        className="sm:max-w-lg"
        title={deleteCopy.title}
        // The consequences list stands IN PLACE of the contract body (the
        // entry's web `slot`). Rendered AS the body so the card announces it.
        // Accurate per-team consequences (REV2-55/REV2-36): a solo team is
        // destroyed, a shared team survives.
        body={
          <ul className="list-disc space-y-1 pl-5">
            <li>
              Teams where nobody else has joined are deleted with all their
              boards, issues and files.
            </li>
            <li>
              Teams you share with others stay exactly as they are.
            </li>
            <li>
              In shared teams, the issues you created and the images you
              uploaded stay (they are part of the team&apos;s work); your
              comments are deleted and mentions of your email address are
              anonymized.
            </li>
            <li>{DELETE_ACCOUNT_CHATS}</li>
          </ul>
        }
        actions={promptActions(deleteCopy, {
          delete: {
            busy: deleting,
            disabled: confirmation !== email,
            onSelect: () => handleDelete(),
          },
        })}
      >
        <div className="space-y-2">
          <Label htmlFor="delete-account-confirm">
            <span>
              Type <span className="font-semibold">{email}</span> to confirm
            </span>
          </Label>
          <Input
            id="delete-account-confirm"
            data-prompt-autofocus
            value={confirmation}
            onChange={(e) => setConfirmation(e.target.value)}
            placeholder={email}
          />
        </div>
      </Prompt>
      <StepUpDialog stepUp={stepUp} />
    </>
  )
}
