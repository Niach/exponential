import { useState } from "react"
import { Link, useParams } from "@tanstack/react-router"
import {
  Button,
  ClaudeIcon,
  conceptIcon,
  CursorIcon,
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  OpenAiIcon,
} from "@exp/ui"
import {
  buildCodexMcpAddCommand,
  buildMcpAddCommand,
  buildMcpEndpoint,
  buildMcpRemoteBridgeCommand,
  buildMcpServersConfig,
} from "@/lib/widget-snippet"
import { docsUrl } from "@/lib/docs-links"
import { GETTING_STARTED_STEP_TITLES } from "@/components/getting-started/getting-started-copy"
import { GenuiTabs } from "@/components/genui-tabs"

// Per-client MCP setup instructions (EXP-141): concise numbered steps + one
// copyable snippet per client; the full walkthroughs live in the docs.
// EXP-1259 D6: Getting started's "Connect your tools" row opens them in
// `McpSetupDialog` (the row is done once an MCP grant or API key exists).

const CheckIcon = conceptIcon(`ui-check`)
const CopyIcon = conceptIcon(`ui-copy`)

export function CopySnippetButton({
  label,
  text,
}: {
  label: string
  text: string
}) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      size="sm"
      variant="outline"
      onClick={() => {
        void navigator.clipboard.writeText(text)
        setCopied(true)
        window.setTimeout(() => setCopied(false), 1_500)
      }}
    >
      {copied ? (
        <>
          <CheckIcon className="mr-1 size-4" /> Copied
        </>
      ) : (
        <>
          <CopyIcon className="mr-1 size-4" /> {label}
        </>
      )}
    </Button>
  )
}

function Snippet({ text, copyLabel = `Copy` }: { text: string; copyLabel?: string }) {
  return (
    <div className="space-y-2">
      <pre className="max-h-48 overflow-auto rounded-md border bg-muted/30 p-3 text-left text-xs">
        {text}
      </pre>
      <CopySnippetButton label={copyLabel} text={text} />
    </div>
  )
}

function Steps({ children }: { children: React.ReactNode }) {
  return (
    <ol className="list-decimal space-y-1.5 pl-5 text-sm text-muted-foreground">
      {children}
    </ol>
  )
}

function Note({ children }: { children: React.ReactNode }) {
  return <p className="text-xs text-muted-foreground/80">{children}</p>
}

type McpClient = `claude` | `openai` | `cursor` | `other`
/** The brand marks (no concept glyphs): the host's own glyphs. */
const CLIENT_GLYPHS = {
  "client-claude": <ClaudeIcon className="size-4" />,
  "client-openai": <OpenAiIcon className="size-4" />,
  "client-cursor": <CursorIcon className="size-4" />,
}
const MCP_CLIENTS = [
  { value: `claude`, label: `Claude`, icon: `client-claude` },
  { value: `openai`, label: `OpenAI`, icon: `client-openai` },
  { value: `cursor`, label: `Cursor`, icon: `client-cursor` },
  { value: `other`, label: `Other`, icon: `ui-mcp` },
]

