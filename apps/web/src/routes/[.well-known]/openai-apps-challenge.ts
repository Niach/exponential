import { createFileRoute } from "@tanstack/react-router"

// #EXP-1153: OpenAI's domain check for the plugin's MCP server. The portal
// shows a token during submission; the deployment sets it as
// OPENAI_APPS_CHALLENGE and this answers it as plain text, nothing else.
// Unset ⇒ 404 (every self-hosted instance).
export const Route = createFileRoute(`/.well-known/openai-apps-challenge`)({
  server: {
    handlers: {
      GET: () => {
        const token = process.env.OPENAI_APPS_CHALLENGE?.trim()
        if (!token) return new Response(`Not found`, { status: 404 })
        return new Response(token, {
          headers: { "Content-Type": `text/plain; charset=utf-8`, "Cache-Control": `no-store` },
        })
      },
    },
  },
})
