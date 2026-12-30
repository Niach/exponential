# Third-party licences — the non-OSS components

The repository itself is Apache-2.0 (`LICENSE`, EXP-352) and the bulk of its
dependency graph is MIT/Apache/BSD/ISC, which the notice generator (EXP-375)
attributes mechanically. This file covers the handful of components a generator
**cannot** decide for us: source-available and closed-source code whose terms
have to be read, applied to our own entity, and re-checked over time.

Every determination below is dated. Re-open this file when headcount changes,
when a pinned version moves across a major boundary, or when a new distribution
surface appears.

## Published images install only their own workspace (EXP-380, REV-2)

Every image the repo builds runs its published `bun install` with
`--filter '<its workspace>'` (`@exp/web`, `@exp/steer-relay`,
`@exp/push-relay`). Unfiltered, the install pulls in every other workspace's
production dependencies — the site, the shots pipeline — and
hands them to whoever pulls the image, including the self-hosters of the public
`ghcr.io/niach/exponential-web` and `ghcr.io/niach/exponential-steer-relay`
images. None of those apps' code runs in an image, and the per-client notices
below only inventory what each client actually ships, so an unscoped install
would redistribute components no notice covers.

The web image's builder stage deliberately still installs everything: it is
discarded, only `apps/web/.output` is copied out of it, and `@exp/widget`'s
build reaches across the workspace. The relays have no build step, so their
builder's install IS the published one (the runtime stage copies its
`node_modules` wholesale) and filtering it is the whole fix.

`apps/web/src/lib/third-party-licences.test.ts` gates **every** image the repo
builds and asserts the `node_modules` provenance each gate assumes — so an image
that starts copying a builder's `node_modules` fails the test until someone
re-reads which install is published.

## libvips inside sharp: copyleft in the public web image (EXP-854)

### What we depend on

`apps/web/package.json` depends on `sharp` (0.34.5) for EXP-854: the MCP tool
`exponential_attachments_get` bounds the image it inlines into an agent's
context (`apps/web/src/lib/emcp/inline-image.ts`). `sharp` itself is Apache-2.0,
and so is every `@img/sharp-<platform>` binding prebuild. What needs a reading
is the layer under them: the ten `@img/sharp-libvips-<platform>` packages,
each a prebuilt libvips shared library declared **LGPL-3.0-or-later**. They are
installed by platform, so the published `ghcr.io/niach/exponential-web` image
carries the Linux ones, and that image is also the self-host distribution.

`packages/shots` already depended on `sharp`, but that is a local capture tool
which no image ships, so this is the first time the prebuilds are redistributed.

### Determination 1: shipping the prebuilt libvips (2026-09-12)

**Permitted, and the obligations are discharged by the notice.**

LGPL-3.0 section 4 allows conveying a Combined Work under terms of our choosing
provided the recipient can relink it against a modified libvips. We use libvips
through `sharp`'s native binding, which loads it as a **separate, unmodified
shared library**, which is exactly the case section 4(d)(0) is written for: the
library is its own file in `node_modules`, replacing it needs no build of ours,
and we ship it byte-identical to the npm prebuild, at a pinned version anyone
can rebuild from libvips upstream. What is owed on top of that is notice
(sections 4(a) and 4(b)): the licence text and the statement that libvips is
used and covered by the LGPL. `apps/web/public/NOTICES.txt` reproduces the full
LGPL-3.0 text and names all ten components, and the image serves it at
`/NOTICES.txt` next to `/app/LICENSE` and `/app/NOTICE`.

The LGPL is an open source licence granted to everyone downstream, so passing
the image on carries the rights with it. Nothing is sublicensed and nothing is misstated.

**Re-read this the moment we stop using the prebuilds as shipped**, that is, if
we ever vendor, patch or statically link libvips. Static linking moves us out of
section 4(d)(0) and into 4(d)(1), which owes the recipient the object code to
relink with.

### Determination 2: where it belongs in the notices (2026-09-12)

**The aggregate, not the commercially licensed section.**

The rule further down routes source-available and closed-source components into
a dedicated section because their terms were never granted to our recipients.
The LGPL is neither: it is an OSI-approved open source licence whose terms flow
to everyone who receives the image. It gets its own licence heading inside the
ordinary generated body, with its text reproduced in full, which is what the
generator already does for every id it meets. Do not move it.

### How the inventory stays honest

`bun run --filter @exp/licenses collect:npm` refused this dependency twice
before it was recorded, which is the gate working:

1. No SPDX template for `LGPL-3.0-or-later`. The id is now in
   `scripts/fetch-texts.ts` and `texts/spdx/LGPL-3.0-or-later.txt` holds the
   canonical text from the pinned SPDX tag. Nothing here is hand-written.
2. The musl families (`@img/sharp-libvips-linuxmusl-*`,
   `@img/sharp-linuxmusl-*`) install on no host we collect from, so they have
   no on-disk evidence and would drift between a macOS and a Linux run. Both
   carry a reviewed `PLATFORM_LICENCE_FALLBACK` entry in
   `scripts/collect-npm.ts`, verified against the registry metadata
   (LGPL-3.0-or-later for the libvips prebuilds, Apache-2.0 for the bindings).

## Closed-source Google binaries — mobile only

Found in the same EXP-262 audit. All three are shipped inside the store builds,
none is open source, and none may appear in the MIT/Apache aggregate.

| Component | Client | Pulled in by | Terms |
| --- | --- | --- | --- |
| `GoogleAppMeasurement` | iOS | `firebase-ios-sdk` 12.19.3 (`apps/ios/Tuist/Package.resolved`) | Closed-source binary framework under Google's own terms — `github.com/google/GoogleAppMeasurement` ships no OSS licence for the binaries |
| `google-ads-on-device-conversion-ios-sdk` | iOS | `firebase-ios-sdk` 12.19.3 | Closed-source binary, Google Ads terms |
| `com.google.android.play:app-update-ktx` 2.1.0 | Android | `apps/android/gradle/libs.versions.toml` | Play Core Software Development Kit Terms of Service |

These are store-build-only and never reach the web app or the public image, so
there is no redistribution question — only a notices question, answered below.

### Android: the resolved graph carries ten, not one — 2026-07-31

Building EXP-375's collector against the real `productionRelease` runtime
configuration (rather than against `libs.versions.toml`, which names none of
them) surfaced that `app-update-ktx` is not alone. Ten resolved artifacts
declare proprietary terms in their POMs; folding them into the Apache aggregate
would assert terms Google never granted.

| Artifact | Terms |
| --- | --- |
| `com.google.android.play:app-update-ktx` 2.1.0 | Play Core SDK Terms of Service |
| `com.google.android.play:app-update` 2.1.0 | Play Core SDK Terms of Service |
| `com.google.android.play:core-common` 2.0.3 | Play Core SDK Terms of Service |
| `com.google.android.gms:play-services-base` 18.0.1 | Android SDK License |
| `com.google.android.gms:play-services-basement` 18.3.0 | Android SDK License |
| `com.google.android.gms:play-services-cloud-messaging` 17.2.0 | Android SDK License |
| `com.google.android.gms:play-services-stats` 17.0.2 | Android SDK License |
| `com.google.android.gms:play-services-tasks` 18.1.0 | Android SDK License |
| `com.google.firebase:firebase-iid-interop` 17.1.0 | Android SDK License |
| `com.google.firebase:firebase-measurement-connector` 19.0.0 | Android SDK License |

