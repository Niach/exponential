import type { BetterAuthPlugin } from "better-auth"
import { createAuthMiddleware } from "better-auth/api"
import { trustEmailSetting, type OidcProviderConfig } from "@/lib/oidc-providers"

// When an OIDC sign-in joins the account that already has its address: when
// the provider confirms the address (`email_verified`), or the server's admin
// says that this provider only knows confirmed ones (`trustEmail`). An account
// already linked signs in either way, and a signed-in person links any.

/** Pure: does the profile say the address is confirmed? Some providers send
 *  the boolean as text. No word about it is no. */
export function confirmsEmail(profile: Record<string, unknown>): boolean {
  return profile.email_verified === true || profile.email_verified === `true`
}

/** Pure: the log line for the admin after a sign-in that joined no account. */
export function refusedLinkLine(provider: OidcProviderConfig): string {
  return `[auth] ${provider.id}: a sign-in was not joined to the account that has its address. If ${provider.id} doesn't send email_verified: true and every address in it is confirmed, set ${trustEmailSetting(provider.id)}. If it does send that, the account's own address was never confirmed, and the setting doesn't change it. The person can also sign in another way and add ${provider.id} under Account.`
}

/** Tells the admin which setting it is; the person sees the login page's
 *  `account_not_linked` message. */
export function oidcEmailPlugin(providers: OidcProviderConfig[]): BetterAuthPlugin {
  return {
    id: `exp-oidc-email`,
    hooks: {
      after: [
        {
          matcher: (ctx) => ctx.path === `/callback/:id`,
          handler: createAuthMiddleware(async (ctx) => {
            const id = (ctx.params as { id?: unknown } | undefined)?.id
            const provider = providers.find((p) => p.id === id && !p.trustEmail)
            if (!provider) return
            const returned = ctx.context.returned as { headers?: HeadersInit } | undefined
            const location = new Headers(returned?.headers).get(`location`)
            if (location && /[?&]error=account_not_linked\b/.test(location)) console.warn(refusedLinkLine(provider))
          }),
        },
      ],
    },
  }
}
