import { useEffect, useRef, useState } from "react"
import {
  promptActions,
  removePasswordPrompt,
  unlinkSignInMethodPrompt,
} from "@/lib/prompts"
import { trpc } from "@/lib/trpc-client"
import { authClient } from "@/lib/auth/client"
import { authErrorMessage } from "@/lib/auth/error-messages"
import { oauthLinkErrorMessage } from "@/lib/deep-link"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { STEP_UP_NOT_FRESH, useStepUp } from "@/lib/step-up"
import { StepUpDialog } from "@/components/account/step-up-dialog"
import {
  AppleIcon,
  GithubIcon,
  GoogleIcon,
} from "@/components/oauth-provider-buttons"
import { ChangeEmailDialog } from "@/components/account/change-email-dialog"
import {
  Button,
  FEEDBACK_WORDS,
  GlassSectionHeader,
  ListRow,
  SETTINGS_LIST_CLASS,
  Prompt,
  conceptIcon,
  toast,
} from "@exp/ui"
import type { SignInMethods, SignInProvider } from "@/lib/auth/sign-in-methods"

const MailIcon = conceptIcon(`ui-mail`)

// What the page arrived with after a provider round-trip: `?linked=<id>` on
// success, `?link_error=1&error=<reason>` on failure (Better Auth appends the
// reason to errorCallbackURL).
export interface LinkReturn {
  linked?: string
  linkError?: string
}

function formatDate(value: string | null): string {
  if (!value) return ``
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? `` : date.toLocaleDateString()
}

type Notice = { tone: `ok` | `error`; text: string }

function showNotice(notice: Notice) {
  if (notice.tone === `error`) toast.error(notice.text)
  else toast.success(notice.text)
}

function noticeFromReturn(
  linkReturn: LinkReturn,
  providers: SignInProvider[]
): Notice | null {
  if (linkReturn.linked) {
    const name =
      providers.find((p) => p.id === linkReturn.linked)?.name ?? linkReturn.linked
    return { tone: `ok`, text: `${name} linked to your account.` }
  }
  if (linkReturn.linkError) {
    return { tone: `error`, text: oauthLinkErrorMessage(linkReturn.linkError) }
  }
  return null
}

function ProviderMark({ provider }: { provider: SignInProvider }) {
  if (provider.kind === `google`) return <GoogleIcon />
  if (provider.kind === `apple`) return <AppleIcon />
  if (provider.kind === `github`) return <GithubIcon />
  return null
}

// EXP-1126: Settings › Account › Sign-in methods. ONE list of every way into
// the account: the code to the primary email (always present, changeable, a
// convenience that never counts toward `waysIn`, EXP-1209),
// the configured providers (Apple, Google, OIDC) with Link/Unlink, and a
// password row while one is set. Passkeys keep their own band right below
// (PasskeysSection). Removals go through tRPC so the last-way-in rule is
// enforced in one place (lib/auth/sign-in-methods.ts).
/** The Email code row's caption ×4: the address, plus "Off on this server"
 *  while the server has no mail transport. */
export function emailCodeCaption(email: string, enabled: boolean): string {
  return enabled ? email : `${email} · Off on this server`
}