The first three come in through `play-app-update-ktx`; the rest through
`firebase-messaging` via `compose-bom`/`firebase-bom` expansion. The collector
emits all ten with an empty `licenses` array, which is the marker that routes a
component into the commercially-licensed section — see the notices rule below.
This list is not maintained by hand: it is whatever the resolved graph declares,
and `apps/web/src/lib/licenses.test.ts` fails if one of them ever appears in the
open-source aggregate.

## The notices rule

Whatever the generator (EXP-375) emits, these components go in a dedicated
**"Commercially licensed components"** section of the per-client notices, and
**never** in the MIT/Apache aggregate — folding a source-available or
closed-source component into a list headed by a permissive licence asserts terms
that were never granted.

- **iOS** (`apps/ios/Exponential/Resources/NOTICES.txt`) — `GoogleAppMeasurement`
  and `google-ads-on-device-conversion-ios-sdk`, identified as closed-source
  Google binaries with a pointer to Google's terms (there is no licence body to
  reproduce).
- **Android** (`apps/android/app/src/main/assets/NOTICES.txt`) — the ten
  proprietary Google artifacts tabulated above, under the Play Core SDK Terms of
  Service and the Android SDK License.
- **Web** (`apps/web/public/NOTICES.txt`), **site**
  (`apps/site/public/NOTICES.txt`) and **desktop** — nothing from this
  file, and the section should be absent rather than empty.

This sits alongside, and follows the same rule as, EXP-375's trademarks section:
marks and non-OSS components each get their own heading, never an OSS one.

### Brand marks in the MCP catalog (2026-09-29)

Settings › MCP servers (web + desktop) labels each well-known hosted server
with its REAL brand mark. The files are the LIGHT SVGs of selfh.st/icons
(CC-BY-4.0, attribution carried in the selfh.st/icons entry of the notices),
vendored verbatim under `packages/icons/brand/` and emitted unchanged by
`packages/icons` (a React component per slug for the web, the file itself as
`apps/desktop/assets/icons/brand-<slug>.svg` for the desktop; #EXP-1795: the
same elements as a `brand-<slug>` imageset on iOS and an `ExpBrandIcons`
ImageVector on Android, for the phones' MCP server pickers). The licence
covers the icon FILES; the marks themselves are their owners' trademarks and
are listed one by one under the notices' Trademarks heading with the owner
and the nominative use. Rules that follow from that: never recolour, restyle
or redraw a mark (sizing is the only change a call site may make), never fold
one into the Lucide grid, never ship one where no such server is offered. Adding a catalog entry = a light
SVG under `brand/`, a row in `icons.json` `brand` (with `owner`), a row in
`contract.json` `mcpCatalog`, a `TRADEMARKS` row in
`packages/licenses/curated/supplement.ts`, then the three generators.

### The cua driver, gone (EXP-1273, 2026-10-19)

`apps/desktop/crates/computer` (now `epilot`) linked the cua driver (trycua/cua, MIT) from
EXP-1196 to EXP-1273. It links nothing of it any more: computer use is a
thin foreground backend of our own on crates already in the tree (`x11rb`,
`core-graphics` and the `objc2` family, `windows-sys`, `image`), so the git
dependency, its `uniffi` binding layer, the fetched `cua-LICENSE.txt`
reproduction and the curated supplement rows for them went with it; nothing
of cua was ever copied into this repository.

### Codex, a managed download (EXP-1232, 2026-10-07)

The desktop app and the `exponential` CLI no longer look for a `codex` the
person installed: `apps/desktop/crates/coding/src/managed_codex.rs` pins ONE
upstream release of OpenAI's Codex CLI (openai/codex, Apache-2.0) by tag and
by the sha256 of each target's tarball, and the person's machine downloads
that tarball from OpenAI's GitHub release the first time Codex is needed.
Nothing of Codex is copied into this repository, compiled into any binary,
or carried in any release asset or image of ours — the bytes travel from
OpenAI to the user's data dir, so there is no redistribution and nothing to
add to the notices. The pinned digests are an integrity check, not a
licence determination. Bumping the pin = the version, the tag and the six
digests in that one file.

### genUI: the vendored A2UI basic catalog and the json-render wording (VAPP-85, 2026-10-07)

`packages/exponential-ui` (the `@exponential_app/eui` catalog package, private,
unpublished until VAPP-91) carries two Apache-2.0 sources:

- **A2UI** (a2ui-project/a2ui, formerly google/A2UI, Apache-2.0, Google LLC):
  the A2UI **1.0** schemas, basic catalog, test cases and protocol document,
  copied byte-for-byte into `packages/exponential-ui/vendor/a2ui/v1_0/` from
  `main`, commit `a23b19c4f2102695c506adb7d1ded1f5f81a7688` (Round 9,
  VAPP-289), with the repository `LICENSE` beside them and every file's sha256
  pinned by `vendor.test.ts`. They are never edited: the basic catalog is MAPPED onto
  ours (`catalog/basic-map.json`), not modified, so Apache-2.0 section 4(b) (a
  statement of changes) does not apply; 4(a)/4(c) are met by the vendored
  licence and the untouched headers. Round 9 also adds **Unicode 17.0.0**
  `DerivedCoreProperties.txt` (Unicode licence, data file, byte-for-byte) under
  `packages/exponential-ui/vendor/unicode/`, read by the identifier tables.
- **json-render** (vercel-labs/json-render, Apache-2.0, Vercel, Inc.): the
  model-facing descriptions and the prop vocabulary of the 36 shadcn-named
  components in `catalog/core.catalog.json` were DERIVED from
  `packages/shadcn/src/catalog.ts` (`@json-render/shadcn` 0.21.0, commit
  `fc2a696a50a30cb30c878ab1eb65e102487eea0f`): rewritten into our schema
  format and re-edited sentence by sentence, no code copied. The attribution
  is kept anyway (`packages/exponential-ui/vendor/json-render/`, licence
  verbatim) because the wording is a derivative.

- **shadcn/ui** (shadcn-ui/ui, MIT, shadcn): the built-in `neutral` theme
  (`packages/exponential-ui/themes/neutral.theme.json`, VAPP-92) carries the
  stock "neutral" palette VALUES of shadcn's `globals.css` (OKLCH converted to
  hex) and recipes that describe the stock component look in our own recipe
  format. No code is copied; colour values and a visual description are not a
  copyrightable work, so no notice is owed. Recorded here for provenance.

