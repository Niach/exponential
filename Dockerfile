# #NEW-134: the embedding model (multilingual-e5-small, int8 ONNX, MIT) for
# semantic issue search, fetched HERE, at build, from a pinned commit and
# checked by sha256 (apps/web/embedder/model.json), then baked into the image:
# the running server never downloads weights and works offline. Its own stage,
# so a source change does not fetch 135 MB again.
FROM oven/bun:1.4.4-alpine AS embedding-model
WORKDIR /embedder
COPY apps/web/embedder/model.json apps/web/embedder/model.mjs apps/web/embedder/fetch-model.mjs ./
RUN bun fetch-model.mjs

FROM oven/bun:1.4.4-alpine AS builder
WORKDIR /app
COPY package.json bun.lock bunfig.toml ./
COPY apps/web/package.json apps/web/package.json
COPY apps/site/package.json apps/site/package.json
COPY apps/arc-docs/package.json apps/arc-docs/package.json
COPY apps/push-relay/package.json apps/push-relay/package.json
COPY packages/db-schema/package.json packages/db-schema/package.json
COPY packages/design-tokens/package.json packages/design-tokens/package.json
COPY packages/docs-kit/package.json packages/docs-kit/package.json
COPY packages/domain-contract/package.json packages/domain-contract/package.json
COPY packages/eagent/package.json packages/eagent/package.json
COPY packages/ecode/package.json packages/ecode/package.json
COPY packages/ecore/package.json packages/ecore/package.json
COPY packages/emcp/package.json packages/emcp/package.json
COPY packages/eengine/package.json packages/eengine/package.json
COPY packages/ede/package.json packages/ede/package.json
COPY packages/uicore/package.json packages/uicore/package.json
COPY packages/etalk/package.json packages/etalk/package.json
COPY packages/electric-protocol/package.json packages/electric-protocol/package.json
COPY packages/emoji/package.json packages/emoji/package.json
COPY packages/exponential-ui/package.json packages/exponential-ui/package.json
COPY packages/exponential-ui-react/package.json packages/exponential-ui-react/package.json
COPY packages/exponential-ui-solid/package.json packages/exponential-ui-solid/package.json
COPY packages/exponential-ui-element/package.json packages/exponential-ui-element/package.json
COPY packages/exponential-ui-bench/package.json packages/exponential-ui-bench/package.json
COPY packages/icons/package.json packages/icons/package.json
COPY packages/mcp-apps/package.json packages/mcp-apps/package.json
COPY packages/plugin-kit/package.json packages/plugin-kit/package.json
COPY packages/licenses/package.json packages/licenses/package.json
COPY packages/steer-ticket/package.json packages/steer-ticket/package.json
COPY apps/steer-relay/package.json apps/steer-relay/package.json
COPY packages/tsconfig/package.json packages/tsconfig/package.json
COPY packages/ui/package.json packages/ui/package.json
COPY packages/widget/package.json packages/widget/package.json
COPY apps/runner/web/package.json apps/runner/web/package.json
COPY packages/store-shots/package.json packages/store-shots/package.json
COPY packages/view-catalog/package.json packages/view-catalog/package.json
COPY packages/shots/package.json packages/shots/package.json
RUN bun install --frozen-lockfile
COPY . .
# #ERR-43: the commit build-web.yml builds from, inlined into the client and
# server bundles as the GlitchTip release (`exponential-web@<version>+<sha>`).
# Unset (self-hosted `docker build`) = the plain version. Declared here, after
# the install layer, so it never busts the dependency cache.
ARG GIT_SHA=""
# Widget + MCP Apps first: they emit loader.js/widget.js and mcp-apps/<view>.html
# into apps/web/public, which the web build then copies into .output/public.
RUN bun --filter @exp/widget build && bun --filter @exp/mcp-apps build && bun --filter @exp/web build
# Data scripts under src/db that read through src/lib (which the image does
# not ship) run from a bundle: the GitHub id backfill.
RUN cd apps/web && bun build src/db/backfill-github-ids.ts --target=bun --packages=external --outfile=src/db/dist/backfill-github-ids.js

