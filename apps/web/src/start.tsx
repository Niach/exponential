// src/start.tsx
import { createMiddleware, createStart } from "@tanstack/react-start"
import { captureException, startSpan } from "@sentry/core"

// #LOGS-2: every server function is a span (`<name>`, op `function.server`)
// and an error it throws is reported before Start serializes it to the
// client. Server-only (the compiler strips `.server()` from the client
// bundle); a no-op while diagnostics are off.
const serverFnObservability = createMiddleware({ type: `function` }).server(
  ({ next, serverFnMeta }) =>
    startSpan(
      {
        name: serverFnMeta.name,
        op: `function.server`,
        attributes: { "code.filepath": serverFnMeta.filename },
      },
      async () => {
        try {
          return await next()
        } catch (error) {
          // Thrown redirects / notFound() are control flow, not failures.
          if (error instanceof Error && !(`isNotFound` in error)) {
            captureException(error)
          }
          throw error
        }
      }
    )
)

// #EXP-2516: `/t/<previous slug>/…` → 301 to the team's current slug, same
// rest and query, before auth and for every child route
// (lib/team-slug-redirect.ts). Server-only; a failed lookup serves the page.
const teamSlugRedirect = createMiddleware().server(async ({ request, next }) => {
  if (request.url.includes(`/t/`)) {
    try {
      const [{ teamSlugRedirect: redirectFor }, { db }] = await Promise.all([
        import(`@/lib/team-slug-redirect`),
        import(`@/db/connection`),
      ])
      const response = await redirectFor(request, db)
      if (response) return response
    } catch (error) {
      captureException(error)
    }
  }
  return next()
})

export const startInstance = createStart(() => {
  return {
    defaultSsr: false, // or true for SSR
    requestMiddleware: [teamSlugRedirect],
    functionMiddleware: [serverFnObservability],
  }
})