export function SignInMethodsSection({
  initialMethods,
  accountPath,
  linkReturn,
  onLinkReturnConsumed,
  onChanged,
}: {
  initialMethods: SignInMethods
  /** #EXP-2027: the Account page's own path (`/settings/account` on md+,
   *  `/t/<slug>/settings/account` on phones): the link round trip lands there. */
  accountPath: string
  linkReturn: LinkReturn
  onLinkReturnConsumed: () => void
  // EXP-1209: the Passkeys band below gates its last Remove on `waysIn` too.
  onChanged?: () => void
}) {
  const [methods, setMethods] = useState<SignInMethods>(initialMethods)
  // A passkey added or removed below reloads the page's payload: take it.
  useEffect(() => setMethods(initialMethods), [initialMethods])
  // The arrival outcome toasts ONCE (StrictMode re-runs effects, and
  // stripping the params below re-renders with an empty return).
  const arrivalToasted = useRef(false)
  const [pendingLink, setPendingLink] = useState<string | null>(null)
  const [unlinkTarget, setUnlinkTarget] = useState<SignInProvider | null>(null)
  const [unlinking, setUnlinking] = useState(false)
  const [changeOpen, setChangeOpen] = useState(false)

  const refresh = async () => {
    try {
      setMethods(await trpc.users.signInMethods.query())
    } catch (err) {
      console.error(`[sign-in-methods] refresh failed:`, err)
    }
  }

  // The provider round-trip lands back here: the loader already fetched the
  // post-link state. Toast the outcome (the root mounts the Toaster BEFORE
  // the route tree, so it is already subscribed), then strip the params so
  // a reload does not repeat it.
  useEffect(() => {
    if (!linkReturn.linked && !linkReturn.linkError) return
    if (!arrivalToasted.current) {
      arrivalToasted.current = true
      const notice = noticeFromReturn(linkReturn, initialMethods.providers)
      if (notice) showNotice(notice)
    }
    onLinkReturnConsumed()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [linkReturn.linked, linkReturn.linkError])

  // A sign-in older than a day confirms it in place, then the link starts.
  const linkingName = useRef(``)
  const stepUp = useStepUp((message) =>
    failedAction(`link`, linkingName.current, undefined, { description: message })
  )

  const link = async (provider: SignInProvider) => {
    if (pendingLink) return
    linkingName.current = provider.name
    await stepUp.run(() => startLink(provider))
  }

  const startLink = async (provider: SignInProvider): Promise<`not-fresh` | void> => {
    setPendingLink(provider.id)
    const callbackURL = `${accountPath}?linked=${encodeURIComponent(provider.id)}`
    const errorCallbackURL = `${accountPath}?link_error=1`
    try {
      // better-auth 1.7: OIDC providers link through linkSocial too.
      const { error: startError } = await authClient.linkSocial({
        provider: provider.id,
        callbackURL,
        errorCallbackURL,
      })
      if (startError?.code === STEP_UP_NOT_FRESH) {
        setPendingLink(null)
        return `not-fresh`
      }
      if (startError) {
        failedAction(`link`, provider.name, startError, {
          description: authErrorMessage(startError, ``) || undefined,
          retry: () => void link(provider),
        })
        setPendingLink(null)
      }
      // On success the client follows Better Auth's redirect to the provider.
    } catch (err) {
      failedAction(`link`, provider.name, err, { retry: () => void link(provider) })
      setPendingLink(null)
    }
  }

  const unlink = async () => {
    if (!unlinkTarget || unlinking) return
    setUnlinking(true)
    try {
      await trpc.users.unlinkSignInMethod.mutate(
        { providerId: unlinkTarget.id },
        SKIP_ERROR_TOAST
      )
      toast.success(
        unlinkTarget.kind === `password`
          ? `Password removed.`
          : `${unlinkTarget.name} unlinked.`
      )
      setUnlinkTarget(null)
      await refresh()
      onChanged?.()
    } catch (err) {
      if (unlinkTarget.kind === `password`) failedAction(`remove`, `the password`, err)
      else failedAction(`unlink`, unlinkTarget.name, err)
    } finally {
      setUnlinking(false)
    }
  }

  const onlyWayIn = methods.waysIn <= 1

  const unlinkCopy =
    unlinkTarget?.kind === `password`
      ? removePasswordPrompt()
      : unlinkSignInMethodPrompt(unlinkTarget?.name ?? `this method`)

  return (
    <div>
      <GlassSectionHeader label="Sign-in methods" />
      <div className={SETTINGS_LIST_CLASS}>
        <ListRow className="justify-between gap-3 px-3 py-2">
          <div className="flex min-w-0 items-center gap-3">
            <span className="flex size-8 shrink-0 items-center justify-center text-muted-foreground [&_svg]:size-4">
              <MailIcon />
            </span>
            <div className="min-w-0">
              <div className="truncate text-sm font-medium">Email code</div>
              <div className="truncate text-xs text-muted-foreground">
                {emailCodeCaption(methods.email, methods.emailOtpEnabled)}
              </div>
            </div>
          </div>
          {methods.emailOtpEnabled && (
            <Button
              size="sm"
              variant="outline"
              className="shrink-0"
              onClick={() => setChangeOpen(true)}
            >
              Change
            </Button>
          )}
        </ListRow>

        {methods.providers.map((provider) => {
          const blocked = provider.linked && provider.available && onlyWayIn
          return (
            <ListRow key={provider.id} className="justify-between gap-3 px-3 py-2">
              <div className="flex min-w-0 items-center gap-3">
                <span className="flex size-8 shrink-0 items-center justify-center [&_svg]:size-4">
                  <ProviderMark provider={provider} />
                </span>
                <div className="min-w-0">
                  <div className="truncate text-sm font-medium">{provider.name}</div>
                  <div className="truncate text-xs text-muted-foreground">
                    {provider.linked
                      ? blocked
                        ? `Linked · your only way to sign in`
                        : provider.available
                          ? `Linked${provider.linkedAt ? ` ${formatDate(provider.linkedAt)}` : ``}`
                          : `Linked · no longer offered on this instance`
                      : `Not linked`}
                  </div>
                </div>
              </div>
              {provider.linked ? (
                <Button
                  size="sm"
                  variant="outline"
                  className="shrink-0 text-destructive hover:text-destructive"
                  disabled={blocked}
                  onClick={() => setUnlinkTarget(provider)}
                >
                  {provider.kind === `password` ? `Remove` : `Unlink`}
                </Button>
              ) : (
                <Button
                  size="sm"
                  variant="outline"
                  className="shrink-0"
                  pending={pendingLink === provider.id}
                  pendingLabel={FEEDBACK_WORDS.pending.connect}
                  disabled={pendingLink !== null}
                  onClick={() => void link(provider)}
                >
                  Link
                </Button>
              )}
            </ListRow>
          )
        })}
      </div>

      <ChangeEmailDialog
        open={changeOpen}
        currentEmail={methods.email}
        onOpenChange={setChangeOpen}
        onChanged={(email) => {
          setMethods((prev) => ({ ...prev, email, emailVerified: true }))
          toast.success(`Your email is now ${email}.`)
        }}
      />

      <StepUpDialog stepUp={stepUp} />

      <Prompt
        open={unlinkTarget !== null}
        onOpenChange={(open) => {
          if (!open) setUnlinkTarget(null)
        }}
        busy={unlinking}
        title={unlinkCopy.title}
        body={unlinkCopy.body}
        actions={promptActions(unlinkCopy, {
          [unlinkTarget?.kind === `password` ? `remove` : `unlink`]: {
            busy: unlinking,
            onSelect: () => unlink(),
          },
        })}
      />
    </div>
  )
}