export function McpSetupTabs() {
  // SSR-safe origin (defaultSsr is off, but keep the guard): the cloud
  // origin is only a placeholder fallback.
  const origin =
    typeof window === `undefined`
      ? `https://app.exponential.at`
      : window.location.origin
  const endpoint = buildMcpEndpoint(origin)
  // Only rendered inside the team layout today, but the slug is read
  // loosely so the component keeps working if that ever changes.
  const { teamSlug } = useParams({ strict: false }) as { teamSlug?: string }
  const [client, setClient] = useState<McpClient>(`claude`)
  const [claudeApp, setClaudeApp] = useState(`claude`)
  const [openaiApp, setOpenaiApp] = useState(`chatgpt`)

  return (
    <div className="space-y-3">
      {/* Two-level tabs (EXP-184): six flat client tabs overflowed the card
          horizontally — group by brand (Claude / OpenAI) with a compact
          sub-switcher inside; #EXP-2696: both levels are THE genUI Tabs
          over the original per-client panels. */}
      <div className="overflow-x-auto [scrollbar-width:none]">
        <GenuiTabs
          surfaceId="mcp-setup-client"
          value={client}
          onChange={(next) => setClient(next as McpClient)}
          glyphs={CLIENT_GLYPHS}
          tabs={MCP_CLIENTS}
        />
      </div>

        {client === `claude` && (
          <div className="flex flex-col gap-3">
            <GenuiTabs
              surfaceId="mcp-setup-claude"
              value={claudeApp}
              onChange={setClaudeApp}
              tabs={[
                { value: `claude`, label: `Claude app` },
                { value: `claude-code`, label: `Claude Code` },
              ]}
            />

            {claudeApp === `claude` && (
            <div className="space-y-3">
              <Steps>
                <li>Settings → Connectors → Add custom connector.</li>
                <li>Paste the URL below and click Add.</li>
                <li>
                  Click Connect. The browser OAuth flow lets you pick which
                  teams and boards to share.
                </li>
              </Steps>
              <Snippet text={endpoint} copyLabel="Copy URL" />
              <Note>
                Connectors connect from Anthropic&apos;s cloud. A self-hosted
                instance must be reachable from the internet.
              </Note>
            </div>
            )}

            {claudeApp === `claude-code` && (
            <div className="space-y-3">
              <Steps>
                <li>Register the server:</li>
              </Steps>
              <Snippet
                text={buildMcpAddCommand(origin)}
                copyLabel="Copy command"
              />
              <Steps>
                <li value={2}>
                  Run <code>/mcp</code> inside claude to sign in (OAuth).
                </li>
              </Steps>
              <Note>
                API-key alternative: append{` `}
                <code>
                  --header &quot;Authorization: Bearer expu_...&quot;
                </code>{" "}
                to the add command. With a header set it won&apos;t fall back to
                OAuth.
              </Note>
            </div>
            )}
          </div>
        )}

        {client === `openai` && (
          <div className="flex flex-col gap-3">
            <GenuiTabs
              surfaceId="mcp-setup-openai"
              value={openaiApp}
              onChange={setOpenaiApp}
              tabs={[
                { value: `chatgpt`, label: `ChatGPT` },
                { value: `codex`, label: `Codex CLI` },
              ]}
            />

            {openaiApp === `chatgpt` && (
            <div className="space-y-3">
              <Steps>
                <li>
                  On chatgpt.com, enable Settings → Apps &amp; Connectors →
                  Advanced → Developer mode (menu location may vary; Plus, Pro,
                  or Business).
                </li>
                <li>
                  Create a connector with the MCP server URL below and
                  Authentication: OAuth.
                </li>
                <li>In a chat, choose it via + → More.</li>
              </Steps>
              <Snippet text={endpoint} copyLabel="Copy URL" />
              <Note>
                ChatGPT connectors are OAuth-only. API-key headers are not
                supported.
              </Note>
            </div>
            )}

            {openaiApp === `codex` && (
            <div className="space-y-3">
              <Steps>
                <li>Add the server, then sign in via OAuth:</li>
              </Steps>
              <Snippet
                text={buildCodexMcpAddCommand(origin)}
                copyLabel="Copy commands"
              />
              <Note>
                Alternatively, configure the server in{" "}
                <code>~/.codex/config.toml</code>
                {` `}
                with <code>bearer_token_env_var</code> pointing at an env var
                holding a personal <code>expu_</code> API key.
              </Note>
            </div>
            )}
          </div>
        )}

        {client === `cursor` && (
        <div className="space-y-3">
          <Steps>
            <li>
              Add this to <code>~/.cursor/mcp.json</code> (or a board&apos;s
              {` `}
              <code>.cursor/mcp.json</code>):
            </li>
          </Steps>
          <Snippet
            text={buildMcpServersConfig(origin)}
            copyLabel="Copy config"
          />
          <Steps>
            <li value={2}>
              Hit Connect / login in Cursor&apos;s MCP list to complete the
              OAuth flow.
            </li>
          </Steps>
          <Note>
            Optional for headless use: add{` `}
            <code>
              &quot;headers&quot;: {`{"Authorization": "Bearer expu_..."}`}
            </code>
            {` `}
            to the server entry.
          </Note>
        </div>
        )}

        {client === `other` && (
        <div className="space-y-3">
          <Steps>
            <li>
              Most MCP clients accept an <code>mcpServers</code> config:
            </li>
          </Steps>
          <Snippet
            text={buildMcpServersConfig(origin)}
            copyLabel="Copy config"
          />
          <Note>
            Clients that only speak stdio can bridge via{` `}
            <code>{buildMcpRemoteBridgeCommand(origin)}</code>; VS Code uses a
            top-level <code>servers</code> key with{` `}
            <code>&quot;type&quot;: &quot;http&quot;</code>.
          </Note>
          <Note>
            <a
              href={docsUrl(`build/mcp`)}
              target="_blank"
              rel="noreferrer"
              className="underline underline-offset-2 hover:text-foreground"
            >
              Full setup guides in the docs
            </a>
          </Note>
        </div>
        )}
      <Note>
        Signing in via OAuth lets you scope access per team/board; personal API
        keys (Bearer expu_…) work for headless use and can be scoped to
        teams/boards when you create one:{` `}
        {teamSlug ? (
          <Link
            to="/t/$teamSlug/settings/security"
            params={{ teamSlug }}
            className="underline underline-offset-2 hover:text-foreground"
          >
            create one in Settings → Security
          </Link>
        ) : (
          `create one in Settings → API keys`
        )}
        .
      </Note>
    </div>
  )
}

/** Getting started's `mcp` target: the per-client instructions in a dialog. */
export function McpSetupDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg" aria-describedby={undefined}>
        <DialogHeader>
          <DialogTitle>{GETTING_STARTED_STEP_TITLES.mcp}</DialogTitle>
        </DialogHeader>
        <McpSetupTabs />
      </DialogContent>
    </Dialog>
  )
}
