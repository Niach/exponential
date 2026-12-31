import type { ReferenceSource } from "@exp/docs-kit/reference/sync.ts"

/* The ARC's own reference pages, generated from repo markdown (one source:
   what the agent reads is what the docs show). */
export const REFERENCE: ReferenceSource[] = [
  {
    source: `apps/desktop/crates/arc-core/skill/references/drawing.md`,
    slug: `build/reference`,
    title: `Drawing reference`,
    description: `Every part a screen on the ARC can use, the rules that make it fit, and eight examples: the guide your agent reads before it draws.`,
    transform: (md) =>
      `This is the guide your agent reads before it draws on your ARC, word for word. It speaks to the agent, but the rules are the same when you write a screen yourself.\n\n${md}`,
  },
]
