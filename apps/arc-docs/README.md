# ARC docs

agentremotecontrols.com/docs (#ARC-81): a Starlight site on `@exp/docs-kit`, with exponential.at's tree
(Get started, Using, Build, SDK). The SDK pages are the kit's (`packages/docs-kit/content`), the same source
exponential.at renders. Built with `base: "/docs"`.

```sh
bun run dev:arc-docs     # http://localhost:4321/docs/
bun run build:arc-docs   # apps/arc-docs/dist
```

- `src/content/docs/`: the ARC's own pages. `build/reference` is generated from the agent's drawing guide
  (`apps/desktop/crates/arc-core/skill/references/drawing.md`, `scripts/reference/arc.ts`).
- `src/examples/focus.json`: the example screen; its picture (`public/build/focus-sim.webp`) is from the ARC
  simulator, fed with `cargo run -p arc-display --example preview -- focus.json --sim focus.disp`.
- `src/integrations/arc-serve.ts`: makes the build fit the site's CSP (no inline script) and its /docs folder.

## Publish

Only through the ARC site's deploy script in the arc-os repo, with a person's go. It builds this repo's merged
`master`, backs up the site, uploads `/srv/arc-site/www/docs/` and checks the live pages:

```sh
web/site/deploy/deploy.sh docs <path to an Exponential checkout>   # run in arc-os
```

Check it in Chromium under the real headers: `bun run apps/arc-docs/scripts/paint-check.ts https://agentremotecontrols.com`.
