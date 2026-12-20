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

The ARC site's server (arc-os repo, `web/site/deploy`) serves `/srv/arc-site/docs/` under `/docs`, with its own
CSP. With a person's go:

```sh
bun run build:arc-docs
rsync -rlt --chmod=D755,F644 --delete apps/arc-docs/dist/ root@46.225.140.133:/srv/arc-site/docs/
```

Check it in Chromium under the real headers: `bun run apps/arc-docs/scripts/paint-check.ts https://agentremotecontrols.com`.