**Which clients bundle it (VAPP-87, 2026-10-07):** the web app, through
`@exponential_app/eui-react` (the React renderer, `packages/exponential-ui-react`)
on its `/exponential-ui-kitchen-sink` route, which imports the catalog JSON
and the built-in themes. The two Apache-2.0 sources therefore have one
`VENDORED` row each in `packages/licenses/curated/supplement.ts` with
`clients: ["web"]`, reproducing the vendored `LICENSE.txt` files. The React
renderer itself adds no third-party source: its natives are Radix behaviour
(MIT, in the npm inventory) painted from the theme's recipes, and the shadcn
primitive set that moved from `@exp/ui` into `src/primitives/` was already
ours (MIT-derived shadcn code, recorded with the web app's dependencies).
The Solid renderer (FEED-128, `@exponential_app/eui-solid`,
`packages/exponential-ui-solid`) adds none either: its runtime set is
`solid-js` 1.9 (MIT), `@floating-ui/dom` 1.7 (MIT), `aria-hidden` 1.2 (MIT)
and `lucide-solid` 0.544 (ISC), each declared in its npm tarball (verified
2026-10-21; FEED-131 dropped `@kobalte/core`); no client bundles it (only its
npm package, the ui.exponential.at guide and the `web-solid` sample), so no
inventory changes. Its primitives (FEED-131) are ports of our own React set,
and its `styles.css` is the React package's compiled sheet. The catalog
package's new runtime dependencies (FEED-131, the shared primitive recipes),
`class-variance-authority` 0.7 (Apache-2.0), `clsx` 2.1 (MIT) and
`tailwind-merge` 3 (MIT), were already in the web app's inventory through
`@exponential_app/eui-react`, so no inventory changes either.
The desktop app (VAPP-90), the iOS SwiftUI painter (VAPP-88,
`packages/exponential-ui-swift`, whose xcframework embeds the same Rust core
with the generated catalog and themes) and the Android Compose painter
(VAPP-89, `packages/exponential-ui-compose`, whose AAR ships the same core as
the `exponential-ui-ffi` `.so`) now carry them too, so both rows read
`clients: ["web", "desktop", "ios", "android"]`. The Compose painter AAR's
runtime third-party set is Jetpack Compose (Apache-2.0, already in the Android
app's inventory) plus JNA 5.18.1 (`net.java.dev.jna:jna@aar`, dual
LGPL-2.1-or-later / Apache-2.0; we elect Apache-2.0) and, for Video /
AudioPlayer playback (VAPP-103), AndroidX Media3 1.11.1
(`media3-exoplayer` + `media3-ui`, Apache-2.0, the same line the Android
app already ships and inventories); Robolectric and
Roborazzi are test-only. Since EXP-1280 (the plan card's inline surface) the
Exponential Android app links the painter (`:ui-compose`) itself, so JNA and
the `.so` are in its `NOTICES.txt` inventory (`collect:android` picks JNA up
from the app's licence report).
**When a native painter (VAPP-88/89/90) bundles the catalog JSON or the
built-in themes into iOS, Android or the desktop app, add that client to the
two rows' `clients` and regenerate the notices** — the same rule as the
desktop's vendored crates above.

### genUI: the QR Code generator port (VAPP-162, 2026-10-29)

The QrCode native's matrix is computed by the core, not by a platform
library: `packages/exponential-ui/src/qr-code.ts` is a TypeScript port of
**Project Nayuki's QR Code generator library**
(nayuki/QR-Code-generator, MIT, Copyright (c) Project Nayuki), narrowed to
one byte-mode segment, the exact error-correction level and the automatic
mask; the Rust core carries a second port of the same algorithm, locked bit
for bit by `fixtures/qr-code.json`. MIT asks for the copyright and
permission notice in every copy: it sits in
`packages/exponential-ui/vendor/nayuki-qr/LICENSE.txt` (shipped in the npm
package with `vendor/`), and a `VENDORED` row in
`packages/licenses/curated/supplement.ts` reproduces it in the NOTICES of
every client the catalog reaches (`web`, `desktop`, `ios`, `android`).

### The web runner: SQLite-WASM (VAPP-269, 2026-11-06)

The web runner (`apps/runner/web`, the static PWA an exported app runs in)
keeps an app's records in **SQLite compiled to WebAssembly**, the official
`@sqlite.org/sqlite-wasm` (3.54.1-build1) on OPFS, in a worker. SQLite itself
is dedicated to the **public domain** (no notice is required; the authors ask
for none); the npm package's JavaScript wrapper is **Apache-2.0** (the SQLite
project's). Checked 2026-11-06 (VAPP-270): neither the npm tarball nor the
repository at tag `3.54.1-build1` ships a licence or NOTICE file, so the notice
reproduces the canonical Apache-2.0 text; the glue's own header says it is an
amalgamation that includes the **Emscripten** runtime (SDK 5.0.5, offered
under MIT and the University of Illinois/NCSA licence), whose LICENSE is
vendored verbatim at that tag (`packages/licenses/texts/emscripten/`) and
reproduced. Both ship inside every web export (`assets/sqlite3-*.wasm`,
`assets/sqlite3-*.js`), so the export carries them: the runner's
`public/NOTICES.txt` lands beside `index.html` (with `@noble/hashes`, MIT,
the runner's synchronous SHA-256, `lucide-react`'s ISC glyphs, React and
genUI's npm closure). The runner uses no other wasm but genUI's own Motion
module, whose Rust closure (`eui-motion-wasm` on `wasm32-unknown-unknown`) is
in the same notice. `fake-indexeddb` (Apache-2.0) is a test-only dependency
and never ships. No font binary ships (the system stack).

### The runner kits' notices (VAPP-270, 2026-11-06)

Every `exponential bundle` export ships its runner kit's `NOTICES.txt`
(inside the `.app`, the APK/AAB assets, the iOS app bundle, or beside
`index.html`). Each is generated like the clients' notices and gated by
`apps/web/src/lib/licenses.test.ts`, but from the closure of what THAT runner
ships (`packages/licenses/README.md`, "The runner kits"):

- **Desktop** (`apps/desktop/crates/eengine-runner/NOTICES.txt`): the Rust
  closure of `exponential-runner` on macOS, Linux and Windows (a subset of the
  desktop app's graph, gated), plus the embedded Inter TTFs (OFL-1.1, the only
  font `assets.rs` embeds), Lucide and selfh.st geometry, and the same record of
  gpui's patched-out GPL crates.
- **Android** (`apps/runner/android/NOTICES.txt`): the Rust closures of the two
  `.so` files (eengine-ffi, exponential-ui-ffi; default features, so no
  tokio/hyper/rmcp) on the three ABIs, plus the runner's resolved `release`
  Gradle runtime graph (Compose BOM expansion, media3 through eui-compose, JNA
  under the Apache-2.0 election above). No Google closed binary: the section
  for them is absent.
- **iOS** (`apps/runner/ios/NOTICES.txt`): the same two Rust closures on
  `aarch64-apple-ios`. No Swift package resolves anything remote.
- **Web** (`apps/runner/web/public/NOTICES.txt`): above.

Each opens with its own paragraph: the export is its author's app on
Exponential's runner (Apache-2.0, reproduced), and the file does not cover the
app's package. genUI's vendored A2UI schemas, the json-render wording, the
Nayuki QR port and the lottie-web port reach every runner and are reproduced
in each.

### P2P push-only facade in the mobile apps (EXP-1435)

The iOS app + its Notification Service Extension (`ExpPush`) and the Android
app link the PUSH-ONLY build of `exponential-net-ffi` (MIT OR Apache-2.0, ours):
`enet-core` without its `node` feature, so the third-party Rust set is
the RustCrypto crates `chacha20poly1305` / `chacha20` / `poly1305` / `aead` /
`cipher` / `universal-hash`, `hkdf`, `hmac`, `sha2`, `digest` (all MIT OR
Apache-2.0), `curve25519-dalek` 5 (BSD-3-Clause), `getrandom` (MIT OR
Apache-2.0), `data-encoding` (MIT), `thiserror` (MIT OR Apache-2.0) and
`uniffi` 0.31 (MPL-2.0, unmodified). No iroh, no tokio. Android loads it
through JNA (already inventoried above). Native NOTICES inventories pick these
up at the next release regeneration.

### P2P: the patched iroh (EXP-1484, 2026-11-02)

`apps/desktop/vendor/iroh` is the `iroh` 1.4.1 crate from crates.io (n0, inc.
and the iroh contributors, MIT OR Apache-2.0; its `LICENSE-BSD3` for the
Tailscale-derived code kept as shipped), carried through `[patch.crates-io]`
with ONE modified function (`handle_connection_close`, path reselection) until
an iroh release has the fix. `vendor/iroh/PATCHES.md` is the statement of
changes (Apache-2.0 4(b)); the modified block is marked in the source. It is
excluded from the workspace, so the Rust collector still inventories it as the
third-party `iroh@1.4.1` (same licence election and texts). Every client that
links the P2P node (desktop, CLI, the browser's wasm) ships it.

### Linux input methods: the patched xim-ctext (ERR-18, 2026-11-13)

`apps/desktop/vendor/xim-ctext` is the `xim-ctext` 0.3.0 crate from crates.io
(Riey, MIT; `LICENSE` from the same xim-rs repository), carried through
`[patch.crates-io]` with its COMPOUND_TEXT decoder rewritten so it never
fails (Latin-1 and the other ISO 2022 designations; an "ü" from an X input
method panicked the IDE). `vendor/xim-ctext/PATCHES.md` lists the change,
which is marked in the source. It is excluded from the workspace, so the Rust
collector still inventories it as the third-party `xim-ctext@0.3.0`. The
Linux desktop app ships it (gpui's X11 backend, through `zed-xim`).

### Diagnostics: the Sentry SDK in the desktop app and the CLI (LOGS-2, 2026-11-09)

`apps/desktop/crates/observability` links the `sentry` 0.49 crates
(Functional Software, Inc., MIT) with `sentry-tracing`, plus their new
transitive crates (`debugid` Apache-2.0, `hostname`, `os_info` MIT, `uname`
MIT OR Apache-2.0); every one is on deny.toml's allow-list and in the
generated desktop notices. No transport feature: the envelopes go through
the app's own reqwest client to the connected server's `/api/monitoring`
tunnel, never to a third-party host, so no second HTTP or TLS stack ships.
The Engine runner never links it (`eengine-runner/tests/dependency_gate.rs`
forbids `sentry` and `tracing-subscriber`); `eengine` and `eengine-ffi` gain
only `tracing` (MIT, no default features) for their spans.

### Code: gitoxide in the `ecode` crate (EXP-1615, 2026-11-13)

`apps/desktop/crates/ecode`'s `LocalRepo` (feature `repo`, on by default
through `local`) links `gix` 0.90 (Sebastian Thiel and the gitoxide
contributors, MIT OR Apache-2.0) with `default-features = false` and only
`sha1` + `revision` (object and ref access, rev walks, merge bases; no network
client, no index-backed status, no blob merge). The lock gains 54 third-party packages:
the 45 `gix`/`gix-*` crates of that closure (all MIT OR Apache-2.0) plus `sha1dc`
(MIT OR Apache-2.0), `defmt` and `heapless` (MIT OR Apache-2.0), `clru`,
`faster-hex`, `nonempty`, `prodash` (MIT), `unicode-bom` (Apache-2.0) and
`zlib-rs` (Zlib); every one is on deny.toml's allow-list. Size: about 2.4 MB of
crate sources; the `repo` graph adds 78 crates the desktop app does not
already build. The `coding` crate links `ecode` without default features
(credentials only), so no client compiles gix yet; the inventory still lists
it because the collector resolves the workspace with `--all-features` (what
cargo-deny audits). `tests/dependency_gate.rs` pins the gix feature set:
widening it needs a size note here.

### Code: yaml-rust2 in the `ecode` crate (EXP-1617, 2026-11-13)

`ecode`'s feature `workflows` reads GitHub workflow YAML text on a device
(a host without a server) with `yaml-rust2` 0.13 (Ethiraric,
MIT OR Apache-2.0; MIT elected, like the rest of the inventory). Its own
dependencies were already in the tree, so the lockfile gains this one crate.
The inventory (`collect:rust`) and the NOTICES carry it; no app crate turns the
feature on today. The server parses the same text with the `yaml` npm package
(ISC), already in the web app's inventory.

### genUI: the conformance fonts (round 2, 2026-10-08)

`packages/exponential-ui/conformance/fonts/` holds the fonts the conformance
harness lays text out with on every renderer, so web and native measure the
same glyphs:

- **Nunito** 3.602 (googlefonts/nunito, SIL OFL 1.1, The Nunito Project
  Authors; no Reserved Font Name): seven static instances made from Google
  Fonts' `Nunito[wght].ttf` and `Nunito-Italic[wght].ttf` with
  `fonttools varLib.instancer --update-name-table`. OFL allows modified
  versions under the same licence; with no Reserved Font Name the family name
  may stay. `Nunito-Variable.ttf` is Google Fonts' `Nunito[wght].ttf` itself,
  unmodified (#VAPP-166: the renderers' variable-font weight tests).
- **Fira Code** 6.2 (tonsky/FiraCode, SIL OFL 1.1, The Fira Code Project
  Authors): the release's TTFs, unmodified.

Each family's licence sits beside the files (`OFL-Nunito.txt`,
`OFL-FiraCode.txt`), which is what OFL section 2 asks of any copy. Only the
harness and the renderers' conformance tests load them. No app bundle, native
build or notice uses them, and `release/prepare-npm.ts` leaves the folder out
of the npm package. The public web image does carry them, because its runtime
stage copies `packages/` whole; the licence files travel with them, so that
copy is covered too.

## How this is enforced — EXP-375

The rule above is mechanical, not aspirational. `packages/licenses` generates
all five `NOTICES.txt` from the real dependency graphs, and a component is
routed into the commercially-licensed section by having an EMPTY `licenses`
array in its inventory entry — see `packages/licenses/README.md`.

Determinations that a collector cannot derive live in
`packages/licenses/curated/overrides.ts`, each one dated and carrying its
evidence, next to this file. An override that stops matching anything is a hard
error, so a determination cannot outlive the dependency it was written for.

## Shipping the licence files — EXP-376

Apache-2.0 section 4(a) requires giving recipients a copy of the License, and
4(d) requires propagating our `NOTICE`. Every distributed artifact now carries
both:

| Artifact | Where |
| --- | --- |
| macOS `.app` | `Contents/Resources/{LICENSE,NOTICE,NOTICES.txt}` |
| Linux `.AppImage` | `usr/share/doc/exponential/{LICENSE,NOTICE,NOTICES.txt}` |
| GitHub Release (incl. the bare Windows `.exe`) | `LICENSE`, `NOTICE`, `NOTICES.txt` alongside `SHA256SUMS.txt` |
| `ghcr.io/niach/exponential-web` | `/app/LICENSE`, `/app/NOTICE`; the inventory is served at `/NOTICES.txt` |
| `ghcr.io/niach/exponential-steer-relay` | `/app/LICENSE`, `/app/NOTICE` (REV-2) |
| Desktop binary | `include_str!` — `apps/desktop/crates/app/src/licenses.rs` |

The steer relay image ships no per-dependency inventory: it is not a client, it
serves no HTTP surface to host one, and `packages/licenses` has no collector for
it. Its whole runtime graph is `hono` + `zod` + `@exp/steer-ticket`, all MIT or
ours, so what is outstanding is reproducing two MIT copyright notices — a real
obligation, but a small one, and
deliberately left to whoever adds a sixth collector.

The desktop binary embeds `NOTICES.txt` because `assets.rs` compiles in ~3.6 MB
of OFL-licensed Font Software and Lucide's ISC geometry while the `LICENSE.txt`
files sitting beside them are outside the rust-embed include list. The generated
notice reproduces both bodies in full, which discharges OFL section 2 and the
ISC notice without widening that list.

## exponentialTalk: the voice and its runtime (NEW-53)

Retired by NEW-74. NEW-53 linked sherpa-onnx 2.0.0 (Apache-2.0, with ONNX
Runtime and its native dependencies) statically through a vendored
`sherpa-onnx-sys`, and downloaded the Kokoro v1.0 voice at runtime. Both are
gone: nothing of sherpa-onnx is linked any more, the vendored crate and its
licence texts are deleted, and the worker removes the old Kokoro download.

## exponentialTalk: one voice engine on the GPU (NEW-74)

### What we download, and the one piece we ship (macOS)

On Linux and Windows the speech worker fetches all of these on first use
from the publishers' own servers; on macOS the CrispASR runtime instead ships
INSIDE the signed, notarized app bundle (`Contents/Frameworks`, put there by
`apps/desktop/scripts/build-macos-app.sh` from the same pinned release asset,
re-signed with our identity) and only the models are fetched. The worker checks each download against a pinned sha256 BEFORE it unpacks or
loads it (`apps/desktop/crates/etalk-crispasr`: `platform.rs`, `models.rs`), keeps
only the named files, and re-hashes every library before `dlopen`. A
mismatch deletes the file and the voice backs off (1 min doubling to 1 h).

| what | version | licence | where from | platforms |
|---|---|---|---|---|
| CrispASR runtime: `libcrispasr` + ggml (`libggml*`), plus libgomp (GCC Runtime Library Exception) and the reference BLAS on Linux | v0.8.55 release assets | MIT (its `THIRD_PARTY_NOTICES.txt` lists the rest; built without espeak-ng, the only GPL component it knows) | github.com/CrispStrobe/CrispASR releases | Linux x86_64 (CUDA on NVIDIA; #EXP-2311: Vulkan on AMD and Intel, with the system's Vulkan loader) and Windows x86_64 (Vulkan): downloaded; macOS arm64 (Metal): shipped in the bundle |
| NVIDIA CUDA runtime (`libcudart.so.12`) and cuBLAS (`libcublas.so.12`, `libcublasLt.so.12`) | 12.9.79 / 12.9.2.10 | NVIDIA CUDA Toolkit EULA (proprietary, redistributable); its text is kept beside the files | NVIDIA's own wheels on PyPI (`nvidia-cuda-runtime-cu12`, `nvidia-cublas-cu12`) | Linux x86_64 only |
| Qwen3-TTS 12 Hz 0.6B Base, F16 GGUF | cstr/qwen3-tts-0.6b-base-GGUF @ 94072f5 | Apache-2.0 | Hugging Face | all three |
| Qwen3-TTS 12 Hz tokenizer (codec), F16 GGUF | cstr/qwen3-tts-tokenizer-12hz-GGUF @ 344e279 | Apache-2.0 | Hugging Face | all three |
| NEW-78: CrispASR CPU-only runtime (`libcrispasr` + ggml; on Linux with libgomp (GCC Runtime Library Exception), OpenBLAS (BSD-3-Clause), libgfortran (GCC Runtime Library Exception) and libquadmath (LGPL-2.1)) | v0.8.55 release assets | MIT (+ the listed) | github.com/CrispStrobe/CrispASR releases | Linux x86_64 and Windows x86_64 without a GPU driver, for push to talk only |
| NEW-78: GNU OpenMP runtime `libgomp.so.1` (inside every Linux CrispASR archive, CUDA, Vulkan and CPU-only; unmodified, from Ubuntu 22.04's `gcc-12`) | as built into CrispASR v0.8.55 | GPL-3.0-or-later WITH GCC-exception-3.1 (GCC Runtime Library Exception); corresponding source: `apt-get source gcc-12`, gcc.gnu.org, or the CrispASR maintainers (their `THIRD_PARTY_NOTICES.txt`) | github.com/CrispStrobe/CrispASR releases | Linux x86_64 only |
| ARC-44: Microsoft Visual C++ runtime: `msvcp140.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`, `vcomp140.dll` | the newest `VC\Redist\MSVC` of the build machine (the build prints it) | Microsoft Software License Terms for Visual Studio, Distributable Code: "any of the files within … `VC\redist`" but `debug_nonredist` (learn.microsoft.com/visualstudio/releases/2022/redistribution, read 2026-12-29); unmodified, with an app of our own, under terms that protect them | SHIPPED inside `ARC-Setup.exe`, beside `exponential.exe` (`packaging/vc-runtime.ps1`) | Windows x86_64 only |
| NEW-78: Parakeet TDT 0.6B v3 (NVIDIA), Q8_0 GGUF | cstr/parakeet-tdt-0.6b-v3-GGUF @ dff69b0 | **CC BY 4.0** (attribution + "converted and quantised by cstr" in the notices) | Hugging Face | all three |
| NEW-78: Silero VAD v6.2, ggml | ggml-org/whisper-vad @ 9ffd54a | MIT | Hugging Face | all three |

Sizes of the first-use download: Linux ~2.97 GB with NVIDIA (runtime 198 MB, cuBLAS
581 MB, model 1.83 GB, codec 358 MB), ~2.22 GB with AMD or Intel (Vulkan runtime 26 MB), macOS ~2.19 GB (the models only; the
bundle grows by ~25 MB), Windows ~2.28 GB.

On disk: Linux ~3.29 GB unpacked (runtime + cuBLAS 1.09 GB, models
2.19 GB, built-in clips 1 MB), macOS ~2.19 GB plus the ~25 MB in the
bundle, Windows ~2.3 GB.

### On disk: `{data_dir}/talk/`

| path | what | written by |
|---|---|---|
| `crispasr-0.8.55/` | the runtime libraries (Linux: the CUDA build), their licences, one `.<artifact id>.sha256` manifest per artifact (Linux, Windows; macOS reads `Contents/Frameworks` of the bundle instead) | `etalk_crispasr::artifact::ensure` |
| `crispasr-0.8.55-vulkan/` | #EXP-2311: Linux's Vulkan build, on AMD and Intel GPUs | same |
| `crispasr-0.8.55-cpu/` | NEW-78: the CPU-only runtime, where no GPU driver exists (Linux, Windows) | same |
| `crispasr-0.8.45*/` | an earlier pin: what it holds that the current one still pins (the NVIDIA wheels) moves over, then it is deleted | `etalk_crispasr::retire_old_runtimes` |
| `models/` | `qwen3-tts-12hz-0.6b-base.gguf`, `qwen3-tts-tokenizer-12hz.gguf`, NEW-78's `parakeet-tdt-0.6b-v3-q8_0.gguf` (674 MB) and `ggml-silero-v6.2.0.bin` (0.9 MB), and their manifests | same |
| `voices/` | `builtin-<language>.wav`, the built-in clips written out for CrispASR (rewritten when they differ) | `etalk_engine::builtin::materialize` |
| `no-gpu.txt` | the "this GPU and driver were too slow" verdict (fingerprint + time; tested again at the next start and after a day) | the speech worker |
| `warm-up.lock` | empty: the workers of one computer load and test the voice one at a time | the speech worker |
| `<artifact id>.part` | a download in progress (deleted on failure or after unpacking) | `etalk_crispasr::artifact::download` |
| `<file>.tmp` | a file being unpacked (renamed into place when complete) | `etalk_crispasr::artifact::write_kept` |

The NEW-53 `kokoro-multi-lang-v1_0/` directory is deleted by the worker on
start. #NEW-63: the IDE deletes the whole `{data_dir}/talk/` once an
account's settings move its voice device away from this machine and no
account signed in here still names it (`{data_dir}/voice-device-claims.json`),
and sweeps leftover `*.part` / `*.tmp` files whenever the speech worker shuts
down; both wait on the worker's lock (`etalk::SpeechClient::remove_voice_data`,
`etalk::SpeechClient::remove_partial_downloads`).

The built-in reference clips (`apps/desktop/crates/etalk-engine/assets/`, in the
binary, ~0.9 MB) are our own output of Qwen3-TTS 0.6B CustomVoice
(Apache-2.0), preset speaker `ryan`; no person's voice is in them (see the
README there). A member's own reference clip is stored on their Exponential server and used on
the voice device.

### Determination (2026-10-26)

Permitted, with attribution. MIT and Apache-2.0 allow use and
redistribution; on Linux and Windows we redistribute none of it (the user's
machine fetches it), on macOS we redistribute the MIT CrispASR runtime inside
the bundle, and the desktop notices reproduce CrispASR's licence and
third-party notices either way ("exponentialTalk's voice runtime"). The NVIDIA libraries
are fetched by the user's machine from NVIDIA's distribution under NVIDIA's
EULA, not shipped by Exponential. No GPL: CrispASR's espeak-ng path is off in
these builds and its phonemizer is not used by Qwen3-TTS. On macOS library
validation stays ON (review of #1237, 2026-10-26): no
`disable-library-validation` entitlement; the bundled dylibs carry our
signature and are loaded by absolute path from the running bundle only.
CrispASR watermarks every synthesized clip (an inaudible AI-content mark, EU
AI Act Art. 50(2)); it stays on. NEW-78 (2026-10-26): Parakeet is CC BY 4.0,
which permits use with attribution and a note of changes: the notices name
NVIDIA, the licence, cstr's GGUF conversion and Q8_0 quantisation; we change
nothing and redistribute nothing (the voice device fetches it). Silero and its
ggml conversion are MIT. The CPU-only runtime's GCC runtime libraries are
fetched by the user's machine with CrispASR's notices, not shipped by us.
Re-check on every CrispASR or model bump:
the pins, the release's notices, and that no GPL component entered the
prebuilt library.

## Voice wake word models (EXP-1424)

### What we download

A wake phrase with a model of its own (`apps/desktop/crates/etalk-wakeword`,
`models.rs`; never `Hey Claude`) is heard by
openWakeWord's pipeline instead of Parakeet. The speech worker fetches its
files the first time the phrase is asked for, sha256-pinned like the voice
models, into `{data_dir}/talk/models/wakeword/`; nothing is in the binary.
They run on tract (MIT OR Apache-2.0, linked, listed by the notice generator
with the other Rust crates): no ONNX Runtime is linked or downloaded.

| what | version | licence | where from |
|---|---|---|---|
| openWakeWord `melspectrogram.onnx` (a fixed torch melspectrogram) | v0.5.1 release asset (byte-identical to livekit-wakeword 0.1.3's copy) | Apache-2.0 (openWakeWord's code licence; livekit-wakeword redistributes the same file under Apache-2.0) | github.com/dscripka/openWakeWord releases |
| openWakeWord `embedding_model.onnx` (Google's speech_embedding, re-implemented) | v0.5.1 release asset | Apache-2.0 (Google's TF Hub module) | same |
| `<phrase>.onnx`, the phrase's classifier | ours, trained by `crates/etalk-wakeword/train/train.sh` | Apache-2.0 (ours) | pinned in `models.rs` |

The tests and the CPU example also fetch livekit-wakeword 0.1.3's crate
tarball (Apache-2.0) by sha256 for its `hey_livekit.onnx` and two WAVs; they
never ship.

### Training data (what the classifier learnt from)

livekit-wakeword (Apache-2.0, pinned revision in `train.sh`) trains it from
Piper VITS samples only (the `en-us-libritts-high` checkpoint it publishes;
LibriTTS is CC BY 4.0), augmented with MUSAN noise (CC BY 4.0) and the MIT
environmental impulse responses (CC BY 4.0), and with openWakeWord's
pre-computed ACAV100M speech features (~2,000 h) as negatives. No person's
recorded voice is a positive sample.

### Determination (2026-10-29)

Permitted, with attribution (the desktop notices name openWakeWord, Google's
speech embedding, livekit-wakeword and tract). We never ship openWakeWord's
own PRE-TRAINED wake-word models: those are CC BY-NC-SA 4.0. The open point:
openWakeWord gives exactly the ACAV100M negatives as the reason its
pre-trained models are non-commercial ("datasets with unknown or restrictive
licensing"); livekit-wakeword trains on the same features and publishes its
`hey_livekit` model under Apache-2.0, and we follow it, but whether a
classifier is a derived work of its training data is untested. Re-check
before selling a model, and retrain without the
ACAV100M features if the answer changes.

## arcOS's bundled Xwayland (NEW-120)

The arcos .deb ships Xwayland 24.1.x at `/usr/lib/arcos/bin/Xwayland`, built
from the unmodified X.Org tarball (`apps/ede/packaging/xwayland/build.sh`).
Its licence is the MIT/X11 family (permissive, notice-preserving), and the
.deb carries its `COPYING` as `/usr/share/doc/arcos/xwayland-copyright`. It
links only noble's own system libraries, which come in through the .deb's
Depends and are never copied into it. xorgproto is used at build time only:
it is headers, and nothing of it ships.

## arcOS's diagnostics: the Sentry SDK (LOGS-2, 2026-11-09)

eDE's long-running binaries (the compositor, the session, the services,
the shell, the sealed surfaces, the portal and `exponential-ui`) link the
Sentry Rust SDK (`sentry`
0.49 and its `sentry-*` crates, MIT) through `apps/ede/crates/ede-observability`,
with default features off: no native-tls, no built-in transport, no minidumps.
What it adds to eDE's graph is permissive and notice-preserving only: MIT or
Apache-2.0 (`os_info`, `findshlibs`, `hostname`, `uname`, `backtrace`,
`addr2line`, `gimli`, `object`, `rustc-demangle`, `time`, `nix`), Apache-2.0
(`debugid`). The HTTP side is the reqwest + rustls-on-ring that eMCP already
puts in the graph; no aws-lc, no OpenSSL. Nothing ships as a separate binary and
no service is bundled: the envelopes go to the Exponential server's own tunnel
(`/api/monitoring`). The eDE packages carry no per-dependency inventory yet
(`packages/licenses` collects `apps/desktop` only); these crates join whoever
adds that collector.

## arcOS's taskbar widgets and clipboard manager (#EDE-314, #EDE-315, 2026-12-15)

Danny's Cinnamon spices (`multicore-sys-monitor@ccadeptic23`, `temperature@fevimu`,
`color-picker@fmete`, `scripts@paucapo.com`, `clipboard-qr@wrouesnel`) were the model
for what eDE's widgets and clipboard manager do, but no code, icon or text was taken
from any of them. Most spices declare no licence in their `metadata.json`, so nothing
of theirs could be reused. `apps/desktop/crates/ede-widgets` and `ede-clipboard` are
written from the kernel's documented formats (`/proc/stat`, `/proc/meminfo`, hwmon and
amdgpu sysfs), `nvidia-smi`'s CSV output, the freedesktop/GTK clipboard types and the
QR capacity table. Icons come from `packages/icons`. The QR code is drawn by genUI's own
QrCode, so no QR library was added. Both crates depend only on serde and serde_json,
which are already in the inventory.

Weather comes from MET Norway's Locationforecast 2.0 (`api.met.no`, the `compact`
endpoint), behind `ede_widgets::weather::ForecastProvider`. Open-Meteo was dropped on
2026-12-15 because its free tier is non-commercial only, and eDE is part of a
commercial product. Terms read on 2026-12-15: the ToS (last revised 2026-11-05), the
Licence page and the Locationforecast HowTO.
- **Licence.** The data is NLOD 2.0 and CC BY 4.0, with no key and no fee, so
  commercial use is allowed. Credit goes to MET Norway ("Data from MET Norway"), with a
  link and the licence. The weather popup shows "Weather data from MET Norway", linking
  to api.met.no/doc/License. "Yr" is not used in any name, and MET's weather icons are
  not shipped (packages/icons are used).
- **Requests.**
  - Every request carries the User-Agent `eDE/<version> https://exponential.at`: the
    product and its site, never a person.
  - Coordinates are rounded to 4 decimals; they refuse 5 or more.
  - `Expires` is respected, with at least 30 minutes between fetches plus random jitter.
  - A refresh sends `If-Modified-Since` with the stored `Last-Modified`.
  - A 429 backs off (`Retry-After`, else an hour), and a 203 (deprecated) is flagged.
- **Off by default.** The widget fetches nothing until a person adds it and picks a
  place. A line under the city field says the forecast is fetched from MET Norway,
  because their IP address reaches MET (who log it).
- **The open point.** MET counts traffic per application across all installs (20 req/s
  in total). Their ToS says "Browsers and mobile apps should not contact the API
  directly, but instead use a local proxy (backend for frontend) server", and that heavy
  traffic must go through a caching proxy. While eDE's install base is small, every
  machine calls `api.met.no` directly. Before eDE ships widely, an Exponential caching
  proxy goes in front; the provider's base URL is configurable, so the widget does not
  change (#EDE-314's checklist).

Places come from GeoNames' `cities15000` (CC BY 4.0, commercial use allowed, read
2026-12-15), shipped in the eDE packages, so a city search never leaves the machine.
- The trimmed list is `apps/ede/data/geonames-cities15000.tsv`, installed as
  `/usr/share/arcos/data/` (about 34k places, 1.6 MB).
- It keeps only name, country, first-level division, latitude, longitude and population.
- Its credit and the changes made are in `NOTICE-geonames.txt`, installed in
  `/usr/share/licenses/arcos/`.
- The eDE packages have no NOTICES generator in `packages/licenses` yet (`apps/desktop`
  only), so this notice ships beside the package's LICENSE.

## Android crash reporting: the Sentry SDK (#LOGS-2)

### What we ship (2026-11-09)

The Android app links `io.sentry:sentry-android-core`, `-ndk`, `-navigation`,
`sentry-okhttp` and `sentry` 8.63.0 plus `sentry-native-ndk` 0.17.6 (all MIT,
Copyright (c) Sentry) and `com.abovevacant:epitaph` 0.2.0 (MIT). The NDK
module ships `libsentry.so` (sentry-native, MIT) per ABI. Everything sits in
`collect:android`'s inventory. The gradle licence report leaves
`sentry-android-core` out, so the collector adds it from its own POM
(`REPORT_OMISSIONS` in `collect-android.ts`).

No session replay (`sentry-android-replay`) and no Sentry Gradle plugin are
linked. Events leave only through the signed-in server's `/api/monitoring`
tunnel, never to a Sentry or GlitchTip host directly.

## JetBrains Mono on every client (#EXP-1629, 2026-11-10)

The genUI `exponential` theme's mono family (`type.family.mono`) is
**JetBrains Mono** 2.305 (JetBrains/JetBrainsMono, SIL OFL 1.1, Copyright 2020
The JetBrains Mono Project Authors; no Reserved Font Name), so every client
ships the same four faces (Regular, Italic, Bold, BoldItalic) and none falls
back to a system monospace:

- **Desktop:** the TTFs in `apps/desktop/assets/fonts/` (unchanged; the IDE's
  terminal and code face). The desktop RUNNER still embeds Inter only.
- **Web:** woff2 conversions of the same TTFs (fonttools, every glyph and
  feature kept) self-hosted in `apps/web/public/fonts/`, with the OFL text
  beside them; never fetched from Google Fonts.
- **iOS / Android:** the TTFs in the app bundle (`UIAppFonts`) and
  `res/font/`.

The curated supplement (`packages/licenses/curated/supplement.ts`, `FONTS`)
lists `web`, `ios` and `android` beside `desktop` and `site`, so the OFL text
(`apps/desktop/assets/fonts/JetBrainsMono-OFL.txt`) is reproduced in each of
those clients' `NOTICES.txt`.

## Inter on every client: genUI's key-symbol fallback (2026-11-28)

**Inter** 4.001 (rsms/inter, SIL OFL 1.1, Copyright 2016 The Inter Project
Authors; no Reserved Font Name) was already shipped by the desktop app and the
desktop runner (the TTFs in `apps/desktop/assets/fonts/`, embedded by
`assets.rs`, licence `LICENSE.txt` beside them) and self-hosted by the site.
Geist and Nunito have no ⌘, so every genUI renderer now bundles **Inter
Symbols**, a Modified Version of Inter: the four static faces (Regular,
Medium, SemiBold, Bold) subset with fonttools to the key symbols of
`packages/exponential-ui/fonts/inter-symbols.json` (⌘⌥⇧⌃, the arrows, return,
delete, escape, tab…) and renamed `Inter Symbols`, under 5 KB a face
(`packages/exponential-ui/fonts/build.py`). OFL allows modified versions under
the same licence, and with no Reserved Font Name the derived name may keep
"Inter". Each copy carries the OFL text beside it (section 2):

| where | the faces | the licence |
|---|---|---|
| `@exponential_app/eui` (npm, the web recipes of React, Solid and the element) | `fonts/InterSymbols-*.woff2` + `.ttf`, and the woff2 inlined as `@font-face` data URLs in `src/web/inter-symbols.generated.ts` | `fonts/OFL-Inter.txt` (the package ships `fonts/`) |
| `ExponentialUI` (SwiftPM) | `Sources/ExponentialUI/Resources/Fonts/InterSymbols-*.ttf` | `OFL-Inter.txt` in the same resource folder |
| `ui-compose` (AAR) | `src/main/res/font/inter_symbols_*.ttf` | `ui-compose/OFL-Inter.txt` |
| `eui-gpui` (crate) | `assets/fonts/InterSymbols-*.ttf` | `assets/fonts/OFL-Inter.txt` |
| the web app (the MCP Apps views' `/fonts/` files, inlined nowhere: genui.html's 2 MiB cap) | `apps/web/public/fonts/InterSymbols-*.woff2` | `apps/web/public/fonts/InterSymbols-OFL.txt` |

The curated supplement's `Inter` entry (`packages/licenses/curated/supplement.ts`,
`FONTS`) now lists `web`, `ios`, `android` and the three app runners beside
`desktop`, `site` and `runner-desktop`, so every client's `NOTICES.txt`
reproduces Inter's OFL.

## Inter on the phones: the apps' and genUI's sans face (#EXP-2215, 2026-11-28)

The iOS and Android apps drew the system font (SF, Roboto) while web and
desktop drew Inter, and genUI's `exponential` theme (`type.family.sans`:
`Inter`) fell back to the system face on both phones. The two mobile genUI
SDKs now bundle **Inter** 4.001 itself, unmodified: the four static faces the
clients use (Regular, Medium, SemiBold, Bold), the very files of
`apps/desktop/assets/fonts/` (about 410 KB a face). Each SDK resolves a theme's
`Inter` to them when the host registered none and hands the same family to
its app (`ExponentialUi.inter` / the Swift SDK's Inter API), so each phone app
ships ONE copy, through the SDK. The OFL text is the one #3682 already put
beside the Inter Symbols faces:

| where | the faces | the licence |
|---|---|---|
| `ui-compose` (AAR; the Android app through it) | `src/main/res/font/inter_{regular,medium,semibold,bold}.ttf`, and `inter_italic.ttf` (#EXP-2221) | `ui-compose/OFL-Inter.txt` (`META-INF/OFL-Inter.txt` in the AAR) |
| `ExponentialUIPrimitives` (SwiftPM; `ExponentialUI` and the iOS app, its share extension included, through it) | `Sources/ExponentialUIPrimitives/Resources/Fonts/Inter-{Regular,Medium,SemiBold,Bold,Italic}.ttf` | a copy of `OFL-Inter.txt` in the same resource folder |

The curated supplement's `Inter` entry already lists `ios` and `android`, so
both apps' `NOTICES.txt` reproduce Inter's OFL unchanged.

Since #EXP-2221 both SDKs also bundle Inter's Regular italic (`Inter-Italic.ttf`, the desktop's file), so italic text draws Inter's own italic. A heavier italic (500 and up) is that weight's upright face slanted at Inter-Italic's angle (-9.4°): iOS slants it at draw time (a CoreText matrix); Android cannot slant at an arbitrary angle, so `ui-compose` bundles **Inter Medium, SemiBold and Bold Italic** as Modified Versions of Inter (#EXP-2223): the upright faces' outlines sheared about the baseline, hinting dropped, advances and kerning unchanged (`res/font/inter_{medium,semibold,bold}_italic.ttf`, about 340 KB each, built by `packages/exponential-ui-compose/fonts/slant.py`), under the same OFL (no Reserved Font Name), its text beside them as `ui-compose/OFL-Inter.txt`.

## Semantic issue search: the embedding model and its runtime (#NEW-134, 2026-11-24)

Semantic issue search computes one embedding per issue **inside the web
server** (a worker thread of the web process). No issue text and no vector is
sent to a third party, and the running server downloads nothing: everything
below is in the published web image (`ghcr.io/niach/exponential-web`), which is
also the self-host distribution. None of it reaches a browser.

### What the image ships

- **multilingual-e5-small** (Wang, Yang, Huang, Yang, Majumder, Wei; Microsoft;
  `intfloat/multilingual-e5-small`, **MIT**): the weights and the tokenizer, as
  the 8-bit quantised ONNX export published for Transformers.js
  (`Xenova/multilingual-e5-small`, commit
  `761b726dd34fb83930e26aab4e9ac3899aa1fa78`: `onnx/model_quantized.onnx`,
  118 MB, and `tokenizer.json`, 17 MB), unmodified. The image build fetches
  the two files from that commit and checks their sha256
  (`apps/web/embedder/model.json`); a changed file fails the build. The
  conversion repository carries no licence of its own: it is a format
  conversion of the MIT model and names it as its base. The model derives
  from Multilingual-MiniLM-L12-H384 (Microsoft, MIT) and uses the XLM-RoBERTa
  tokenizer (MIT).
- **onnxruntime-web** 1.31.1 (**MIT**, Microsoft) with `onnxruntime-common`,
  and its declared npm dependencies (`flatbuffers` Apache-2.0, `protobufjs`
  BSD-3-Clause, `long` Apache-2.0, `guid-typescript` ISC, `platform` MIT), all
  in `collect:npm`'s inventory. Only the Node build and the plain WASM backend
  are kept in the image (the Dockerfile deletes the WebGPU / WebGL / JSPI
  builds). The WASM binary is **ONNX Runtime** 1.31.1 compiled with
  Emscripten: its `LICENSE` and `ThirdPartyNotices.txt` are in no npm package,
  so they are vendored verbatim from the same release's Python wheel
  (`packages/licenses/texts/onnxruntime/`, source and sha256 in `SOURCE.txt`)
  and reproduced in the web notice. Those notices list every build's
  components; Eigen (**MPL-2.0**, unmodified) is among them, with its source
  URL named in the notice.
- **@huggingface/tokenizers** 0.2.0 (**Apache-2.0**), pure JavaScript, no
  dependencies. Pinned exactly: `apps/web/embedder/tokenizer.mjs` swaps the
  Unigram model's vocabulary lookup for a smaller one (memory), without
  changing the library's files.

No telemetry: onnxruntime-web has none, and Transformers.js (which would look
models up on the Hugging Face Hub) is not used at all.

### Determination (2026-11-24)

Everything is MIT, Apache-2.0, BSD-3-Clause or ISC, plus MPL-2.0 Eigen inside
the unmodified ONNX Runtime binary (file-level copyleft, no source of ours
touched, source URL given). Shipping the weights in the image is redistribution
under MIT: the curated supplement (`VENDORED`, client `web`) names the authors,
both repositories and the pinned commit, and the MIT text is in the notice.

### The database image: pgvector

`ghcr.io/niach/exponential-postgres` (`infra/postgres/Dockerfile`) is the
official `postgres:<major>-alpine` image plus **pgvector** 0.8.7
(`pgvector/pgvector`, the **PostgreSQL License**, Copyright (c) 1996-2026
PostgreSQL Global Development Group), built from the release tarball pinned by
sha256, unmodified. Its `LICENSE` ships in the image at
`/usr/local/share/doc/pgvector/LICENSE`. The image is a database server, not a
client: it has no `NOTICES.txt`, like the stock Postgres image it extends.

## Local AI: the Qwen3.5 base models (#AOS-4, 2026-12-30)

Nothing of these is in a build. When a person presses Download under Local AI,
their computer fetches the file from Hugging Face, one pinned revision, and
checks size and sha256 before it is used
(`apps/desktop/crates/genui-local/src/base.rs`).

| what | version | licence | where from |
|---|---|---|---|
| Qwen3.5 4B (Qwen team, Alibaba Cloud), Q4_K_M GGUF | unsloth/Qwen3.5-4B-GGUF @ e87f176, 2.74 GB | Apache-2.0 | Hugging Face |
| Qwen3.5 2B (Qwen team, Alibaba Cloud), Q4_K_M GGUF | unsloth/Qwen3.5-2B-GGUF @ f6d5376, 1.28 GB | Apache-2.0 | Hugging Face |

Permitted: Apache-2.0 allows use; we change nothing and redistribute nothing.
The desktop notices name both ("Qwen3.5 base models").
