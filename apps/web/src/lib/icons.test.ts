// EXP-273 — drift gates for the shared icon registry (@exp/icons).
//
// The registry is the single source of icon truth for four clients whose
// generated outputs are COMMITTED, so this file is what stands between a
// stale `icons.json` edit and four silently-diverging apps. Sibling of
// domain-contract.test.ts, which locks the enum values the same way.

import { describe, expect, it } from "vitest"
import { execFileSync } from "node:child_process"
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs"
import { join } from "node:path"
import { contract } from "@exp/domain-contract"
import { boardIconValues, deviceIconValues } from "@exp/db-schema/domain"
import registry from "@exp/icons/icons.json" with { type: "json" }
import {
  BRAND_ICON_NAMES,
  CUSTOM_ICONS,
  DEVICE_ICONS,
  ICON_NAMES,
  PICKABLE_ICONS,
  SEMANTIC_ICONS,
  isBrandIcon,
  isIconName,
  isPickableIcon,
} from "@exp/icons"
import { PICKABLE_ICON_SVG } from "@exp/icons/pickable-svg"
import { megaphoneIconSvg } from "@exp/widget/theme"
import { createElement } from "react"
import { emptyStateCopy } from "./empty-states"
import { renderToStaticMarkup } from "react-dom/server"
import {
  BRAND_ICONS,
  ICON_COMPONENTS,
  MCP_CATALOG,
  brandIcon,
  conceptIcon,
} from "@exp/ui"

const repoRoot = join(import.meta.dirname, `..`, `..`, `..`, `..`)
const iconsPkg = join(repoRoot, `packages/icons`)

