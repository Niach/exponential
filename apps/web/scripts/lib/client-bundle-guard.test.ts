import { describe, expect, it } from "vitest"
import { importerChain, serverOnlyModules } from "./client-bundle-guard"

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
