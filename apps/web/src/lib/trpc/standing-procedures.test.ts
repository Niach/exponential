// @vitest-environment node
// A mutation that gives lasting access reads the caller's sign-in from its
// row: it is a `standingProcedure` (lib/trpc.ts).
import { readdirSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"

const DIR = import.meta.dirname
const STANDING = /^(standingProcedure|personProcedure)\b/
/** Writes a key, a link or a stored credential. */
const LASTING = /\b(createApiKey|createInstallToken|mintSignInLinkTicket|grantMcpConsent)\(|\.insert\((apikeys|authSessions|cliInstallTokens|mcpCredentials|mcpOauthFlows|mcpGrants|fcmTokens|teamInvites|installs)\)/

const procedures = readdirSync(DIR)
  .filter((file) => file.endsWith(`.ts`) && !file.includes(`.test.`))
  .flatMap((file) => {
    const source = readFileSync(join(DIR, file), `utf8`)
    const heads = [...source.matchAll(/^ {2,4}(\w+): (?=\w*[pP]rocedure\b)/gm)]
    return heads.map((head, i) => ({
      name: `${file.slice(0, -3)}.${head[1]}`,
      body: source.slice(head.index + head[0].length, heads[i + 1]?.index ?? source.length),
    }))
  })

describe(`procedures that give lasting access`, () => {
  it(`every one that writes a credential reads the sign-in from its row`, () => {
    const writers = procedures.filter(({ body }) => LASTING.test(body))
    expect(writers.length).toBeGreaterThan(3)
    expect(writers.filter(({ body }) => !STANDING.test(body)).map(({ name }) => name)).toEqual([])
  })

  it.each([
    `users.mintPersonalApiKey`, `users.mintSignInLinkTicket`, `devices.createInstallToken`,
    `member-spaces.request`, `member-spaces.provision`,
    `mcp-grants.grantAndConsent`, `mcp-grants.grantAppsAndConsent`,
    `mcp-servers.create`, `mcp-servers.update`, `mcp-servers.connect`, `mcp-servers.setSecret`,
    `repositories.add`, `repositories.create`, `repositories.import`, `repositories.setMirror`, `repositories.setSync`,
    `installs.register`, `installs.claimRoot`, `installs.approve`, `cloud.create`,
    `team-invites.create`, `team-members.updateRole`, `push-tokens.register`,
    `app-access.rotateHook`, `app-access.setShareLink`,
    `repositories.installationToken`, `repositories.credentials`,
    `ci.setSecret`, `ci.actionsRunnerToken`, `ci.setRunner`, `ci.jobSecrets`,
    `devices.register`, `devices.setShared`, `devices.merge`, `team-invites.accept`, `widgets.create`,
    `app-access.set`, `app-access.setDefault`, `agents.create`, `team-imports.create`,
    `mcp-servers.setShared`, `teams.create`,
  ])(`%s`, (name) => {
    expect(procedures.find((p) => p.name === name)?.body ?? ``).toMatch(STANDING)
  })
})