describe(`icon registry`, () => {
  it(`pickable matches the domain contract's boardIcon values`, () => {
    // boards.icon is validated against the contract enum while the picker is
    // rendered from the registry: drift means a user can pick an icon the
    // server rejects, or the server accepts one no client can draw.
    expect(registry.pickable).toEqual(contract.boardIcon.values)
    expect(registry.pickable).toEqual([...boardIconValues])
  })

  it(`pickable is append-only against the original 16`, () => {
    // Reordering or dropping a name orphans every board row that stored it.
    const original = [
      `code`,
      `square-kanban`,
      `megaphone`,
      `bug`,
      `rocket`,
      `book-open`,
      `globe`,
      `heart`,
      `star`,
      `zap`,
      `wrench`,
      `shield`,
      `package`,
      `terminal`,
      `lightbulb`,
      `message-circle`,
    ]
    expect(registry.pickable.slice(0, original.length)).toEqual(original)
  })

  it(`has no duplicate pickable entries`, () => {
    expect(new Set(registry.pickable).size).toBe(registry.pickable.length)
  })

  it(`generated.ts mirrors icons.json`, () => {
    expect([...PICKABLE_ICONS]).toEqual(registry.pickable)
    expect(SEMANTIC_ICONS).toEqual(registry.semantic)
    expect([...DEVICE_ICONS]).toEqual(registry.devicePickable)
    // Imported marks (EXP-924) ship through the custom-glyph path.
    const custom = [
      ...Object.keys(registry.custom),
      ...Object.keys(registry.imported),
    ]
    expect([...CUSTOM_ICONS]).toEqual([...custom].sort())
    expect([...ICON_NAMES]).toEqual(
      [
        ...new Set([
          ...registry.pickable,
          ...registry.devicePickable,
          ...Object.values(registry.semantic),
          ...custom,
        ]),
      ].sort()
    )
  })

  it(`the device set matches the contract and leads with the kind defaults`, () => {
    // EXP-924: devices.icon is validated against the contract enum while the
    // picker renders from the registry, the boardIcon rule. NULL resolves to
    // the `ui-device` / `ui-server` concepts, so both must be pickable or a
    // fresh machine would show a glyph its own picker cannot select.
    expect(registry.devicePickable).toEqual(contract.deviceIcon.values)
    expect(registry.devicePickable).toEqual([...deviceIconValues])
    expect(registry.devicePickable.slice(0, 2)).toEqual([
      registry.semantic[`ui-device`],
      registry.semantic[`ui-server`],
    ])
    expect(new Set(registry.devicePickable).size).toBe(
      registry.devicePickable.length
    )
  })

  it(`imported marks are one filled path inside the 24-unit grid`, () => {
    for (const [name, entry] of Object.entries(registry.imported)) {
      const { file, fill } = entry as { file: string; fill?: string }
      expect(existsSync(join(iconsPkg, file)), `${name}: ${file}`).toBe(true)
      const svg = readFileSync(
        join(repoRoot, `apps/desktop/assets/icons/${name}.svg`),
        `utf8`
      )
      expect(svg.match(/<path /g)).toHaveLength(1)
      // #EXP-1764: a mark with its OWN colour (`brand-claude`) carries it.
      expect(svg).toContain(`fill="${fill ?? `currentColor`}" stroke="none"`)
      const d = svg.match(/ d="([^"]+)"/)![1]
      // Absolute coordinates only appear after an uppercase command; the
      // first moveto anchors the mark, and it must sit inside the grid.
      const [x, y] = d.match(/^M(-?[\d.]+) (-?[\d.]+)/)!.slice(1).map(Number)
      for (const v of [x, y]) {
        expect(v).toBeGreaterThanOrEqual(0)
        expect(v).toBeLessThanOrEqual(24)
      }
    }
  })

  it(`brand marks are the vendored selfh.st LIGHT SVGs, verbatim, a set of their own`, () => {
    // The MCP catalog's marks: real trademarks, never in the Lucide grid,
    // never recoloured. The registry vendors the light variant only, the
    // web inlines it element for element, the desktop ships the file as-is
    // under a `brand-` name (so `icon_named!` can never confuse a mark with
    // a same-named deprecated Lucide brand glyph). iOS/Android: nothing.
    const brand = registry.brand as Record<
      string,
      { file: string; source: string; owner: string }
    >
    expect([...BRAND_ICON_NAMES]).toEqual(Object.keys(brand).sort())
    expect(BRAND_ICON_NAMES.length).toBeGreaterThanOrEqual(18)
    for (const [slug, { file, source, owner }] of Object.entries(brand)) {
      expect(slug).toMatch(/^[a-z][a-z0-9-]*$/)
      expect(file).toBe(`brand/${slug}.svg`)
      expect(source).toBe(
        `https://cdn.jsdelivr.net/gh/selfhst/icons/svg/${slug}-light.svg`
      )
      expect(owner.length, `${slug}: owner`).toBeGreaterThan(0)
      const svg = readFileSync(join(iconsPkg, file), `utf8`)
      expect(svg, `${slug}: viewBox`).toContain(`viewBox="0 0 512 512"`)
      // Light variant only: every fill is white, nothing else is coloured.
      const fills = [...svg.matchAll(/fill\s*[:=]\s*"?([^;"\s]+)/g)].map((m) => m[1])
      expect(fills.length, `${slug}: has a fill`).toBeGreaterThan(0)
      expect(new Set(fills.map((f) => f.toLowerCase())), slug).toEqual(new Set([`#fff`]))
      expect(svg).not.toMatch(/<(script|image|style|mask|clipPath|linearGradient|radialGradient)\b/)
      // Desktop: the file byte-for-byte, under the brand- prefix.
      expect(
        readFileSync(join(repoRoot, `apps/desktop/assets/icons/brand-${slug}.svg`), `utf8`),
        `${slug}: desktop asset drifted from the vendored file`
      ).toBe(svg)
      // Never a glyph, never on the natives. A slug may share its word with
      // a Lucide icon (`box`); the `brand-` prefix is what keeps them apart.
      expect((ICON_NAMES as readonly string[]).includes(`brand-${slug}`)).toBe(false)
      expect(
        existsSync(join(repoRoot, `apps/ios/Exponential/Assets.xcassets/lucide-brand-${slug}.imageset`))
      ).toBe(false)
      // Web: a component per slug, its own viewBox, white fills kept, and
      // it sizes like a glyph (24 attrs, className passes through).
      const Mark = brandIcon(slug as (typeof BRAND_ICON_NAMES)[number])
      expect(BRAND_ICONS[slug as (typeof BRAND_ICON_NAMES)[number]]).toBe(Mark)
      const markup = renderToStaticMarkup(createElement(Mark, { className: `size-4` }))
      expect(markup.startsWith(`<svg `), slug).toBe(true)
      expect(markup).toContain(`viewBox="0 0 512 512"`)
      expect(markup).toContain(`width="24" height="24"`)
      expect(markup).toContain(`class="size-4"`)
      expect(markup).toContain(`aria-hidden="true"`)
      expect(markup).toContain(`fill="#fff"`)
      expect(markup).not.toContain(`currentColor`)
      expect(markup).not.toContain(`<switch`)
      expect(markup).not.toContain(`foreignObject`)
      expect(isBrandIcon(slug)).toBe(true)
    }
    expect(isBrandIcon(`vercel`)).toBe(false)
    // The Rust side names the same set.
    const rs = readFileSync(
      join(repoRoot, `apps/desktop/crates/ui/src/icons.generated.rs`),
      `utf8`
    )
    const rustSlugs = rs.match(/pub mod brand \{[\s\S]*?pub const SLUGS: &\[&str\] = &\[([\s\S]*?)\];/)![1]
      .match(/"([a-z0-9-]+)"/g)!
      .map((q) => q.slice(1, -1))
    expect(rustSlugs).toEqual([...BRAND_ICON_NAMES])
    for (const slug of BRAND_ICON_NAMES) {
      const variant = slug.split(`-`).map((w) => w[0]!.toUpperCase() + w.slice(1)).join(``)
      expect(rs).toContain(`"${slug}" => ExpIcon::Brand${variant},`)
    }
  })

  it(`the MCP catalog names only vendored marks and has one endpoint per row`, () => {
    // contract.json's mcpCatalog is the ONE table (web + desktop read it);
    // a mark that no client vendors would render blank on both.
    const servers = contract.mcpCatalog.servers
    expect(servers.length).toBeGreaterThanOrEqual(19)
    expect(new Set(servers.map((s) => s.id)).size).toBe(servers.length)
    expect(new Set(servers.map((s) => s.url)).size).toBe(servers.length)
    for (const entry of servers) {
      expect(isBrandIcon(entry.mark), `${entry.id}: mark ${entry.mark}`).toBe(true)
      expect(entry.id).toMatch(/^[a-z][a-z0-9-]*$/)
      expect(entry.name.length).toBeGreaterThan(0)
      expect(entry.url.startsWith(`https://`), entry.id).toBe(true)
    }
    // A template is a `{host}` URL; the typed catalog agrees.
    const templates = MCP_CATALOG.filter((e) => e.template).map((e) => e.id)
    expect(templates).toEqual(
      servers.filter((s) => s.url.includes(`{host}`)).map((s) => s.id)
    )
    expect(templates).toContain(`gitlab-self-managed`)
    // The old per-purpose MCP concepts are gone: marks, not concepts.
    for (const key of Object.keys(SEMANTIC_ICONS)) {
      expect(key.startsWith(`mcp-`), `${key}: MCP rows wear brand marks now`).toBe(false)
    }
  })

  it(`every lucide registry name has a real, non-deprecated lucide icon`, () => {
    // A typo would otherwise surface as a missing asset on three clients and
    // a broken import on the fourth; an alias ships geometry-less art.
    // Custom (hand-authored) names deliberately have no lucide file.
    const custom = new Set<string>(CUSTOM_ICONS)
    for (const name of ICON_NAMES.filter((n) => !custom.has(n))) {
      const file = join(
        repoRoot,
        `node_modules/lucide-react/dist/esm/icons`,
        `${name}.js`
      )
      expect(existsSync(file), `${name}: no such lucide icon`).toBe(true)
      expect(
        readFileSync(file, `utf8`).includes(`__iconNode`),
        `${name}: deprecated lucide alias — use the canonical name`
      ).toBe(true)
    }
  })

  it(`custom glyphs are single-color and never shadow a lucide name`, () => {
    // EXP-314 pie clocks: the wedge must be a filled, stroke-less path (the
    // SVG wrapper's stroke-width 2 would otherwise fatten it), and the whole
    // glyph must stay one-color — desktop gpui rasterizes SVGs to a single
    // tinted alpha mask.
    const custom = registry.custom as unknown as Record<
      string,
      [string, Record<string, string>][]
    >
    for (const [name, nodes] of Object.entries(custom)) {
      expect(
        existsSync(
          join(repoRoot, `node_modules/lucide-react/dist/esm/icons/${name}.js`)
        ),
        `${name}: shadows a real lucide icon`
      ).toBe(false)
      for (const [tag, attrs] of nodes) {
        if (tag === `path` && `fill` in attrs) {
          expect(attrs.fill).toBe(`currentColor`)
          expect(
            (attrs as Record<string, string>).stroke,
            `${name}: filled wedge must carry stroke="none"`
          ).toBe(`none`)
        }
      }
    }
  })

  it(`every registry name resolves to a web component and a concept`, () => {
    for (const name of ICON_NAMES) {
      expect(ICON_COMPONENTS[name], `${name}: missing component`).toBeTruthy()
    }
    for (const key of Object.keys(SEMANTIC_ICONS)) {
      expect(conceptIcon(key as keyof typeof SEMANTIC_ICONS)).toBeTruthy()
    }
  })

  it(`ships one SVG asset per name to desktop and iOS`, () => {
    for (const name of ICON_NAMES) {
      expect(
        existsSync(join(repoRoot, `apps/desktop/assets/icons/${name}.svg`)),
        `${name}: missing desktop asset`
      ).toBe(true)
      const imageset = join(
        repoRoot,
        `apps/ios/Exponential/Assets.xcassets/lucide-${name}.imageset`
      )
      expect(existsSync(imageset), `${name}: missing iOS imageset`).toBe(true)
      expect(
        existsSync(join(imageset, `lucide-${name}.svg`)) &&
          existsSync(join(imageset, `Contents.json`)),
        `${name}: incomplete iOS imageset`
      ).toBe(true)
    }
  })

  it(`covers every enum value that clients render an icon for`, () => {
    // The inbox derives its icons from `notification-<kebab>` concepts, and
    // the status/priority tables from `status-*`/`priority-*`. A new enum
    // value with no concept would render blank on one client and fall back on
    // another — which is the exact drift this registry exists to remove.
    const kebab = (v: string) => v.replace(/_/g, `-`)
    for (const type of contract.notificationType.values) {
      expect(
        SEMANTIC_ICONS,
        `notification type "${type}" has no registry concept`
      ).toHaveProperty(`notification-${kebab(type)}`)
    }
    for (const status of contract.issueStatus.values) {
      expect(SEMANTIC_ICONS).toHaveProperty(`status-${kebab(status)}`)
    }
    for (const priority of contract.issuePriority.values) {
      expect(SEMANTIC_ICONS).toHaveProperty(`priority-${kebab(priority)}`)
    }
    for (const state of contract.prState.values) {
      expect(SEMANTIC_ICONS).toHaveProperty(`pr-${kebab(state)}`)
    }
  })

  it(`gives each notification type a distinct glyph`, () => {
    // The web inbox used to draw `issue_mention` and `issue_comment` with the
    // same speech bubble, so a mention was indistinguishable from a comment.
    const glyphs = contract.notificationType.values.map(
      (t) =>
        SEMANTIC_ICONS[
          `notification-${t.replace(/_/g, `-`)}` as keyof typeof SEMANTIC_ICONS
        ]
    )
    expect(new Set(glyphs).size).toBe(glyphs.length)
  })

  it(`narrowing guards agree with the generated lists`, () => {
    expect(isIconName(`bug`)).toBe(true)
    expect(isIconName(`definitely-not-an-icon`)).toBe(false)
    expect(isPickableIcon(`code`)).toBe(true)
    // A concept-only glyph is a real icon but must not appear in the picker.
    expect(isPickableIcon(`chevron-right`)).toBe(false)
  })

  it(`pickable SVG map embeds every pickable icon (EXP-569)`, () => {
    // The widget config endpoint innerHTML-serves these into third-party
    // pages, so the shape is part of the contract: standalone currentColor
    // SVGs, aria-hidden like the widget's built-in glyph.
    expect(Object.keys(PICKABLE_ICON_SVG).sort()).toEqual(
      [...PICKABLE_ICONS].sort()
    )
    for (const name of PICKABLE_ICONS) {
      const svg = PICKABLE_ICON_SVG[name]
      expect(svg.startsWith(`<svg aria-hidden="true" `), name).toBe(true)
      expect(svg.endsWith(`</svg>`), name).toBe(true)
      expect(svg, name).toContain(`stroke="currentColor"`)
      expect(svg, name).toContain(`viewBox="0 0 24 24"`)
    }
    // The widget's built-in fallback glyph must carry the registry
    // megaphone's exact geometry, so "no icon picked" and "megaphone picked"
    // render identically.
    const geometryOf = (svg: string) => svg.slice(svg.indexOf(`>`) + 1)
    expect(geometryOf(megaphoneIconSvg)).toBe(
      geometryOf(PICKABLE_ICON_SVG.megaphone)
    )
  })

  it(`committed generated output is current`, () => {
    // Re-run the generator and assert nothing moved. Deliberately compares
    // file contents rather than `git status`, so it behaves the same on a
    // clean checkout, a dirty tree, and in CI.
    const targets = [
      join(iconsPkg, `src/generated.ts`),
      join(iconsPkg, `src/pickable-svg.generated.ts`),
      join(repoRoot, `packages/ui/src/icons.generated.ts`),
      join(repoRoot, `apps/desktop/crates/ui/src/icons.generated.rs`),
      join(repoRoot, `apps/ios/ExpUI/Sources/AppIcons.generated.swift`),
      join(
        repoRoot,
        `apps/android/app/src/main/java/com/exponential/app/ui/icons/ExpIcons.generated.kt`
      ),
      ...ICON_NAMES.map((n) =>
        join(repoRoot, `apps/desktop/assets/icons/${n}.svg`)
      ),
      join(repoRoot, `packages/ui/src/brand-icons.generated.tsx`),
      ...BRAND_ICON_NAMES.map((n) =>
        join(repoRoot, `apps/desktop/assets/icons/brand-${n}.svg`)
      ),
    ]
    const before = new Map(targets.map((f) => [f, readFileSync(f, `utf8`)]))
    execFileSync(`bun`, [`run`, `scripts/generate.ts`], {
      cwd: iconsPkg,
      stdio: `pipe`,
    })
    for (const [file, contents] of before) {
      expect(
        readFileSync(file, `utf8`),
        `${file} is stale — run \`bun run --filter @exp/icons generate\``
      ).toBe(contents)
    }
  })

  it(`leaves the hand-maintained desktop brand marks alone`, () => {
    // The generator shares apps/desktop/assets/icons with brand art it must
    // never own (the icon_named! macro turns every file there into a variant).
    // EXP-849 dropped pi.svg with the agent.
    const brand = [`claude`, `codex`, `logo`, `apple`, `google`]
    for (const name of brand) {
      expect(
        existsSync(join(repoRoot, `apps/desktop/assets/icons/${name}.svg`)),
        `${name}.svg went missing — the generator must only write registry names`
      ).toBe(true)
      expect((ICON_NAMES as readonly string[]).includes(name)).toBe(false)
    }
  })

  it(`every desktop SVG is a well-formed 24x24 lucide glyph`, () => {
    // gpui renders these through resvg; a malformed file fails at paint time,
    // not at build time, so check the shape of what we emit.
    const dir = join(repoRoot, `apps/desktop/assets/icons`)
    for (const name of ICON_NAMES) {
      const svg = readFileSync(join(dir, `${name}.svg`), `utf8`)
      expect(svg.startsWith(`<svg `), `${name}: bad header`).toBe(true)
      expect(svg).toContain(`viewBox="0 0 24 24"`)
      expect(svg).toContain(`stroke="currentColor"`)
      expect(svg.trimEnd().endsWith(`</svg>`), `${name}: truncated`).toBe(true)
    }
    // Sanity: the directory holds the registry plus brand marks, nothing odd.
    const files = readdirSync(dir).filter((f) => f.endsWith(`.svg`))
    expect(files.length).toBeGreaterThanOrEqual(ICON_NAMES.length)
    for (const f of files) {
      expect(statSync(join(dir, f)).size).toBeGreaterThan(0)
    }
  })
})

