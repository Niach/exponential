import { existsSync, readFileSync, readdirSync } from "node:fs"
import { join, resolve } from "node:path"
import { describe, expect, it } from "vitest"

// #EXP-1153: integrations/chatgpt (the ChatGPT/Codex plugin, zipped by
// scripts/pack-chatgpt-plugin.ts) checked before an upload, against OpenAI's
// submission limits (developers.openai.com/plugins/deploy/submission and
// submission-errors) and the plugin guidelines. The portal takes a longer
// draft and refuses it only at Submit, the slow way to learn the same thing.

const root = resolve(import.meta.dirname, `../../../../integrations/chatgpt`)
const read = (path: string) => readFileSync(join(root, path), `utf8`)
const manifest = JSON.parse(read(`plugin.json`))
const openai = manifest.extensions[`com.openai`]
const ui = openai.interface
const review = openai.review

// The endpoint's tool names, read off the server's own table.
const toolsSource = readFileSync(resolve(import.meta.dirname, `emcp/plugin/tools.ts`), `utf8`)
const TOOLS = new Set([...toolsSource.matchAll(/^\s+name: `([a-z_]+)`,/gm)].map((m) => m[1]))

// No prices, promotions or comparisons; no internal names.
const FORBIDDEN = /\b(free|pricing|price|trial|discount|subscription|upgrade|better than|unlike|official)\b|\$|€/i
const INTERNAL = /exponential_|\bop\b|\bsessions?\b|\bagents?\b|eMCP|genUI|\bMCP server\b/i

describe(`plugin.json`, () => {
  it(`is an Agent Plugins manifest`, () => {
    expect(manifest.$schema).toBe(`https://agent-plugins.org/schemas/1.0.0/plugin.schema.json`)
    expect(manifest.name).toMatch(/^[a-z0-9]+(-[a-z0-9]+)*$/)
    expect(manifest.version).toMatch(/^\d+\.\d+\.\d+$/)
    expect(manifest.author.name.length).toBeLessThanOrEqual(120)
    expect(manifest.keywords.length).toBeLessThanOrEqual(25)
  })

  it(`keeps the listing inside the submission limits`, () => {
    expect(ui.displayName.length).toBeLessThanOrEqual(30)
    expect(ui.displayName).not.toMatch(/\b(mcp|plugin|server|chatgpt|openai)\b/i)
    expect(ui.shortDescription.length).toBeLessThanOrEqual(30)
    expect(ui.longDescription.length).toBeLessThanOrEqual(4000)
    expect(ui.developerName.length).toBeLessThanOrEqual(80)
    // The verified individual publishes it: the listing names the same person.
    expect(ui.developerName).toBe(manifest.author.name)
    expect(ui.capabilities.length).toBeLessThanOrEqual(20)
    for (const capability of ui.capabilities) expect(capability.length).toBeLessThanOrEqual(120)
    expect(ui.defaultPrompt.length).toBeLessThanOrEqual(3)
    expect(new Set(ui.defaultPrompt).size).toBe(ui.defaultPrompt.length)
    for (const prompt of ui.defaultPrompt) {
      expect(prompt.length).toBeLessThanOrEqual(128)
      expect(prompt).not.toContain(`@`)
    }
    for (const url of [ui.websiteURL, ui.supportURL, ui.privacyPolicyURL, ui.termsOfServiceURL]) {
      expect(url).toMatch(/^https:\/\//)
      expect(url.length).toBeLessThanOrEqual(1024)
    }
    expect([`Productivity`, `Developer Tools`, `Business & Operations`]).toContain(ui.category)
  })

  it(`sells nothing, compares with nobody and says no internal names`, () => {
    for (const text of [manifest.description, ui.shortDescription, ui.longDescription, ...ui.capabilities, ...ui.defaultPrompt, openai.publication.release_notes]) {
      expect(text, text).not.toMatch(FORBIDDEN)
      expect(text, text).not.toMatch(INTERNAL)
    }
    expect(review.commerce).toBe(false)
  })

  it(`ships its icon: a square PNG within bounds`, () => {
    for (const rel of [ui.composerIcon, ui.logo]) {
      expect(rel).toMatch(/^\.\/assets\/.+\.png$/)
      const png = readFileSync(join(root, rel))
      const width = png.readUInt32BE(16)
      expect(png.readUInt32BE(20)).toBe(width)
      expect(width).toBeGreaterThanOrEqual(48)
      expect(width).toBeLessThanOrEqual(4096)
      expect(png.byteLength).toBeLessThanOrEqual(5 * 1024 * 1024)
    }
  })

  it(`points onboarding at a packaged skill`, () => {
    expect(existsSync(join(root, openai.onboardingSkill))).toBe(true)
  })

  it(`carries exactly five positive and three negative review cases on real tools`, () => {
    expect(review.test_cases.positive).toHaveLength(5)
    expect(review.test_cases.negative).toHaveLength(3)
    for (const c of review.test_cases.positive) {
      for (const tool of c.tools_triggered.split(`,`).map((t: string) => t.trim())) expect(TOOLS.has(tool), `${c.description}: ${tool}`).toBe(true)
      expect(c.expected_behavior.length).toBeGreaterThan(20)
    }
    for (const c of review.test_cases.negative) expect(c.expected_behavior.length).toBeGreaterThan(20)
    expect(openai.publication.release_notes.length).toBeGreaterThan(20)
  })
})

describe(`mcp.json`, () => {
  it(`names one remote server: the plugin's endpoint, signed in with OAuth by dynamic registration`, () => {
    const mcp = JSON.parse(read(`mcp.json`))
    const servers = Object.values(mcp.mcpServers) as Record<string, any>[]
    expect(servers).toHaveLength(1)
    const [server] = servers
    expect(server.type).toBe(`streamable-http`)
    expect(server.url).toBe(`https://app.exponential.at/api/mcp/plugin`)
    expect(server.headers).toBeUndefined()
    const auth = server.extensions[`com.openai`].auth
    expect(auth).toMatchObject({
      type: `oauth`,
      authorizationUrl: `https://app.exponential.at/api/mcp/plugin/authorize`,
      tokenUrl: `https://app.exponential.at/api/auth/oauth2/token`,
      registrationUrl: `https://app.exponential.at/api/auth/oauth2/register`,
      client: { mode: `dcr` },
    })
  })
})

describe(`skills`, () => {
  const dirs = readdirSync(join(root, `skills`))

  it(`each has a SKILL.md whose front matter names it`, () => {
    for (const dir of dirs) {
      const front = read(`skills/${dir}/SKILL.md`).match(/^---\n([\s\S]*?)\n---\n/)
      expect(front, dir).not.toBeNull()
      expect(front![1]).toMatch(new RegExp(`^name: ${dir}$`, `m`))
      const description = front![1].match(/^description: "(.*)"$/m)?.[1] ?? ``
      expect(description.length).toBeGreaterThan(0)
      expect(description.length).toBeLessThanOrEqual(1024)
    }
  })

  it(`names only the endpoint's tools and nothing internal`, () => {
    for (const dir of dirs) {
      const md = read(`skills/${dir}/SKILL.md`)
      expect(md).not.toMatch(INTERNAL)
      expect(md).not.toMatch(FORBIDDEN)
      for (const m of md.matchAll(/`([a-z]+(?:_[a-z]+)+)`/g)) {
        if ([`in_progress`, `in_review`].includes(m[1]!)) continue
        expect(TOOLS.has(m[1]!), `${dir}: ${m[1]}`).toBe(true)
      }
    }
  })
})
