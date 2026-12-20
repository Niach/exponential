// The one exponential.at (spike, docs/site/audit.md): Astro pages for the
// landing pages, Starlight for the docs and the product pages, one header.
import { defineConfig } from "astro/config"
import react from "@astrojs/react"
import starlight from "@astrojs/starlight"
import starlightLlmsTxt from "starlight-llms-txt"
import { fileURLToPath } from "node:url"
import { euiStyles } from "@exp/docs-kit/integrations/eui-styles.ts"
import { serveConfig } from "@exp/docs-kit/integrations/serve-config.ts"
import { shotStore } from "@exp/docs-kit/integrations/shot-store.ts"
import { SHARED_CONTENT_DIR } from "@exp/docs-kit/content/loader.ts"
import { REDIRECTS } from "./src/redirects.ts"
import { SIDEBAR } from "./src/sidebar/index.ts"

const KIT = `@exp/docs-kit`

export default defineConfig({
  site: `https://exponential.at`,
  trailingSlash: `always`,
  integrations: [
    shotStore(),
    starlight({
      title: `Exponential`,
      description: `The issue tracker where coding agents work in sessions.`,
      logo: { dark: `./public/logo-light.svg`, light: `./public/logo-dark.svg` },
      favicon: `/favicon.ico`,
      customCss: [`./src/styles/fonts.css`, `${KIT}/styles/theme.css`, `./src/styles/landing.css`, `${KIT}/styles/parts.css`, `${KIT}/styles/docs.css`, `${KIT}/styles/libraries.css`],
      components: {
        Header: `./src/components/Header.astro`,
        Head: `${KIT}/components/Head.astro`,
        Footer: `./src/components/Footer.astro`,
        ThemeProvider: `${KIT}/components/ThemeProvider.astro`,
        ThemeSelect: `${KIT}/components/ThemeSelect.astro`,
      },
      social: [{ icon: `github`, label: `GitHub`, href: `https://github.com/Niach/exponential` }],
      editLink: { baseUrl: `https://github.com/Niach/exponential/edit/master/apps/site/` },
      lastUpdated: false,
      markdown: { processedDirs: [SHARED_CONTENT_DIR] },
      pagefind: true,
      plugins: [
        starlightLlmsTxt({
          projectName: `Exponential`,
          description: `Exponential is a real-time issue tracker with coding agents, and the Exponential SDK it is built on, with the modules genUI (generative native UI), Motion, Voice, P2P, Computer Use, MCP Proxy, Agents, Core and Apps.`,
        }),
      ],
      sidebar: SIDEBAR,
      routeMiddleware: `./src/route-data.ts`,
    }),
    react(),
    euiStyles(),
    serveConfig({ base: fileURLToPath(new URL(`./serve.base.json`, import.meta.url)), redirects: REDIRECTS }),
  ],
})
