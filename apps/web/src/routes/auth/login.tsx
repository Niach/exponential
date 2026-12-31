import * as React from "react"
import { createFileRoute, Link } from "@tanstack/react-router"
import { authClient, sessionHasEnded } from "@/lib/auth/client"
import { DEVICE_SIGNED_OUT } from "@exp/domain-contract/devices-list"
import { type AuthConfig, getAuthConfig } from "@/lib/auth/config"
import { captureOAuthResumeUrl } from "@/lib/auth/oauth-resume"
import { withFirstTouchParams } from "@/lib/conversion/first-touch"
import { sanitizeRedirectPath } from "@/lib/auth/safe-redirect"
import { authErrorMessage } from "@/lib/auth/error-messages"
import { failedAction } from "@/lib/action-error"
import {
  ASK_NAME_HEADER,
  NAME_REQUIRED_CODE,
  SIGN_UP_NAME_COPY,
  TOO_MANY_CODES_CODE,
} from "@/lib/auth/sign-up-copy"
import { SIGN_IN_COPY } from "@exp/domain-contract/step-up"
import { oauthErrorMessage } from "@/lib/deep-link"
import {
  loginErrorFromSearch,
  readPendingInvite,
  resolveLoginDestination,
} from "@/lib/pending-invite"
import { useState } from "react"
import {
  conceptIcon,
  Button,
  FEEDBACK_WORDS,
  FieldError,
  Input,
  Label,
  AuthFormShell,
  PasswordInput,
} from "@exp/ui"
import {
  OAuthProviderButtons,
  useOAuthSignIn,
} from "@/components/oauth-provider-buttons"
import { pageTitle } from "@/lib/page-title"

// EXP-632: the server-fn RPC is the only thing standing between a visitor and
// the login form, and it is also the call most exposed to a broken hop — a
// proxy (or Node 26's unix-socket fetch) that strips the response headers makes
// TanStack Start throw `expected content-type header to be set` instead of
// returning, and the router renders an error boundary over the sole way into
// the app. `/api/auth-config` is a plain route handler serving the SAME
// buildAuthConfig() shape, so retrying there keeps login reachable.
async function loadAuthConfig(): Promise<AuthConfig> {
  try {
    return await getAuthConfig()
  } catch {
    const res = await fetch(`/api/auth-config`)
    if (!res.ok) {
      throw new Error(`Could not load auth config (${res.status})`)
    }
    return (await res.json()) as AuthConfig
  }
}

// The native browser handoff (EXP-857): a desktop/mobile app that cannot run
// a ceremony itself opens this page with the return route as `redirect`
// (/api/mobile-oauth-start?provider=browser sets the state cookie first), and
// the completed login deep-links back into the app from there.
const NATIVE_RETURN_PATH = `/api/mobile-oauth-return`

// Passkey ceremony outcomes the user caused on purpose — nothing to explain.
const PASSKEY_SILENT_CODES = new Set([
  `AUTH_CANCELLED`,
  `ERROR_CEREMONY_ABORTED`,
  `NotAllowedError`,
])

export const Route = createFileRoute(`/auth/login`)({
  head: () => ({ meta: [{ title: pageTitle(`Sign in`) }] }),
  component: LoginPage,
  ssr: false,
  loader: () => loadAuthConfig(),
  // Pass unknown params through — an in-flight OAuth authorize query
  // (client_id, redirect_uri, ...) must survive router normalization.
  validateSearch: (
    search: Record<string, unknown>
  ): { redirect?: string; error?: string; password?: unknown } & Record<string, unknown> => ({
    ...search,
    redirect: sanitizeRedirectPath(search.redirect),
    // The native OAuth hop bounces failures here as `?error=<reason>`
    // (REV2-53), Better Auth a state-less callback as `?state=state_not_found`;
    // both fold into one string the page renders.
    error: loginErrorFromSearch(search),
  }),
})

// `name` (EXP-1026): a first sign-in with a code for an address that has no
// account yet — the server answered NAME_REQUIRED and left the code intact,
// so the same code is resubmitted with the typed name.
type Step = `methods` | `email` | `code` | `name`
type EmailMode = `otp` | `password`

