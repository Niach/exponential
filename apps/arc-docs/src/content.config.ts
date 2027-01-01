import { defineCollection, z } from "astro:content"
import { docsSchema } from "@astrojs/starlight/schema"
import { docsKitLoader } from "@exp/docs-kit/content/loader.ts"

export const collections = {
  docs: defineCollection({
    loader: docsKitLoader({ underDocsBase: true }),
    schema: docsSchema({
      extend: z.object({
        /** Reference pages generated from repo markdown. */
        source: z.string().optional(),
      }),
    }),
  }),
}
