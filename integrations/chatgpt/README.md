# Exponential for ChatGPT and Codex

The plugin OpenAI's directory lists for ChatGPT and Codex (#EXP-1153): the
listing (`plugin.json`), the server it connects to (`mcp.json`), one skill and
the icon. `bun scripts/pack-chatgpt-plugin.ts` writes the ZIP the portal takes
(platform.openai.com/plugins); `apps/web/src/lib/chatgpt-plugin.test.ts` checks
it against the submission limits.

## The server

`https://app.exponential.at/api/mcp/plugin`: the same sign-in, consent and
audit as `/api/mcp`, but only the plugin's 15 tools (one operation each, none
deletes; `apps/web/src/lib/emcp/plugin`). Its sign-in starts at
`/api/mcp/plugin/authorize`, which pins the OAuth resource to that endpoint: a
token minted there is refused everywhere else. The domain check is
`/.well-known/openai-apps-challenge` (env `OPENAI_APPS_CHALLENGE`).

Keep the client mode `cimd` (`mcp.json`), never `dcr`: ChatGPT then names itself
by its own address, so the consent page can show where it comes from
(`chatgpt.com`); a registered client would read "Not verified". OpenAI's portal
signs in to it with `none` + PKCE (`apps/web/src/lib/auth/metadata-client-auth.ts`).

## Before "Submit for review"

- The draft holds the ZIP packed from master, and its `mcp.json` says `cimd`.
- Connected, and the scan found 15 tools.
- Danny has seen the final texts and every declaration, and said yes.

## Review account

`apps/web/scripts/seed-review-demo.ts` creates it on the target database: a
password-only account (no 2FA, no email code) in its own demo team
"Northwind", and nothing else. Password sign-in is off on app.exponential.at,
so the account's address goes on `AUTH_PASSWORD_ALLOWLIST`
(`apps/web/src/lib/auth/password-allowlist.ts`); the form is at
`/auth/login?password`. The release shepherd runs it; the password lives
only in a 0600 file and in the portal's review details. `--reset` rebuilds the
demo team after a test run, so WEB-1… start over.

### Sign-in text for the reviewer (Review details)

> No device, phone, email code or sign-up is needed. The login can be used again.
>
> 1. Open https://app.exponential.at/auth/login?password and sign in with the
>    email address and password above ("Continue").
> 2. In ChatGPT, connect Exponential. You are already signed in, so the
>    "Authorize" screen opens: leave "Everything" switched on and choose
>    "Allow access".
>
> If ChatGPT's connect step shows Exponential's sign-in page first, add
> `&password` to the end of that page's address and press Enter: the email and
> password fields appear, and after "Continue" you return to the "Authorize"
> screen.
>
> The account belongs to one team, Northwind, with the boards Website (WEB)
> and Mobile App (MOB). The test cases use these boards.

## Demo video script

Test data only (the review account), one new chat per case, nothing else on
screen (no other chats, no email addresses but the review account's, no
passwords: sign in off camera).

1. Show the plugin connected (the Exponential icon in the composer's tools).
2. Positive cases 1 to 5 from `plugin.json`, in order. After 3, 4 and 5, show
   the result in Exponential's web app (the new issue; WEB-5's assignee and
   priority; the comment on WEB-3).
3. Negative cases 1 to 3: ChatGPT refuses, nothing changes.
4. In Exponential, Settings → MCP → Clients: the ChatGPT connection, and that
   "Revoke" would end it.

After recording, the shepherd runs the seed with `--reset` so the reviewer
starts from the same data.
