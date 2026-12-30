import { useState } from "react"
import { authClient, invalidateSessionCache } from "@/lib/auth/client"
import { authErrorMessage } from "@/lib/auth/error-messages"
import { useSession } from "@/hooks/use-session"
import { failedAction } from "@/lib/action-error"
import { STEP_UP_NOT_FRESH, useStepUp } from "@/lib/step-up"
import { StepUpDialog } from "@/components/account/step-up-dialog"
import {
  Button,
  FEEDBACK_WORDS,
  FieldError,
  Dialog,
  DialogBody,
  DialogCancel,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
} from "@exp/ui"

// EXP-1126: change the primary email. Two steps against Better Auth's
// email-otp plugin: the new address gets a 6-digit code
// (`/email-otp/request-email-change`), the code swaps the address and marks
// it verified (`/email-otp/change-email`). Both need a fresh sign-in: an older
// one confirms it in place first (lib/step-up.ts). Mirrors the login
// page's code step so the two feel like one product.
/** What the change ends (lib/auth/end-access.ts), said before it is confirmed. */
export const CHANGE_ENDS = `All other devices, API keys and connected apps will be signed out. Computers that run agents have to be signed in again.`

export function ChangeEmailDialog({
  open,
  currentEmail,
  onOpenChange,
  onChanged,
}: {
  open: boolean
  currentEmail: string
  onOpenChange: (open: boolean) => void
  onChanged: (newEmail: string) => void
}) {
  const { refetch } = useSession()
  const [step, setStep] = useState<`address` | `code`>(`address`)
  const [newEmail, setNewEmail] = useState(``)
  const [code, setCode] = useState(``)
  const [busy, setBusy] = useState(false)
  // The typed address/code was refused: inline under its field. A thrown
  // (transport) failure is a toast.
  const [error, setError] = useState(``)

  const stepUp = useStepUp(setError)

  const reset = () => {
    setStep(`address`)
    setNewEmail(``)
    setCode(``)
    setBusy(false)
    setError(``)
  }

  const close = () => {
    onOpenChange(false)
    reset()
  }

  const sendCode = async (address: string) => {
    const target = address.trim().toLowerCase()
    if (!target) return
    if (target === currentEmail.toLowerCase()) {
      setError(`That is already your email.`)
      return
    }
    await stepUp.run(() => requestCode(target))
  }

  const requestCode = async (target: string): Promise<`not-fresh` | void> => {
    setBusy(true)
    setError(``)
    try {
      const { error: sendError } = await authClient.emailOtp.requestEmailChange({
        newEmail: target,
      })
      if (sendError?.code === STEP_UP_NOT_FRESH) return `not-fresh`
      if (sendError) {
        setError(authErrorMessage(sendError, `Couldn't send the code.`))
        return
      }
      setNewEmail(target)
      setCode(``)
      setStep(`code`)
    } catch (err) {
      failedAction(`send`, `the code`, err)
    } finally {
      setBusy(false)
    }
  }

  const confirm = async () => {
    if (code.trim().length < 6) return
    await stepUp.run(redeemCode)
  }

  const redeemCode = async (): Promise<`not-fresh` | void> => {
    setBusy(true)
    setError(``)
    try {
      const { error: changeError } = await authClient.emailOtp.changeEmail({
        newEmail,
        otp: code.trim(),
      })
      if (changeError?.code === STEP_UP_NOT_FRESH) return `not-fresh`
      if (changeError) {
        setError(authErrorMessage(changeError, `Couldn't change the email.`))
        return
      }
      // The session cookie cache (5 min) and the module cache (30 s) both
      // still say the old address — bypass both so the chrome updates now.
      invalidateSessionCache()
      await authClient.getSession({ query: { disableCookieCache: true } })
      await refetch()
      onChanged(newEmail)
      close()
    } catch (err) {
      failedAction(`change`, `the email`, err)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) close()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Change your email</DialogTitle>
          <DialogDescription>
            {step === `address`
              ? `We'll send a code to the new address. Sign-in codes, notifications and @mentions use it once confirmed; your old address stops working for sign-in.`
              : `Enter the 6-digit code we sent to ${newEmail}. It expires in 10 minutes.`}
          </DialogDescription>
        </DialogHeader>
        {step === `address` ? (
          <form
            onSubmit={(e) => {
              e.preventDefault()
              void sendCode(newEmail)
            }}
          >
            <DialogBody className="space-y-2">
              <Label htmlFor="new-email">New email</Label>
              <Input
                id="new-email"
                type="email"
                autoComplete="email"
                autoFocus
                required
                value={newEmail}
                onChange={(e) => {
                  setNewEmail(e.target.value)
                  if (error) setError(``)
                }}
                placeholder="you@example.com"
                aria-invalid={error ? true : undefined}
                aria-describedby={error ? `new-email-error` : undefined}
              />
              <FieldError id="new-email-error">{error}</FieldError>
            </DialogBody>
            <DialogFooter>
              <DialogCancel variant="outline" onClick={close} />
              <Button
                type="submit"
                pending={busy}
                pendingLabel={FEEDBACK_WORDS.pending.send}
                disabled={!newEmail.trim()}
              >
                Send code
              </Button>
            </DialogFooter>
          </form>
        ) : (
          <form
            onSubmit={(e) => {
              e.preventDefault()
              void confirm()
            }}
          >
            <DialogBody className="space-y-3">
              <p className="text-sm">{CHANGE_ENDS}</p>
              <div className="space-y-2">
                <Label htmlFor="email-change-code">Code</Label>
                <Input
                  id="email-change-code"
                  type="text"
                  inputMode="numeric"
                  pattern="[0-9]*"
                  autoComplete="one-time-code"
                  autoFocus
                  required
                  maxLength={6}
                  value={code}
                  onChange={(e) => {
                    setCode(e.target.value.replace(/\D/g, ``))
                    if (error) setError(``)
                  }}
                  placeholder="123456"
                  className="text-center text-lg tracking-[0.4em]"
                  aria-invalid={error ? true : undefined}
                  aria-describedby={error ? `email-change-code-error` : undefined}
                />
                <FieldError id="email-change-code-error">{error}</FieldError>
              </div>
              <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
                <Button
                  type="button"
                  variant="link"
                  className="h-auto p-0 text-xs text-muted-foreground underline-offset-4 hover:underline"
                  disabled={busy}
                  onClick={() => void sendCode(newEmail)}
                >
                  Resend code
                </Button>
                <Button
                  type="button"
                  variant="link"
                  className="h-auto p-0 text-xs text-muted-foreground underline-offset-4 hover:underline"
                  disabled={busy}
                  onClick={() => {
                    setError(``)
                    setCode(``)
                    setStep(`address`)
                  }}
                >
                  Use a different email
                </Button>
              </div>
            </DialogBody>
            <DialogFooter>
              <DialogCancel variant="outline" onClick={close} />
              <Button
                type="submit"
                pending={busy}
                disabled={code.trim().length < 6}
              >
                Confirm
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
    <StepUpDialog stepUp={stepUp} />
    </>
  )
}