FROM oven/bun:1.4.4-alpine
WORKDIR /app
COPY --from=builder /app/apps/web/.output .output
COPY --from=builder /app/apps/web/src/db apps/web/src/db
COPY --from=builder /app/apps/web/drizzle.config.ts apps/web/drizzle.config.ts
COPY --from=builder /app/apps/web/tsconfig.json apps/web/tsconfig.json
COPY --from=builder /app/apps/web/package.json apps/web/package.json
COPY --from=builder /app/package.json .
COPY --from=builder /app/bun.lock .
COPY --from=builder /app/bunfig.toml .
COPY --from=builder /app/apps/site/package.json apps/site/package.json
COPY --from=builder /app/apps/push-relay/package.json apps/push-relay/package.json
COPY --from=builder /app/apps/steer-relay/package.json apps/steer-relay/package.json
COPY --from=builder /app/apps/runner/web/package.json apps/runner/web/package.json
COPY --from=builder /app/packages packages
# EXP-380: scoped to @exp/web on purpose. Unfiltered, this reinstalled the ENTIRE
# workspace into the published image, so every recipient would receive the other
# apps' dependencies too (and the licence inventory would have to cover them; see
# docs/third-party-licences.md). The web app imports none of them; the site is a
# separately built and separately deployed Astro site. The filter keeps drizzle-kit
# and the workspace packages the boot-time migrate needs.
# The site/push-relay/steer-relay package.json COPYs above must stay even so
# — --frozen-lockfile validates the full workspace set and fails if one is absent.
# #NEW-134: + drop what of onnxruntime-web the server never loads. The embedder
# (apps/web/embedder/worker.mjs) runs its Node build on the plain WASM backend
# (ort.node.min.mjs + ort-wasm-simd-threaded.{mjs,wasm}); the WebGPU / WebGL /
# JSPI / asyncify builds and the source maps are ~125 MB of browser code
# (deleted from bun's install cache too: node_modules hard-links into it).
# apps/web/embedder/bench.mjs (build-web.yml's smoke) proves what is left loads.
RUN bun install --frozen-lockfile --filter '@exp/web' \
 && for dist in node_modules/onnxruntime-web/dist "$HOME"/.bun/install/cache/onnxruntime-web@*/dist; do \
      (cd "$dist" && rm -f *.map ort-wasm-simd-threaded.jsep.* ort-wasm-simd-threaded.asyncify.* ort-wasm-simd-threaded.jspi.* \
        ort.all.* ort.webgl.* ort.webgpu.* ort.jspi.* ort.bundle.* ort.wasm.* ort.js ort.mjs ort.min.*); \
    done
# #NEW-134: the embedding worker runs unbundled next to the server bundle, with
# the model beside it (see the first stage).
COPY --from=builder /app/apps/web/embedder apps/web/embedder
COPY --from=embedding-model /embedder/models apps/web/embedder/models
# Pictures are opened by a process of their own, unbundled as well
# (apps/web/src/lib/storage/picture-process.ts).
COPY --from=builder /app/apps/web/pictures apps/web/pictures
RUN touch apps/web/.env
# EXP-376: Apache-2.0 section 4(a) requires giving every recipient of the work a
# copy of the License. This image is published PUBLICLY as
# ghcr.io/niach/exponential-web and is also the self-host distribution, so its
# recipients are the ones the clause is about. NOTICE carries our own attribution
# notice (section 4(d)); the per-dependency inventory is served by the app itself
# at /NOTICES.txt, from apps/web/public/NOTICES.txt.
COPY --from=builder /app/LICENSE /app/NOTICE ./
# REV2-6: Bun caps simultaneous outbound fetch() at 256 per process. Every
# Electric shape long-poll is proxied through one fetch() held open ~20-60s
# (apps/web/src/lib/electric-proxy.ts), and each fully-synced client holds 14
# of them — the default saturates at ~18 clients and then stalls ALL other
# outbound fetches (GitHub App tokens, push relay, Creem, steer relay).
# 65336 is Bun's documented maximum; it is a cap, not a preallocation. See the
# header comment in apps/web/src/server-bun.ts and
# packages/electric-protocol/README.md ("Infra knobs").
ENV BUN_CONFIG_MAX_HTTP_REQUESTS=65336
# REV-5: neither the oven/bun base image nor any deploy recipe sets NODE_ENV,
# and vite does NOT inline `process.env.NODE_ENV` into the server bundle — so
# runtime NODE_ENV checks (ours and our dependencies') silently took their dev
# branch in production. App-level security posture now derives from the build
# (src/lib/production-build.ts); this is belt-and-braces for library-internal
# checks (e.g. Better Auth's default-secret guard).
ENV NODE_ENV=production
# CSP, HSTS, nosniff, X-Frame-Options and Referrer-Policy from the Bun server
# (buildSecurityHeaders in apps/web/src/lib/security-headers.ts). Baked into the image
# because THIS image is cloud, staging AND the self-host distribution, and the
# self-host stack's bundled Caddy sets no headers of its own — an opt-in flag
# documented only in .env.example meant every default install shipped bare. A
# proxy that REPLACES headers (Caddy `header`) still wins; one that APPENDS
# (nginx `add_header`) would emit two CSPs and browsers enforce the
# intersection — such a deploy passes SECURITY_HEADERS_ENABLED=false.
ENV SECURITY_HEADERS_ENABLED=true
EXPOSE 3000
# start-period covers the migrate step before the server begins listening.
# REV2-68: probe whatever the server actually binds — server-bun.ts reads
# NITRO_PORT, then PORT, then falls back to 3000. The self-host recipe runs the
# image with -e PORT=5173, where a hardcoded 3000 measured the compose Caddy (or
# nothing at all) instead of this container.
# EXP-1474: healthy = the BODY says `"ok":true`, never the status alone — a
# server whose every route fails a module import still answered /api/health
# with 200 and the error page.
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
  CMD bun -e "fetch('http://localhost:'+(Number.parseInt(process.env.NITRO_PORT||process.env.PORT||'')||3000)+'/api/health').then(r=>r.json()).then(b=>process.exit(b&&b.ok===true?0:1)).catch(()=>process.exit(1))"
# #EXP-2133: EXPONENTIAL_ROLE=embedder makes this image the host's one embedder
# instead (apps/web/embedder/server.ts: no database, no migrations).
CMD ["sh", "-c", "if [ \"$EXPONENTIAL_ROLE\" = embedder ]; then exec bun apps/web/embedder/server.ts; fi; bun --filter @exp/web migrate && bun .output/server/index.mjs"]
