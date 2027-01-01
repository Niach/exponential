# GitHub Actions

Two workflows publish ghcr images on every push to `master` and on
`v*.*.*` / `v*.*.*-dev` tags — the distribution channel for both the cloud
and self-hosting:

- `build-web.yml` → `ghcr.io/niach/exponential-web` (root `Dockerfile`,
  multi-arch amd64 + arm64 via native runners + a digest-merge job)
- `build-steer-relay.yml` → `ghcr.io/niach/exponential-steer-relay`
  (`Dockerfile.steer-relay`, multi-arch via QEMU)

Tag scheme (both images): `latest` + `master` + `sha-<short>` on master
pushes, semver (`0.18.21` / `0.18`) on tag pushes. `latest` moves on every
master push — self-hosters pin semver (`selfhost/docker-compose.yaml` +
`INSTALL.md`). Both ghcr packages must stay **public** so anonymous
`docker pull` works.

`point-latest.yml` (by hand) moves `latest` of both images to the builds of
one commit without building anything; by default it only checks. It is the only
way `latest` moves while the pause in those two workflows is on.

The cloud at https://app.exponential.at runs a Coolify dockerimage app that
pulls the web image; the steer relays (steer.exponential.at /
steer-next.exponential.at) pull the relay image the same way. Coolify's
control plane is home-LAN-only, so **there is no auto-redeploy webhook**.
After a green Actions run, deploy manually from a LAN-connected machine,
after the pre-deploy check against the TARGET database (FEED-149: it exits 1
on any machine more than one account shares into one team; a team owner
drops the extra share, the Team devices row's Remove, before the deploy):

```
cd apps/web && DATABASE_URL=<target database> bun run check:device-shares
coolify deploy uuid <app-uuid>
```

Or click "Deploy" in the Coolify UI.

GlitchTip (#LOGS-1, error tracking, performance, uptime monitors and logs) runs
on the Hetzner host as the Coolify service `glitchtip` (project `exponential`):
`glitchtip/glitchtip:6.2.6` web + worker, a one-shot `migrate` job, Postgres 17
and Valkey on persistent volumes, plus a `cloudflared` sidecar. Nothing
publishes a host port and no service has an FQDN, so the Coolify proxy has no
route to it and the Hetzner firewall stays unchanged. Ways in:

- `https://glitchtip.exponential.at`: Cloudflare Tunnel `glitchtip-hetzner`
  (ingress `http://web:8000`) behind the Cloudflare Access app "GlitchTip (owner
  only)": the One-time PIN login, ONE allowed email, a 1 h session, HttpOnly +
  SameSite=lax + binding cookies (never strict: the login's cross-site
  redirect back drops a strict cookie and loops on the team domain). Every path redirects to the Access login
  (`/`, `/api/0/`, `/admin/`, and the ingest `/api/<id>/envelope/` too).
  GlitchTip's own login (registration and org creation off, one admin) is the
  second factor.
- CI debug-file uploads (`sentry-cli`, #LOGS-2): a second Access app scoped to
  `/api/0/organizations/exponential/chunk-upload`, `.../releases` and
  `/api/0/projects/exponential/`, with a non-identity policy for one Access
  service token. Repo secrets `CF_ACCESS_CLIENT_ID` / `CF_ACCESS_CLIENT_SECRET`
  (pass both as `sentry-cli --header`) + `GLITCHTIP_AUTH_TOKEN` (a GlitchTip
  token with only `project:releases`). Works with sentry-cli 2.58 and 3.8;
  without the headers the upload gets a 401. Desktop, CLI and eDE upload
  through `.github/scripts/glitchtip-debug-files.sh`: the pinned,
  sha256-checked sentry-cli binary (the self-hosted Linux runners have no
  npx) and three attempts 30 s / 90 s apart (a GlitchTip redeploy = ~30 s of
  Cloudflare 530s). A failed upload only warns, so check a release's
  annotations; backfill with Actions → `glitchtip-symbols` (product + tag):
  it rebuilds the tag, uploads only the binaries whose build-id matches the
  published asset (the job fails naming the others), and publishes nothing.
  Linux desktop releases up to 0.14.183 were built on the Mint (another
  checkout path in the debug info), so they cannot be backfilled any more. eDE's `arcos-shell` and
  `arcos-sealed` do not rebuild reproducibly, so for them only the
  release's own upload counts.
- Event ingest never crosses Cloudflare: clients post to our backend's
  `/api/monitoring` tunnel, and the web app forwards to `http://glitchtip-web:8000`
  over the host's shared `coolify` Docker network (the `glitchtip-web` alias on
  the web container). Web env (runtime, server-only, set on cloud + next):
  `GLITCHTIP_INTERNAL_URL`, `SENTRY_DSN_{WEB,SERVER,DESKTOP,EDE,IOS,ANDROID}`,
  `SENTRY_ENVIRONMENT` (`prod` / `staging`).

Server settings: org `exponential`, projects web, web-server, desktop, ede, ios,
android; IP addresses and PII scrubbed at ingest (org + project
`scrub_ip_addresses`, `scrub_config` with `ip_address`/`ip`/`remote_addr` keys
and emails); retention `GLITCHTIP_RETENTION_DAYS=30`; debug files: the last 3
releases + the floor release per platform (`glitchtip_maintenance.py`, daily,
after each client advert and at 90% disk), production tag builds only, upload
chunks gone after 1 h, a disk alert at 80% mailed to the instance admins
(`.github/hetzner/README.md`, #ERR-15, #EXP-2147). Uptime monitors (60 s):
app + next, both `/api/health` (`"ok":true`), the teams shape
(`snapshot-end`) and the site. Backups: a systemd timer on the host
(`glitchtip-backup.timer`, 00:15 UTC) `pg_dump -Fc` into
`/data/coolify/backups/databases/root-team-0/glitchtip-postgres-*`, 14 days.
The DSNs, admin login, tunnel and token values live in the operations notes,
never here. Upgrade: bump the image tag in the service compose (Coolify), the
`migrate` job runs before web and worker start.

Electric (cloud and next) is a Coolify dockerimage app PINNED to the same
`ghcr.io/niach/exponential-electric:<version>-p<n>` tag as `docker-compose.yaml`
and `selfhost/docker-compose.yaml` (`1.8.1-p1`), never a floating `latest`: a
restart must not upgrade it. That image is the upstream release pinned by
digest plus `apt-get upgrade` (`infra/electric/Dockerfile`), built by
`build-electric.yml` (smoke: boots, `/v1/health` active, a shape served; Trivy
counts of upstream vs ours in the run summary; a published `-p<n>` tag is never
overwritten). Newer Debian fixes = bump `PATCH`; an Electric upgrade = bump
`ELECTRIC_VERSION` + its digest and reset `PATCH` to 1. Either way: merge, let
the workflow publish, set the Coolify image tag on next first, check
`/api/health` and the Electric log, then the cloud. A version that changes
Electric's shape storage starts with 0 shapes, so every client resyncs once
(one 409 each); the rollback is the previous pin.

Electric's storage (`ELECTRIC_STORAGE_DIR=/app/persistent`) is a persistent
volume on every deployment, never the container's writable layer, and
`ELECTRIC_MAX_SHAPES` (2000) bounds it: least recently used shapes beyond it
are evicted with their files (an evicted client resyncs once).

Health (EXP-1474): `build-web.yml` boots each image leg before pushing it
(`apps/web/scripts/smoke-server.ts`: `/`, `/auth/login` must be our app
shell, `/api/health` must say `{"ok":true}`), and the image's HEALTHCHECK
matches that body. A dead server can answer `/api/health` with 200 and an
error page, so Coolify's own health check on the web app must match the
response text too: path `/api/health`, return code 200, response text
`"ok":true`, host `127.0.0.1` (busybox wget resolves `localhost` to ::1 and
the server listens on IPv4 only, so `localhost` fails every probe). Locally after `bun run build`: `cd apps/web && bun run
smoke:server -- --boot` (needs `DATABASE_URL` + `BETTER_AUTH_SECRET`).

The device-shares gate (FEED-149/FEED-155) is a production deploy step, not
a CI job: no workflow can reach the production database. It is read-only and
lists every machine id two accounts share into one team, host row first, with
each row's id. Settle each pair before deploying: the team's owner removes
the extra share (Team devices, Remove, which is `devices.dropShare`); when the
owner does not respond, an instance admin calls `admin.dropDeviceShare({id,
teamId})` with the row id from the check's output. Rerun the check until it
exits 0. A machine whose key another account pinned first (FEED-154: its
owner's share is refused with "Another account holds this machine's key") is
reset with `admin.clearDeviceKey({deviceId})`; the box's next register pins
again. The operations runbook (credentials, Coolify app uuids, the target
database URLs) lives outside this repository.

One-off right AFTER the deploy that ships migrations 0206 + 0213 (FEED-165):
`cd apps/web && DATABASE_URL=<target database> bun run audit:device-first-seen`
(it prints the host/database it reads and refuses the local dev database
without `--dev`). It is read-only (a READ ONLY transaction) and lists every
machine id whose first-seen account (the FEED-159 pin owner) is not the
account with the earliest evidence (first session on the id, eldest
`devices` row, the pin), and every id whose pin another account holds, with
each candidate's evidence and the `admin.clearDeviceKey({deviceId, pinTo})`
call that settles it. 0213 recomputes first-seen from that same rule but
leaves three kinds of row alone, which the audit therefore lists as
mismatches ON PURPOSE: a first-seen account that holds the pin (a migration
never moves a live pin: a pre-deploy squat's pin and an owner's after a
Remove + relaunch look the same in the data), one with a `device_removals`
row for the id (its Remove deleted its original row, so an older squat row
could read as earliest), and a row an admin `pinTo` (or a register after
the deploy) wrote. Review each by hand: keep it (no call) or settle it with
the printed `pinTo`. Any OTHER mismatch means the rule and the migration
drifted. Review the pin list by hand too. Settling WITHDRAWS EVERY share of
the id, the rightful owner's included (their hosted runs end, they are
told): the owner re-shares the machine afterwards. The call is a raw tRPC
POST as an instance admin, no transformer:
`POST /api/trpc/admin.clearDeviceKey` with the JSON body
`{"deviceId":"…","pinTo":"<userId>"}`. The audit refuses localhost:54321
(the local dev DB), so a tunnel to the target database must listen on
another local port. During the
rolling deploy, old pods still register without writing first-seen (a short
window: the next register on a new pod writes it).

Steer relay order (#EXP-1405, the `live` ticket claim): deploy the relay BEFORE web, and roll web
back with any relay rollback. Web mints `live` viewer tickets for idle
sessions; a relay that ignores the claim shows those sessions as Ended.

## What runs when (2026-10-26)

| When | Workflow | What |
|---|---|---|
| pull request | `test.yml` (required check `gate`) | typecheck, web unit tests (4 shards), the web production build (the Dockerfile's build step; only when the PR touches `apps/web`, `packages/`, the root manifests or the Dockerfile, #EXP-1677), migrations from scratch + drift + custom triggers, desktop `cargo check` (only when the PR touches it), the eUI conformance pass (`exponential-ui.yml` with `conformance_only` + `skip_swift`: every renderer but SwiftUI + `conformant`, only when the PR touches eUI) |
| pull request, informational (not in `gate`, 2026-11-01) | `test.yml` → `ios-core.yml`, `test-ios.yml` (`compile_only`), `exponential-ui.yml` (`swift_only`) | the three Mac-runner legs, so the Macs never block a merge: `ios-app` (the app target's unsigned Release device compile, no simulator, no suites; only when the PR touches `apps/ios`, `packages/exponential-ui-swift` or the two FFI crates; on the Macs it reuses `~/.cache/exp-ios-xcframeworks` while those crates are unchanged, #EXP-1680), `ios-core` (`swift test` of `apps/ios/ExpCore/Package.swift`, every fixture's Swift replay + the GRDB pin; only when the PR touches ExpCore, `apps/ios/Tuist` or a fixture it reads; #EXP-2453: the package links the macOS slice of `ExponentialMobileFFI.xcframework` (ExpCore's CI page, CI run, code view and diff rules are the domain core's, `domain-ffi`), which the job builds first with `MOBILE_APPLE_TARGETS=aarch64-apple-darwin build-ios.sh` or reuses from `~/.cache/exp-expcore-xcframework` on the Macs while `apps/desktop/crates` and the fixtures (compiled in) are unchanged; on a Mac, run `bash apps/desktop/crates/exponential-mobile-ffi/build-ios.sh` once (and after a Rust change) before `swift test --package-path apps/ios/ExpCore`; ~2 min warm; it compiles only the domain binding, so every `#if ENET_NODE` test (the call seal's fixture and line, `TreeKeyHolder`, `ChatStore`, `SealedContent`, `SteerCarrier`, the eNet install nodes) compiles out here: they run in `test-ios.yml`'s full mode, which builds `ExponentialMobileFFI.xcframework` first: release-suite's `ios` leg on the release tags, `-f only=ios` by hand on a branch, or `bash apps/desktop/crates/exponential-mobile-ffi/build-ios.sh && bun run ios:test` on a Mac, #EDE-140) and `eui-swift-info` (the SwiftUI conformance pass; only when the PR touches eUI but nothing Swift compiles; when it does, `eui-swift` runs REQUIRED by `gate` on the PR run; a merge-train run skips both, Danny 2026-11-11, #FEED-221: two PRs passing Swift alone can break it together, the next PR's run catches that), plus `ios-runner` (`ios-runner.yml`, #VAPP-268: the Engine's Swift suites, RunnerKit's `swift test`, the generated runner project's simulator build; only when the PR touches the runner, the Engine crates or the SwiftUI renderer). A red one is worth fixing before the next release: all three block it in `release-suite.yml` |
| master push | `build-web.yml`, `build-steer-relay.yml` | the ghcr images the deploys pull |
| master push touching `apps/desktop/Cargo.lock` | `seed-cargo-registry.yml` | one registry-only cache entry at master scope, so a PR's first hosted cargo job doesn't download every crate (#EXP-1692) |
| release tags (`desktop-v*`, `android-v*`, `ios-v*`, `cli-v*`, `eui-v*`, `etalk-v*`, `epilot-v*`, `enet-v*`, `v*.*.*`) + `workflow_dispatch` | `release-suite.yml` (once per commit) | everything heavy, the release blockers: `exponential-ui.yml` in full (renderer suites, conformance incl. SwiftUI, parity, guides, size, bench, Simulator + emulator), `test-ios.yml`, `ios-core.yml` (red = no ios-v* build ships), `ios-runner.yml`, Android unit + lint + licences, desktop `cargo test` + licences, site build + paint check, `shots:check`, package + bun suites, real-DB suites, the feedback-widget Playwright e2e on the compose stack, push-relay image smoke build, ePilot's live agent space (`epilot-space-live`: a headless compositor on a runner with a user manager, the space guard and polkit's rule, driven through `serve --space`, #EXP-2011) |
| release tags | `build-*.yml`, `release-eui.yml` | the release artifacts |
| by hand on master (`test_version`) | `build-cli.yml` | a CLI + ARC build for invited testers: the prerelease `cli-test-v<version>`, signed like a release. Create that tag first (see the top of the file). Here and on `cli-v*`, the job `sign-macos` gives the plain Mac CLIs the Developer ID and identifier of ARC.app's copy (#EXP-2954); without the keys nothing is published. Never `cli-v*`: installers and the updater's fallback take the newest `cli-v*`, offered or not |
| `store-v*` | `build-store.yml` | the arcOS extension store: every package of `apps/ede/store/`, listed and signed with the updater's key, as one GitHub release. The website (arc-os) publishes the newest one on its next deploy |
| by hand on master, once per CrispASR version (`tag`) | `release-speech-macos.yml` | the Mac speech library signed by us, which a CLI outside an app bundle downloads by checksum: publish it before the program that names it, never replace it |
| `ede-v*` tags, by hand (`publish` input), PRs touching `apps/ede/packaging/` | `build-ede.yml` | Exponential Desktop: one build on noble staged once, packed as .debs (noble with the bundled Xwayland 24.1, resolute, trixie), the Fedora .rpm and the Arch package; the signed static apt/dnf/pacman repositories (`PKG_SIGNING_KEY`); install tests in Ubuntu 24.04/26.04, Mint 22, Debian 13, Fedora 44/45 and Arch containers; on tags rsync to the package host (`PKG_SSH_*`, host in `apps/ede/packaging/repo.env`) + a GitHub Release |
| branch push touching `etalk-crispasr`, `voice_smoke.rs` or the workflow itself, and by hand (`run_id` = a release's build-desktop run) | `smoke-voice-windows.yml` | the voice engine on Windows: both pinned runtimes load, transcribe and speak on the CPU, and the packaged app's speech worker transcribes; not in `gate` (#EXP-2311) |
| branch push touching git's `exp://` helper or its installer, and by hand | `git-helper-windows.yml` | hosted repositories on Windows: Git for Windows pushes, clones and fetches through the installed `git-remote-exp`, with the real CLI and the real desktop app behind it, against a stand-in server; not in `gate` (#EXP-2932) |
| in every `build-cli.yml` run with ARC, and by hand (`run_id` = a build-cli run) | `smoke-voice-cli.yml` | the finished CLI and ARC packages hear: Linux x86_64 and ARM (program, .deb, .rpm), Apple Silicon (program, ARC.app's), Windows (program, ARC-Setup.exe); a release that ships ARC waits for it |
| branch push touching the run's own files, and by hand | `smoke-arc-windows.yml` | ARC's setup on Windows, built from the commit: a scripted phone pairs, signs the computer in, disconnects and signs out against the real `exponential.exe`, and pictures of ARC's real windows with the buttons pressed by mouse; the sign-in server is a stand-in and the internet is blocked for `exponential.exe` and the tray app; runs only when the branch itself differs from master in these files; not in `gate` (#ARC-44) |
| push to `exp/arc-installer*`, and by hand (`older`, `newer`, `expect`) | `smoke-arc-installer.yml` | the released `ARC-Setup.exe` on a clean Windows: install, scan and sign in with a scripted phone, a question, the newer version over it, removal and installing again; and whether a computer without Microsoft's Visual C++ runtime hears a question; the sign-in server and Claude's API are stand-ins and our own servers are blocked; not in `gate` (#ARC-44) |
| push to `exp/arc-removal*`, and by hand (`version`, `older`) | `smoke-arc-removal.yml` | the released ARC on a Mac or a Linux computer: the newer version over the older one (pairing, sign-in and conversation go on, also after the service restarts), then what is left once a person removes it, in four ways, each on a fresh machine: processes, the service, and whether a scripted phone still gets an answer, also after a new sign-in; the sign-in server and Claude's API are stand-ins and our own servers are blocked; not in `gate` (#ARC-44) |
| by hand after a desktop release (`tag`) | `smoke-desktop-windows.yml` | the released Windows exe starts, and its speech worker answers without its runtime (EXP-1396) |
| by hand | `exponential-ui-fuzz.yml`, `record-compose-fixtures.yml`, `bump-versions.yml` | fuzzing, re-recording the Compose fixtures, the version-bump PR |

Bench timings never fail (warnings only); counts and bytes still gate.

## Exponential Desktop follows the desktop floor (#EDE-227)

Since #EDE-227 the eDE package carries the app: `exponential-app`, its
session component, built from `apps/desktop` at the tag's commit
(`apps/ede/packaging/stage.sh`). It talks to the server as the desktop app
does and reports the desktop workspace's version (`apps/desktop/Cargo.toml`,
0.14.x), not the package's (`apps/ede/Cargo.toml`, 0.2.x). So
`CLIENT_MIN_VERSION_DESKTOP` gates eDE too: past the floor the component
gets 426 and shows "Update Exponential Desktop" (it has no updater of its
own; the package manager updates it).

- **Raising the floor:** first publish an `ede-v*` tag cut from a commit
  whose `apps/desktop/Cargo.toml` version is at or above the new floor (its
  install tests green, the repositories synced to the package host), then
  set `CLIENT_MIN_VERSION_DESKTOP` on next, then on the cloud. The same round
  that ships the desktop release the floor needs ships that eDE release.
- **Which version an eDE release carries:** the desktop version at its tag's
  commit (`git show ede-v<x>:apps/desktop/Cargo.toml`); say it in the release
  notes ("component: desktop 0.14.x").
- **Never** raise the floor past the desktop version of the newest published
  eDE: every eDE machine would stop syncing until a package exists.

## Release trust boundary (#EXP-2151)

What ships never reads what a pull request job wrote.

| | Pull requests, trains, branches | Releases (tags, master, `release-suite`) |
|---|---|---|
| Machines | GitHub-hosted + `exp-linux` (Mint), `exp-mac` (MacBook) | GitHub-hosted only: a fresh VM per job |
| Caches | sccache, `~/.cargo`, `~/.rustup`, Gradle on the machines' disks; Actions caches of their own ref + master | builds: none, every release compiles cold. `release-suite` tests: Actions caches of their own ref + master |
| Secrets | `RUNNER_STATUS_TOKEN` (Administration: read) | the `release` environment |

- **Release builds** (`build-{desktop,cli,android,ios,ede}.yml`, `desktop-build.yml`, `release-e*.yml`, `glitchtip-symbols.yml`) name hosted images and never call `pick-runner.yml`. That includes every signed macOS and iOS build (`macos-26`, `xcode-27`): no signed job runs on the MacBook, so it needs no release runner.
- **`pick-runner.yml`** hands out a self-hosted machine only for pull requests and branches. A tag, master (a master job can write the master caches every ref reads) and `release-suite` always get GitHub-hosted.
- **Actions caches** are scoped by GitHub: a pull request's entry is readable by that pull request only, and master entries are written by hosted jobs on merged code.
- **Secrets**: every job that reads a release secret declares `environment: release` (train.yml: `train`), also for dispatches; the environment's deployment policy admits master and the release tags (`train`: master). On another ref the expression is empty, so the job runs unsigned. build-ede's pull-request and branch runs sign their package repositories with a key they make themselves (trusted by nobody; publishing needs a tag or master). Release secrets belong in these environments ONLY (`gh secret set NAME --env release`): a secret left at repository level is readable by any pull request that edits a workflow. Since 2026-11-26 the environments hold every release secret (`release` 31, `train` MERGE_TRAIN_TOKEN); the repository copies stay until a release has used each one and a person confirmed KeePass holds it (#EXP-2151).
- **Release tags** (`refs/tags/*-v*`, `refs/tags/v*`) are created, moved and deleted only by repo admins (ruleset "release tags"): neither a job's `GITHUB_TOKEN` nor a session's `git push` (the Exponential App's token) can mint one and start a release with the `release` secrets. The release shepherd tags as the admin login: `gh api repos/Niach/exponential/git/refs -f ref=refs/tags/<tag> -f sha=<commit>` (side commits too). No other session creates a release tag with Danny's gh login: an instruction, not a lock, since sessions on his machines can use it.
- **A desktop release without macOS**: `.github/desktop-macos-hold` (a `reason:` and a `macos-version:`) on the tagged commit; Linux and Windows are then both required and any macOS file stops the release (`.github/scripts/desktop-release-files.sh`). Keep `CLIENT_LATEST_VERSION_DESKTOP` on the macOS version meanwhile: there is one advert for every desktop OS, and a Mac offered a release without its file shows a banner it cannot install.
- **The gate**: `.github/scripts/release-trust.sh`, in test.yml's `actionlint` job.
- **What is left**: anything with push access as an admin or the App (a person, a session's merge) is inside the boundary, and master itself is guarded by the `gate` check only. The self-hosted machines hold no release secret; treat them as writable by any pull request.

Adding a release workflow: hosted `runs-on`, no cache, `cargo-fetch` with `restore: 'false'`, `environment` on each job with a secret, its file in release-trust.sh and its tag covered by the environment's policy.

Build time, measured 2026-11-25 (cold, hosted; before = the releases up to 0.14.183): desktop Linux 5-24 → 23 min, macOS 83-96 → 83, Windows 30-39 → 36 (a desktop release still waits on macOS); Android 30-50 → 51; CLI 27 (x86_64), 19 (arm64), 36 (macOS), unchanged. `release-suite`'s iOS leg: 20 min on the MacBook, over 60 hosted.

## Release secrets and variables (EXP-1430)

The shared actions behind these workflows live in `../actions/` (see its
README; Niach/spezl calls the same ones). Every signing/upload step is
GATED: a missing secret = a `::warning::` and the unsigned/un-uploaded
fallback, never a red run, except where noted. "Person" = a human has to
create it in the vendor's console and paste it into the repo's Actions
secrets (the values live in KeePass, never in the repo). spezl needs its own
copies in Niach/spezl; the Apple ones can be the same values (same team).

| Name | Kind | Used by | What | Who provides |
|---|---|---|---|---|
| `MACOS_CERT_P12`, `MACOS_CERT_PASSWORD` | secret | `macos-app` | Developer ID Application cert (base64 .p12) | person (Apple Developer) |
| `NOTARY_KEY_ID`, `NOTARY_ISSUER_ID`, `NOTARY_KEY` | secret | `macos-app` | App Store Connect API key for notarytool (`NOTARY_KEY` = base64 .p8) | person (App Store Connect) |
| `IOS_DIST_CERT_P12`, `IOS_DIST_CERT_PASSWORD` | secret | `apple-signing` | Apple Development + Distribution certs (base64 .p12) | person |
| `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_CONTENT` | secret | `build-ios.yml`, `testflight-upload` | App Store Connect API key (profiles + TestFlight upload) | person |
| `GLITCHTIP_AUTH_TOKEN`, `CF_ACCESS_CLIENT_ID`, `CF_ACCESS_CLIENT_SECRET` | secret | `build-ios.yml` | #LOGS-2: dSYM upload to GlitchTip (upload-only token + Cloudflare Access service token); absent = step skipped | person |
| `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET` | secret | `windows-sign` | an Entra app registration with the "Artifact Signing Certificate Profile Signer" role | person (Azure; identity validation first). A PARTIAL set fails the Windows leg |
| `WINDOWS_SIGNING_ENDPOINT`, `WINDOWS_SIGNING_ACCOUNT`, `WINDOWS_SIGNING_PROFILE` | variable | `windows-sign` | Artifact Signing region endpoint, account, certificate profile | person |
| `UPDATE_SIGNING_KEY` | secret | `updater-feed`, the desktop build (`BINARIES_SIGNING_KEY`) | minisign secret key (`minisign -G -W`, base64 of the file) signing `SHA256SUMS.txt` and the AppImage's `binaries.sha256` (eDE's first-party screen consent) | person (generate once, keep in KeePass) |
| `UPDATE_SIGNING_PUBKEY` | variable | `updater-feed`, the desktop + CLI + eDE builds (`EXP_UPDATE_PUBKEY`) | the public key; compiled in, every update then MUST be signed. Set without the secret = the release FAILS | person (second line of the .pub) |
| `ANDROID_KEYSTORE_B64`, `RELEASE_STORE_PASSWORD`, `RELEASE_KEY_ALIAS`, `RELEASE_KEY_PASSWORD` | secret | `build-android.yml` | Play upload keystore | person |
| `PLAY_SERVICE_ACCOUNT_JSON` | secret | `play-upload` | Google Cloud service-account key, invited in Play Console as Release manager on the app | person. The Play app record + first upload must exist (the API cannot create apps) |
| `RELEASE_BOT_TOKEN` | secret | `bump-versions.yml` | token for the bump PR so `gate` runs on it (GITHUB_TOKEN PRs trigger no workflows) | person (optional) |
| `RUNNER_STATUS_TOKEN` | secret | `pick-runner.yml` | lists the self-hosted runners (Administration: read) | person (optional) |
| `GLITCHTIP_AUTH_TOKEN`, `CF_ACCESS_CLIENT_ID`, `CF_ACCESS_CLIENT_SECRET` | secret | `build-ede.yml` (releases) | #LOGS-2: `sentry-cli debug-files upload` of eDE's split debug info to GlitchTip (org `exponential`, project `ede`): an upload-only token and the Cloudflare Access service token in front of `glitchtip.exponential.at`. Missing = a notice, a failed upload = a warning | person |
| `CLOUD_IMAGE_SIGNING_KEY` / `CLOUD_IMAGE_SIGNING_PUBKEY` | secret / variable | `build-cloud-image.yml` | #EXP-2365: minisign pair signing the cloud guest image's `SHA256SUMS.txt` (the hosts pin the public key). Missing = an unsigned dry run | person |
| `CLOUD_IMAGE_S3_ACCESS_KEY`, `CLOUD_IMAGE_S3_SECRET_KEY` / `CLOUD_IMAGE_S3_ENDPOINT`, `CLOUD_IMAGE_S3_BUCKET`, `CLOUD_IMAGE_S3_REGION` | secret / variable | `build-cloud-image.yml` | Object Storage the cloud hosts pull `cloud-images/<version>/` from. Missing = dry run (prints the uploads) | person |
| `NPM_TOKEN`, `CARGO_REGISTRY_TOKEN`, `MAVEN_CENTRAL_USERNAME`, `MAVEN_CENTRAL_PASSWORD`, `SIGNING_KEY`, `SIGNING_PASSWORD`, `SWIFT_DIST_TOKEN` | secret | `release-eui.yml` | Exponential UI package publishing | person |

Turning on the signed updater feed: `minisign -G -W -p update.pub -s update.key`,
`UPDATE_SIGNING_KEY` = `base64 < update.key`, `UPDATE_SIGNING_PUBKEY` = line 2
of `update.pub`, then the next `desktop-v*` / `cli-v*` tag ships pinned
clients. Rotation needs one transition release (`../actions/updater-feed/README.md`).

Version bumps: Actions → `bump-versions` → pick the products; it opens a PR
(config `.github/release-versions.json`), a person tags after the merge.
Locally: `bun run bump:versions -- --dry-run desktop=patch android=patch ios=patch`.
