import { describe, expect, it } from "vitest"
import { entryClosure, entryProblems, importerChain, serverOnlyModules } from "./client-bundle-guard"

describe(`client bundle guard (#EXP-2467)`, () => {
  it(`flags drizzle-orm and drizzle-zod modules, nothing else`, () => {
    expect(
      serverOnlyModules([
        `/repo/node_modules/drizzle-orm/pg-core/table.js`,
        `/repo/node_modules/drizzle-zod/index.mjs`,
        `C:\\repo\\node_modules\\drizzle-orm\\entity.js`,
        `/repo/node_modules/zod/v4/core/core.js`,
        `/repo/packages/db-schema/src/rows.ts`,
        `/repo/node_modules/drizzle-orm-extra/index.js`,
      ])
    ).toEqual([
      `/repo/node_modules/drizzle-orm/pg-core/table.js`,
      `/repo/node_modules/drizzle-zod/index.mjs`,
      `C:\\repo\\node_modules\\drizzle-orm\\entity.js`,
    ])
  })

  it(`names the shortest chain up to the app file that imported it`, () => {
    const importers: Record<string, string[]> = {
      "/r/node_modules/drizzle-orm/entity.js": [`/r/node_modules/drizzle-orm/alias.js`, `/r/node_modules/drizzle-orm/index.js`],
      "/r/node_modules/drizzle-orm/alias.js": [`/r/node_modules/drizzle-orm/sql.js`],
      "/r/node_modules/drizzle-orm/sql.js": [`/r/node_modules/drizzle-orm/alias.js`],
      "/r/node_modules/drizzle-orm/index.js": [`/r/packages/db-schema/src/schema.ts`],
      "/r/packages/db-schema/src/schema.ts": [`/r/apps/web/src/lib/collections.ts`],
    }
    expect(importerChain(`/r/node_modules/drizzle-orm/entity.js`, (id) => importers[id])).toEqual([
      `/r/node_modules/drizzle-orm/entity.js`,
      `/r/node_modules/drizzle-orm/index.js`,
      `/r/packages/db-schema/src/schema.ts`,
      `/r/apps/web/src/lib/collections.ts`,
    ])
  })
})

describe(`entry chunk budget (#EXP-2422)`, () => {
  const chunk = (fileName: string, size: number, imports: string[], moduleIds: string[], isEntry = false) => ({
    type: `chunk`,
    fileName,
    isEntry,
    imports,
    moduleIds,
    code: `x`.repeat(size),
  })
  const bundle = {
    "index.js": chunk(`index.js`, 100, [`react.js`, `shared.js`], [`/r/apps/web/src/router.tsx`], true),
    "react.js": chunk(`react.js`, 50, [], [`/r/node_modules/react/index.js`]),
    "shared.js": chunk(`shared.js`, 30, [`react.js`], [`/r/apps/web/src/lib/link-no-access.ts`]),
    // Only `import()`ed: a page's own chunk, never in the entry closure.
    "chat.js": chunk(`chat.js`, 5000, [`react.js`], [`/r/apps/web/src/hooks/use-session-tree.ts`]),
    "style.css": { type: `asset`, fileName: `style.css` },
  }

  it(`sums the entry chunk and its static imports, not the lazy chunks`, () => {
    expect(entryClosure(bundle)).toEqual({
      files: [`index.js`, `react.js`, `shared.js`],
      bytes: 180,
      moduleIds: [`/r/apps/web/src/router.tsx`, `/r/node_modules/react/index.js`, `/r/apps/web/src/lib/link-no-access.ts`],
    })
    expect(entryProblems(bundle, 180)).toEqual([])
  })

  it(`fails over the budget and on a heavy module statically in the entry`, () => {
    expect(entryProblems(bundle, 179)).toEqual([`the entry chunk and its static imports are 180 B, over the budget of 179 B`])
    // 2026-12-12: the root's link toast imported its string from app-link.ts.
    const leaked = { ...bundle, "shared.js": chunk(`shared.js`, 30, [], [`/r/apps/web/src/lib/app-link.ts`, `/r/packages/exponential-ui-react/src/index.ts`]) }
    expect(entryProblems(leaked, 10_000)).toEqual([
      `/apps/web/src/lib/app-link.ts is in the entry chunk (/r/apps/web/src/lib/app-link.ts)`,
      `/packages/exponential-ui-react/src/index.ts is in the entry chunk (/r/packages/exponential-ui-react/src/index.ts)`,
    ])
  })
})
