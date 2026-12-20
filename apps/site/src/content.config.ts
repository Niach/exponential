import { defineCollection, z } from "astro:content"
import { docsSchema } from "@astrojs/starlight/schema"
import { docsKitLoader } from "@exp/docs-kit/content/loader.ts"

export const collections = {
  docs: defineCollection({
    loader: docsKitLoader(),
    schema: docsSchema({
      extend: z.object({
        /** Reference pages generated from the repo's docs/*.md. */
        source: z.string().optional(),
      }),
    }),
  }),
}
