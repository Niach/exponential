import { useState } from "react"
import { Prompt } from "@exp/ui"
import { promptActions, WEB_PROMPTS } from "@/lib/prompts"
import { trpc } from "@/lib/trpc-client"
import { SKIP_ERROR_TOAST } from "@/lib/action-error"
import { isNavigableAuthorizeUrl, UNSAFE_AUTHORIZE_URL_MESSAGE } from "@/lib/mcp-servers"

type Asked = { name: string; signInAt: string; receiver: string; authorizeUrl: string; onStop: () => void }

/** Connect to an MCP server's OAuth provider, the one way every Connect goes:
 *  the browser leaves for the provider's page. When that page belongs to
 *  another site than the server that gets the access, the member is told both
 *  first. `signIn` throws when it can't start; `onStop` = the member stayed. */
export function useMcpSignIn() {
  const [asked, setAsked] = useState<Asked | null>(null)
  const signIn = async (serverId: string, returnTo: string, onStop: () => void) => {
    const { authorizeUrl, confirm } = await trpc.mcpServers.connect.mutate({ serverId, returnTo }, SKIP_ERROR_TOAST)
    if (!isNavigableAuthorizeUrl(authorizeUrl)) throw new Error(UNSAFE_AUTHORIZE_URL_MESSAGE)
    if (confirm) setAsked({ ...confirm, authorizeUrl, onStop })
    else window.location.assign(authorizeUrl)
  }
  const copy = WEB_PROMPTS.connectMcpServer(asked?.name ?? ``, asked?.signInAt ?? ``, asked?.receiver ?? ``)
  const signInPrompt = (
    <Prompt
      open={asked !== null}
      onOpenChange={(open) => {
        if (open || !asked) return
        setAsked(null)
        asked.onStop()
      }}
      title={copy.title}
      body={copy.body}
      actions={promptActions(copy, { connect: { onSelect: () => asked && window.location.assign(asked.authorizeUrl) } })}
    />
  )
  return { signIn, signInPrompt }
}