// ONE screen for signing in AND signing up (EXP-188, reworded in EXP-857):
// every button says "Continue with …" because the same tap creates the
// account when it does not exist yet. The stack is Apple, Google, the
// configured OIDC providers, email and passkey; "Continue with email" expands
// in place into the one-time-code flow (or the password form on an instance
// without mail, with its create-account toggle).
function LoginPage() {
  const { redirect: redirectTo, error: errorParam, password: passwordParam } = Route.useSearch()
  const {
    passwordEnabled,
    signupEnabled,
    passwordResetEnabled,
    oidcProviders,
    googleLoginEnabled,
    appleLoginEnabled,
    githubLoginEnabled,
    emailOtpEnabled,
    passkeyEnabled,
  } = Route.useLoaderData()
  const [oauthResumeUrl] = useState(captureOAuthResumeUrl)
  // oauthResumeUrl is the separately-guarded MCP OAuth resume path (an
  // internally composed relative URL) — only the router-provided redirect
  // needs the same-origin-path clamp (re-applied here as sink-side defense).
  const destination = oauthResumeUrl || sanitizeRedirectPath(redirectTo)
  const nativeHandoff = destination === NATIVE_RETURN_PATH
  // #EXP-1153: `?password` opens the password form even where password
  // sign-in is off for everyone else: the server takes it only for the
  // addresses of AUTH_PASSWORD_ALLOWLIST (lib/auth/password-allowlist.ts).
  // Sign-up and "Forgot password?" keep following the instance's own switches.
  const passwordLink = passwordParam !== undefined
  const passwordShown = passwordEnabled || passwordLink
  const emailAvailable = emailOtpEnabled || passwordShown
  const [step, setStep] = useState<Step>(passwordLink ? `email` : `methods`)
  const [emailMode, setEmailMode] = useState<EmailMode>(
    emailOtpEnabled && !passwordLink ? `otp` : `password`
  )
  const [mode, setMode] = useState<`signin` | `signup`>(`signin`)
  const isSignup =
    mode === `signup` && emailMode === `password` && passwordEnabled && signupEnabled
  const [name, setName] = useState(``)
  const [email, setEmail] = useState(``)
  const [password, setPassword] = useState(``)
  const [code, setCode] = useState(``)
  const [sentTo, setSentTo] = useState(``)
  const [isLoading, setIsLoading] = useState(false)
  const [passkeyPending, setPasskeyPending] = useState(false)
  const {
    pendingProvider,
    error,
    setError,
    signInWithOidc,
    signInWithGoogle,
    signInWithGithub,
    signInWithApple,
  } = useOAuthSignIn(destination)

  // A failed native OAuth hop lands back here with `?error=<reason>`
  // (REV2-53). Seed the shared error state so the page explains itself instead
  // of showing a blank form; any later sign-in attempt clears it as usual.
  React.useEffect(() => {
    if (errorParam) setError(oauthErrorMessage(errorParam))
    else if (sessionHasEnded()) setError(DEVICE_SIGNED_OUT.session)
  }, [errorParam, setError])

  const finishLogin = React.useCallback(async () => {
    await authClient.getSession()
    // Full-page navigation wipes the in-memory first-touch capture —
    // forward any ref/utm params so the next load can claim them
    // (cookieless attribution, EXP-362; no-op without params). EXP-1132: with
    // no destination the remembered invite is resumed here too, not only by
    // onboarding, so an existing member whose OAuth return dropped the
    // redirect still lands on the invite.
    window.location.href = withFirstTouchParams(
      resolveLoginDestination(destination, readPendingInvite())
    )
  }, [destination])

  // EXP-1132: a visitor who is ALREADY signed in and was sent here with a
  // destination (an invite link opened mid-OAuth-return, a stale tab) or
  // with an invite remembered goes straight on instead of signing in a
  // second time. Never for the MCP resume or the native handoff (those are
  // ceremonies of their own), nor when the page is here to explain an error.
  React.useEffect(() => {
    if (oauthResumeUrl || nativeHandoff || errorParam) return
    const target = resolveLoginDestination(destination, readPendingInvite())
    if (target === `/`) return
    let cancelled = false
    void authClient
      .getSession()
      .then(({ data }) => {
        if (!cancelled && data?.user) {
          window.location.replace(withFirstTouchParams(target))
        }
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [oauthResumeUrl, nativeHandoff, errorParam, destination])

  // Passkey conditional UI (EXP-857): browsers that support it list the
  // user's passkeys in the email field's autofill, so a returning user
  // never has to pick a method. The pending request is aborted by any later
  // explicit ceremony; its rejection is noise, not an error.
  React.useEffect(() => {
    if (!passkeyEnabled || typeof window === `undefined`) return
    const credential = (
      window as Window & {
        PublicKeyCredential?: {
          isConditionalMediationAvailable?: () => Promise<boolean>
        }
      }
    ).PublicKeyCredential
    if (!credential?.isConditionalMediationAvailable) return
    let cancelled = false
    void credential
      .isConditionalMediationAvailable()
      .then(async (available) => {
        if (!available || cancelled) return
        const { error: passkeyError } = await authClient.signIn.passkey({
          autoFill: true,
        })
        if (!passkeyError && !cancelled) await finishLogin()
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [passkeyEnabled, finishLogin])

  const openEmailStep = () => {
    setError(``)
    setStep(`email`)
  }

  const backToMethods = () => {
    setError(``)
    setStep(`methods`)
    setCode(``)
  }

  const toggleMode = (next: `signin` | `signup`) => {
    setMode(next)
    setError(``)
  }

  const switchEmailMode = (next: EmailMode) => {
    setEmailMode(next)
    setStep(`email`)
    setCode(``)
    setError(``)
  }

  const sendCode = async (target: string) => {
    setIsLoading(true)
    setError(``)
    try {
      const { error: sendError } = await authClient.emailOtp.sendVerificationOtp(
        { email: target, type: `sign-in` }
      )
      if (sendError) {
        setError(authErrorMessage(sendError, `Couldn't send the code. Try again.`))
        // The latest code still works: on to the field for it.
        if (sendError.code === TOO_MANY_CODES_CODE) {
          setSentTo(target)
          setStep(`code`)
        }
        return
      }
      setSentTo(target)
      setCode(``)
      setStep(`code`)
    } catch (err) {
      // Never reached the server: a toast, the typed address is fine.
      failedAction(`send`, `the code`, err)
    } finally {
      setIsLoading(false)
    }
  }

  const handleEmailSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (emailMode === `otp`) {
      await sendCode(email.trim())
      return
    }
    setIsLoading(true)
    setError(``)
    try {
      const { error: authError } = isSignup
        ? await authClient.signUp.email(
            { name, email, password },
            { onSuccess: finishLogin }
          )
        : await authClient.signIn.email(
            { email, password },
            { onSuccess: finishLogin }
          )
      if (authError) {
        setError(
          authErrorMessage(
            authError,
            isSignup
              ? `Couldn't create your account. Try again.`
              : `Couldn't sign you in. Try again.`
          )
        )
      }
    } catch (err) {
      if (isSignup) failedAction(`create`, `your account`, err)
      else failedAction(`sign`, `you in`, err)
    } finally {
      setIsLoading(false)
    }
  }

  // EXP-1026: every code submit opts in to the name step. With no name the
  // server asks for one (new address, valid code); with one it creates the
  // account under it.
  const submitCode = async (signUpName?: string) => {
    setIsLoading(true)
    setError(``)
    try {
      const { error: otpError } = await authClient.signIn.emailOtp(
        {
          email: sentTo,
          otp: code.trim(),
          ...(signUpName ? { name: signUpName } : {}),
        },
        { headers: { [ASK_NAME_HEADER]: `1` }, onSuccess: finishLogin }
      )
      if (otpError) {
        if ((otpError as { code?: string }).code === NAME_REQUIRED_CODE) {
          setStep(`name`)
          return
        }
        setError(authErrorMessage(otpError, `Couldn't check the code. Try again.`))
      }
    } catch (err) {
      failedAction(`check`, `the code`, err)
    } finally {
      setIsLoading(false)
    }
  }

  const handleCodeSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    await submitCode()
  }

  const handleNameSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    const trimmed = name.trim()
    if (!trimmed) {
      setError(SIGN_UP_NAME_COPY.emptyNameError)
      return
    }
    await submitCode(trimmed)
  }

  const signInWithPasskey = async () => {
    setPasskeyPending(true)
    setError(``)
    try {
      const { error: passkeyError } = await authClient.signIn.passkey()
      if (!passkeyError) {
        await finishLogin()
        return
      }
      const code = (passkeyError as { code?: string }).code
      if (code && PASSKEY_SILENT_CODES.has(code)) {
        return
      }
      setError(
        authErrorMessage(passkeyError, `Couldn't sign you in with a passkey.`)
      )
    } catch (err) {
      failedAction(`sign`, `you in with a passkey`, err)
    } finally {
      setPasskeyPending(false)
    }
  }

  const busy = isLoading || passkeyPending || pendingProvider !== null
  const PasskeyIcon = conceptIcon(`auth-passkey`)
  const MailIcon = conceptIcon(`ui-mail`)

  const title =
    step === `name`
      ? SIGN_UP_NAME_COPY.title
      : step === `code`
        ? `Check your email`
        : isSignup
          ? `Create an account`
          : `Continue to Exponential`
  // EXP-1176: only lines that carry STATE go under the title. "Sign in or
  // create your account" and "Enter your details to get started" restated
  // the buttons below them and are gone.
  const description =
    step === `name`
      ? SIGN_UP_NAME_COPY.body
      : step === `code`
        ? SIGN_IN_COPY.sent.replace(`{email}`, sentTo)
        : nativeHandoff
          ? `You'll be sent back to the app once you continue.`
          : undefined

  const footer =
    step === `email` && emailMode === `password` && passwordEnabled && signupEnabled ? (
      <p className="mt-4 text-center text-sm text-muted-foreground">
        {isSignup ? (
          <>
            Already have an account?{` `}
            <Button
              type="button"
              variant="link"
              className="h-auto p-0 text-primary underline-offset-4 hover:underline"
              onClick={() => toggleMode(`signin`)}
            >
              Continue with your email
            </Button>
          </>
        ) : (
          <>
            Don&apos;t have an account?{` `}
            <Button
              type="button"
              variant="link"
              className="h-auto p-0 text-primary underline-offset-4 hover:underline"
              onClick={() => toggleMode(`signup`)}
            >
              Create one
            </Button>
          </>
        )}
      </p>
    ) : null

  return (
    <AuthFormShell title={title} description={description} footer={footer}>
      <div className="space-y-4">
        {step === `methods` && (
          <div className="space-y-2.5">
            <OAuthProviderButtons
              oidcProviders={oidcProviders}
              googleLoginEnabled={googleLoginEnabled}
              appleLoginEnabled={appleLoginEnabled}
              githubLoginEnabled={githubLoginEnabled}
              verb="Continue"
              pendingProvider={pendingProvider}
              showDivider={false}
              onOidc={signInWithOidc}
              onGoogle={signInWithGoogle}
              onApple={signInWithApple}
              onGithub={signInWithGithub}
            />

            {emailAvailable && (
              <Button
                type="button"
                variant="outline"
                className="w-full"
                disabled={busy}
                onClick={openEmailStep}
              >
                <MailIcon />
                Continue with email
              </Button>
            )}

            {passkeyEnabled && (
              <Button
                type="button"
                variant="outline"
                className="w-full"
                pending={passkeyPending}
                pendingLabel="Waiting for your passkey"
                disabled={isLoading || pendingProvider !== null}
                onClick={signInWithPasskey}
              >
                <PasskeyIcon />
                Login with passkey
              </Button>
            )}

            <FieldError>{error}</FieldError>

            {/* EXP-1651: the natives' "Use a self-hosted instance" line, between
                the buttons and Privacy · Terms, in that line's muted style; on
                the web it opens the self-host guide. */}
            <p className="pt-2 text-center text-xs text-muted-foreground">
              <a
                href="https://exponential.at/docs/self-host/"
                className="underline-offset-4 hover:text-foreground hover:underline"
                target="_blank"
                rel="noreferrer"
                data-testid="login-self-host-link"
              >
                Use a self-hosted instance
              </a>
            </p>
          </div>
        )}

        {step === `email` && (
          <form onSubmit={handleEmailSubmit} className="space-y-4">
            {isSignup && (
              <div className="space-y-2">
                <Label htmlFor="name">Name</Label>
                <Input
                  id="name"
                  type="text"
                  autoComplete="name"
                  required
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="Your name"
                />
              </div>
            )}
            <div className="space-y-2">
              <Label htmlFor="email">Email</Label>
              <Input
                id="email"
                type="email"
                autoComplete={passkeyEnabled ? `username webauthn` : `email`}
                autoFocus
                required
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="you@example.com"
                aria-invalid={error && emailMode === `otp` ? true : undefined}
              />
            </div>
            {emailMode === `password` && (
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <Label htmlFor="password">Password</Label>
                  {!isSignup && passwordResetEnabled && (
                    <Link
                      to="/auth/forgot-password"
                      className="text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                    >
                      Forgot password?
                    </Link>
                  )}
                </div>
                <PasswordInput
                  id="password"
                  autoComplete={isSignup ? `new-password` : `current-password`}
                  required
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Password"
                  aria-invalid={error ? true : undefined}
                />
              </div>
            )}

            <FieldError>{error}</FieldError>

            <Button
              type="submit"
              className="w-full"
              pending={isLoading}
              pendingLabel={emailMode === `otp` ? FEEDBACK_WORDS.pending.send : undefined}
              disabled={passkeyPending || pendingProvider !== null}
            >
              {emailMode === `otp`
                ? `Send code`
                : isSignup
                  ? `Create account`
                  : `Continue`}
            </Button>

            <div className="flex flex-wrap justify-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
              <Button
                type="button"
                variant="link"
                className="h-auto p-0 text-xs text-muted-foreground underline-offset-4 hover:underline"
                onClick={backToMethods}
              >
                All options
              </Button>
              {emailOtpEnabled && passwordShown && (
                <Button
                  type="button"
                  variant="link"
                  className="h-auto p-0 text-xs text-muted-foreground underline-offset-4 hover:underline"
                  onClick={() =>
                    switchEmailMode(emailMode === `otp` ? `password` : `otp`)
                  }
                >
                  {emailMode === `otp` ? `Use a password instead` : `Use a code instead`}
                </Button>
              )}
            </div>
          </form>
        )}

        {step === `code` && (
          <form onSubmit={handleCodeSubmit} className="space-y-4">
            <div className="space-y-2">
              <Label htmlFor="code">Code</Label>
              <Input
                id="code"
                type="text"
                inputMode="numeric"
                pattern="[0-9]*"
                autoComplete="one-time-code"
                autoFocus
                required
                maxLength={12}
                value={code}
                onChange={(e) => setCode(e.target.value.replace(/\D/g, ``))}
                placeholder="123456"
                className="text-center text-lg tracking-[0.4em]"
                aria-invalid={error ? true : undefined}
              />
              <FieldError>{error}</FieldError>
            </div>

            <Button
              type="submit"
              className="w-full"
              pending={isLoading}
              disabled={passkeyPending || pendingProvider !== null || code.trim().length < 6}
            >
              Continue
            </Button>

            <div className="flex flex-wrap justify-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
              <Button
                type="button"
                variant="link"
                className="h-auto p-0 text-xs text-muted-foreground underline-offset-4 hover:underline"
                disabled={busy}
                onClick={() => void sendCode(sentTo)}
              >
                Resend code
              </Button>
              <Button
                type="button"
                variant="link"
                className="h-auto p-0 text-xs text-muted-foreground underline-offset-4 hover:underline"
                onClick={() => {
                  setError(``)
                  setCode(``)
                  setStep(`email`)
                }}
              >
                Use a different email
              </Button>
            </div>
          </form>
        )}

        {step === `name` && (
          <form onSubmit={handleNameSubmit} className="space-y-4" noValidate>
            <div className="space-y-2">
              <Label htmlFor="signup-name">{SIGN_UP_NAME_COPY.fieldLabel}</Label>
              <Input
                id="signup-name"
                type="text"
                autoComplete="name"
                autoFocus
                value={name}
                onChange={(e) => {
                  setName(e.target.value)
                  if (error) setError(``)
                }}
                placeholder={SIGN_UP_NAME_COPY.placeholder}
                aria-invalid={error ? true : undefined}
              />
              <FieldError>{error}</FieldError>
            </div>

            <Button
              type="submit"
              className="w-full"
              pending={isLoading}
              disabled={passkeyPending || pendingProvider !== null}
            >
              {SIGN_UP_NAME_COPY.button}
            </Button>

            <div className="flex flex-wrap justify-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
              <Button
                type="button"
                variant="link"
                className="h-auto p-0 text-xs text-muted-foreground underline-offset-4 hover:underline"
                onClick={() => {
                  setError(``)
                  setCode(``)
                  setStep(`email`)
                }}
              >
                Use a different email
              </Button>
            </div>
          </form>
        )}
      </div>
    </AuthFormShell>
  )
}