// ---------------------------------------------------------------------------
// EXP-317 — cross-client call-site gates.
//
// The registry only guarantees parity for call sites that USE it. These three
// checks are what keep web and desktop from quietly drawing something else:
// the settings nav (the drift this issue was filed for), gpui-component's own
// icon set on desktop, and lucide's deprecated aliases on web.
// ---------------------------------------------------------------------------

function walk(dir: string, ext: string): string[] {
  const out: string[] = []
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name)
    if (entry.isDirectory()) out.push(...walk(path, ext))
    else if (entry.name.endsWith(ext)) out.push(path)
  }
  return out
}

describe(`icon call sites`, () => {
  it(`web and desktop draw the same settings nav`, () => {
    // The reported EXP-317 symptom: two hand-picked icon lists for one screen.
    // Both sides now name `settings-*` concepts, so this compares the concept
    // each section resolves to rather than the glyph it happens to import.
    const web = readFileSync(
      join(repoRoot, `apps/web/src/routes/t/$teamSlug/settings/-shared.tsx`),
      `utf8`
    )
    // #EXP-2549: the desktop's settings nav is the settings dialog's page
    // table, generated from settings-nav.json (`dialog.pages`) into the domain
    // crate; the old hand-kept `section_icon` arms are gone with the old rail.
    const desktop = readFileSync(
      join(repoRoot, `apps/desktop/crates/domain/src/settings_dialog_tables.rs`),
      `utf8`
    )

    // web: `label: \`General\`, to: …, icon: conceptIcon(\`settings-general\`)`
    const webNav = new Map<string, string>()
    for (const m of web.matchAll(
      /label: `([^`]+)`,\s*\n\s*to: `[^`]+`,\s*\n\s*icon: conceptIcon\(`([a-z0-9-]+)`\)/g
    )) {
      webNav.set(m[1], m[2])
    }
    // desktop: `Page { id: "members", label: "Members", icon: "settings-members", …`
    const desktopNav = new Map<string, string>()
    for (const m of desktop.matchAll(/Page \{ id: "([a-z0-9-]+)", label: "[^"]+", icon: "([a-z0-9-]+)"/g)) {
      desktopNav.set(m[1], m[2])
    }

    // Every icon on both screens comes from the registry — no stragglers.
    expect(web).not.toMatch(/icon: [A-Z]\w+,/)
    // EXP-238: + the Personal group (Account, Notifications, API keys).
    // EXP-792: + MCP servers (Features), web-only for now.
    // EXP-630: + Import (Team), web-only, and + Issues (Team),
    // the parent entry Labels and Statuses now nest under on both clients.
    // SLOP-4: − Helpdesk (the widget is the one Features entry).
    // NEW-2: + Prompts (Agents), web-only for now.
    // NEW-67: + Voice (Personal). S-3: − Voice (the Assistant page's
    // section now).
    // #EXP-1659: + Skills (Agents); the desktop's twin (#EXP-1660) adds the
    // shared pair below.
    // #EXP-1987: + Assistant (Personal, the Agents group's `@assistant` entry
    // moved there).
    // #EXP-2251: − Plan & Billing (nothing is sold).
    // #EXP-3001: − Design systems (pages of their own).
    // #AOS-4: + Models (Personal).
    expect(webNav.size).toBe(18)
    // EXP-262: + About (desktop-only in the settings nav, like Tools/Agents).
    // EXP-500: + Archived boards (EXP-862: on both clients' navs now).
    // EXP-771: + Feedback widget (SLOP-4: labelled Widget; Helpdesk gone).
    // EXP-807: + MCP servers, the IDE pane the desktop sub-issue added — the
    // count the EXP-792 comment here predicted.
    // EXP-886: + Sessions (desktop-only, the This device group).
    // EXP-630: + Issues, the parent pane Labels and Statuses nest under on
    // both clients.
    // NEW-6: Settings → Prompts on the desktop too.
    // VAPP-114: + Apps (the per-app rows are injected at render on web, like
    // Agents).
    // NEW-67: + Voice (Personal), on both clients.
    // #EXP-1660: + Skills (Agents), on both clients.
    // #EXP-2248: + Models (desktop-only, the This device group).
    // #EXP-3001: − Design systems (pages of their own), on both clients.
    // #AOS-4: + Models (Personal), on both clients.
    // #EXP-2549: the dialog's pages (Personal, This device, Team, About).
    expect(desktopNav.size).toBe(28)

    // The sections both clients render, web label → the dialog's page id.
    const shared: [string, string][] = [
      [`General`, `general`],
      [`Members`, `members`],
      [`Issues`, `issues`],
      [`Labels`, `labels`],
      [`Statuses`, `statuses`],
      [`Storage`, `storage`],
      // EXP-862: the web Boards group flattened like the desktop's, so the
      // shared static entry is All boards (#NEW-37) (per-board rows are injected
      // at render on both clients).
      [`All boards`, `all-boards`],
      [`Repositories`, `repositories`],
      [`Prompts`, `prompts`],
      [`Widget`, `widget`],
      // EXP-807: member-visible on both clients, so the pair belongs in the
      // SHARED list — without the row here the gate never bites on it.
      [`MCP`, `mcp`],
      // #EXP-1659/1660: member-visible on both clients.
      [`Skills`, `skills`],
      [`Account`, `account`],
      // #AOS-4: one model per job, on both clients.
      [`Models`, `model-jobs`],
      [`Notifications`, `notifications`],
      // EXP-862: the Personal entry is labelled Security on both clients.
      [`Security`, `security`],
    ]
    for (const [webLabel, desktopSection] of shared) {
      const concept = webNav.get(webLabel)
      expect(concept, `web settings nav lost "${webLabel}"`).toBeTruthy()
      expect(
        desktopNav.get(desktopSection),
        `settings "${webLabel}" drifted: web ${concept}, desktop ${desktopNav.get(desktopSection)}`
      ).toBe(concept)
      expect(SEMANTIC_ICONS).toHaveProperty(concept!)
    }
  })

  it(`the desktop draws no gpui-component icons outside the window controls`, () => {
    // gpui-component ships its OWN lucide-ish set: its `github` is a filled
    // octocat, its `delete` is a backspace key, and a dozen more glyphs are a
    // different vintage than the registry's. Only the title bar's
    // window-management buttons (no lucide equivalent) may use it.
    const src = join(repoRoot, `apps/desktop/crates/ui/src`)
    const offenders = walk(src, `.rs`)
      .filter((f) => !f.endsWith(`title_bar.rs`))
      .filter((f) => /\bIconName::/.test(readFileSync(f, `utf8`)))
      .map((f) => f.slice(repoRoot.length + 1))
    expect(
      offenders,
      `use crate::icons::registry (or ExpIcon) instead of gpui-component's IconName`
    ).toEqual([])
  })

  it(`"Move to board" draws nav-boards on every web surface (EXP-687)`, () => {
    // Three menus used to ship three glyphs for one action (folder-input in
    // the issue row menu, folder-kanban in the board switcher, the iOS one on
    // the natives). The concept is the fix; a raw lucide import is the
    // regression, so gate the import as well as the call.
    for (const file of [
      `packages/ui/src/issue-menu.ts`,
      `apps/web/src/components/issue-actions-menu.tsx`,
    ]) {
      const source = readFileSync(join(repoRoot, file), `utf8`)
      expect(source, `${file}: must name the nav-boards concept`).toContain(
        `conceptIcon(\`nav-boards\`)`
      )
      expect(source, `${file}: raw FolderInput import`).not.toMatch(
        /\bFolderInput\b/
      )
      expect(source, `${file}: raw FolderKanban import`).not.toMatch(
        /\bFolderKanban\b/
      )
    }
    // EXP-1274: the sidebar's empty board list draws its boards glyph
    // through `<Empty id="board-switcher">` off the ×4 fixture.
    expect(emptyStateCopy(`board-switcher`).icon).toBe(`nav-boards`)
    expect(SEMANTIC_ICONS[`nav-boards`]).toBe(`folder-kanban`)
  })

  it(`web imports only canonical, non-deprecated lucide names`, () => {
    // lucide keeps deprecated aliases importable (`MoreHorizontal`,
    // `Loader2`, `AlertTriangle`, …). They still render, so nothing breaks —
    // they just make the same glyph look like two different icons across the
    // codebase, and some (`Code2` → `code-xml`) are not even the icon the
    // name suggests.
    const iconsDir = join(repoRoot, `node_modules/lucide-react/dist/esm/icons`)
    const kebab = (name: string) =>
      name
        .replace(/(?<=[a-z])(?=[A-Z])/g, `-`)
        .replace(/(?<=[A-Z])(?=[A-Z][a-z])/g, `-`)
        .replace(/(?<=[A-Za-z])(?=[0-9])/g, `-`)
        .toLowerCase()
    const bad: string[] = []
    // EXP-887: the shadcn set moved into @exp/ui, so the gate walks BOTH the
    // app and the package — the raw lucide imports the generated components
    // carry now live there. VAPP-87: the shadcn set moved on into the SDK's
    // primitives (direct lucide imports, no concept registry there).
    const sources = [
      `apps/web/src`,
      `packages/ui/src`,
      `packages/exponential-ui-react/src/primitives`,
    ].flatMap((root) =>
      walk(join(repoRoot, root), `.tsx`).concat(walk(join(repoRoot, root), `.ts`))
    )
    for (const file of sources) {
      const source = readFileSync(file, `utf8`)
      for (const block of source.matchAll(
        /import\s*\{([^}]*)\}\s*from\s*"lucide-react"/g
      )) {
        for (const raw of block[1].split(`,`)) {
          const name = raw.trim().split(` as `)[0].replace(/^type /, ``).trim()
          if (!name || name === `LucideIcon` || name === `createLucideIcon`) {
            continue
          }
          // shadcn's generated components import the `<Name>Icon` aliases.
          const candidates = [kebab(name)]
          if (name.endsWith(`Icon`)) candidates.push(kebab(name.slice(0, -4)))
          const resolved = candidates
            .map((c) => join(iconsDir, `${c}.js`))
            .find((p) => existsSync(p))
          if (!resolved) {
            bad.push(`${name} (no such lucide icon)`)
          } else if (!readFileSync(resolved, `utf8`).includes(`__iconNode`)) {
            bad.push(`${name} (deprecated alias)`)
          }
        }
      }
    }
    expect([...new Set(bad)].sort()).toEqual([])
  })

  it(`the web app draws icons only through concepts (#EXP-2426)`, () => {
    // A glyph imported straight from lucide-react skips the registry, so the
    // same meaning can drift to a different icon than iOS, Android and the
    // desktop draw. The app takes every icon from `conceptIcon(...)` (add a
    // concept to packages/icons/icons.json when one is missing); only the
    // `LucideIcon` TYPE may still come from lucide-react.
    const bad: string[] = []
    const sources = walk(join(repoRoot, `apps/web/src`), `.tsx`).concat(
      walk(join(repoRoot, `apps/web/src`), `.ts`)
    )
    for (const file of sources) {
      if (/\.test\.tsx?$/.test(file)) continue
      const source = readFileSync(file, `utf8`)
      for (const m of source.matchAll(
        /import\s+(type\s+)?(\{[^}]*\}|\*\s+as\s+\w+|\w+)\s*from\s*"lucide-react(?:\/[^"]*)?"/g
      )) {
        if (m[1]) continue
        const names = m[2].startsWith(`{`)
          ? m[2]
              .slice(1, -1)
              .split(`,`)
              .map((raw) => raw.trim())
              .filter((raw) => raw && !raw.startsWith(`type `))
          : [m[2]]
        for (const name of names) {
          bad.push(`${file.slice(repoRoot.length + 1)}: ${name}`)
        }
      }
    }
    expect(bad).toEqual([])
  })
})
