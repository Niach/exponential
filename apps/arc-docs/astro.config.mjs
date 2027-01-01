// The ARC docs (agentremotecontrols.com/docs, #ARC-81): a second Starlight
// site on @exp/docs-kit, with exponential.at's tree (Get started, Using,
// Build, SDK). The SDK's pages are the kit's, the same source as
// exponential.at's. Served from the arc-os repo's site container under
// /docs (web/site/deploy: its own folder, its own CSP).
import { defineConfig } from "astro/config"
import react from "@astrojs/react"
import starlight from "@astrojs/starlight"
import { SHARED_CONTENT_DIR } from "@exp/docs-kit/content/loader.ts"
import { euiStyles } from "@exp/docs-kit/integrations/eui-styles.ts"
import { shotStore } from "@exp/docs-kit/integrations/shot-store.ts"
import { arcServe } from "./src/integrations/arc-serve.ts"
import { SIDEBAR } from "./src/sidebar.ts"

const KIT = `@exp/docs-kit`

export default defineConfig({
  site: `https://agentremotecontrols.com`,
  base: `/docs`,
  trailingSlash: `always`,
  integrations: [
    shotStore(),
    starlight({
      title: `ARC`,
      description: `Set up your ARC, talk to your agent and make screens for it.`,
      favicon: `/favicon.svg`,
      customCss: [`@fontsource-variable/inter/wght.css`, `${KIT}/styles/theme.css`, `${KIT}/styles/parts.css`, `${KIT}/styles/docs.css`, `${KIT}/styles/libraries.css`, `./src/styles/arc.css`],
      components: {
        Header: `./src/components/Header.astro`,
        Head: `${KIT}/components/Head.astro`,
        MobileMenuFooter: `./src/components/MobileMenuFooter.astro`,
        ThemeProvider: `./src/components/ThemeProvider.astro`,
        ThemeSelect: `${KIT}/components/ThemeSelect.astro`,
      },
      lastUpdated: false,
      pagefind: true,
      markdown: { processedDirs: [SHARED_CONTENT_DIR] },
      sidebar: SIDEBAR,
    }),
    react(),
    euiStyles(),
    arcServe(),
  ],
})
