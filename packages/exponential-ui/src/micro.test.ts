// #CHRM-4: the core-micro profile: its schema offers exactly the profile's
// components and props, its specimens reduce on it without issues, a
// component outside it is refused.

import { describe, expect, test } from "bun:test"
import { CORE_MICRO_CATALOG_ID, coreCatalog, coreMicro } from "./catalog"
import { MICRO_CATALOG_ID, MICRO_COMPONENTS } from "./catalog.generated"
import { reduceNested } from "./reducer"
import { coreMicroSchema } from "./schema"
import type { NestedNode } from "./types"
import specimens from "../fixtures/micro-specimens.json" with { type: "json" }

const PROFILE = [`Stack`, `Text`, `Heading`, `Icon`, `Badge`, `Progress`, `Ring`, `Row`, `List`, `Button`, `Spinner`, `VoiceWave`, `Image`]

describe(`core-micro`, () => {
  test(`the profile the issue names, generated alike`, () => {
    expect(CORE_MICRO_CATALOG_ID).toBe(`https://ui.exponential.at/catalogs/core-micro/v1`)
    expect(MICRO_CATALOG_ID).toBe(CORE_MICRO_CATALOG_ID)
    expect(coreMicro()).toEqual(PROFILE)
    expect([...MICRO_COMPONENTS] as string[]).toEqual(PROFILE)
    expect(coreCatalog.micro.components.Button).toEqual([`label`, `variant`, `size`, `tone`, `disabled`])
  })

  test(`the schema offers only the profile's props`, () => {
    const schema = coreMicroSchema() as { catalogId: string; components: Record<string, { properties: Record<string, unknown> }> }
    expect(schema.catalogId).toBe(CORE_MICRO_CATALOG_ID)
    expect(Object.keys(schema.components)).toEqual(PROFILE)
    expect(Object.keys(schema.components.Button.properties)).not.toContain(`icon`)
    expect(Object.keys(schema.components.VoiceWave.properties)).not.toContain(`variant`)
    expect(Object.keys(schema.components.Button.properties)).toContain(`label`)
    expect(Object.keys(schema.components.Image.properties)).toEqual([`component`, `src`, `alt`, `aspectRatio`, `style`, `visible`])
  })

  test(`every micro specimen reduces on core-micro`, () => {
    expect(specimens.catalogId).toBe(CORE_MICRO_CATALOG_ID)
    expect(specimens.specimens.length).toBeGreaterThanOrEqual(PROFILE.length)
    for (const name of PROFILE) expect(specimens.specimens.some((s) => s.component === name), name).toBe(true)
    for (const s of specimens.specimens) {
      const result = reduceNested(s.node as unknown as NestedNode, { catalogId: CORE_MICRO_CATALOG_ID, available: [CORE_MICRO_CATALOG_ID] })
      expect(result.issues, s.id).toEqual([])
    }
  })

  test(`a component outside the profile is refused`, () => {
    const tree = { id: `root`, component: `Stack`, children: [{ id: `t`, component: `Table`, props: {} }] } as unknown as NestedNode
    const result = reduceNested(tree, { catalogId: CORE_MICRO_CATALOG_ID, available: [CORE_MICRO_CATALOG_ID] })
    expect(result.issues.some((i) => i.id === `t`)).toBe(true)
  })
})
